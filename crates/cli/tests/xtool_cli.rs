#![cfg_attr(not(unix), allow(unused))]

use std::process::{Command, Output};
use std::time::{Duration, Instant};

use xtool_sim::{Faults, SimConfig, SimHandle, When, spawn_pty};

fn sim(network: &str, faults: Faults) -> (String, SimHandle) {
    spawn_pty(SimConfig {
        network: Some(network.into()),
        faults,
        ..SimConfig::default()
    })
    .expect("xtool-sim on a pty")
}

fn vehiclebench(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(args)
        .output()
        .expect("run vehiclebench")
}

fn ok(args: &[&str]) -> String {
    let o = vehiclebench(args);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        o.status.success(),
        "{args:?}\n{out}\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

fn link(path: &str) -> String {
    format!("xtool:{path}")
}

#[test]
#[cfg(unix)]
fn scan_on_the_ev_through_xtool_sim_lists_five_modules() {
    let (path, h) = sim("ev", Faults::default());
    let out = ok(&["--link", &link(&path), "scan"]);
    assert!(out.contains("adapter: XTOOL A30M"), "{out}");
    assert!(out.contains("firmware 60 C0: version 02.15"), "{out}");
    assert!(
        out.contains("ISO 15765-4 (CAN 11/500) through the XTOOL VCI"),
        "{out}"
    );
    assert!(out.contains("control units (5):"), "{out}");
    for line in [
        "  7E8 OBD-II and UDS",
        "  7EA UDS",
        "  7EB UDS",
        "  7EC OBD-II and UDS",
        "  7ED OBD-II",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    assert!(h.stats().frames > 5);
    assert!(h.stats().refused.is_empty());
    let named = ok(&["--link", "xtool:sim:ev", "scan"]);
    assert!(named.contains("  7EB abs (abs), UDS"), "{named}");
    assert!(!named.contains("missing"), "{named}");
}

#[test]
#[cfg(unix)]
fn read_dtc_through_xtool_sim() {
    let (path, _h) = sim("ev", Faults::default());
    let out = ok(&["--link", &link(&path), "read-dtc"]);
    assert!(out.contains("stored codes (mode 03):"), "{out}");
    assert!(out.contains("ECU 7E8: P0A80"), "{out}");
    assert!(out.contains("ECU 7EC: P0AFA"), "{out}");
}

#[test]
#[cfg(unix)]
fn uds_read_did_f190_through_xtool_sim() {
    let (path, _h) = sim("ev", Faults::default());
    let out = ok(&["--link", &link(&path), "uds", "read-did", "F190"]);
    assert!(out.contains("F190 VIN: \"SIMEVCAR000000001\""), "{out}");
    let out = ok(&[
        "--link",
        &link(&path),
        "uds",
        "--tx",
        "7E3",
        "read-did",
        "F187",
    ]);
    assert!(out.contains("\"SIM-ABS-PART-01\""), "{out}");
}

#[test]
#[cfg(unix)]
fn kwp_ecu_id_through_xtool_sim() {
    let (path, _h) = sim("ev", Faults::default());
    let out = ok(&["--link", &link(&path), "kwp", "ecu-id", "90", "91"]);
    assert!(out.contains("init: fast init by the VCI to 10"), "{out}");
    assert!(out.contains("1A 90 VIN: \"SIMKLINE000000001\""), "{out}");
    let out = ok(&["--link", &link(&path), "kwp", "--init", "5baud", "dtc"]);
    assert!(out.contains("init: 5 baud init by the VCI to 33"), "{out}");
    assert!(
        out.contains("DTCs for status 00 in group FF00 (3):"),
        "{out}"
    );
}

#[test]
#[cfg(unix)]
fn a_lost_acknowledge_ends_in_a_timeout_not_a_hang() {
    let (path, _h) = sim(
        "ev",
        Faults {
            lose_ack: When::Every,
            ..Faults::default()
        },
    );
    let started = Instant::now();
    let o = vehiclebench(&["--link", &link(&path), "scan"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success());
    assert!(started.elapsed() < Duration::from_secs(10), "{err}");
    assert!(err.contains("60 C9 (link test)"), "{err}");
    assert!(err.contains("acknowledge"), "{err}");
    assert!(err.contains("within"), "{err}");
}

#[test]
#[cfg(unix)]
fn a_bad_check_byte_on_the_data_answer_is_named() {
    let (path, _h) = sim(
        "ev",
        Faults {
            bad_check: When::Every,
            ..Faults::default()
        },
    );
    let o = vehiclebench(&["--link", &link(&path), "scan"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success());
    assert!(err.contains("check byte"), "{err}");
}

#[test]
fn the_xtool_link_spec_is_checked() {
    let o = vehiclebench(&["--link", "xtool:", "scan"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("xtool:/dev/rfcomm0"));
    let o = vehiclebench(&["--link", "xtool:/dev/x?can=fast", "scan"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("bad CAN bit rate"));
    let o = vehiclebench(&["--link", "xtool:/dev/vehiclebench-none", "scan"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("/dev/vehiclebench-none"));
}

#[test]
fn the_built_in_xtool_simulator_link_runs_uds() {
    let out = ok(&[
        "--link",
        "xtool:sim:car29",
        "uds",
        "--tx",
        "18DA40F1",
        "read-did",
        "F187",
    ]);
    assert!(out.contains("\"SIM29-BCM-PART\""), "{out}");
}
