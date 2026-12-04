#![cfg(all(feature = "socketcan", target_os = "linux"))]

use std::process::Command;
use std::sync::{Arc, Mutex};

use elm_sim::{Car, serve_can};
use isotp::{IsoTpConfig, SocketCanBus};

#[test]
fn uds_over_vcan_end_to_end() {
    let Ok(ifname) = std::env::var("VEHICLEBENCH_VCAN") else {
        eprintln!(
            "skipped: set VEHICLEBENCH_VCAN to an up vcan interface, see scripts/vcan-test.sh"
        );
        return;
    };
    let bus = SocketCanBus::open(&ifname).unwrap();
    let ecu = serve_can(
        bus,
        IsoTpConfig::obd_11bit(0).reversed(),
        Arc::new(Mutex::new(Car::default())),
    );
    let spec = format!("socketcan:{ifname}");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
            .env("VEHICLEBENCH_DIR", "")
            .args(["--link", &spec])
            .args(args)
            .output()
            .unwrap()
    };
    let o = run(&["uds", "read-did", "F190", "F18C"]);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        o.status.success(),
        "{out}\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(out.contains(&format!("link: SocketCAN {ifname}")), "{out}");
    assert!(out.contains("F190 VIN: \"1D4GP00R55B123456\""), "{out}");
    assert!(
        out.contains("F18C ECUSerialNumber: \"SIM0000000042\""),
        "{out}"
    );
    let o = run(&["uds", "dtc", "--supported"]);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("supported DTCs (4)"));
    let o = run(&["uds", "clear"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("not sent"));
    let o = run(&["uds", "clear", "--confirm", "7E0"]);
    assert!(!o.status.success());
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(out.contains("battery: 12.6 V"), "{out}");
    assert!(
        out.contains("not done") && out.contains("NRC 22 conditionsNotCorrect"),
        "{out}"
    );
    ecu.stop().unwrap();
}
