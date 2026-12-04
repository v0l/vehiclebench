use std::time::{Duration, Instant};

use elm::{CheckResult, Chip, EcuId, Elm, ElmError, Fault, ObdReads, Timeouts, Verdict};
use elm_sim::{Bus, Car, Profile, SIM_CALIBRATION_IDS, SIM_VIN, spawn};
use link::{Link, pipe_links};
use obd::Dtc;

fn fast() -> Timeouts {
    Timeouts {
        command: Duration::from_millis(500),
        reset: Duration::from_millis(800),
        search: Duration::from_secs(2),
        recover: Duration::from_millis(400),
    }
}

fn session(profile: Profile, car: Car) -> (Elm<link::PipeLink>, elm_sim::SimHandle) {
    let (link, sim) = spawn(profile, car);
    (Elm::with_timeouts(link, fast()), sim)
}

#[test]
fn init_sends_the_documented_sequence() {
    let (mut elm, _sim) = session(Profile::genuine(), Car::default());
    elm.initialize().unwrap();
    let sent: Vec<&str> = elm
        .transcript()
        .iter()
        .map(|e| e.command.as_str())
        .collect();
    assert_eq!(&sent[..5], &["ATZ", "ATE0", "ATL0", "ATS0", "ATH1"]);
    elm.detect_protocol().unwrap();
    let sent: Vec<&str> = elm
        .transcript()
        .iter()
        .map(|e| e.command.as_str())
        .collect();
    assert!(sent.contains(&"ATSP0"));
}

#[test]
fn genuine_adapter_has_no_clone_signs() {
    let (mut elm, _sim) = session(Profile::genuine(), Car::default());
    let report = elm.initialize().unwrap().clone();
    assert_eq!(
        report.chip,
        Chip::Elm {
            version: "2.1".into()
        }
    );
    assert_eq!(
        report.verdict(),
        Verdict::LooksGenuine,
        "{:?}",
        report.checks
    );
    assert_eq!(report.voltage.as_deref(), Some("12.6V"));
    elm.detect_protocol().unwrap();
    assert_eq!(elm.check_multi_frame().result, CheckResult::Pass);
    assert!(!elm.adapter().unwrap().is_suspect());
}

#[test]
fn a_plain_request_refuses_mode_04_and_08_and_sends_nothing() {
    let car = Car {
        allow_clear: true,
        ..Car::default()
    };
    let (mut elm, sim) = session(Profile::genuine(), car);
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let before = elm.transcript().len();
    for req in [[0x04u8].as_slice(), &[0x08, 0x01]] {
        let err = elm.request(req).unwrap_err();
        assert!(err.to_string().contains("write gate"), "{err}");
    }
    assert_eq!(elm.transcript().len(), before);
    assert_eq!(sim.car.lock().unwrap().clears, 0);
}

#[test]
fn battery_voltage_is_read_from_atrv_as_a_number() {
    let (mut elm, _sim) = session(Profile::genuine(), Car::default());
    elm.initialize().unwrap();
    assert_eq!(elm.battery_volts().unwrap(), 12.6);
    let low = Profile {
        voltage: "11.4V".into(),
        ..Profile::genuine()
    };
    let (mut elm, _sim) = session(low, Car::default());
    elm.initialize().unwrap();
    assert_eq!(elm.battery_volts().unwrap(), 11.4);
    assert_eq!(elm::parse_volts("12.0V"), Some(12.0));
    assert_eq!(elm::parse_volts(" 13.9 v"), Some(13.9));
    assert_eq!(elm::parse_volts("?"), None);
    assert_eq!(elm::parse_volts("V"), None);
}

#[test]
fn battery_voltage_from_an_adapter_without_atrv_is_an_error() {
    let unknown = Profile {
        voltage: "?".into(),
        ..Profile::genuine()
    };
    let (mut elm, _sim) = session(unknown, Car::default());
    elm.initialize().unwrap();
    let err = elm.battery_volts().unwrap_err();
    assert!(err.to_string().contains("ATRV"), "{err}");
}

#[test]
fn permanent_codes_calibration_ids_and_cvns_on_can_and_kline() {
    for bus in [Bus::Can11, Bus::Iso9141] {
        let car = Car {
            bus,
            ..Car::default()
        };
        let (mut elm, _sim) = session(Profile::genuine(), car);
        elm.initialize().unwrap();
        elm.detect_protocol().unwrap();
        let permanent = elm.read_permanent_dtcs().unwrap();
        assert_eq!(
            permanent[0].codes,
            vec![Dtc::parse("P0420").unwrap()],
            "{bus:?}"
        );
        let cal = elm.read_calibration_ids().unwrap();
        assert_eq!(cal[0].values, SIM_CALIBRATION_IDS, "{bus:?}");
        let cvn = elm.read_cvns().unwrap();
        assert_eq!(cvn[0].values, vec!["1234ABCD", "0F1E2D3C"], "{bus:?}");
    }
}

#[test]
fn can11_protocol_is_detected_by_search() {
    let (mut elm, _sim) = session(Profile::genuine(), Car::default());
    elm.initialize().unwrap();
    let p = elm.detect_protocol().unwrap().clone();
    assert_eq!(p.number, 6);
    assert!(p.auto);
    assert!(p.name.contains("CAN 11/500"), "{}", p.name);
}

#[test]
fn can29_and_iso9141_are_detected() {
    for (bus, number) in [(Bus::Can29, 7), (Bus::Iso9141, 3)] {
        let car = Car {
            bus,
            ..Car::default()
        };
        let (mut elm, _sim) = session(Profile::genuine(), car);
        elm.initialize().unwrap();
        assert_eq!(elm.detect_protocol().unwrap().number, number);
        assert_eq!(elm.read_vin().unwrap(), SIM_VIN, "{bus:?}");
        let dtcs = elm.read_dtcs().unwrap();
        assert_eq!(dtcs.stored[0].codes.len(), 3, "{bus:?}");
        assert_eq!(elm.read_pid(0x0C).unwrap().value, 1726.0);
    }
}

#[test]
fn no_vehicle_gives_a_clear_error() {
    let car = Car {
        bus: Bus::Absent,
        ..Car::default()
    };
    let (mut elm, _sim) = session(Profile::genuine(), car);
    elm.initialize().unwrap();
    let err = elm.detect_protocol().unwrap_err();
    assert!(matches!(
        err,
        ElmError::NoVehicle {
            fault: Fault::UnableToConnect
        }
    ));
    assert!(err.to_string().contains("ignition"), "{err}");
}

#[test]
fn reads_supported_pids_live_data_dtcs_and_vin() {
    let (mut elm, _sim) = session(Profile::genuine(), Car::default());
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let pids = elm.supported_pids().unwrap();
    for pid in [0x01, 0x05, 0x0C, 0x0D, 0x20, 0x40, 0x42] {
        assert!(pids.contains(&pid), "{pid:02X} missing from {pids:02X?}");
    }
    assert_eq!(elm.read_pid(0x0C).unwrap().value, 1726.0);
    assert_eq!(elm.read_pid(0x0D).unwrap().value, 50.0);
    assert_eq!(elm.read_pid(0x05).unwrap().value, 90.0);
    let dtcs = elm.read_dtcs().unwrap();
    assert_eq!(dtcs.stored[0].ecu, EcuId::Can(0x7E8));
    assert_eq!(
        dtcs.stored[0].codes,
        vec![
            Dtc::parse("P0133").unwrap(),
            Dtc::parse("P0420").unwrap(),
            Dtc::parse("B1000").unwrap(),
        ]
    );
    assert_eq!(dtcs.pending[0].codes, vec![Dtc::parse("P0300").unwrap()]);
    assert_eq!(elm.read_vin().unwrap(), SIM_VIN);
}

#[test]
fn unsupported_pid_is_no_data() {
    let (mut elm, _sim) = session(Profile::genuine(), Car::default());
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let err = elm.read_pid(0x5C).unwrap_err();
    assert_eq!(err.fault(), Some(&Fault::NoData));
}

#[test]
fn clone_v21_is_reported_with_the_commands_it_got_wrong() {
    let (mut elm, _sim) = session(Profile::clone_v21(), Car::default());
    let report = elm.initialize().unwrap().clone();
    let Verdict::LikelyClone { reasons } = report.verdict() else {
        panic!("not flagged: {:?}", report.checks);
    };
    let all = reasons.join("\n");
    assert!(all.contains("AT@1"), "{all}");
    assert!(all.contains("ATCTM1"), "{all}");
    assert!(report.verdict_message().contains("likely a clone"));
    assert!(elm.timeouts().command > fast().command);
    elm.detect_protocol().unwrap();
    let mf = elm.check_multi_frame();
    assert_eq!(mf.result, CheckResult::Fail, "{mf:?}");
    assert!(mf.detail.contains("incomplete"), "{}", mf.detail);
    let err = elm.read_vin().unwrap_err();
    assert!(matches!(err, ElmError::Frame { .. }), "{err}");
    assert_eq!(elm.read_pid(0x0C).unwrap().value, 1726.0);
}

#[test]
fn clone_v15_is_flagged_by_its_version() {
    let (mut elm, _sim) = session(Profile::clone_v15(), Car::default());
    let report = elm.initialize().unwrap().clone();
    let Verdict::LikelyClone { reasons } = report.verdict() else {
        panic!("not flagged");
    };
    assert!(
        reasons[0].contains("v1.5 was never released"),
        "{reasons:?}"
    );
}

#[test]
fn stn_chip_is_identified_by_sti() {
    let (mut elm, _sim) = session(Profile::stn(), Car::default());
    let report = elm.initialize().unwrap().clone();
    assert_eq!(
        report.chip,
        Chip::Stn {
            firmware: "STN2232 v5.10.3".into(),
            device: Some("OBDLink MX+ r3.2.1".into())
        }
    );
    assert_eq!(report.verdict(), Verdict::Stn);
    assert_eq!(report.title(), "OBDLink MX+ r3.2.1 (STN2232 v5.10.3)");
}

#[test]
fn unknown_device_names_what_was_tried_and_what_answered() {
    let (mut elm, _sim) = session(Profile::unknown(), Car::default());
    let err = elm.initialize().unwrap_err();
    let text = err.to_string();
    assert!(matches!(err, ElmError::Unrecognised { .. }));
    for needle in ["ATZ", "ATI", "STI", "ERROR", "simulator"] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
}

#[test]
fn silent_device_fails_fast_and_names_the_link() {
    let (host, _device) = pipe_links("silent");
    let mut elm = Elm::with_timeouts(host, fast());
    let start = Instant::now();
    let err = elm.initialize().unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(5));
    let text = err.to_string();
    assert!(text.contains("silent"), "{text}");
    assert!(text.contains("no prompt"), "{text}");
}

#[test]
fn slow_adapter_times_out_then_recovers() {
    let (mut elm, _sim) = session(Profile::slow(), Car::default());
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let mut short = fast();
    short.command = Duration::from_millis(100);
    let link = elm.into_link();
    let mut elm = Elm::with_timeouts(link, short);
    elm.initialize().unwrap();
    elm.detect_protocol().ok();
    let err = elm.request(&[0x01, 0x0C]);
    let err = match err {
        Err(e) => e,
        Ok(m) => panic!("expected timeout, got {m:?}"),
    };
    assert!(matches!(err, ElmError::Timeout { .. }), "{err}");
    assert!(err.to_string().contains("010C"), "{err}");
    let reply = elm.command("ATRV").unwrap();
    assert_eq!(reply.first_line(), Some("12.6V"));
}

#[test]
fn slow_adapter_works_with_enough_time() {
    let (link, _sim) = spawn(Profile::slow(), Car::default());
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let start = Instant::now();
    assert_eq!(elm.read_pid(0x0D).unwrap().value, 50.0);
    assert!(start.elapsed() >= Duration::from_millis(300));
}

#[test]
fn request_before_protocol_is_a_usage_error() {
    let (mut elm, _sim) = session(Profile::genuine(), Car::default());
    elm.initialize().unwrap();
    assert!(matches!(
        elm.request(&[0x01, 0x00]),
        Err(ElmError::Usage(_))
    ));
}

#[test]
fn closed_link_is_an_error_not_a_panic() {
    let (host, mut device) = pipe_links("closing");
    device.close().unwrap();
    drop(device);
    let mut elm = Elm::with_timeouts(host, fast());
    let err = elm.initialize().unwrap_err();
    assert!(!err.to_string().is_empty());
}

struct Overshoot;

impl Link for Overshoot {
    fn send(&mut self, _bytes: &[u8]) -> Result<(), link::LinkError> {
        Ok(())
    }
    fn read_until(&mut self, _delimiter: u8) -> Result<Vec<u8>, link::LinkError> {
        Err(link::LinkError::Timeout {
            waited: Duration::from_millis(137),
            partial: Vec::new(),
        })
    }
    fn set_timeout(&mut self, _timeout: Duration) {}
    fn timeout(&self) -> Duration {
        Duration::from_millis(100)
    }
    fn discard_input(&mut self) -> Result<Vec<u8>, link::LinkError> {
        Ok(Vec::new())
    }
    fn close(&mut self) -> Result<(), link::LinkError> {
        Ok(())
    }
    fn describe(&self) -> String {
        "overshoot".into()
    }
}

#[test]
fn a_timeout_names_the_configured_wait_not_the_measured_one() {
    let mut short = fast();
    short.command = Duration::from_millis(100);
    let mut elm = Elm::with_timeouts(Overshoot, short);
    let err = elm.command("0100").unwrap_err();
    assert!(err.to_string().contains("within 100 ms"), "{err}");
    let last = elm.transcript().last().unwrap().answer.clone();
    assert!(last.contains("within 100 ms"), "{last}");
}
