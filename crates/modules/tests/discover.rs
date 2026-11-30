use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use can_net_sim::shipped::{SHIPPED, shipped};
use can_net_sim::{Network, Runner, parse};
use elm::{CanObd, Elm, ObdReads, Protocol, Timeouts};
use elm_sim::{Profile, spawn_network};
use isotp::{CanChannel, CanId, IsoTpConfig};
use modules::{
    CanProbe, ElmProbe, IdValue, NameFrom, Options, Probe, ProbeError, Progress, Scan, ScanProfile,
    Speaks, Stage, State, by_network, discover, read_only,
};

fn fast() -> Timeouts {
    Timeouts {
        command: Duration::from_millis(1500),
        reset: Duration::from_millis(800),
        search: Duration::from_secs(3),
        recover: Duration::from_millis(400),
    }
}

fn opts() -> Options {
    Options {
        wait: Duration::from_millis(40),
        read_wait: Duration::from_millis(1000),
        ..Options::default()
    }
}

fn runner(name: &str) -> Runner {
    Runner::start(Network::new(parse(shipped(name).unwrap().text).unwrap()))
}

fn elm_on(runner: &Runner) -> (Elm<link::PipeLink>, elm_sim::SimHandle) {
    let (link, sim) = spawn_network(Profile::genuine(), runner.port("elm"));
    let mut elm = Elm::with_timeouts(link, fast());
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    (elm, sim)
}

fn can_on(runner: &Runner, extended: bool) -> CanObd<CanChannel<can_net_sim::NetPort>> {
    let config = if extended {
        IsoTpConfig::obd_29bit(0x10)
    } else {
        IsoTpConfig::obd_11bit(0)
    };
    let protocol = Protocol {
        number: if extended { 7 } else { 6 },
        name: format!("ISO 15765-4 (CAN {}/500)", if extended { 29 } else { 11 }),
        auto: false,
    };
    CanObd::new(CanChannel::new(runner.port("tester"), config), protocol)
}

fn scan_with(probe: &mut dyn Probe, profile: Option<&ScanProfile>) -> (Scan, Vec<Progress>) {
    let cancel = AtomicBool::new(false);
    let mut seen = Vec::new();
    let scan = discover(probe, profile, opts(), &cancel, &mut |p| seen.push(p));
    (scan, seen)
}

fn elm_scan(name: &str, profile: Option<&ScanProfile>) -> (Scan, Runner) {
    let runner = runner(name);
    let (mut elm, _sim) = elm_on(&runner);
    let (scan, _) = scan_with(&mut ElmProbe::new(&mut elm), profile);
    (scan, runner)
}

fn answered(scan: &Scan) -> Vec<String> {
    scan.modules
        .iter()
        .filter(|m| m.answered())
        .map(|m| m.response.hex())
        .collect()
}

fn expected_online(runner: &Runner) -> Vec<String> {
    let mut ids: Vec<(bool, u32, String)> = runner
        .with(|n| n.info())
        .into_iter()
        .filter(|m| m.online)
        .map(|m| (m.response.is_extended(), m.request.raw(), m.response.hex()))
        .collect();
    ids.sort();
    ids.into_iter().map(|(_, _, h)| h).collect()
}

#[test]
fn discovery_finds_every_module_on_each_shipped_network_through_an_elm327() {
    for s in SHIPPED {
        let profile = by_network(s.name);
        let (scan, runner) = elm_scan(s.name, profile.as_ref());
        assert_eq!(
            answered(&scan),
            expected_online(&runner),
            "{}: {:#?}",
            s.name,
            scan.notes
        );
        assert!(!scan.cancelled);
        runner.stop();
    }
}

#[test]
fn discovery_finds_every_module_on_each_shipped_network_on_a_raw_can_link() {
    for s in SHIPPED {
        let runner = runner(s.name);
        let extended = runner.with(|n| n.file.is_29bit());
        let mut obd = can_on(&runner, extended);
        let profile = by_network(s.name);
        let (scan, _) = scan_with(&mut CanProbe::new(&mut obd), profile.as_ref());
        assert_eq!(answered(&scan), expected_online(&runner), "{}", s.name);
        runner.stop();
    }
}

#[test]
fn a_silent_module_the_profile_expects_is_listed_as_no_answer() {
    let profile = by_network("workshop").unwrap();
    let (scan, runner) = elm_scan("workshop", Some(&profile));
    let silent: Vec<(&str, &str)> = scan
        .modules
        .iter()
        .filter(|m| m.state == State::NoAnswer)
        .map(|m| (m.name.as_str(), m.bus.as_str()))
        .collect();
    assert_eq!(
        silent,
        vec![("sunroof", "body"), ("head up display", "body")]
    );
    let sunroof = scan
        .module(CanId::standard(0x753))
        .expect("listed though silent");
    assert_eq!(sunroof.faults_text(), "no answer");
    assert!(sunroof.identity.is_empty());
    assert!(scan.modules.len() >= 30, "{}", scan.modules.len());
    runner.stop();
}

#[test]
fn a_module_taken_offline_without_a_profile_is_simply_not_listed() {
    let runner = runner("petrol");
    runner.with(|n| n.set_online("gearbox", false)).unwrap();
    let (mut elm, _sim) = elm_on(&runner);
    let (scan, _) = scan_with(&mut ElmProbe::new(&mut elm), None);
    assert_eq!(answered(&scan), vec!["7E8"]);
    assert_eq!(scan.modules.len(), 1);
    runner.stop();
}

#[test]
fn the_identity_reads_parse_and_missing_dids_show_as_missing() {
    let (scan, runner) = elm_scan("petrol", None);
    let engine = scan.module(CanId::standard(0x7E0)).unwrap();
    assert_eq!(engine.part(), Some("SIM-ENG-PART-01"));
    assert_eq!(engine.software(), Some("1.0.0"));
    assert_eq!(engine.id(modules::DID_SUPPLIER), Some("SIM-SUPPLIER-A"));
    assert_eq!(engine.id(modules::DID_SERIAL), Some("SIMENG0000001"));
    assert_eq!(engine.id(modules::DID_HARDWARE), Some("SIM-ENG-HW-03"));
    assert_eq!(engine.id(modules::DID_VIN), Some("SIMPETROL00000001"));
    assert_eq!(engine.name, "ECM-EngineControl");
    assert_eq!(engine.name_from, NameFrom::Ecu);
    assert_eq!(engine.speaks, Some(Speaks::Uds));
    assert!(engine.obd);
    let gearbox = scan.module(CanId::standard(0x7E1)).unwrap();
    assert_eq!(gearbox.name, "TCU-Gearbox");
    let hw = gearbox
        .identity
        .iter()
        .find(|i| i.did == modules::DID_HARDWARE)
        .unwrap();
    assert_eq!(hw.value, IdValue::Missing);
    assert_eq!(hw.value.shown(), "missing");
    assert!(gearbox.notes.is_empty(), "{:?}", gearbox.notes);
    assert_eq!(scan.vin.as_deref(), Some("SIMPETROL00000001"));
    runner.stop();
}

#[test]
fn names_come_from_the_ecu_then_the_profile_then_unknown() {
    let profile = by_network("workshop").unwrap();
    let (scan, runner) = elm_scan("workshop", Some(&profile));
    let by = |raw: u32| scan.module(CanId::standard(raw)).unwrap();
    assert_eq!(
        (by(0x730).name.as_str(), by(0x730).name_from),
        ("ABS-ESC", NameFrom::Ecu)
    );
    assert_eq!(
        (by(0x734).name.as_str(), by(0x734).name_from),
        ("suspension", NameFrom::Profile)
    );
    assert_eq!(by(0x7E5).name, "OBC-Charger");
    assert_eq!(by(0x7E5).speaks, Some(Speaks::ObdOnly));
    assert_eq!(by(0x743).speaks, Some(Speaks::Kwp));
    assert_eq!(by(0x743).name, "DRL-Door");
    assert_eq!(by(0x734).bus, "chassis");
    let suspension_missing = by(0x734)
        .identity
        .iter()
        .all(|i| i.value == IdValue::Missing);
    assert!(suspension_missing, "{:?}", by(0x734).identity);
    runner.stop();
    let (bare, runner) = elm_scan("ev", None);
    let inverter = bare.module(CanId::standard(0x7E2)).unwrap();
    assert_eq!(inverter.name, modules::UNKNOWN_NAME);
    assert_eq!(inverter.name_from, NameFrom::Unknown);
    assert_eq!(inverter.bus, "OBD port, CAN 11 bit");
    assert_eq!(bare.buses.len(), 1);
    runner.stop();
}

#[test]
fn the_extended_session_is_used_only_where_the_profile_asks_and_ends_in_default() {
    let profile = by_network("workshop").unwrap();
    let (scan, runner) = elm_scan("workshop", Some(&profile));
    let airbag = scan.module(CanId::standard(0x732)).unwrap();
    assert_eq!(airbag.id(modules::DID_SERIAL), Some("WSSRS00077"));
    assert!(
        airbag.notes.iter().any(|n| n.contains("extended session")),
        "{:?}",
        airbag.notes
    );
    for m in runner.with(|n| n.info()) {
        assert_eq!(m.session, 1, "{} left in session {}", m.name, m.session);
    }
    let requests = runner.with(|n| {
        n.modules
            .iter()
            .map(|(name, _)| (name.clone(), n.module(name).unwrap().ecu.requests.clone()))
            .collect::<Vec<_>>()
    });
    for (name, reqs) in requests {
        for r in &reqs {
            if r.first() == Some(&0x10) {
                assert!(
                    name == "airbag" && (r == &vec![0x10, 0x03] || r == &vec![0x10, 0x01]),
                    "{name} got a session change {r:02X?}"
                );
            }
        }
    }
    runner.stop();
}

#[test]
fn the_dtc_count_per_module_is_right() {
    let profile = by_network("workshop").unwrap();
    let (scan, runner) = elm_scan("workshop", Some(&profile));
    let truth: Vec<(String, usize)> = runner
        .with(|n| n.info())
        .into_iter()
        .filter(|m| m.online)
        .map(|m| (m.request.hex(), m.dtcs))
        .collect();
    for (req, dtcs) in truth {
        let m = scan
            .modules
            .iter()
            .find(|m| m.request.hex() == req)
            .unwrap();
        assert_eq!(m.fault_count() as usize, dtcs, "{} {}", req, m.name);
        let want = if dtcs > 0 { State::Faults } else { State::Ok };
        assert_eq!(m.state, want, "{req}");
    }
    let engine = scan.module(CanId::standard(0x7E0)).unwrap();
    assert_eq!(engine.faults.unwrap().confirmed, 2);
    let climate = scan.module(CanId::standard(0x744)).unwrap();
    assert_eq!(climate.faults.unwrap().count, 1);
    assert_eq!(climate.faults.unwrap().confirmed, 0);
    let charger = scan.module(CanId::standard(0x7E5)).unwrap();
    assert_eq!(charger.fault_count(), 1);
    runner.stop();
}

#[test]
fn the_29_bit_car_is_found_by_the_functional_request_and_the_sweep() {
    let runner = runner("car29");
    let (mut elm, _sim) = elm_on(&runner);
    let (scan, progress) = scan_with(&mut ElmProbe::new(&mut elm), None);
    assert_eq!(answered(&scan), vec!["18DAF110", "18DAF118", "18DAF140"]);
    assert_eq!(
        scan.module(CanId::extended(0x18DA_40F1)).unwrap().name,
        "BCM-Body"
    );
    let sweep = progress
        .iter()
        .filter(|p| p.stage == Stage::Sweep)
        .map(|p| p.total)
        .max()
        .unwrap();
    assert_eq!(sweep, 253);
    assert_eq!(progress.last().unwrap().stage, Stage::Done);
    assert_eq!(elm.read_vin().unwrap(), "SIMCAN29000000001");
    runner.stop();
}

#[test]
fn the_sweep_is_cancelled_cleanly_and_the_link_still_reads() {
    let runner = runner("car29");
    let (mut elm, _sim) = elm_on(&runner);
    let cancel = AtomicBool::new(false);
    let mut calls = 0;
    let scan = discover(
        &mut ElmProbe::new(&mut elm),
        None,
        opts(),
        &cancel,
        &mut |p| {
            calls += 1;
            if p.stage == Stage::Sweep && p.done == 20 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    assert!(scan.cancelled);
    assert!(scan.requests < 40, "{} requests", scan.requests);
    assert!(scan.modules.is_empty());
    assert!(calls < 30);
    assert_eq!(elm.read_vin().unwrap(), "SIMCAN29000000001");
    assert_eq!(elm.find_modules().unwrap().len(), 3);
    runner.stop();
}

#[test]
fn cancelling_during_identity_keeps_what_was_read() {
    let runner = runner("workshop");
    let profile = by_network("workshop").unwrap();
    let mut obd = can_on(&runner, false);
    let cancel = AtomicBool::new(false);
    let scan = discover(
        &mut CanProbe::new(&mut obd),
        Some(&profile),
        opts(),
        &cancel,
        &mut |p| {
            if p.stage == Stage::Identity && p.done == 3 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    assert!(scan.cancelled);
    assert!(scan.modules.len() <= 4, "{}", scan.modules.len());
    assert!(scan.modules.iter().all(|m| m.state != State::NoAnswer));
    assert_eq!(obd.read_vin().unwrap(), "SIMWORKSHOP000001");
    runner.stop();
}

struct Recorder<'a> {
    inner: &'a mut dyn Probe,
    sent: Vec<Vec<u8>>,
}

impl Probe for Recorder<'_> {
    fn describe(&self) -> String {
        self.inner.describe()
    }
    fn extended(&self) -> bool {
        self.inner.extended()
    }
    fn set_functional_width(&mut self, extended: bool) -> Result<bool, ProbeError> {
        self.inner.set_functional_width(extended)
    }
    fn functional(&mut self, request: &[u8]) -> Result<Vec<modules::Answer>, ProbeError> {
        self.sent.push(request.to_vec());
        self.inner.functional(request)
    }
    fn physical(
        &mut self,
        tx: CanId,
        rx: CanId,
        request: &[u8],
        wait: Duration,
    ) -> Result<Option<Vec<u8>>, ProbeError> {
        self.sent.push(request.to_vec());
        self.inner.physical(tx, rx, request, wait)
    }
    fn finish(&mut self) {
        self.inner.finish()
    }
}

#[test]
fn nothing_but_reads_reach_the_car() {
    let runner = runner("workshop");
    let profile = by_network("workshop").unwrap();
    let mut obd = can_on(&runner, false);
    let mut inner = CanProbe::new(&mut obd);
    let mut rec = Recorder {
        inner: &mut inner,
        sent: Vec::new(),
    };
    let (scan, _) = scan_with(&mut rec, Some(&profile));
    assert!(scan.answered() > 20);
    for r in &rec.sent {
        assert!(read_only(r, true).is_ok(), "{r:02X?}");
        assert!(
            ![
                0x04, 0x14, 0x2E, 0x2F, 0x31, 0x34, 0x3B, 0x11, 0x27, 0x28, 0x85
            ]
            .contains(&r[0]),
            "{r:02X?}"
        );
    }
    runner.with(|n| {
        for (name, _) in n.modules.clone() {
            let ecu = &n.module(&name).unwrap().ecu;
            assert!(ecu.written.is_empty(), "{name}");
            assert_eq!(ecu.clears, 0, "{name}");
        }
    });
    runner.stop();
}

#[test]
fn the_read_only_guard_refuses_writes_and_session_changes() {
    for req in [
        vec![0x04],
        vec![0x14, 0xFF, 0xFF, 0xFF],
        vec![0x2E, 0xF1, 0x90, 0x41],
        vec![0x31, 0x01, 0x02, 0x03],
        vec![0x11, 0x01],
        vec![0x27, 0x01],
        vec![0x10, 0x02],
        vec![0x22, 0x01, 0x00],
        vec![0x3B, 0x90],
    ] {
        assert!(read_only(&req, true).is_err(), "{req:02X?}");
    }
    assert!(read_only(&[0x10, 0x03], false).is_err());
    assert!(read_only(&[0x10, 0x03], true).is_ok());
    assert!(read_only(&[0x22, 0xF1, 0x87], false).is_ok());
    assert!(read_only(&[0x19, 0x01, 0xFF], false).is_ok());
}

#[test]
fn the_flash_network_lists_its_flashable_ecu_with_its_identity() {
    let (scan, runner) = elm_scan("flash", None);
    assert_eq!(answered(&scan), vec!["7E8"]);
    let ecu = scan.module(CanId::standard(0x7E0)).unwrap();
    assert_eq!(ecu.name, "ECM-SimFlash");
    assert_eq!(ecu.part(), Some("SIM-FLASH-PART-01"));
    assert_eq!(ecu.software(), Some("0100"));
    assert_eq!(ecu.id(modules::DID_HARDWARE), Some("SIMFLASH-HW-0001"));
    assert_eq!(ecu.id(modules::DID_SERIAL), Some("SIMFLASH0000001"));
    assert_eq!(ecu.speaks, Some(Speaks::Uds));
    runner.stop();
}

#[test]
fn the_ev_profile_draws_the_gateway_between_its_two_buses() {
    let profile = by_network("ev").unwrap();
    let (scan, runner) = elm_scan("ev", Some(&profile));
    assert_eq!(
        scan.buses
            .iter()
            .map(|b| b.name.as_str())
            .collect::<Vec<_>>(),
        vec!["diagnostic", "powertrain"]
    );
    assert_eq!(scan.gateways.len(), 1);
    assert!(scan.modules.iter().all(|m| m.bus == "powertrain"));
    let map = modules::text_map(&scan);
    assert!(map.contains("=== diagnostic (the OBD port)"), "{map}");
    assert!(
        map.contains("[gateway] joins diagnostic and powertrain"),
        "{map}"
    );
    assert!(map.contains("[7E4 BMS-Battery] 1 fault"), "{map}");
    let table = modules::table(&scan, modules::Sort::Faults);
    let first = table.lines().nth(1).unwrap();
    assert!(first.starts_with("7E0"), "{table}");
    let csv = modules::csv(&scan);
    assert!(csv.starts_with("request,response,name"), "{csv}");
    assert!(
        csv.contains(
            "7E3,7EB,ABS-Brakes,ecu,powertrain,faults,UDS,1,1,SIM-ABS-PART-01,12.4,,SIM-SUPPLIER-C,"
        ),
        "{csv}"
    );
    let json: serde_json::Value = serde_json::from_str(&modules::json(&scan)).unwrap();
    assert_eq!(json["modules"][0]["request"], "7E0");
    assert_eq!(json["gateways"][0]["to"], "powertrain");
    runner.stop();
}

#[test]
fn every_shipped_scan_profile_parses_and_bad_ones_are_refused() {
    assert_eq!(modules::shipped().len(), modules::SHIPPED.len());
    for bad in [
        "[profile]\nid = \"x\"\nname = \"x\"\n[[module]]\nname = \"a\"\nrequest = \"7XX\"\nresponse = \"7E8\"\n",
        "[profile]\nid = \"x\"\nname = \"x\"\n[[bus]]\nname = \"a\"\n[[gateway]]\nname = \"g\"\nfrom = \"a\"\nto = \"b\"\n",
        "[profile]\nid = \"x\"\nname = \"x\"\n[[module]]\nname = \"a\"\nrequest = \"7E0\"\nresponse = \"18DAF110\"\n",
        "[profile]\nid = \"x\"\nname = \"x\"\nmaker_secret = 1\n",
    ] {
        assert!(ScanProfile::parse(bad).is_err(), "{bad}");
    }
}
