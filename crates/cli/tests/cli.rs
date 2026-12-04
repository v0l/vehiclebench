#![cfg_attr(not(unix), allow(unused))]

use std::net::TcpListener;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread;

use elm_sim::{Car, Profile, serve, serve_listener};
use link::{Link, serial_from_port};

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

#[test]
fn scan_against_the_genuine_simulator() {
    let o = vehiclebench(&["--link", "sim", "scan"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    for needle in [
        "link: simulator (genuine)",
        "adapter: ELM327 v2.1",
        "verdict: no clone sign found",
        "protocol: ISO 15765-4 (CAN 11/500) (protocol 6, found by automatic search)",
        "multi-frame read: 0902 returned a full VIN",
        "0C Engine speed (rpm)",
        "0D Vehicle speed (km/h)",
        "05 Engine coolant temperature (C)",
        "20 supported PIDs 21 to 40",
        "40 supported PIDs 41 to 60",
    ] {
        assert!(out.contains(needle), "missing {needle:?} in\n{out}");
    }
}

#[test]
fn scan_flags_the_clone_profile() {
    let o = vehiclebench(&["--link", "sim:clone", "scan"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(out.contains("likely a clone"), "{out}");
    assert!(out.contains("check FAIL AT@1"), "{out}");
    assert!(out.contains("check FAIL v2.1 commands"), "{out}");
    assert!(out.contains("check FAIL multi-frame read"), "{out}");
    assert!(
        stderr(&o).contains("command timeout raised"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn scan_names_an_stn_chip() {
    let o = vehiclebench(&["--link", "sim:stn", "scan"]);
    let out = stdout(&o);
    assert!(
        out.contains("adapter: OBDLink MX+ r3.2.1 (STN2232 v5.10.3)"),
        "{out}"
    );
    assert!(out.contains("verdict: STN chip"), "{out}");
}

#[test]
fn read_dtc_lists_stored_and_pending() {
    let o = vehiclebench(&["--link", "sim", "read-dtc"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(
        out.contains("stored codes (mode 03):\n  ECU 7E8: P0133 P0420 B1000\n    P0133 Bank 1 sensor 1 oxygen sensor: answers too slowly\n    P0420 Bank 1 catalytic converter system: cleaning less than it should\n    B1000 body, maker defined code\n"),
        "{out}"
    );
    assert!(
        out.contains("pending codes (mode 07):\n  ECU 7E8: P0300\n    P0300 Combustion: misfire on random or several cylinders\n"),
        "{out}"
    );
}

#[test]
fn read_dtc_on_a_kline_car() {
    let o = vehiclebench(&["--link", "sim:genuine:iso9141", "read-dtc"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(out.contains("ISO 9141-2 (protocol 3"), "{out}");
    assert!(out.contains("ECU 10: P0133 P0420 B1000"), "{out}");
}

#[test]
fn live_reads_rpm_speed_and_coolant() {
    let o = vehiclebench(&[
        "--link",
        "sim",
        "live",
        "0C",
        "0D",
        "05",
        "--count",
        "2",
        "--interval-ms",
        "10",
    ]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert_eq!(out.matches("0C Engine speed: 1726 rpm").count(), 2, "{out}");
    assert!(out.contains("0D Vehicle speed: 50 km/h"), "{out}");
    assert!(out.contains("05 Engine coolant temperature: 90 C"), "{out}");
}

#[test]
fn live_unsupported_pid_fails_with_no_data() {
    let o = vehiclebench(&["--link", "sim", "live", "5C"]);
    assert!(!o.status.success());
    assert!(
        stdout(&o).contains("5C error: 015C: NO DATA"),
        "{}",
        stdout(&o)
    );
}

#[test]
fn vin_from_the_simulator() {
    let o = vehiclebench(&["--link", "sim", "vin"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("VIN: 1D4GP00R55B123456"));
}

#[test]
fn vin_on_the_clone_reports_an_incomplete_answer() {
    let o = vehiclebench(&["--link", "sim:clone", "vin"]);
    assert!(!o.status.success());
    let err = stderr(&o);
    assert!(err.contains("error: 0902: could not read"), "{err}");
    assert!(err.contains("missing"), "{err}");
}

#[test]
fn no_car_says_check_the_ignition() {
    let o = vehiclebench(&["--link", "sim:genuine:none", "scan"]);
    assert!(!o.status.success());
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(out.contains("UNABLE TO CONNECT"), "{out}");
    assert!(out.contains("ignition"), "{out}");
}

#[test]
fn read_dtc_with_no_car_still_fails_with_the_ignition_hint() {
    let o = vehiclebench(&["--link", "sim:genuine:none", "read-dtc"]);
    assert!(!o.status.success());
    assert!(stderr(&o).contains("UNABLE TO CONNECT"), "{}", stderr(&o));
    assert!(stderr(&o).contains("ignition"));
}

#[test]
fn unknown_dongle_error_lists_what_was_tried() {
    let o = vehiclebench(&["--link", "sim:unknown", "scan"]);
    assert!(!o.status.success());
    let err = stderr(&o);
    assert!(err.contains("does not answer like an ELM327"), "{err}");
    assert!(err.contains("ATZ -> \"ERROR\""), "{err}");
    assert!(err.contains("STI -> \"ERROR\""), "{err}");
}

#[test]
fn slow_profile_with_a_short_timeout_fails_cleanly() {
    let o = vehiclebench(&[
        "--link",
        "sim:slow",
        "--timeout-ms",
        "100",
        "--search-timeout-ms",
        "2000",
        "live",
        "0C",
    ]);
    assert!(!o.status.success());
    let out = stdout(&o);
    assert!(
        out.contains("0C error: 010C: no prompt within"),
        "{out}\n{}",
        stderr(&o)
    );
}

#[test]
fn slow_profile_with_the_default_timeout_works() {
    let o = vehiclebench(&["--link", "sim:slow", "live", "0D"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("0D Vehicle speed: 50 km/h"));
}

#[test]
fn verbose_prints_the_transcript() {
    let o = vehiclebench(&["--link", "sim", "--verbose", "vin"]);
    let err = stderr(&o);
    assert!(err.contains("> ATZ\n< \"ELM327 v2.1\""), "{err}");
    assert!(err.contains("> 0902"), "{err}");
}

#[test]
fn bad_link_specs_are_usage_errors() {
    for spec in ["nfc:x", "sim:fake", "tcp:host:notaport", "serial:", "ble:"] {
        let o = vehiclebench(&["--link", spec, "scan"]);
        assert_eq!(o.status.code(), Some(2), "{spec}: {}", stderr(&o));
        assert!(stderr(&o).starts_with("error: "), "{spec}");
    }
}

#[test]
fn ble_without_the_feature_says_how_to_build_it() {
    if cfg!(feature = "ble") {
        return;
    }
    let o = vehiclebench(&["--link", "ble:vLinker", "scan"]);
    assert!(!o.status.success());
    assert!(stderr(&o).contains("--features ble"), "{}", stderr(&o));
}

#[test]
fn serial_path_that_does_not_exist() {
    let o = vehiclebench(&["--link", "/dev/vehiclebench-missing", "scan"]);
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("/dev/vehiclebench-missing"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn tcp_link_against_the_simulator_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let car = Arc::new(Mutex::new(Car::default()));
    thread::spawn(move || serve_listener(listener, Profile::genuine(), car, true));
    let spec = format!("tcp:127.0.0.1:{port}");
    let o = vehiclebench(&["--link", &spec, "vin"]);
    assert!(o.status.success(), "{}\n{}", stdout(&o), stderr(&o));
    assert!(stdout(&o).contains(&format!("link: Wi-Fi TCP 127.0.0.1:{port}")));
    assert!(stdout(&o).contains("VIN: 1D4GP00R55B123456"));
}

#[test]
fn tcp_link_refused_names_the_address() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let spec = format!("tcp:127.0.0.1:{port}");
    let o = vehiclebench(&["--link", &spec, "scan"]);
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains(&format!("127.0.0.1:{port}")),
        "{}",
        stderr(&o)
    );
}

#[test]
#[cfg(unix)]
fn serial_link_against_the_simulator_on_a_pty() {
    let (master, slave) = serialport::TTYPort::pair().expect("pty pair");
    let path = serialport::SerialPort::name(&slave).expect("pty name");
    let mut device = serial_from_port(Box::new(master), "pty simulator");
    device.set_timeout(std::time::Duration::from_secs(5));
    let car = Arc::new(Mutex::new(Car::default()));
    thread::spawn(move || serve(device, Profile::genuine(), car));
    let spec = format!("serial:{path}@115200");
    let o = vehiclebench(&["--link", &spec, "live", "0C"]);
    drop(slave);
    assert!(o.status.success(), "{}\n{}", stdout(&o), stderr(&o));
    assert!(stdout(&o).contains(&format!("link: serial {path} at 115200 baud")));
    assert!(
        stdout(&o).contains("0C Engine speed: 1726 rpm"),
        "{}",
        stdout(&o)
    );
}
