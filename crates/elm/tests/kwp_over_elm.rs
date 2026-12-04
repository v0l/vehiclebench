use std::sync::{Arc, Mutex};
use std::time::Duration;

use elm::{Elm, ElmKwp, KwpInit, parse_keywords};
use elm_sim::{Bus, Car, Profile, spawn};
use kline_sim::KlineEcu;
use kwp::{KeyBytes, KwpError, KwpService};

fn kwp(bus: Bus, init: KwpInit) -> (ElmKwp<link::PipeLink>, elm_sim::SimHandle) {
    let car = Car {
        bus,
        ..Car::default()
    };
    let (link, sim) = spawn(Profile::genuine(), car);
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    let k = ElmKwp::new(elm, 0x10, init, 0x33)
        .map_err(|e| e.error)
        .unwrap();
    (k, sim)
}

fn commands(k: &ElmKwp<link::PipeLink>) -> Vec<String> {
    k.elm()
        .transcript()
        .iter()
        .map(|e| e.command.clone())
        .collect()
}

#[test]
fn fast_init_selects_protocol_5_and_a_physical_header() {
    let (mut k, sim) = kwp(Bus::KwpFast, KwpInit::Fast);
    assert_eq!(
        k.keywords(),
        Some(KeyBytes {
            kb1: 0x6B,
            kb2: 0x8F
        })
    );
    let sent = commands(&k);
    for cmd in ["ATSP5", "ATH1", "ATFI", "ATKW", "ATSH8110F1"] {
        assert!(sent.iter().any(|c| c == cmd), "{cmd} not in {sent:?}");
    }
    assert_eq!(
        k.read_ecu_identification(0x90).unwrap(),
        b"SIMKLINE000000001"
    );
    assert_eq!(k.ecu(), 0x10);
    assert!(
        k.describe()
            .starts_with("KWP2000 to ECU 10 after fast init")
    );
    let log = sim.car.lock().unwrap().bus_log.clone();
    assert!(
        log.iter().any(|l| l.starts_with("tester 82 10 F1 1A 90")),
        "{log:?}"
    );
    k.close().unwrap();
}

#[test]
fn five_baud_init_on_protocol_4() {
    let (mut k, _sim) = kwp(Bus::Kwp5Baud, KwpInit::FiveBaud);
    assert_eq!(k.keywords().map(|k| k.kb1), Some(0x6B));
    let sent = commands(&k);
    for cmd in ["ATSP4", "ATIIA33", "ATSI"] {
        assert!(sent.iter().any(|c| c == cmd), "{cmd} not in {sent:?}");
    }
    let dtcs = k.read_dtcs_by_status(0x00, 0xFF00).unwrap();
    let shown: Vec<String> = dtcs
        .iter()
        .map(|d| format!("{} {}", d.code, d.status_text()))
        .collect();
    assert_eq!(shown, vec!["P0133 E0", "P0420 20", "P0300 60"]);
}

#[test]
fn response_pending_then_the_answer_on_one_prompt() {
    let (mut k, _sim) = kwp(Bus::KwpFast, KwpInit::Fast);
    assert_eq!(k.read_local_identifier(0x02).unwrap(), vec![0x82]);
    assert_eq!(k.pending_seen(), 1);
}

#[test]
fn negative_answer_is_named() {
    let (mut k, _sim) = kwp(Bus::KwpFast, KwpInit::Fast);
    let err = k.read_ecu_identification(0x99).unwrap_err();
    assert_eq!(
        err.to_string(),
        "ECU 10 refused service 1A: NRC 31 requestOutOfRange"
    );
}

#[test]
fn busy_is_asked_again() {
    let ecu = Arc::new(Mutex::new(KlineEcu {
        init: kline_sim::InitSupport::FastOnly,
        busy_once: true,
        ..KlineEcu::default()
    }));
    let car = Car {
        bus: Bus::KwpFast,
        kline: Some(ecu.clone()),
        ..Car::default()
    };
    let (link, _sim) = spawn(Profile::genuine(), car);
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    let mut k = ElmKwp::new(elm, 0x10, KwpInit::Fast, 0x33)
        .map_err(|e| e.error)
        .unwrap();
    assert_eq!(k.read_ecu_identification(0x94).unwrap(), b"SIM-SW-0.1");
    assert_eq!(ecu.lock().unwrap().requests.len(), 2);
}

#[test]
fn wrong_init_says_which_to_try() {
    let car = Car {
        bus: Bus::Kwp5Baud,
        ..Car::default()
    };
    let (link, _sim) = spawn(Profile::genuine(), car);
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    let err = match ElmKwp::new(elm, 0x10, KwpInit::Fast, 0x33) {
        Ok(_) => panic!("fast init worked on a 5 baud only ECU"),
        Err(e) => e.error,
    };
    let text = err.to_string();
    assert!(text.contains("ATFI answered"), "{text}");
    assert!(text.contains("try --init 5baud"), "{text}");
}

#[test]
fn a_can_car_does_not_answer_a_kwp_init() {
    let (link, _sim) = spawn(Profile::genuine(), Car::default());
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    let err = ElmKwp::new(elm, 0x10, KwpInit::Fast, 0x33)
        .map(|_| ())
        .unwrap_err();
    assert!(matches!(err.error, KwpError::Adapter(_)), "{}", err.error);
}

#[test]
fn an_ecu_that_does_not_answer_is_no_response() {
    let ecu = Arc::new(Mutex::new(KlineEcu {
        init: kline_sim::InitSupport::FastOnly,
        ..KlineEcu::default()
    }));
    let car = Car {
        bus: Bus::KwpFast,
        kline: Some(ecu.clone()),
        ..Car::default()
    };
    let (link, _sim) = spawn(Profile::genuine(), car);
    let mut elm = Elm::with_timeouts(
        link,
        elm::Timeouts {
            command: Duration::from_millis(500),
            ..elm::Timeouts::default()
        },
    );
    elm.initialize().unwrap();
    let mut k = ElmKwp::new(elm, 0x11, KwpInit::Fast, 0x33)
        .map_err(|e| e.error)
        .unwrap();
    let err = k.tester_present().unwrap_err();
    assert!(
        matches!(err, KwpError::NoResponse { service: 0x3E, .. }),
        "{err}"
    );
}

#[test]
fn write_services_never_reach_the_adapter() {
    let (mut k, sim) = kwp(Bus::KwpFast, KwpInit::Fast);
    let err = k.request(&[0x14, 0xFF, 0x00]).unwrap_err();
    assert!(
        matches!(err, KwpError::WriteNotAllowed { service: 0x14 }),
        "{err}"
    );
    assert!(!commands(&k).iter().any(|c| c.starts_with("14")));
    let ecu = sim.car.lock().unwrap().kline.clone().unwrap();
    assert!(ecu.lock().unwrap().requests.is_empty());
    assert_eq!(
        k.request_write(&[0x14, 0xFF, 0x00]).unwrap_err().nrc(),
        Some(0x22)
    );
}

#[test]
fn keyword_line_parsing() {
    assert_eq!(parse_keywords("1:EB 2:8F"), Some((0xEB, 0x8F)));
    assert_eq!(parse_keywords("1:08 2:08"), Some((0x08, 0x08)));
    assert_eq!(parse_keywords("OK"), None);
}
