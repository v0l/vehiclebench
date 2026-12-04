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

#[test]
fn sim_list_names_the_shipped_networks() {
    let out = ok(&["sim", "list"]);
    for n in [
        "petrol (data/sim/petrol.toml)",
        "ev (data/sim/ev.toml)",
        "car29 (data/sim/car29.toml)",
    ] {
        assert!(out.contains(n), "{out}");
    }
    assert!(
        out.contains("abs abs on powertrain: 7E3 answers 7EB, uds"),
        "{out}"
    );
}

#[test]
fn sim_check_accepts_each_shipped_file() {
    for f in [
        "data/sim/petrol.toml",
        "data/sim/ev.toml",
        "data/sim/car29.toml",
    ] {
        let out = ok(&["sim", "check", f]);
        assert!(out.starts_with(&format!("{f}: ok")), "{out}");
    }
}

#[test]
fn sim_check_reports_problems_with_their_lines() {
    let dir = std::env::temp_dir().join(format!("vehiclebench-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bad.toml");
    std::fs::write(
        &path,
        "[[module]]\nname = \"a\"\nkind = \"abs\"\nrequest_id = \"7E0\"\nresponse_id = \"7XX\"\n[[module.pid]]\npid = 0x0C\nvalue = 1\n",
    )
    .unwrap();
    let p = path.to_string_lossy().into_owned();
    let o = vehiclebench(&["sim", "check", &p]);
    assert_eq!(o.status.code(), Some(2));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains(&format!("{p}: line 5: module \"a\": response_id \"7XX\"")),
        "{err}"
    );
    assert!(
        err.contains("line 6: module \"a\": PID 0C (Engine speed) has 2 data bytes"),
        "{err}"
    );
    assert!(err.contains("2 problem(s)"), "{err}");
    let o = vehiclebench(&["sim", "check", "data/sim/none.toml"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("could not read"));
}

#[test]
fn sim_run_prints_candump_on_the_virtual_clock() {
    let out = ok(&["sim", "run", "petrol", "--ms", "30"]);
    let first = out.lines().next().unwrap();
    assert_eq!(first, "(0000000000.000240) powertrain 0C9#181F3C0000000000");
    assert_eq!(out, ok(&["sim", "run", "petrol", "--ms", "30"]));
    assert!(
        out.contains("# bus powertrain 500000 bit/s: 6 frames"),
        "{out}"
    );
}

#[test]
fn scan_on_the_petrol_car_lists_both_modules() {
    let out = ok(&["--sim-net", "petrol", "scan"]);
    assert!(out.contains("control units (2):"), "{out}");
    assert!(
        out.contains("  7E8 engine (engine), OBD-II and UDS"),
        "{out}"
    );
    assert!(
        out.contains("  7E9 gearbox (transmission), OBD-II and UDS"),
        "{out}"
    );
    assert!(!out.contains("missing"), "{out}");
}

#[test]
fn scan_on_the_ev_lists_five_modules_behind_the_gateway() {
    let out = ok(&["--sim-net", "data/sim/ev.toml", "scan"]);
    assert!(out.contains("control units (5):"), "{out}");
    for line in [
        "  7E8 vcu (engine), OBD-II and UDS",
        "  7EA inverter (other), UDS",
        "  7EB abs (abs), UDS",
        "  7EC bms (other), OBD-II and UDS",
        "  7ED charger (body), OBD-II",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
}

#[test]
fn scan_on_the_29_bit_car() {
    let out = ok(&["--sim-net", "car29", "scan"]);
    assert!(out.contains("ISO 15765-4 (CAN 29/500)"), "{out}");
    assert!(
        out.contains("  18DAF110 engine (engine), OBD-II and UDS"),
        "{out}"
    );
    assert!(
        out.contains("  18DAF118 gearbox (transmission), OBD-II and UDS"),
        "{out}"
    );
    assert!(out.contains("  18DAF140 body (body), UDS"), "{out}");
    assert!(ok(&["--sim-net", "car29", "vin"]).contains("VIN: SIMCAN29000000001"));
}

#[test]
fn a_module_that_is_offline_is_reported_missing() {
    let dir = std::env::temp_dir().join(format!("vehiclebench-offline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/sim/petrol.toml"
    ))
    .unwrap()
    .replace(
        "name = \"gearbox\"\n",
        "name = \"gearbox\"\nonline = false\n",
    );
    let path = dir.join("offline.toml");
    std::fs::write(&path, text).unwrap();
    let out = ok(&["--sim-net", &path.to_string_lossy(), "scan"]);
    assert!(out.contains("control units (1):"), "{out}");
    assert!(
        out.contains("  missing: 7E9 gearbox (transmission) did not answer"),
        "{out}"
    );
}

#[test]
fn codes_are_read_from_every_module() {
    let out = ok(&["--sim-net", "petrol", "read-dtc"]);
    assert!(out.contains("  ECU 7E8: P0301 P0420"), "{out}");
    assert!(
        out.contains(
            "  ECU 7E9: P0700\n    P0700 Gearbox control: asked to light the warning lamp\n"
        ),
        "{out}"
    );
    let ev = ok(&["--sim-net", "ev", "read-dtc"]);
    assert!(
        ev.contains("ECU 7E8: P0A80") || ev.contains("ECU 7EC: P0AFA"),
        "{ev}"
    );
}

#[test]
fn live_data_reads_through_the_network() {
    let out = ok(&["--sim-net", "petrol", "live", "05", "0F"]);
    assert!(out.contains("Intake air temperature: 25 C"), "{out}");
}

#[test]
fn uds_reaches_each_module_by_its_ids() {
    let out = ok(&[
        "--sim-net",
        "petrol",
        "uds",
        "--tx",
        "7E1",
        "read-did",
        "F187",
        "F195",
    ]);
    assert!(out.contains("\"SIM-TCU-PART-01\""), "{out}");
    assert!(out.contains("\"2.1.0\""), "{out}");
    let out = ok(&["--sim-net", "ev", "uds", "--tx", "7E3", "read-did", "F187"]);
    assert!(out.contains("\"SIM-ABS-PART-01\""), "{out}");
    let out = ok(&[
        "--sim-net",
        "car29",
        "uds",
        "--tx",
        "18DA40F1",
        "read-did",
        "F187",
    ]);
    assert!(out.contains("\"SIM29-BCM-PART\""), "{out}");
    let out = ok(&["--sim-net", "car29", "uds", "--tx", "18DA40F1", "dtc"]);
    assert!(
        out.contains("  B1000-00 status 08 (confirmedDTC)\n    body, maker defined code\n"),
        "{out}"
    );
    let out = ok(&["--link", "sim-net-can:ev", "uds", "--tx", "7E4", "dtc"]);
    assert!(
        out.contains("P0AFA") && out.contains("powertrain, standard code: hybrid propulsion"),
        "{out}"
    );
}

#[test]
fn a_gated_clear_reaches_one_module_and_leaves_the_others() {
    let o = vehiclebench(&["--sim-net", "petrol", "clear", "--ecu", "7E1"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("not sent"));
    let out = ok(&[
        "--sim-net",
        "petrol",
        "clear",
        "--ecu",
        "7E0",
        "--confirm",
        "7E0",
    ]);
    assert!(out.contains("write: clear trouble codes"), "{out}");
    assert!(
        out.contains("done: control unit 7E0 confirmed clear trouble codes"),
        "{out}"
    );
    let o = vehiclebench(&[
        "--sim-net",
        "ev",
        "uds",
        "--tx",
        "7E3",
        "clear",
        "--confirm",
        "7E3",
    ]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(!o.status.success(), "{out}");
    assert!(out.contains("not done") && out.contains("NRC 22"), "{out}");
}
