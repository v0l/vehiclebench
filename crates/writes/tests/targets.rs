use std::time::Duration;

use elm::{Elm, ElmTransport, ObdReads, Timeouts};
use elm_sim::{Bus, Car, Profile, SimHandle, spawn};
use isotp::{CanChannel, CanId, IsoTpConfig, VirtualBus};
use uds::UdsClient;
use writes::*;

const ECU: CanId = CanId::standard(0x7E0);

fn fast() -> Timeouts {
    Timeouts {
        command: Duration::from_millis(500),
        reset: Duration::from_millis(800),
        search: Duration::from_secs(2),
        recover: Duration::from_millis(400),
    }
}

fn elm(profile: Profile, car: Car) -> (Elm<link::PipeLink>, SimHandle) {
    let (link, sim) = spawn(profile, car);
    let mut elm = Elm::with_timeouts(link, fast());
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    (elm, sim)
}

fn accepting() -> Car {
    Car {
        allow_clear: true,
        ..Car::default()
    }
}

fn clear(elm: &mut Elm<link::PipeLink>, ecu: CanId, gate: &mut Gate) -> Report {
    let allow = gate
        .allow(ecu, &Function::ObdClear, &ecu.to_string())
        .unwrap();
    let mut t = ObdTarget::new(elm, ecu).unwrap();
    gate.run(&mut t, Some(&allow), &Function::ObdClear)
}

#[test]
fn obd_clear_on_a_simulator_that_accepts_is_done_and_the_codes_are_gone() {
    let (mut elm, sim) = elm(Profile::genuine(), accepting());
    let r = clear(&mut elm, ECU, &mut Gate::on());
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.battery, Some(12.6));
    assert_eq!(sim.car.lock().unwrap().clears, 1);
    let codes = elm.read_dtcs().unwrap();
    assert!(codes.stored.iter().all(|g| g.codes.is_empty()));
    let sent: Vec<&str> = elm
        .transcript()
        .iter()
        .map(|e| e.command.as_str())
        .collect();
    let at = sent.iter().position(|c| *c == "04").unwrap();
    assert_eq!(sent[at - 1], "ATSH7E0");
    assert_eq!(sent[at + 1], "ATSH7DF");
}

#[test]
fn the_simulators_refused_clear_reports_not_done() {
    let (mut elm, sim) = elm(Profile::genuine(), Car::default());
    let r = clear(&mut elm, ECU, &mut Gate::on());
    assert!(!r.done());
    assert!(r.sent());
    assert_eq!(r.nrc(), Some(0x22));
    assert!(
        r.text()
            .contains("not done: clear trouble codes (OBD mode 04) on 7E0: 7E8 refused it with NRC 22 conditionsNotCorrect"),
        "{}",
        r.text()
    );
    assert_eq!(sim.car.lock().unwrap().stored.len(), 3);
}

#[test]
fn obd_clear_on_29_bit_can() {
    let car = Car {
        bus: Bus::Can29,
        ..accepting()
    };
    let (mut elm, sim) = elm(Profile::genuine(), car);
    let ecu = CanId::extended(0x18DA_10F1);
    let r = clear(&mut elm, ecu, &mut Gate::on());
    assert!(r.done(), "{}", r.text());
    assert_eq!(sim.car.lock().unwrap().clears, 1);
}

#[test]
fn obd_clear_to_an_ecu_that_is_not_there_is_not_done() {
    let (mut elm, sim) = elm(Profile::genuine(), accepting());
    let r = clear(&mut elm, CanId::standard(0x7E3), &mut Gate::on());
    assert_eq!(
        r.outcome,
        Outcome::NotDone(NotDone::NoReply),
        "{}",
        r.text()
    );
    assert_eq!(sim.car.lock().unwrap().clears, 0);
    assert!(elm.read_dtcs().unwrap().stored[0].codes.len() == 3);
}

#[test]
fn low_adapter_voltage_refuses_the_clear_before_it_is_sent() {
    let low = Profile {
        voltage: "11.1V".into(),
        ..Profile::genuine()
    };
    let (mut elm, sim) = elm(low, accepting());
    let before = elm.transcript().len();
    let r = clear(&mut elm, ECU, &mut Gate::on());
    assert!(matches!(
        r.outcome,
        Outcome::Refused(Refusal::BatteryLow { .. })
    ));
    assert!(!r.sent());
    assert_eq!(sim.car.lock().unwrap().clears, 0);
    let sent: Vec<&str> = elm.transcript()[before..]
        .iter()
        .map(|e| e.command.as_str())
        .collect();
    assert_eq!(sent, vec!["ATRV"]);
}

#[test]
fn obd_clear_is_not_offered_on_kline() {
    let car = Car {
        bus: Bus::Iso9141,
        ..accepting()
    };
    let (mut elm, _sim) = elm(Profile::genuine(), car);
    let err = ObdTarget::new(&mut elm, ECU).err().unwrap();
    assert!(err.contains("only on CAN"), "{err}");
}

#[test]
fn obd_clear_without_a_token_through_the_simulator_sends_nothing() {
    let (mut elm, sim) = elm(Profile::genuine(), accepting());
    let before = elm.transcript().len();
    let mut gate = Gate::on();
    let allow = gate
        .allow(CanId::standard(0x7E1), &Function::ObdClear, "7E1")
        .unwrap();
    let mut t = ObdTarget::new(&mut elm, ECU).unwrap();
    let none = gate.run(&mut t, None, &Function::ObdClear);
    let other = gate.run(&mut t, Some(&allow), &Function::ObdClear);
    assert!(!none.sent() && !other.sent());
    assert_eq!(elm.transcript().len(), before);
    assert_eq!(sim.car.lock().unwrap().clears, 0);
}

fn uds_elm(car: Car) -> (UdsClient<ElmTransport<link::PipeLink>>, SimHandle) {
    let (elm, sim) = elm(Profile::genuine(), car);
    let t = ElmTransport::new(elm, IsoTpConfig::obd_11bit(0))
        .map_err(|e| e.error)
        .unwrap();
    (UdsClient::new(t), sim)
}

fn uds_accepting() -> Car {
    let mut car = Car::default();
    car.uds.as_mut().unwrap().allow_clear = true;
    car
}

#[test]
fn uds_clear_through_the_elm_reads_atrv_and_f186_and_is_done() {
    let (mut c, sim) = uds_elm(uds_accepting());
    let f = Function::UdsClear { group: 0xFF_FFFF };
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &f, "7E0").unwrap();
    let r = gate.run(&mut UdsTarget::through_elm(&mut c), Some(&allow), &f);
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.battery, Some(12.6));
    assert_eq!(r.session, Some(0x01));
    assert!(
        sim.car
            .lock()
            .unwrap()
            .uds
            .as_ref()
            .unwrap()
            .dtcs
            .is_empty()
    );
}

#[test]
fn uds_clear_refused_by_the_simulator_is_not_done() {
    let (mut c, _sim) = uds_elm(Car::default());
    let f = Function::UdsClear { group: 0xFF_FFFF };
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &f, "7E0").unwrap();
    let r = gate.run(&mut UdsTarget::through_elm(&mut c), Some(&allow), &f);
    assert!(!r.done());
    assert_eq!(r.nrc(), Some(0x22));
    assert!(
        r.text().contains("NRC 22 conditionsNotCorrect"),
        "{}",
        r.text()
    );
}

fn uds_can(
    car: Car,
) -> (
    UdsClient<CanChannel<isotp::VirtualPort>>,
    elm_sim::CanEcuHandle,
) {
    let bus = VirtualBus::new();
    let config = IsoTpConfig::obd_11bit(0);
    let ecu = elm_sim::serve_can(
        bus.port("ecu"),
        config.reversed(),
        std::sync::Arc::new(std::sync::Mutex::new(car)),
    );
    (
        UdsClient::new(CanChannel::new(bus.port("tester"), config)),
        ecu,
    )
}

#[test]
fn uds_on_bare_can_reads_the_voltage_from_f442() {
    let (mut c, ecu) = uds_can(uds_accepting());
    let f = Function::UdsClear { group: 0xFF_FFFF };
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &f, "7E0").unwrap();
    let r = gate.run(
        &mut UdsTarget::reading_voltage_from_the_ecu(&mut c),
        Some(&allow),
        &f,
    );
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.battery, Some(12.6));
    ecu.stop().unwrap();
}

#[test]
fn uds_routine_in_the_default_session_is_refused_before_sending() {
    let (mut c, ecu) = uds_can(Car::default());
    let f = Function::routine_start(0x0203, Vec::new());
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &f, "7E0").unwrap();
    let r = gate.run(
        &mut UdsTarget::reading_voltage_from_the_ecu(&mut c),
        Some(&allow),
        &f,
    );
    assert!(matches!(
        r.outcome,
        Outcome::Refused(Refusal::Session { have: 0x01, .. })
    ));
    assert!(!c.log().iter().any(|x| x.request[0] == 0x31));
    ecu.stop().unwrap();
}

#[test]
fn uds_routine_and_write_did_in_the_extended_session_are_not_done_on_the_simulator() {
    let (mut c, ecu) = uds_can(Car::default());
    c.session_control(0x03).unwrap();
    for f in [
        Function::routine_start(0x0203, Vec::new()),
        Function::write_did(0xF199, vec![0x26, 0x01, 0x02]),
    ] {
        let mut gate = Gate::on();
        let allow = gate.allow(ECU, &f, "7E0").unwrap();
        let r = gate.run(
            &mut UdsTarget::reading_voltage_from_the_ecu(&mut c),
            Some(&allow),
            &f,
        );
        assert!(!r.done(), "{f}");
        assert_eq!(r.nrc(), Some(0x11), "{}", r.text());
        assert!(r.text().contains("serviceNotSupported"), "{}", r.text());
    }
    ecu.stop().unwrap();
}

#[test]
fn ecu_addresses_pair_up() {
    assert_eq!(response_id(ECU), Some(CanId::standard(0x7E8)));
    assert_eq!(
        request_id(CanId::standard(0x7E9)),
        Some(CanId::standard(0x7E1))
    );
    assert_eq!(
        request_id(CanId::extended(0x18DA_F110)),
        Some(CanId::extended(0x18DA_10F1))
    );
    assert_eq!(request_id_of(&elm::EcuId::Can(0x7E8)), Some(ECU));
    assert_eq!(request_id_of(&elm::EcuId::Legacy(0x10)), None);
}
