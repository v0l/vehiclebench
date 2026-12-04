#![cfg(unix)]

use std::process::{Command, Output};

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};

fn petrol() -> Runner {
    Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ))
}

fn run(spec: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .args(["--link", spec])
        .args(args)
        .output()
        .unwrap()
}

fn out(o: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn uds_and_obd_run_over_slcan_on_a_pseudo_terminal() {
    let runner = petrol();
    let (path, sim) = canif_sim::spawn_pty(runner.port("slcan adapter")).unwrap();
    let spec = format!("slcan:{path}");

    let o = run(&spec, &["uds", "read-did", "F190"]);
    let text = out(&o);
    assert!(o.status.success(), "{text}");
    assert!(text.contains("slcan"), "{text}");
    assert!(text.contains("F190 VIN: \"SIMPETROL00000001\""), "{text}");

    let o = run(&spec, &["scan"]);
    let text = out(&o);
    assert!(o.status.success(), "{text}");
    assert!(text.contains("0C Engine speed"), "{text}");

    let o = run(&spec, &["vin"]);
    assert!(out(&o).contains("SIMPETROL00000001"), "{}", out(&o));
    assert!(!sim.stats().transmitted.is_empty());
    sim.stop();
    runner.stop();
}

#[test]
fn monitor_on_a_listen_only_slcan_link_hears_frames_and_sends_none() {
    let runner = petrol();
    let (path, sim) = canif_sim::spawn_pty(runner.port("slcan adapter")).unwrap();
    let spec = format!("slcan:{path}?listen");
    let o = run(&spec, &["monitor", "--seconds", "1", "--frames", "5"]);
    let text = out(&o);
    assert!(o.status.success(), "{text}");
    assert!(text.contains("listen only"), "{text}");
    assert!(text.contains("can 0C9#") || text.contains("can "), "{text}");
    assert!(text.contains("5 frames"), "{text}");
    assert!(sim.stats().transmitted.is_empty());
    assert!(sim.stats().commands.contains(&"L".to_string()));
    sim.stop();
    runner.stop();
}

#[test]
fn a_listen_only_link_refuses_uds_without_transmitting() {
    let runner = petrol();
    let (path, sim) = canif_sim::spawn_pty(runner.port("slcan adapter")).unwrap();
    let o = run(
        &format!("slcan:{path}?listen"),
        &["uds", "read-did", "F190"],
    );
    assert!(!o.status.success());
    assert!(out(&o).contains("never transmits"), "{}", out(&o));
    assert!(sim.stats().transmitted.is_empty());
    sim.stop();
    runner.stop();
}

#[test]
fn slcan_specs_are_checked() {
    for (spec, needle) in [
        ("slcan:", "needs a serial port"),
        ("slcan:/dev/ttyACM0?bitrate=33333", "33333"),
        ("slcan:/dev/ttyACM0?speed=1", "unknown slcan option"),
        ("slcan:/dev/ttyACM0@x", "bad serial baud"),
    ] {
        let o = run(spec, &["monitor"]);
        assert_eq!(o.status.code(), Some(2), "{spec}");
        assert!(out(&o).contains(needle), "{spec}: {}", out(&o));
    }
}

#[test]
fn a_missing_serial_port_is_named() {
    let o = run("slcan:/dev/vehiclebench-nope", &["monitor"]);
    assert!(!o.status.success());
    assert!(out(&o).contains("vehiclebench-nope"), "{}", out(&o));
}
