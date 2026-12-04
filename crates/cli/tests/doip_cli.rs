use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Output, Stdio};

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

fn fails(args: &[&str]) -> String {
    let o = vehiclebench(args);
    assert!(!o.status.success(), "{args:?} should fail");
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

struct Gateway {
    child: Child,
    addr: String,
    _out: BufReader<std::process::ChildStdout>,
}

impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn gateway(network: &str) -> Gateway {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args([
            "doip",
            "sim",
            network,
            "--listen",
            "127.0.0.1:0",
            "--seconds",
            "60",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the DoIP simulator");
    let mut first = String::new();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    out.read_line(&mut first).unwrap();
    let addr = first
        .split(" on ")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or_else(|| panic!("no address in {first:?}"))
        .to_string();
    Gateway {
        child,
        addr,
        _out: out,
    }
}

#[test]
fn doip_list_shows_the_vin_logical_address_and_eid() {
    let g = gateway("vw-meb");
    let out = ok(&["doip", "list", "--on", &g.addr, "--wait-ms", "500"]);
    assert!(out.contains("DoIP vehicles (1):"), "{out}");
    assert!(
        out.contains("127.0.0.1 VIN WAUZZZF4XXX000001 logical address 1000 EID 02:00:5E:13:40:01"),
        "{out}"
    );
    assert!(out.contains("connect with --link doip:127.0.0.1"), "{out}");
}

#[test]
fn doip_list_with_nothing_there_says_what_to_check() {
    let quiet = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = quiet.local_addr().unwrap().to_string();
    let out = fails(&["doip", "list", "--on", &addr, "--wait-ms", "200"]);
    assert!(out.contains("no DoIP vehicle answered"), "{out}");
    assert!(out.contains("activation line"), "{out}");
}

#[test]
fn uds_read_did_f190_over_a_doip_address() {
    let g = gateway("vw-meb");
    let link = format!("doip:{}", g.addr);
    let out = ok(&["--link", &link, "uds", "--tx", "7E5", "read-did", "F190"]);
    assert!(out.contains("link: DoIP gateway 127.0.0.1"), "{out}");
    assert!(out.contains("ECU: DoIP 07E5"), "{out}");
    assert!(out.contains("F190 VIN: \"WAUZZZF4XXX000001\""), "{out}");
}

#[test]
fn doip_auto_finds_the_gateway_first() {
    let g = gateway("ev");
    let link = format!("doip:auto?on={}", g.addr);
    let out = ok(&["--link", &link, "vin"]);
    assert!(
        out.contains("found: 127.0.0.1 VIN SIMEVCAR000000001"),
        "{out}"
    );
    assert!(
        out.contains("protocol: ISO 13400 DoIP over Ethernet"),
        "{out}"
    );
    assert!(out.contains("VIN: SIMEVCAR000000001"), "{out}");
}

#[test]
fn uds_takes_a_logical_address_as_tx() {
    let out = ok(&[
        "--link",
        "doip:sim:vw-meb",
        "uds",
        "--tx",
        "doip:07E5",
        "read-did",
        "F197",
    ]);
    assert!(
        out.contains("F197 systemNameOrEngineType: \"BMS-HV-Battery\""),
        "{out}"
    );
}

#[test]
fn the_obd_commands_run_over_doip() {
    let out = ok(&["--link", "doip:sim:petrol", "scan"]);
    assert!(
        out.contains("DoIP 07E8") || out.contains("DoIP 07E0"),
        "{out}"
    );
    let out = ok(&["--link", "doip:sim:petrol", "read-dtc"]);
    assert!(out.contains("stored codes (mode 03)"), "{out}");
}

#[test]
fn a_modules_scan_over_doip_lists_the_gateway_modules() {
    let out = ok(&["--link", "doip:sim:workshop", "modules"]);
    assert!(out.contains("scan profile: workshop-example"), "{out}");
    for line in [
        "DoIP 07E0  DoIP 07E0  ECM-Engine",
        "DoIP 0730  DoIP 0730  ABS-ESC",
        "DoIP 0747  DoIP 0747  IPC-Cluster",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    assert!(out.contains("28 modules answered"), "{out}");
    let json = vehiclebench(&["--link", "doip:sim:ev", "modules", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    let requests: Vec<&str> = v["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["request"].as_str().unwrap())
        .collect();
    assert!(requests.contains(&"DoIP 07E4"), "{requests:?}");
}

#[test]
fn a_refused_activation_names_its_code() {
    let out = fails(&["--link", "doip:sim?refuse=07", "vin"]);
    assert!(out.contains("routing activation refused"), "{out}");
    assert!(
        out.contains("code 07 (secured connection required)"),
        "{out}"
    );
    assert!(out.contains("TLS"), "{out}");
    let out = fails(&["--link", "doip:sim?refuse=00", "vin"]);
    assert!(out.contains("code 00 (unknown tester address)"), "{out}");
    assert!(out.contains("0E80"), "{out}");
}

#[test]
fn writes_are_refused_over_doip() {
    let out = fails(&[
        "--link",
        "doip:sim:petrol",
        "uds",
        "--tx",
        "7E0",
        "clear",
        "--confirm",
        "7E0",
    ]);
    assert!(out.contains("over DoIP vehiclebench only reads"), "{out}");
    let out = fails(&[
        "--link",
        "doip:sim:petrol",
        "clear",
        "--ecu",
        "7E0",
        "--confirm",
        "7E0",
    ]);
    assert!(out.contains("over DoIP vehiclebench only reads"), "{out}");
}

#[test]
fn bad_doip_links_are_explained() {
    let out = fails(&["--link", "doip:10.0.0.1?colour=red", "vin"]);
    assert!(out.contains("unknown doip option"), "{out}");
    let out = fails(&["--link", "doip:10.0.0.1?refuse=07", "vin"]);
    assert!(out.contains("refuse= is a simulator fault"), "{out}");
    let out = fails(&["--link", "doip:127.0.0.1:1", "vin"]);
    assert!(out.contains("could not reach the DoIP gateway"), "{out}");
}
