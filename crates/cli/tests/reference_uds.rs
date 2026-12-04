#![cfg(all(feature = "reference-uds", target_os = "linux"))]

use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use std::thread::sleep;
use std::time::Duration;

use isotp::{CanChannel, IsoTpConfig, SocketCanBus};
use uds::{Timing, UdsClient, UdsError};

static SERIAL: Mutex<()> = Mutex::new(());

struct Bench {
    interface: String,
    s3: Duration,
    _guard: MutexGuard<'static, ()>,
}

fn bench() -> Option<Bench> {
    let Ok(s3_ms) = std::env::var("VEHICLEBENCH_UDS_REFERENCE_S3_MS") else {
        eprintln!(
            "skipped: run through scripts/uds-reference.sh, which starts the reference server"
        );
        return None;
    };
    let s3_ms = s3_ms.parse().expect("S3 milliseconds");
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let interface = std::env::var("VEHICLEBENCH_VCAN").expect("VEHICLEBENCH_VCAN");
    let mut b = Bench {
        interface,
        s3: Duration::from_millis(s3_ms),
        _guard: guard,
    };
    b.reset_session();
    Some(b)
}

impl Bench {
    fn client(&self) -> UdsClient<CanChannel<SocketCanBus>> {
        let bus = SocketCanBus::open(&self.interface).unwrap();
        let timing = Timing {
            p2: Duration::from_millis(1000),
            ..Timing::default()
        };
        UdsClient::with_timing(CanChannel::new(bus, IsoTpConfig::obd_11bit(0)), timing)
    }

    fn reset_session(&mut self) {
        let mut client = self.client();
        client.session_control(0x01).unwrap();
    }

    fn cli(&self, args: &[&str]) -> (bool, String) {
        let spec = format!("socketcan:{}", self.interface);
        let o = Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
            .env("VEHICLEBENCH_DIR", "")
            .args(["--link", &spec])
            .args(args)
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&o.stderr));
        (o.status.success(), text)
    }
}

#[test]
fn cli_reads_dids_the_server_implements() {
    let Some(b) = bench() else { return };
    let (ok, out) = b.cli(&["uds", "read-did", "F190", "F18C"]);
    assert!(ok, "{out}");
    assert!(out.contains("F190 VIN: \"WVWZZZ1KZAW000001\""), "{out}");
    assert!(out.contains("F18C ECUSerialNumber"), "{out}");
}

#[test]
fn cli_names_the_nrc_for_an_unknown_did() {
    let Some(b) = bench() else { return };
    let (_, out) = b.cli(&["uds", "read-did", "F1FF"]);
    assert!(out.contains("NRC 31 requestOutOfRange"), "{out}");
}

#[test]
fn cli_session_change_is_confirmed_by_the_server() {
    let Some(b) = bench() else { return };
    let (ok, out) = b.cli(&["uds", "session", "3"]);
    assert!(ok, "{out}");
    assert!(out.contains("session 03"), "{out}");
}

#[test]
fn cli_lists_dtcs() {
    let Some(b) = bench() else { return };
    let (ok, out) = b.cli(&["uds", "dtc", "--supported"]);
    assert!(ok, "{out}");
    assert!(out.contains("DTC count for status mask FF: 3"), "{out}");
    assert!(out.contains("supported DTCs (3)"), "{out}");
    assert!(out.contains("P0100"), "{out}");
    assert!(out.contains("P0171"), "{out}");
    assert!(out.contains("U0073"), "{out}");
}

#[test]
fn multi_frame_answer_arrives_whole() {
    let Some(b) = bench() else { return };
    let mut client = b.client();
    let data = client.read_did(0xF1A0).unwrap();
    let expected: Vec<u8> = (0..300u32).map(|i| i as u8).collect();
    assert_eq!(data, expected);
}

#[test]
fn unsupported_service_is_service_not_supported() {
    let Some(b) = bench() else { return };
    let mut client = b.client();
    match client.request(&[0x11, 0x01]) {
        Err(e @ UdsError::Negative { .. }) => {
            assert_eq!(e.nrc(), Some(0x11));
            assert!(e.to_string().contains("serviceNotSupported"), "{e}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn unsupported_did_is_request_out_of_range() {
    let Some(b) = bench() else { return };
    let mut client = b.client();
    let e = client.read_did(0xF1FF).unwrap_err();
    assert_eq!(e.nrc(), Some(0x31));
    assert!(e.to_string().contains("requestOutOfRange"), "{e}");
}

#[test]
fn unsupported_session_is_sub_function_not_supported() {
    let Some(b) = bench() else { return };
    let mut client = b.client();
    let e = client.session_control(0x42).unwrap_err();
    assert_eq!(e.nrc(), Some(0x12));
}

#[test]
fn extended_session_holds_with_tester_present_and_drops_after_s3() {
    let Some(b) = bench() else { return };
    let mut client = b.client();
    let t = client.session_control(0x03).unwrap();
    assert_eq!(t.session, 0x03);
    assert_eq!(client.read_did(0xF186).unwrap(), vec![0x03]);
    let beat = b.s3 / 3;
    for _ in 0..6 {
        sleep(beat);
        client.tester_present().unwrap();
    }
    assert_eq!(client.read_did(0xF186).unwrap(), vec![0x03]);
    sleep(b.s3 + Duration::from_millis(500));
    assert_eq!(client.read_did(0xF186).unwrap(), vec![0x01]);
}

#[test]
fn suppressed_tester_present_keeps_the_session_alive() {
    let Some(b) = bench() else { return };
    let mut client = b.client();
    client.session_control(0x03).unwrap();
    let beat = b.s3 / 3;
    for _ in 0..5 {
        sleep(beat);
        client.tester_present_suppressed().unwrap();
    }
    assert_eq!(client.read_did(0xF186).unwrap(), vec![0x03]);
}
