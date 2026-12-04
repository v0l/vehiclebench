use std::process::{Command, Output};

fn vehiclebench(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(args)
        .output()
        .expect("run vehiclebench")
}

fn ok(args: &[&str]) -> (String, String) {
    let o = vehiclebench(args);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{args:?}\n{out}\n{err}");
    (out, err)
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("vehiclebench-modules-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn modules_prints_the_table_with_identity_faults_protocol_and_bus() {
    let (out, err) = ok(&["--sim-net", "petrol", "modules"]);
    assert!(
        out.contains(
            "request  response  name               part             software  faults  protocol  bus"
        ),
        "{out}"
    );
    assert!(
        out.contains("7E0      7E8       ECM-EngineControl  SIM-ENG-PART-01  1.0.0     2       UDS, OBD  OBD port, CAN 11 bit"),
        "{out}"
    );
    assert!(out.contains("7E1      7E9       TCU-Gearbox"), "{out}");
    assert!(
        out.contains("2 modules answered, 2 with faults, 3 faults in all"),
        "{out}"
    );
    assert!(err.contains("scan address sweep"), "{err}");
    assert!(err.contains("scan done, 2 found"), "{err}");
}

#[test]
fn modules_json_is_machine_readable_and_alone_on_stdout() {
    let (out, _) = ok(&["--sim-net", "ev", "modules", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out).expect("stdout is only JSON");
    assert_eq!(v["profile"], "two-bus-example");
    assert_eq!(v["vin"], "SIMEVCAR000000001");
    let mods = v["modules"].as_array().unwrap();
    assert_eq!(mods.len(), 5);
    assert_eq!(mods[0]["request"], "7E0");
    assert_eq!(mods[0]["response"], "7E8");
    assert_eq!(mods[0]["name"], "VCU-VehicleControl");
    assert_eq!(mods[0]["speaks"], "uds");
    assert_eq!(mods[0]["bus"], "powertrain");
    assert_eq!(mods[0]["faults"]["count"], 1);
    let charger = &mods[4];
    assert_eq!(charger["speaks"], "obd_only");
    assert_eq!(charger["name_from"], "profile");
    let ids = mods[1]["identity"].as_array().unwrap();
    let hw = ids.iter().find(|i| i["did"] == "F191").unwrap();
    assert_eq!(hw["state"], "read");
    assert_eq!(hw["value"], "SIM-INV-HW-01");
    let name = ids.iter().find(|i| i["did"] == "F197").unwrap();
    assert_eq!(name["state"], "missing");
    assert_eq!(v["gateways"][0]["from"], "diagnostic");
}

#[test]
fn modules_map_draws_each_bus_the_gateways_and_the_silent_ones() {
    let (out, _) = ok(&["--sim-net", "workshop", "modules", "--map"]);
    assert!(out.contains("=== diagnostic (the OBD port)"), "{out}");
    assert!(
        out.contains("[chassis gateway] joins diagnostic and chassis"),
        "{out}"
    );
    assert!(
        out.contains("=== body (behind the body gateway, 125 kbit/s)"),
        "{out}"
    );
    assert!(out.contains("+-- [753 sunroof] no answer"), "{out}");
    assert!(out.contains("+-- [7E0 ECM-Engine] 2 faults"), "{out}");
    assert!(out.contains("+-- [730 ABS-ESC] 1 fault"), "{out}");
    assert!(out.contains("2 expected and silent"), "{out}");
}

#[test]
fn modules_without_a_profile_draws_the_one_bus_it_reached() {
    let (out, _) = ok(&["--sim-net", "ev", "modules", "--map", "--no-profile"]);
    assert!(
        out.contains("=== OBD port, CAN 11 bit (the bus the adapter reached)"),
        "{out}"
    );
    assert!(out.contains("+-- [7E2 unknown module] 1 fault"), "{out}");
    assert!(!out.contains("gateway"), "{out}");
}

#[test]
fn modules_on_29_bit_sweeps_every_target_address() {
    let (out, err) = ok(&["--sim-net", "car29", "modules", "--wait-ms", "20"]);
    assert!(out.contains("18DA10F1  18DAF110  ECM-Diesel"), "{out}");
    assert!(out.contains("18DA40F1  18DAF140  BCM-Body"), "{out}");
    assert!(err.contains("of 253: 18DA"), "{err}");
}

#[test]
fn modules_saves_csv_and_a_job_sheet() {
    let csv = scratch("modules.csv");
    let report = scratch("report.md");
    ok(&[
        "--sim-net",
        "ev",
        "modules",
        "--csv",
        csv.to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
    ]);
    let csv = std::fs::read_to_string(csv).unwrap();
    assert!(
        csv.starts_with("request,response,name,name_from,bus,state,protocol,faults"),
        "{csv}"
    );
    assert_eq!(csv.lines().count(), 6, "{csv}");
    let report = std::fs::read_to_string(report).unwrap();
    assert!(report.contains("| VIN | SIMEVCAR000000001 |"), "{report}");
    assert!(report.contains("| adapter | ELM327 v2.1 |"), "{report}");
    assert!(report.contains(" UTC |"), "{report}");
    assert!(
        report.contains("| 7E4 > 7EC | BMS-Battery | powertrain | UDS, OBD | 1 |"),
        "{report}"
    );
    assert!(report.contains("Technician:"), "{report}");
}

#[test]
fn modules_on_a_raw_can_link_and_an_xtool_find_the_same_modules() {
    let (elm, _) = ok(&["--sim-net", "ev", "modules", "--json"]);
    let (can, _) = ok(&["--link", "sim-net-can:ev", "modules", "--json"]);
    let (xtool, _) = ok(&["--link", "xtool:sim:ev", "modules", "--json"]);
    let ids = |s: &str| -> Vec<String> {
        let v: serde_json::Value = serde_json::from_str(s).unwrap();
        v["modules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| format!("{} {} {}", m["request"], m["name"], m["faults"]["count"]))
            .collect()
    };
    assert_eq!(ids(&elm), ids(&can));
    assert_eq!(ids(&elm), ids(&xtool));
}

#[test]
fn scan_of_a_car_that_ignores_the_functional_request_still_finds_and_reads_its_modules() {
    let o = vehiclebench(&["--sim-net", "data/sim/uds-only.toml", "scan"]);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(o.status.success(), "{out}");
    assert!(out.contains("7E4"), "{out}");
    assert!(out.contains("7E0"), "{out}");
    assert!(out.contains("P0A80"), "{out}");
    assert!(out.contains("SIM-UDS-BMS-01"), "{out}");
}

#[test]
fn a_bad_scan_profile_is_refused_with_its_reason() {
    let path = scratch("bad.toml");
    std::fs::write(
        &path,
        "[profile]\nid = \"x\"\nname = \"x\"\n[[module]]\nname = \"a\"\nrequest = \"7E0\"\nresponse = \"18DAF110\"\n",
    )
    .unwrap();
    let o = vehiclebench(&[
        "--sim-net",
        "ev",
        "modules",
        "--profile",
        path.to_str().unwrap(),
    ]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("differ in width"), "{err}");
}
