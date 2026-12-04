use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .args(args)
        .output()
        .expect("run vehiclebench")
}

fn ok(args: &[&str]) -> String {
    let o = run(args);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        o.status.success(),
        "{args:?}\n{out}\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

#[test]
fn battery_on_the_kia_simulator_prints_the_summary() {
    let out = ok(&["--sim-net", "kia-egmp", "battery", "--car", "kia-egmp"]);
    for needle in [
        "vehicle: Kia EV6 and Hyundai Ioniq 5 (E-GMP)",
        "state of charge, displayed: 89.0 %",
        "state of charge, real (BMS): 80.0 %",
        "state of health: 86.8 %",
        "pack voltage: 360.0 V",
        "cell voltage min: 3.980 V",
        "cell voltage max: 4.020 V",
        "cell spread: 40 mV",
        "cells read: 192",
        "energy charged: 3.2 kWh",
    ] {
        assert!(out.contains(needle), "missing {needle:?} in\n{out}");
    }
    assert!(!out.contains("problem:"), "{out}");
}

#[test]
fn battery_on_the_meb_simulator_prints_the_summary() {
    let out = ok(&["--sim-net", "vw-meb", "battery", "--car", "vw-meb"]);
    for needle in [
        "vehicle: Audi Q4 e-tron and VW ID (MEB)",
        "state of charge, real (BMS): 78.0 %",
        "cell voltage min: 3.910 V",
        "cell voltage max: 3.950 V",
        "cell spread: 40 mV",
        "odometer: 7716 km",
        "energy charged: 51.2 kWh",
    ] {
        assert!(out.contains(needle), "missing {needle:?} in\n{out}");
    }
    assert!(!out.contains("problem:"), "{out}");
}

#[test]
fn battery_refuses_an_unknown_profile() {
    let o = run(&["--sim", "battery", "--car", "tesla"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("no vehicle profile"));
}
