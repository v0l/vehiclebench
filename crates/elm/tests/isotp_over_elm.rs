use std::time::Duration;

use elm::{Elm, ElmTransport};
use elm_sim::{Bus, Car, Profile, spawn};
use isotp::{CanId, IsoTpConfig, Transport, TransportError};

fn transport(car: Car) -> (ElmTransport<link::PipeLink>, elm_sim::SimHandle) {
    let bus = car.bus;
    let (link, sim) = spawn(Profile::genuine(), car);
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let config = if bus == Bus::Can29 {
        IsoTpConfig::obd_29bit(0x10)
    } else {
        IsoTpConfig::obd_11bit(0)
    };
    let t = ElmTransport::new(elm, config).map_err(|e| e.error).unwrap();
    (t, sim)
}

fn exchange(t: &mut impl Transport, req: &[u8]) -> Vec<Vec<u8>> {
    t.send(req).unwrap();
    let mut out = Vec::new();
    while let Some(r) = t.recv(Duration::from_millis(10)).unwrap() {
        out.push(r.payload);
    }
    out
}

#[test]
fn setup_sends_header_filter_and_flow_control_commands() {
    let (t, _sim) = transport(Car::default());
    let sent: Vec<&str> = t
        .elm()
        .transcript()
        .iter()
        .map(|e| e.command.as_str())
        .collect();
    for cmd in [
        "ATCAF0",
        "ATSH7E0",
        "ATCRA7E8",
        "ATFCSH7E0",
        "ATFCSD300000",
        "ATFCSM1",
    ] {
        assert!(sent.contains(&cmd), "{cmd} missing from {sent:?}");
    }
}

#[test]
fn single_frame_request_and_multi_frame_answer() {
    let (mut t, sim) = transport(Car::default());
    let answers = exchange(&mut t, &[0x22, 0xF1, 0x90]);
    assert_eq!(answers.len(), 1);
    assert_eq!(&answers[0][..3], &[0x62, 0xF1, 0x90]);
    assert_eq!(&answers[0][3..], b"1D4GP00R55B123456");
    let log = sim.car.lock().unwrap().bus_log.clone();
    assert!(log.iter().any(|l| l == "tester 7E0 03 22 F1 90"), "{log:?}");
    assert!(log.iter().any(|l| l == "fc 7E0 30 00 00"), "{log:?}");
}

#[test]
fn pending_then_answer_arrive_in_one_reply() {
    let (mut t, _sim) = transport(Car::default());
    let answers = exchange(&mut t, &[0x22, 0xF1, 0x8C]);
    assert_eq!(answers[0], vec![0x7F, 0x22, 0x78]);
    assert_eq!(&answers[1][..3], &[0x62, 0xF1, 0x8C]);
}

#[test]
fn multi_frame_request_waits_for_flow_control() {
    let (mut t, sim) = transport(Car::default());
    let req = [0x22, 0xF1, 0x90, 0xF1, 0x87, 0xF1, 0x8C, 0xF1, 0x95];
    let answers = exchange(&mut t, &req);
    let last = answers.last().unwrap();
    assert_eq!(last[0], 0x62);
    assert!(last.windows(2).any(|w| w == [0xF1, 0x95]));
    let car = sim.car.lock().unwrap();
    assert_eq!(car.uds.as_ref().unwrap().requests.last().unwrap(), &req);
    let sent: Vec<&str> = t
        .elm()
        .transcript()
        .iter()
        .map(|e| e.command.as_str())
        .collect();
    assert!(sent.contains(&"100922F190F187F1"), "{sent:?}");
    assert!(sent.contains(&"218CF195"), "{sent:?}");
}

#[test]
fn block_size_from_the_ecu_is_honoured() {
    let mut car = Car::default();
    car.uds.as_mut().unwrap().block_size = 1;
    let (mut t, sim) = transport(car);
    let mut req = vec![0x22];
    for _ in 0..10 {
        req.extend_from_slice(&[0xF1, 0x90]);
    }
    let answers = exchange(&mut t, &req);
    assert_eq!(answers.last().unwrap()[0], 0x62);
    let sent: Vec<String> = t
        .elm()
        .transcript()
        .iter()
        .map(|e| e.command.clone())
        .collect();
    assert!(!sent.iter().any(|c| c == "ATR0"), "{sent:?}");
    assert_eq!(
        sim.car
            .lock()
            .unwrap()
            .uds
            .as_ref()
            .unwrap()
            .requests
            .last(),
        Some(&req)
    );
}

#[test]
fn long_block_is_sent_with_responses_off() {
    let (mut t, _sim) = transport(Car::default());
    let mut req = vec![0x22];
    for _ in 0..12 {
        req.extend_from_slice(&[0xF1, 0x87]);
    }
    let answers = exchange(&mut t, &req);
    assert_eq!(answers.last().unwrap()[0], 0x62);
    let sent: Vec<String> = t
        .elm()
        .transcript()
        .iter()
        .map(|e| e.command.clone())
        .collect();
    let r0 = sent.iter().position(|c| c == "ATR0").expect("ATR0 sent");
    let r1 = sent.iter().position(|c| c == "ATR1").expect("ATR1 sent");
    assert!(r0 < r1);
}

#[test]
fn lost_flow_control_through_the_adapter() {
    let mut car = Car::default();
    car.uds.as_mut().unwrap().drop_flow_control = true;
    let (mut t, _sim) = transport(car);
    let err = t
        .send(&[0x22, 0xF1, 0x90, 0xF1, 0x87, 0xF1, 0x8C, 0xF1])
        .unwrap_err();
    assert!(
        matches!(err, TransportError::FlowControlTimeout { id, .. } if id == CanId::standard(0x7E8)),
        "{err}"
    );
}

#[test]
fn functional_request_switches_headers_and_back() {
    let (mut t, _sim) = transport(Car::default());
    t.send_functional(&[0x3E, 0x00]).unwrap();
    let r = t.recv(Duration::from_millis(10)).unwrap().unwrap();
    assert_eq!(r.payload, vec![0x7E, 0x00]);
    let answers = exchange(&mut t, &[0x10, 0x03]);
    assert_eq!(answers[0][..2], [0x50, 0x03]);
    let sent: Vec<&str> = t
        .elm()
        .transcript()
        .iter()
        .map(|e| e.command.as_str())
        .collect();
    let f = sent.iter().position(|c| *c == "ATSH7DF").unwrap();
    let back = sent.iter().rposition(|c| *c == "ATSH7E0").unwrap();
    assert!(f < back, "{sent:?}");
    assert!(sent.contains(&"ATCRA"));
}

#[test]
fn twenty_nine_bit_ids_use_cp_and_sh() {
    let car = Car {
        bus: Bus::Can29,
        ..Car::default()
    };
    let (mut t, _sim) = transport(car);
    let answers = exchange(&mut t, &[0x22, 0xF1, 0x90]);
    assert_eq!(&answers[0][3..], b"1D4GP00R55B123456");
    let sent: Vec<&str> = t
        .elm()
        .transcript()
        .iter()
        .map(|e| e.command.as_str())
        .collect();
    assert!(sent.contains(&"ATCP18"), "{sent:?}");
    assert!(sent.contains(&"ATSHDA10F1"), "{sent:?}");
    assert!(sent.contains(&"ATCRA18DAF110"), "{sent:?}");
}

#[test]
fn wrong_receive_filter_gives_nothing() {
    let (link, _sim) = spawn(Profile::genuine(), Car::default());
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let config = IsoTpConfig::physical(CanId::standard(0x7E1), CanId::standard(0x7E9));
    let mut t = ElmTransport::new(elm, config).map_err(|e| e.error).unwrap();
    assert!(exchange(&mut t, &[0x22, 0xF1, 0x90]).is_empty());
}

#[test]
fn kline_protocol_is_refused_for_iso_tp() {
    let car = Car {
        bus: Bus::Iso9141,
        ..Car::default()
    };
    let (link, _sim) = spawn(Profile::genuine(), car);
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let Err(setup) = ElmTransport::new(elm, IsoTpConfig::obd_11bit(0)) else {
        panic!("ISO-TP on K-line should be refused");
    };
    let err = setup.error;
    assert!(err.to_string().contains("ISO 9141-2"), "{err}");
}
