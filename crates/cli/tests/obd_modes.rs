use std::process::{Command, Output};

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

fn has(out: &str, lines: &[&str]) {
    for l in lines {
        assert!(out.contains(l), "missing {l:?} in\n{out}");
    }
}

#[test]
fn freeze_lists_each_stored_code_with_its_frame_on_the_petrol_car() {
    let out = ok(&["--sim-net", "petrol", "freeze"]);
    has(
        &out,
        &[
            "stored codes with their freeze frames (mode 03 and mode 02):",
            "  ECU 7E8 P0301: frame 0\n    Cylinder 1 combustion: misfire found\n    04 Calculated engine load: 61.96 %\n    05 Engine coolant temperature: 85 C\n    0C Engine speed: 1726 rpm\n    0D Vehicle speed: 48 km/h\n",
            "  ECU 7E8 P0420: frame 1\n    Bank 1 catalytic converter system: cleaning less than it should\n    05 Engine coolant temperature: 91 C\n    0C Engine speed: 2250 rpm\n    11 Throttle position: 21.18 %\n",
            "  ECU 7E9 P0700: no freeze frame\n    Gearbox control: asked to light the warning lamp\n",
        ],
    );
}

#[test]
fn freeze_on_the_ev_and_the_29_bit_car() {
    let out = ok(&["--sim-net", "ev", "freeze"]);
    has(
        &out,
        &[
            "  ECU 7E8 P0A80: frame 0\n    powertrain, standard code: hybrid propulsion\n    0D Vehicle speed: 72 km/h\n    5B (no formula in this build)",
        ],
    );
    let out = ok(&["--sim-net", "car29", "freeze"]);
    has(
        &out,
        &[
            "  ECU 18DAF110 P0171: frame 0\n    Bank 1 fuel mixture: lean\n    05 Engine coolant temperature: 82 C\n    0C Engine speed: 1500 rpm",
        ],
    );
}

#[test]
fn readiness_shows_mil_count_and_each_monitor() {
    let out = ok(&["--sim-net", "petrol", "readiness"]);
    has(
        &out,
        &[
            "ECU 7E8 (spark ignition):\n  MIL: on\n  stored codes: 2\n  ready: 7 of 8 monitors complete",
            "    evaporative system        not complete",
            "    catalyst                  complete",
            "    heated catalyst           not supported",
            "  this drive cycle (PID 41):",
            "ECU 7E9 (spark ignition):\n  MIL: on\n  stored codes: 1",
        ],
    );
    let cycle = out.split("this drive cycle").nth(1).unwrap();
    assert!(
        cycle.contains("    catalyst                  not complete"),
        "{out}"
    );
}

#[test]
fn readiness_of_the_compression_engine_on_29_bit() {
    let out = ok(&["--sim-net", "car29", "readiness"]);
    has(
        &out,
        &[
            "ECU 18DAF110 (compression ignition):\n  MIL: on\n  stored codes: 1\n  ready: 7 of 9 monitors complete",
            "    particulate filter          not complete",
            "    NOx and SCR aftertreatment  not complete",
            "    boost pressure              complete",
        ],
    );
    let diesel = out.split("ECU 18DAF118").next().unwrap();
    for spark_only in ["evaporative system", "oxygen sensor", "heated catalyst"] {
        assert!(!diesel.contains(spark_only), "{out}");
    }
    let ev = ok(&["--sim-net", "ev", "readiness"]);
    has(
        &ev,
        &[
            "ECU 7E8 (spark ignition):\n  MIL: on\n  stored codes: 1\n  ready: 1 of 1 monitors complete",
        ],
    );
}

#[test]
fn tests_show_min_max_and_pass_or_fail() {
    let out = ok(&["--sim-net", "petrol", "tests"]);
    has(
        &out,
        &[
            "on-board monitor test results (mode 06):",
            "ECU 7E8:",
            "  MID 01 O2 sensor bank 1 sensor 1, TID 01 rich to lean threshold voltage: 450.058 mV (min 400.038, max 599.996) pass",
            "  MID 21 catalyst bank 1, TID 80 maker defined test 80: 230 count (min 300, max 65535) FAIL",
            "  MID 21 catalyst bank 1, TID 81 maker defined test 81: -12.5 C (min -40, max 50) pass",
            "  MID A2 misfire cylinder 1, TID 0B misfire average of last ten cycles: 14 count (min 0, max 10) FAIL",
            "2 of 6 results outside their limits",
        ],
    );
    let out = ok(&["--sim-net", "car29", "tests"]);
    has(
        &out,
        &[
            "  MID 85 boost pressure bank 1, TID 91 maker defined test 91: -3.5 kPa (min -10, max 10) pass",
            "0 of 2 results outside their limits",
        ],
    );
    let out = ok(&["--sim-net", "ev", "tests"]);
    has(&out, &["  no control unit reports mode 06 results"]);
}

#[test]
fn tests_on_a_legacy_bus_stay_raw_with_a_note() {
    let out = ok(&["--link", "sim:genuine:iso9141", "tests"]);
    has(
        &out,
        &[
            "  TID 01 CID 11: 450 (max 600) pass, raw",
            "  TID 01 CID 12: 256 (min 200) pass, raw",
            "  TID 02 CID 11: 768 (max 600) FAIL, raw",
            "  note: on protocols older than CAN the test ids",
            "1 of 3 results outside their limits",
        ],
    );
    let out = ok(&["--link", "sim:genuine:iso9141", "freeze"]);
    has(
        &out,
        &["ECU", "P0133: frame 0", "0C Engine speed: 2100 rpm"],
    );
}

#[test]
fn readiness_on_the_built_in_car() {
    let out = ok(&["--sim", "readiness"]);
    has(
        &out,
        &["  MIL: on\n  stored codes: 3\n  ready: 7 of 8 monitors complete"],
    );
}
