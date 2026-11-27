use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use elm::{Elm, ElmTransport};
use elm_sim::{Bus, Car, Profile, UdsEcu, serve_can, spawn};
use isotp::{CanChannel, CanId, IsoTpConfig, Transport, VirtualBus};
use uds::*;

struct Key;

impl KeyAlgorithm for Key {
    fn name(&self) -> &str {
        "simulator test algorithm"
    }
    fn key(&self, _level: u8, seed: &[u8]) -> Result<Vec<u8>, String> {
        Ok(UdsEcu::simulator_key(seed))
    }
}

fn fixtures() -> Vec<(String, Vec<u8>, Vec<Vec<u8>>)> {
    let hex = |s: &str| -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    };
    include_str!("fixtures/uds_answers.txt")
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (name, rest) = l.split_once(':').unwrap();
            let (req, ans) = rest.split_once("=>").unwrap();
            (
                name.trim().to_string(),
                hex(req),
                ans.split('|').map(hex).collect(),
            )
        })
        .collect()
}

#[test]
fn fixture_answers_are_what_the_simulator_sends() {
    for (name, req, answers) in fixtures() {
        let mut ecu = UdsEcu::new(elm_sim::SIM_VIN);
        if name == "session_default_short" {
            let got = ecu.handle(&[0x10, 0x81], Instant::now()).unwrap();
            assert!(got.is_empty());
            continue;
        }
        if name == "security_wrong_session" {
            ecu.handle(&[0x10, 0x01], Instant::now());
        }
        let got = ecu.handle(&req, Instant::now()).unwrap();
        assert_eq!(got, answers, "{name}");
    }
}

fn elm_client(car: Car) -> (UdsClient<ElmTransport<link::PipeLink>>, elm_sim::SimHandle) {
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
    (UdsClient::new(t), sim)
}

fn can_client(
    car: Car,
) -> (
    UdsClient<CanChannel<isotp::VirtualPort>>,
    elm_sim::CanEcuHandle,
    Arc<Mutex<Car>>,
) {
    let bus = VirtualBus::new();
    let config = IsoTpConfig::obd_11bit(0);
    let car = Arc::new(Mutex::new(car));
    let ecu = serve_can(bus.port("ecu"), config.reversed(), car.clone());
    let t = CanChannel::new(bus.port("tester"), config);
    (UdsClient::new(t), ecu, car)
}

fn journey<T: Transport>(c: &mut UdsClient<T>) {
    assert_eq!(c.session_control(0x03).unwrap().p2_ms, 50);
    c.tester_present().unwrap();
    assert_eq!(c.read_did(DID_ACTIVE_SESSION).unwrap(), vec![0x03]);
    assert_eq!(c.read_did(DID_VIN).unwrap(), b"1D4GP00R55B123456");
    assert_eq!(c.read_did(DID_ECU_SERIAL_NUMBER).unwrap(), b"SIM0000000042");
    assert!(c.pending_seen() >= 1);
    let v = c
        .read_dids(&[
            DID_SPARE_PART_NUMBER,
            DID_SUPPLIER_SOFTWARE_VERSION,
            DID_VIN,
        ])
        .unwrap();
    assert_eq!(v.len(), 3);
    assert_eq!(c.dtc_count(0xFF).unwrap().count, 4);
    assert_eq!(c.dtcs_by_status(0x08).unwrap().records.len(), 3);
    assert_eq!(c.supported_dtcs().unwrap().records.len(), 4);
    let snap = c.snapshot(UdsDtc(0x030000), 0xFF).unwrap();
    assert_eq!(snap.records[0].0, 0x01);
    let ext = c.extended_data(UdsDtc(0x030000), 0xFF).unwrap();
    assert_eq!(ext.records.len(), 1);
    assert_eq!(c.read_did(0x1234).unwrap_err().nrc(), Some(0x31));
    assert_eq!(
        c.security_access(0x01, &Key).unwrap(),
        SecurityOutcome::Unlocked
    );
    assert_eq!(
        c.security_access(0x01, &Key).unwrap(),
        SecurityOutcome::AlreadyUnlocked
    );
    assert!(matches!(
        c.clear_dtcs(GROUP_ALL, &WriteGuard::off()).unwrap_err(),
        UdsError::WriteNotAllowed { .. }
    ));
    let ecu = c.target();
    let err = c
        .clear_dtcs(GROUP_ALL, &WriteGuard::off().allow(ecu))
        .unwrap_err();
    assert_eq!(err.nrc(), Some(0x22));
}

#[test]
fn uds_journey_through_the_elm_simulator() {
    let (mut c, sim) = elm_client(Car::default());
    journey(&mut c);
    let car = sim.car.lock().unwrap();
    let ecu = car.uds.as_ref().unwrap();
    assert_eq!(ecu.dtcs.len(), 4);
    assert_eq!(ecu.clear_requests, 1);
}

#[test]
fn answer_after_the_adapter_gave_up_is_named_not_called_endless_pending() {
    let mut car = Car::default();
    car.uds.as_mut().unwrap().answer_after_adapter_gives_up = true;
    let (mut c, _sim) = elm_client(car);
    assert_eq!(c.read_did(DID_VIN).unwrap(), b"1D4GP00R55B123456");
    let err = c.read_did(DID_ECU_SERIAL_NUMBER).unwrap_err();
    assert!(
        err.to_string()
            .contains("the adapter stopped listening before the answer came"),
        "{err}"
    );
    assert_eq!(c.read_did(DID_VIN).unwrap(), b"1D4GP00R55B123456");
}

#[test]
fn uds_journey_on_29_bit_can_through_the_elm_simulator() {
    let car = Car {
        bus: Bus::Can29,
        ..Car::default()
    };
    let (mut c, _sim) = elm_client(car);
    journey(&mut c);
}

#[test]
fn uds_journey_on_the_in_process_can_bus() {
    let (mut c, ecu, car) = can_client(Car::default());
    journey(&mut c);
    ecu.stop().unwrap();
    assert_eq!(car.lock().unwrap().uds.as_ref().unwrap().clear_requests, 1);
}

#[test]
fn allowed_clear_on_an_ecu_that_accepts_it() {
    let mut car = Car::default();
    car.uds.as_mut().unwrap().allow_clear = true;
    let (mut c, ecu, car) = can_client(car);
    let target = c.target();
    c.clear_dtcs(GROUP_ALL, &WriteGuard::off().allow(target))
        .unwrap();
    assert_eq!(c.supported_dtcs().unwrap().records.len(), 0);
    ecu.stop().unwrap();
    assert!(car.lock().unwrap().uds.as_ref().unwrap().dtcs.is_empty());
}

#[test]
fn session_drops_to_default_after_the_s3_timeout() {
    let mut car = Car::default();
    car.uds.as_mut().unwrap().s3 = Duration::from_millis(150);
    let (mut c, ecu, _car) = can_client(car);
    c.session_control(0x03).unwrap();
    std::thread::sleep(Duration::from_millis(80));
    c.tester_present().unwrap();
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(c.read_did(DID_ACTIVE_SESSION).unwrap(), vec![0x03]);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(c.read_did(DID_ACTIVE_SESSION).unwrap(), vec![0x01]);
    ecu.stop().unwrap();
}

#[test]
fn functional_tester_present_keeps_the_session() {
    let mut car = Car::default();
    car.uds.as_mut().unwrap().s3 = Duration::from_millis(150);
    let (mut c, ecu, car) = can_client(car);
    c.session_control(0x03).unwrap();
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(70));
        c.tester_present_functional().unwrap();
    }
    assert_eq!(c.read_did(DID_ACTIVE_SESSION).unwrap(), vec![0x03]);
    ecu.stop().unwrap();
    let car = car.lock().unwrap();
    let reqs = &car.uds.as_ref().unwrap().requests;
    assert_eq!(reqs.iter().filter(|r| **r == [0x3E, 0x80]).count(), 4);
}

#[test]
fn programming_session_is_refused_with_a_name() {
    let (mut c, ecu, _car) = can_client(Car::default());
    let err = c.session_control(0x02).unwrap_err();
    assert_eq!(
        err.to_string(),
        "7E8 refused service 10: NRC 22 conditionsNotCorrect"
    );
    ecu.stop().unwrap();
}

#[test]
fn block_size_and_st_min_from_the_simulated_ecu() {
    let mut car = Car::default();
    {
        let u = car.uds.as_mut().unwrap();
        u.block_size = 2;
        u.st_min = 5;
    }
    let (mut c, ecu, car) = can_client(car);
    let dids: Vec<u16> = std::iter::repeat_n(DID_VIN, 12).collect();
    let start = Instant::now();
    assert_eq!(c.read_dids(&dids).unwrap().len(), 12);
    assert!(start.elapsed() >= Duration::from_millis(5));
    ecu.stop().unwrap();
    assert_eq!(
        car.lock()
            .unwrap()
            .uds
            .as_ref()
            .unwrap()
            .requests
            .last()
            .unwrap()
            .len(),
        25
    );
}

#[test]
fn target_ids() {
    let (c, ecu, _car) = can_client(Car::default());
    assert_eq!(c.target(), CanId::standard(0x7E0));
    drop(c);
    ecu.stop().unwrap();
}
