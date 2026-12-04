use std::process::{Command, Output};

fn vehiclebench(args: &[&str]) -> Output {
    vehiclebench_env(args, &[("VEHICLEBENCH_DIR", "")])
}

fn vehiclebench_env(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_vehiclebench"));
    c.args(args);
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().expect("run vehiclebench")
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
fn j2534_list_shows_the_simulator_and_installed_devices() {
    let dir = std::env::temp_dir().join(format!("vehiclebench-passthru-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("openport2.json"),
        r#"{"NAME": "OpenPort 2.0", "VENDOR": "Tactrix", "FUNCTION_LIB": "/nonexistent/libop20pt32.so", "CAN": true, "ISO15765": true}"#,
    )
    .unwrap();
    let o = vehiclebench_env(
        &["j2534", "list"],
        &[("VEHICLEBENCH_J2534_DIRS", dir.to_str().unwrap())],
    );
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "J2534 devices",
            "sim (vehiclebench simulator)",
            "protocols: CAN, ISO15765, ISO9141, ISO14230",
            "OpenPort 2.0 (Tactrix)",
            "library: /nonexistent/libop20pt32.so",
            "protocols: CAN, ISO15765",
            "openport2.json",
            "problem: /nonexistent/libop20pt32.so does not exist",
        ],
    );
    let o = vehiclebench_env(
        &["--link", "j2534:openport", "vin"],
        &[("VEHICLEBENCH_J2534_DIRS", dir.to_str().unwrap())],
    );
    assert!(!o.status.success());
    has_all(
        &stderr(&o),
        &[
            "no J2534 library at /nonexistent/libop20pt32.so",
            "openport2.json",
        ],
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn uds_read_did_f190_over_j2534_iso15765() {
    let o = vehiclebench(&["--link", "j2534:sim", "uds", "read-did", "F190", "F187"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "link: J2534 sim (vehiclebench simulator)",
            "firmware: vehiclebench simulator, library version",
            "API 04.04",
            "voltage: 12.6V",
            "ECU: 7E0 (ISO 15765 7E0 to 7E8 on J2534 sim",
            "F190 VIN: \"SIMPETROL00000001\"",
            "F187 vehicleManufacturerSparePartNumber: \"SIM-ENG-PART-01\"",
        ],
    );
}

#[test]
fn kwp_ecu_id_over_j2534_iso14230() {
    let o = vehiclebench(&["--link", "j2534:sim", "kwp", "ecu-id", "90", "91", "94"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "init: fast init by the device to 10, key bytes KB1 6B KB2 8F",
            "on the ISO 14230 channel of J2534 sim",
            "1A 90 VIN: \"SIMKLINE000000001\"",
            "1A 94 systemSupplierECUSoftwareNumber: \"SIM-SW-0.1\"",
        ],
    );
}

#[test]
fn kwp_dtc_over_j2534_iso9141_with_the_5_baud_init() {
    let o = vehiclebench(&["--link", "j2534:sim", "kwp", "--init", "5baud", "dtc"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "init: 5 baud init by the device to 33",
            "on the ISO 9141 channel",
            "P0133 status E0",
            "P0300 status 60",
        ],
    );
}

#[test]
fn scan_read_dtc_live_and_vin_over_j2534() {
    let o = vehiclebench(&["--link", "j2534:sim", "scan"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "protocol: ISO 15765-4 (CAN 11/500) through J2534",
            "control units (2):",
            "7E8 OBD-II and UDS",
            "7E9 OBD-II and UDS",
            "0C Engine speed (rpm)",
        ],
    );
    let o = vehiclebench(&["--link", "j2534:sim", "read-dtc"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(&out, &["ECU 7E8: P0301 P0420", "ECU 7E9: P0700"]);
    let o = vehiclebench(&["--link", "j2534:sim", "live", "0C", "0D"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(&out, &["0C Engine speed:", "rpm", "0D Vehicle speed:"]);
    let o = vehiclebench(&["--link", "j2534:sim", "vin"]);
    assert!(o.status.success());
    has_all(&stdout(&o), &["VIN: SIMPETROL00000001"]);
}

#[test]
fn a_29_bit_network_is_found_by_the_j2534_obd_search() {
    let o = vehiclebench(&["--link", "j2534:sim?network=car29", "vin"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "protocol: ISO 15765-4 (CAN 29/500) through J2534",
            "VIN: SIMCAN29000000001",
        ],
    );
}

#[test]
fn clear_over_j2534_goes_through_the_write_gate() {
    let o = vehiclebench(&["--link", "j2534:sim", "clear", "--ecu", "7E0"]);
    assert!(!o.status.success());
    has_all(&stderr(&o), &["not sent", "Confirm it with --confirm 7E0"]);
    let o = vehiclebench(&[
        "--link",
        "j2534:sim",
        "--sim-volts",
        "11.0",
        "clear",
        "--ecu",
        "7E0",
        "--confirm",
        "7E0",
    ]);
    assert!(!o.status.success());
    has_all(&stderr(&o), &["the battery reads 11.0 V, below 11.5 V"]);
    let o = vehiclebench(&[
        "--link",
        "j2534:sim",
        "--sim-allow-clear",
        "clear",
        "--ecu",
        "7E0",
        "--confirm",
        "7E0",
    ]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    has_all(
        &out,
        &[
            "battery: 12.6 V",
            "done: control unit 7E0 confirmed clear trouble codes (OBD mode 04) (positive reply 44)",
        ],
    );
}

#[test]
fn a_missing_j2534_library_gives_a_clear_error() {
    let o = vehiclebench(&["--link", "j2534:/nonexistent/libpassthru.so", "vin"]);
    assert!(!o.status.success());
    assert_eq!(
        stderr(&o).trim(),
        "error: could not open j2534 /nonexistent/libpassthru.so: no J2534 library at /nonexistent/libpassthru.so: the file does not exist"
    );
    let o = vehiclebench(&["--link", "j2534:mongoose", "vin"]);
    assert!(!o.status.success());
    has_all(
        &stderr(&o),
        &[
            "no J2534 device called \"mongoose\"",
            "vehiclebench j2534 list",
        ],
    );
    let o = vehiclebench(&["--link", "j2534:", "vin"]);
    assert_eq!(o.status.code(), Some(2));
    has_all(
        &stderr(&o),
        &["j2534 needs a device name or a library path"],
    );
}

#[test]
fn a_passthru_error_code_is_named_on_the_command_line() {
    let o = vehiclebench(&["--link", "j2534:sim@250000", "uds", "read-did", "F190"]);
    assert!(!o.status.success());
    has_all(
        &stderr(&o),
        &[
            "PassThruConnect on sim (vehiclebench simulator) failed with ERR_INVALID_BAUDRATE (0x19)",
            "the simulated bus runs at 500000 bit/s, not 250000",
        ],
    );
}
