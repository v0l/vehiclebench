use std::time::Duration;

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use elm::{EcuId, Elm, ObdReads, Timeouts};
use elm_sim::{Car, Profile, spawn, spawn_network};

fn fast() -> Timeouts {
    Timeouts {
        command: Duration::from_millis(1500),
        reset: Duration::from_millis(800),
        search: Duration::from_secs(3),
        recover: Duration::from_millis(400),
    }
}

fn on(name: &str) -> (Elm<link::PipeLink>, Runner, elm_sim::SimHandle) {
    let runner = Runner::start(Network::new(parse(shipped(name).unwrap().text).unwrap()));
    let (link, sim) = spawn_network(Profile::genuine(), runner.port("elm"));
    let mut elm = Elm::with_timeouts(link, fast());
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    (elm, runner, sim)
}

fn ids(found: &[elm::FoundModule]) -> Vec<(String, &'static str)> {
    found
        .iter()
        .map(|f| (f.ecu.to_string(), f.speaks()))
        .collect()
}

#[test]
fn a_scan_finds_every_module_of_the_ev_with_what_it_speaks() {
    let (mut elm, runner, _sim) = on("ev");
    let found = elm.find_modules().unwrap();
    assert_eq!(
        ids(&found),
        vec![
            ("7E8".to_string(), "OBD-II and UDS"),
            ("7EA".to_string(), "UDS"),
            ("7EB".to_string(), "UDS"),
            ("7EC".to_string(), "OBD-II and UDS"),
            ("7ED".to_string(), "OBD-II"),
        ]
    );
    runner.stop();
}

#[test]
fn a_module_taken_offline_is_missing_from_the_next_scan() {
    let (mut elm, runner, _sim) = on("petrol");
    let before = elm.find_modules().unwrap();
    assert_eq!(before.len(), 2);
    runner.with(|n| n.set_online("gearbox", false)).unwrap();
    let after = elm.find_modules().unwrap();
    assert_eq!(ids(&after), vec![("7E8".to_string(), "OBD-II and UDS")]);
    runner.with(|n| n.set_online("gearbox", true)).unwrap();
    assert_eq!(elm.find_modules().unwrap().len(), 2);
    runner.stop();
}

#[test]
fn stored_codes_come_back_per_module() {
    let (mut elm, runner, _sim) = on("petrol");
    let codes = elm.read_dtcs().unwrap();
    let stored: Vec<(String, Vec<String>)> = codes
        .stored
        .iter()
        .map(|g| {
            (
                g.ecu.to_string(),
                g.codes.iter().map(|c| c.to_string()).collect(),
            )
        })
        .collect();
    assert_eq!(
        stored,
        vec![
            (
                "7E8".to_string(),
                vec!["P0301".to_string(), "P0420".to_string()]
            ),
            ("7E9".to_string(), vec!["P0700".to_string()]),
        ]
    );
    runner.stop();
}

#[test]
fn the_29_bit_scan_finds_three_modules() {
    let (mut elm, runner, _sim) = on("car29");
    let found = elm.find_modules().unwrap();
    let ecus: Vec<EcuId> = found.iter().map(|f| f.ecu).collect();
    assert_eq!(
        ecus,
        vec![
            EcuId::Can(0x18DA_F110),
            EcuId::Can(0x18DA_F118),
            EcuId::Can(0x18DA_F140)
        ]
    );
    assert_eq!(elm.read_vin().unwrap(), "SIMCAN29000000001");
    runner.stop();
}

#[test]
fn the_built_in_car_is_one_module() {
    let (link, _sim) = spawn(Profile::genuine(), Car::default());
    let mut elm = Elm::with_timeouts(link, fast());
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let found = elm.find_modules().unwrap();
    assert_eq!(ids(&found), vec![("7E8".to_string(), "OBD-II and UDS")]);
}
