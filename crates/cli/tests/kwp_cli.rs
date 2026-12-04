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

fn has_all(out: &str, needles: &[&str]) {
    for needle in needles {
        assert!(out.contains(needle), "missing {needle:?} in\n{out}");
    }
}

#[test]
fn kwp_ecu_id_on_the_simulated_kline() {
    let o = vehiclebench(&["--link", "sim-kline", "kwp", "ecu-id", "90", "91", "94"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "link: simulated K-line ECU 10",
            "init: fast init to 10, ECU 10 answered with key bytes KB1 6B KB2 8F",
            "1A 90 VIN: \"SIMKLINE000000001\"",
            "1A 91 vehicleManufacturerECUHardwareNumber: \"SIM-HW-01\"",
            "1A 94 systemSupplierECUSoftwareNumber: \"SIM-SW-0.1\"",
        ],
    );
}

#[test]
fn kwp_local_id_after_a_5_baud_init_with_response_pending() {
    let o = vehiclebench(&[
        "--link",
        "sim-kline",
        "--verbose",
        "kwp",
        "--init",
        "5baud",
        "local-id",
        "01",
        "02",
    ]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "init: 5 baud init to 33, ECU 10 answered",
            "21 01: 1A F8 32",
            "21 02: 82",
            "note: the ECU answered NRC 78 (response pending) 1 time before the data",
        ],
    );
    has_all(&stderr(&o), &["> 21 02\n< 7F 21 78\n< 61 02 82"]);
}

#[test]
fn kwp_dtc_on_the_simulated_kline() {
    let o = vehiclebench(&["--link", "sim-kline", "kwp", "dtc", "--status", "40"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "DTCs for status 40 in group FF00 (2):\n  P0133 status E0\n    Bank 1 sensor 1 oxygen sensor: answers too slowly\n  P0300 status 60\n    Combustion: misfire on random or several cylinders",
        ],
    );
}

#[test]
fn kwp_refused_option_names_the_nrc_and_fails() {
    let o = vehiclebench(&["--link", "sim-kline", "kwp", "ecu-id", "99"]);
    assert!(!o.status.success());
    has_all(
        &stdout(&o),
        &["1A 99 programmingDate: error: ECU 10 refused service 1A: NRC 31 requestOutOfRange"],
    );
}

#[test]
fn kwp_through_the_elm_simulator_on_protocol_5() {
    let o = vehiclebench(&[
        "--link",
        "sim:genuine:kwp-fast",
        "--verbose",
        "kwp",
        "ecu-id",
        "90",
    ]);
    let out = stdout(&o);
    let err = stderr(&o);
    assert!(o.status.success(), "{out}\n{err}");
    has_all(
        &out,
        &[
            "protocol: ISO 14230-4 (KWP FAST) (protocol 5)",
            "init: fast init through the adapter, key bytes KB1 6B KB2 8F",
            "ECU: 10 (KWP2000 to ECU 10 after fast init through the ELM327 on simulator (genuine))",
            "1A 90 VIN: \"SIMKLINE000000001\"",
        ],
    );
    has_all(
        &err,
        &[
            "> ATSP5\n< \"OK\"",
            "> ATFI\n< \"BUS INIT: OK\"",
            "> ATKW\n< \"1:EB 2:8F\"",
            "> ATSH8110F1\n< \"OK\"",
            "> 1A90\n< \"93F1105A9053494D4B4C494E453030303030303030318B\"",
            "> ATPC\n< \"OK\"",
        ],
    );
}

#[test]
fn kwp_through_the_elm_simulator_on_protocol_4() {
    let o = vehiclebench(&[
        "--link",
        "sim:genuine:kwp-5baud",
        "--verbose",
        "kwp",
        "--init",
        "5baud",
        "dtc",
    ]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "protocol: ISO 14230-4 (KWP 5BAUD) (protocol 4)",
            "DTCs for status 00 in group FF00 (3):",
            "  P0420 status 20",
        ],
    );
    has_all(
        &stderr(&o),
        &["> ATIIA33\n< \"OK\"", "> ATSI\n< \"BUS INIT: OK\""],
    );
}

#[test]
fn kwp_through_an_elm_simulator_over_tcp_on_protocol_5() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let car = elm_sim::Car {
        bus: elm_sim::Bus::KwpFast,
        ..elm_sim::Car::default()
    };
    let shared = std::sync::Arc::new(std::sync::Mutex::new(car));
    let sim = shared.clone();
    std::thread::spawn(move || {
        elm_sim::serve_listener(listener, elm_sim::Profile::clone_v21(), sim, true)
    });
    let spec = format!("tcp:127.0.0.1:{port}");
    let o = vehiclebench(&["--link", &spec, "kwp", "local-id", "01", "02"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(&out, &["21 01: 1A F8 32", "21 02: 82", "response pending"]);
    let car = shared.lock().unwrap();
    assert!(
        car.bus_log.iter().any(|l| l == "tester 82 10 F1 21 01 A5"),
        "{:?}",
        car.bus_log
    );
}

#[test]
fn kwp_wrong_init_through_the_elm_says_what_to_try() {
    let o = vehiclebench(&["--link", "sim:genuine:kwp-5baud", "kwp", "ecu-id"]);
    assert!(!o.status.success());
    has_all(
        &stderr(&o),
        &["ATFI answered BUS INIT: ...ERROR", "try --init 5baud"],
    );
}

#[test]
fn kwp_on_a_can_car_through_the_elm_points_at_scan() {
    let o = vehiclebench(&["--sim", "kwp", "ecu-id"]);
    assert!(!o.status.success());
    has_all(
        &stderr(&o),
        &["vehiclebench scan", "in case the car is on CAN"],
    );
}

#[test]
fn kwp_on_a_kline_ecu_that_wants_the_other_init() {
    let o = vehiclebench(&["--link", "sim-kline", "kwp", "--ecu", "11", "ecu-id"]);
    assert!(!o.status.success());
    has_all(
        &stderr(&o),
        &["no answer to service 81", "try --init 5baud"],
    );
}

#[test]
fn pulse_test_needs_a_cable() {
    let o = vehiclebench(&["--link", "sim-kline", "kwp", "pulse-test"]);
    assert!(!o.status.success());
    has_all(&stderr(&o), &["does not time its break line"]);
    let o = vehiclebench(&["--sim", "kwp", "pulse-test"]);
    assert!(!o.status.success());
    has_all(&stderr(&o), &["an ELM327 makes the init pulses itself"]);
}

#[test]
fn kline_cable_commands_and_links_that_do_not_mix() {
    let o = vehiclebench(&["--link", "sim-kline", "scan"]);
    assert_eq!(o.status.code(), Some(2));
    has_all(&stderr(&o), &["carries only the kwp commands"]);
    let o = vehiclebench(&[
        "--link",
        "sim-kline",
        "clear",
        "--ecu",
        "10",
        "--confirm",
        "10",
    ]);
    assert_eq!(o.status.code(), Some(2));
    has_all(&stderr(&o), &["carries only the kwp commands"]);
    let o = vehiclebench(&["--link", "sim-can", "kwp", "ecu-id"]);
    assert_eq!(o.status.code(), Some(2));
    has_all(&stderr(&o), &["kwp needs an ELM327 or a K-line cable"]);
}

#[test]
fn kline_without_the_feature_says_how_to_build_it() {
    if cfg!(feature = "kline") {
        return;
    }
    let o = vehiclebench(&["--link", "kline:/dev/ttyUSB0", "kwp", "ecu-id"]);
    assert!(!o.status.success());
    has_all(&stderr(&o), &["--features kline"]);
}

#[test]
fn kwp_argument_errors() {
    for args in [
        &["--link", "sim-kline", "kwp", "ecu-id", "900"][..],
        &["--link", "sim-kline", "kwp", "local-id"][..],
        &["--link", "sim-kline", "kwp", "--init", "slow", "dtc"][..],
        &["--link", "sim-kline", "kwp", "dtc", "--group", "FFFFF"][..],
        &["--link", "kline:", "kwp", "dtc"][..],
        &["--link", "sim:genuine:kwp", "kwp", "dtc"][..],
    ] {
        let o = vehiclebench(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
    }
}
