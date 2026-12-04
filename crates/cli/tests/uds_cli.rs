use std::path::PathBuf;
use std::process::{Command, Output};

fn vehiclebench(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .args(args)
        .output()
        .expect("run vehiclebench")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
        .display()
        .to_string()
}

#[test]
fn uds_read_did_against_the_simulator() {
    let o = vehiclebench(&["--sim", "uds", "read-did", "F190", "F187", "F18C", "F195"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    for needle in [
        "ECU: 7E0 (ISO-TP 7E0 to 7E8 through the ELM327 on simulator (genuine))",
        "F190 VIN: \"1D4GP00R55B123456\"",
        "F187 vehicleManufacturerSparePartNumber: \"SIM-PART-0001\"",
        "F18C ECUSerialNumber: \"SIM0000000042\"",
        "F195 systemSupplierECUSoftwareVersionNumber: \"0.1.0\"",
        "note: the ECU answered NRC 78 (response pending) 1 time before the data",
    ] {
        assert!(out.contains(needle), "missing {needle:?} in\n{out}");
    }
}

#[test]
fn uds_read_did_unknown_identifier_names_the_nrc() {
    let o = vehiclebench(&["--sim", "uds", "read-did", "1234"]);
    assert!(!o.status.success());
    assert!(
        stdout(&o).contains(
            "1234 vehicle manufacturer specific: error: 7E8 refused service 22: NRC 31 requestOutOfRange"
        ),
        "{}",
        stdout(&o)
    );
}

#[test]
fn uds_dtc_lists_codes_with_status_bits() {
    let o = vehiclebench(&[
        "--sim",
        "uds",
        "dtc",
        "--mask",
        "08",
        "--supported",
        "--snapshot",
        "P0300",
        "--extended",
        "P0300-00",
    ]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    for needle in [
        "DTC count for status mask 08: 5 (availability mask FF, format ISO 14229-1)",
        "DTCs matching status mask 08 (5):\n  P0133-00 status 09 (testFailed, confirmedDTC)\n    Bank 1 sensor 1 oxygen sensor: answers too slowly\n",
        "supported DTCs (6):",
        "U0100-87 status 50 (testNotCompletedSinceLastClear, testNotCompletedThisOperationCycle)\n    Engine control unit A: no messages received\n",
        "snapshot records of P0300-00",
        "  record 01: 01 01 F4 0C 1A F8",
        "extended data of P0300-00",
        "  record 01: 05 02 10 00",
    ] {
        assert!(out.contains(needle), "missing {needle:?} in\n{out}");
    }
}

#[test]
fn uds_session_extended_and_refused_programming() {
    let o = vehiclebench(&["--sim", "uds", "session", "3"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(
        out.contains("session 03 (extended) active, P2 50 ms, P2* 5000 ms"),
        "{out}"
    );
    assert!(
        out.contains("F186 activeDiagnosticSession: 03 (extended)"),
        "{out}"
    );
    let o = vehiclebench(&["--sim", "uds", "session", "2"]);
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("error: 7E8 refused service 10: NRC 22 conditionsNotCorrect"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn uds_on_29_bit_can() {
    let o = vehiclebench(&["--link", "sim:genuine:can29", "uds", "read-did", "F190"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(out.contains("ISO-TP 18DA10F1 to 18DAF110"), "{out}");
    assert!(out.contains("F190 VIN: \"1D4GP00R55B123456\""), "{out}");
}

#[test]
fn uds_on_the_in_process_can_bus() {
    let o = vehiclebench(&["--link", "sim-can", "uds", "dtc"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(
        out.contains("link: in-process CAN bus (vehiclebench)"),
        "{out}"
    );
    assert!(out.contains("DTC count for status mask FF: 6"), "{out}");
}

#[test]
fn uds_clear_is_refused_without_the_confirmation_and_nothing_is_sent() {
    let o = vehiclebench(&["--sim", "--verbose", "uds", "clear"]);
    assert!(!o.status.success());
    let err = stderr(&o);
    assert!(
        err.contains("not sent: clear diagnostic information"),
        "{err}"
    );
    assert!(err.contains("no confirmation for this write"), "{err}");
    assert!(err.contains("--confirm 7E0"), "{err}");
    assert!(!err.contains("14FFFFFF"), "{err}");
    assert!(!err.contains("uds > 14"), "{err}");
    assert!(
        stdout(&o).contains("verified: never verified on a real car"),
        "{}",
        stdout(&o)
    );
}

#[test]
fn uds_clear_confirmed_for_another_ecu_is_still_refused() {
    for flag in ["--confirm", "--allow-ecu"] {
        let o = vehiclebench(&["--sim", "--verbose", "uds", "clear", flag, "7E1"]);
        assert!(!o.status.success());
        let err = stderr(&o);
        assert!(err.contains("does not name the control unit 7E0"), "{err}");
        assert!(!err.contains("uds > 14"), "{err}");
    }
}

#[test]
fn uds_clear_confirmed_reaches_the_ecu_which_refuses_and_is_not_done() {
    let o = vehiclebench(&["--sim", "--verbose", "uds", "clear", "--confirm", "7E0"]);
    assert!(!o.status.success());
    let out = stdout(&o);
    assert!(
        out.contains("not done: clear diagnostic information, group FFFFFF (UDS 14) on 7E0: 7E8 refused it with NRC 22 conditionsNotCorrect"),
        "{out}"
    );
    assert!(out.contains("battery: 12.6 V"), "{out}");
    assert!(out.contains("session: 01 (default)"), "{out}");
    assert!(!out.contains("done: control unit"), "{out}");
    assert!(stderr(&o).contains("uds > 14 FF FF FF"), "{}", stderr(&o));
}

#[test]
fn uds_clear_confirmed_on_a_simulator_that_accepts() {
    let o = vehiclebench(&[
        "--link",
        "sim-can",
        "--sim-allow-clear",
        "uds",
        "clear",
        "--confirm",
        "7E0",
    ]);
    assert!(o.status.success(), "{}\n{}", stdout(&o), stderr(&o));
    let out = stdout(&o);
    assert!(
        out.contains("done: control unit 7E0 confirmed clear diagnostic information, group FFFFFF (UDS 14) (positive reply 54)"),
        "{out}"
    );
    assert!(out.contains("battery: 12.6 V"), "{out}");
}

#[test]
fn obd_clear_needs_the_confirmation() {
    let o = vehiclebench(&[
        "--sim",
        "--sim-allow-clear",
        "--verbose",
        "clear",
        "--ecu",
        "7E0",
    ]);
    assert!(!o.status.success());
    let err = stderr(&o);
    assert!(err.contains("--confirm 7E0"), "{err}");
    assert!(!err.contains("\n> 04\n"), "{err}");
    let out = stdout(&o);
    assert!(out.contains("lost: freeze frame data"), "{out}");
    assert!(out.contains("readiness monitors are reset"), "{out}");
    assert!(
        out.contains("verified: never verified on a real car"),
        "{out}"
    );
    let o = vehiclebench(&[
        "--sim",
        "--sim-allow-clear",
        "--verbose",
        "clear",
        "--ecu",
        "7E0",
        "--confirm",
        "7E1",
    ]);
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("does not name the control unit 7E0"),
        "{}",
        stderr(&o)
    );
    assert!(!stderr(&o).contains("\n> 04\n"));
}

#[test]
fn obd_clear_confirmed_is_done_on_a_simulator_that_accepts() {
    let o = vehiclebench(&[
        "--sim",
        "--sim-allow-clear",
        "--verbose",
        "clear",
        "--ecu",
        "7E0",
        "--confirm",
        "7E0",
    ]);
    assert!(o.status.success(), "{}\n{}", stdout(&o), stderr(&o));
    assert!(
        stdout(&o).contains(
            "done: control unit 7E0 confirmed clear trouble codes (OBD mode 04) (positive reply 44)"
        ),
        "{}",
        stdout(&o)
    );
    assert!(
        stderr(&o).contains("> ATSH7E0\n< \"OK\"\n> 04\n"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn obd_clear_refused_by_the_simulator_is_not_done() {
    let o = vehiclebench(&["--sim", "clear", "--ecu", "7E0", "--confirm", "7E0"]);
    assert!(!o.status.success());
    let out = stdout(&o);
    assert!(
        out.contains("not done: clear trouble codes (OBD mode 04) on 7E0: 7E8 refused it with NRC 22 conditionsNotCorrect"),
        "{out}"
    );
}

#[test]
fn obd_clear_on_a_low_battery_is_not_sent() {
    let o = vehiclebench(&[
        "--sim",
        "--sim-allow-clear",
        "--sim-volts",
        "11.0",
        "--verbose",
        "clear",
        "--ecu",
        "7E0",
        "--confirm",
        "7E0",
    ]);
    assert!(!o.status.success());
    let err = stderr(&o);
    assert!(err.contains("11.0 V, below 11.5 V"), "{err}");
    assert!(!err.contains("\n> 04\n"), "{err}");
}

#[test]
fn uds_against_a_recorded_session() {
    let spec = format!("replay:{}", fixture("uds_session_can11.log"));
    let o = vehiclebench(&["--link", &spec, "uds", "read-did", "F190", "F18C"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(out.contains("F190 VIN: \"1D4GP00R55B123456\""), "{out}");
    assert!(
        out.contains("F18C ECUSerialNumber: \"SIM0000000042\""),
        "{out}"
    );
    assert!(!stderr(&o).contains("had no answer"), "{}", stderr(&o));
}

#[test]
fn uds_dtc_against_a_recorded_session() {
    let spec = format!("replay:{}", fixture("uds_dtc_can11.log"));
    let o = vehiclebench(&["--link", &spec, "uds", "dtc", "--extended", "P0300"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(out.contains("P0300-00 status 2F"), "{out}");
    assert!(out.contains("  record 01: 05 02 10 00"), "{out}");
}

#[test]
fn uds_vin_against_a_recorded_29_bit_session() {
    let spec = format!("replay:{}", fixture("uds_vin_can29.log"));
    let o = vehiclebench(&["--link", &spec, "uds", "read-did", "F190"]);
    assert!(o.status.success(), "{}\n{}", stdout(&o), stderr(&o));
    assert!(stdout(&o).contains("F190 VIN: \"1D4GP00R55B123456\""));
}

#[test]
fn replay_that_does_not_hold_the_request_says_so() {
    let spec = format!("replay:{}", fixture("uds_session_can11.log"));
    let o = vehiclebench(&["--link", &spec, "uds", "--p2-ms", "200", "read-did", "F187"]);
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("had no answer for 0322F187"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn replay_served_over_tcp() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let replay =
        elm_sim::Replay::load(std::path::Path::new(&fixture("uds_session_can11.log"))).unwrap();
    std::thread::spawn(move || elm_sim::serve_replay_listener(listener, replay, true));
    let spec = format!("tcp:127.0.0.1:{port}");
    let o = vehiclebench(&["--link", &spec, "uds", "read-did", "F190", "F18C"]);
    assert!(o.status.success(), "{}\n{}", stdout(&o), stderr(&o));
    assert!(stdout(&o).contains("F18C ECUSerialNumber: \"SIM0000000042\""));
}

#[test]
fn record_then_replay_round_trip() {
    let dir = std::env::temp_dir().join(format!("vehiclebench-rec-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("vin.log");
    let o = vehiclebench(&[
        "--sim",
        "--record",
        log.to_str().unwrap(),
        "uds",
        "read-did",
        "F195",
    ]);
    assert!(o.status.success(), "{}", stderr(&o));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(
        text.starts_with("# recorded by vehiclebench --record\n> ATZ\n"),
        "{text}"
    );
    assert!(text.contains("> 0322F195"), "{text}");
    let spec = format!("replay:{}", log.display());
    let o = vehiclebench(&["--link", &spec, "uds", "read-did", "F195"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("F195 systemSupplierECUSoftwareVersionNumber: \"0.1.0\""));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn obd_commands_also_replay() {
    let dir = std::env::temp_dir().join(format!("vehiclebench-obd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("vin.log");
    let o = vehiclebench(&["--sim", "--record", log.to_str().unwrap(), "vin"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let spec = format!("replay:{}", log.display());
    let o = vehiclebench(&["--link", &spec, "vin"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("VIN: 1D4GP00R55B123456"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn uds_on_a_kline_car_explains_why_not() {
    let o = vehiclebench(&["--link", "sim:genuine:iso9141", "uds", "read-did", "F190"]);
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("ISO 9141-2 (protocol 3"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn obd_command_on_a_can_link_runs_the_obd_modes() {
    let o = vehiclebench(&["--link", "sim-can", "scan"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("0C Engine speed"), "{}", stdout(&o));
}

#[test]
fn socketcan_without_the_feature_says_how_to_build_it() {
    if cfg!(all(feature = "socketcan", target_os = "linux")) {
        return;
    }
    let o = vehiclebench(&["--link", "socketcan:vcan0", "uds", "read-did", "F190"]);
    assert!(!o.status.success());
    let expected = if cfg!(target_os = "linux") {
        "--features socketcan"
    } else {
        "SocketCAN exists only on Linux"
    };
    assert!(stderr(&o).contains(expected), "{}", stderr(&o));
}

#[test]
fn uds_argument_errors() {
    for args in [
        &["--sim", "uds", "read-did", "F1900"][..],
        &["--sim", "uds", "read-did"][..],
        &["--sim", "uds", "session", "zz"][..],
        &["--sim", "uds", "--tx", "800", "read-did", "F190"][..],
        &["--sim", "uds", "dtc", "--snapshot", "X0300"][..],
        &["--link", "replay:", "uds", "dtc"][..],
        &["--link", "socketcan:", "uds", "dtc"][..],
        &["uds", "dtc"][..],
    ] {
        let o = vehiclebench(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
    }
}
