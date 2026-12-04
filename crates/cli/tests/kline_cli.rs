#![cfg(all(feature = "kline", unix))]

use std::process::Command;

use serialport::SerialPort;

#[test]
#[cfg(unix)]
fn pulse_test_on_a_pty_reports_each_level() {
    let (_master, slave) = serialport::TTYPort::pair().expect("pty pair");
    let path = slave.name().expect("pty name");
    let spec = format!("kline:{path}");
    let o = Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .args(["--link", &spec, "kwp", "pulse-test", "--rounds", "1"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        out.contains(&format!("link: K-line cable on {path}")),
        "{out}"
    );
    assert!(out.contains("fast init wake up: 1 rounds"), "{out}");
    assert!(out.contains("  low  wanted 25.0 ms held 2"), "{out}");
    assert!(out.contains("5 baud address: 1 rounds"), "{out}");
    assert!(out.contains("needs a scope or logic analyser"), "{out}");
}

#[test]
#[cfg(unix)]
fn a_pty_that_never_echoes_is_named_after_the_init_pulse() {
    let (_master, slave) = serialport::TTYPort::pair().expect("pty pair");
    let path = slave.name().expect("pty name");
    let spec = format!("kline:{path}");
    let o = Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .args(["--link", &spec, "kwp", "ecu-id"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("note: break timing, fast init wake up: 2 edges, 50.0 ms wanted"),
        "{err}"
    );
    assert!(err.contains("the cable did not echo"), "{err}");
}
