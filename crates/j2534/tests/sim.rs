use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use isotp::{CanBus, CanFrame, CanId, Retarget, Transport};
use j2534::{
    DeviceEntry, IsoTpChannel, J2534Error, J2534Kwp, KlineInit, KlineOptions, Library, RawCan, ffi,
    parse_json, parse_toml, resolve_in, simulator_library, status_name,
};
use kwp::KwpService;
use uds::UdsClient;

static ONE_DEVICE: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    ONE_DEVICE.lock().unwrap_or_else(|e| e.into_inner())
}

fn sim_path() -> PathBuf {
    simulator_library().expect("the simulator library is built beside the test binary")
}

fn sim() -> Library {
    Library::load(sim_path(), "vehiclebench simulator").expect("loads")
}

fn petrol_channel(dev: &j2534::Device) -> IsoTpChannel {
    IsoTpChannel::open(
        dev,
        CanId::standard(0x7E0),
        CanId::standard(0x7E8),
        Some(CanId::standard(0x7DF)),
        500_000,
    )
    .expect("ISO 15765 channel")
}

#[test]
fn the_simulator_library_loads_and_reports_its_version() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let v = dev.version().expect("version");
    assert_eq!(v.api, "04.04");
    assert_eq!(v.firmware, "vehiclebench simulator");
    assert_eq!(dev.battery_millivolts().expect("battery"), 12_600);
}

#[test]
fn uds_read_did_f190_over_iso15765() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let mut client = UdsClient::new(petrol_channel(&dev));
    let vin = client.read_did(0xF190).expect("F190");
    assert_eq!(String::from_utf8(vin).unwrap(), "SIMPETROL00000001");
}

#[test]
fn a_multi_frame_request_waits_for_the_ecus_flow_control() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let mut client = UdsClient::new(petrol_channel(&dev));
    let values = client
        .read_dids(&[0xF190, 0xF187, 0xF18C, 0xF195])
        .expect("four identifiers in a 9 byte request");
    assert_eq!(values.len(), 4);
    assert_eq!(values[1].1, b"SIM-ENG-PART-01");
}

#[test]
fn retarget_moves_the_flow_control_filter_to_another_ecu() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let mut ch = petrol_channel(&dev);
    ch.retarget(CanId::standard(0x7E1), CanId::standard(0x7E9))
        .expect("retarget");
    let mut client = UdsClient::new(ch);
    let part = client.read_did(0xF187).expect("gearbox F187");
    assert_eq!(part, b"SIM-TCU-PART-01");
}

#[test]
fn a_functional_obd_request_hears_every_ecu() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let mut ch = petrol_channel(&dev);
    ch.send_functional(&[0x01, 0x00]).expect("send");
    let mut from = Vec::new();
    while let Some(m) = ch.recv(Duration::from_millis(300)).expect("recv") {
        assert_eq!(m.payload[0], 0x41);
        from.push(m.from.raw());
    }
    from.sort_unstable();
    assert_eq!(from, vec![0x7E8, 0x7E9]);
}

#[test]
fn raw_can_frames_go_both_ways() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let mut can = RawCan::open(&dev, 500_000).expect("CAN channel");
    can.send(&CanFrame::new(
        CanId::standard(0x7E0),
        &[0x02, 0x01, 0x0D, 0, 0, 0, 0, 0],
    ))
    .expect("send");
    let mut answer = None;
    for _ in 0..200 {
        match can.recv(Duration::from_millis(50)).expect("recv") {
            Some(f) if f.id.raw() == 0x7E8 => {
                answer = Some(f);
                break;
            }
            _ => {}
        }
    }
    let f = answer.expect("7E8 answered");
    assert_eq!(&f.data[..3], &[0x03, 0x41, 0x0D]);
}

#[test]
fn kwp_ecu_id_over_iso14230_with_fast_init() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let mut k = J2534Kwp::connect(&dev, KlineOptions::default()).expect("fast init");
    assert_eq!(k.keys().kb2, 0x8F);
    let vin = k.read_ecu_identification(0x90).expect("1A 90");
    assert_eq!(String::from_utf8(vin).unwrap(), "SIMKLINE000000001");
    let slow = k.read_local_identifier(0x02).expect("21 02 after NRC 78");
    assert_eq!(slow, vec![0x82]);
    assert_eq!(k.pending_seen(), 1);
}

#[test]
fn kwp_dtcs_over_iso9141_with_the_5_baud_init() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let options = KlineOptions {
        protocol: ffi::ISO9141,
        init: KlineInit::FiveBaud,
        ..KlineOptions::default()
    };
    let mut k = J2534Kwp::connect(&dev, options).expect("5 baud init");
    assert_eq!((k.keys().kb1, k.keys().kb2), (0x6B, 0x8F));
    let dtcs = k.read_dtcs_by_status(0x00, 0xFF00).expect("18");
    let codes: Vec<String> = dtcs.iter().map(|d| d.code.to_string()).collect();
    assert_eq!(codes, vec!["P0133", "P0420", "P0300"]);
}

#[test]
fn a_kwp_write_is_refused_before_it_reaches_the_ecu() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let mut k = J2534Kwp::connect(&dev, KlineOptions::default()).expect("fast init");
    let e = k.request(&[0x14, 0xFF, 0x00]).expect_err("refused");
    assert!(matches!(
        e,
        kwp::KwpError::WriteNotAllowed { service: 0x14 }
    ));
    assert!(k.log().is_empty());
}

#[test]
fn a_missing_library_names_the_path() {
    let e = Library::load("/nonexistent/libpassthru.so", "nothing").expect_err("missing");
    assert!(matches!(e, J2534Error::Missing { .. }));
    assert_eq!(
        e.to_string(),
        "no J2534 library at /nonexistent/libpassthru.so: the file does not exist"
    );
}

#[test]
fn a_file_that_is_not_a_library_says_it_could_not_load() {
    let dir = std::env::temp_dir().join(format!("j2534-notlib-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("libfake.so");
    std::fs::write(&path, b"not an ELF file").unwrap();
    let e = Library::load(&path, "fake").expect_err("not loadable");
    assert!(matches!(e, J2534Error::Load { .. }), "{e}");
    assert!(
        e.to_string()
            .starts_with("could not load the J2534 library")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_unknown_device_name_lists_what_is_installed() {
    let known = vec![DeviceEntry {
        name: "OpenPort 2.0".into(),
        vendor: "Tactrix".into(),
        library: sim_path(),
        protocols: vec!["ISO15765".into()],
        source: "test".into(),
        problem: None,
    }];
    let e = resolve_in("mongoose", &known).expect_err("unknown");
    assert!(
        e.to_string()
            .contains("no J2534 device called \"mongoose\". Installed: OpenPort 2.0"),
        "{e}"
    );
    assert_eq!(resolve_in("openport", &known).unwrap().name, "OpenPort 2.0");
    assert_eq!(resolve_in("tactrix", &known).unwrap().name, "OpenPort 2.0");
    let none = resolve_in("mongoose", &[]).expect_err("nothing installed");
    assert!(none.to_string().contains("No J2534 device is installed"));
}

#[test]
fn a_passthru_error_code_is_named_with_the_device() {
    let _one = serial();
    let lib = sim();
    let dev = lib.open(None).expect("opens");
    let e = match dev.connect(ffi::ISO15765, 0, 250_000) {
        Err(e) => e,
        Ok(_) => panic!("the simulated bus runs at 500 kbit/s"),
    };
    assert_eq!(e.code(), Some(ffi::ERR_INVALID_BAUDRATE));
    assert_eq!(e.code_name(), Some("ERR_INVALID_BAUDRATE"));
    assert_eq!(
        e.to_string(),
        "PassThruConnect on vehiclebench simulator failed with ERR_INVALID_BAUDRATE (0x19): the simulated bus runs at 500000 bit/s, not 250000"
    );
}

#[test]
fn a_second_open_is_refused_as_device_in_use() {
    let _one = serial();
    let lib = sim();
    let _dev = lib.open(None).expect("opens");
    let e = match lib.open(None) {
        Err(e) => e,
        Ok(_) => panic!("one device at a time"),
    };
    assert_eq!(e.code_name(), Some("ERR_DEVICE_IN_USE"));
}

#[test]
fn every_status_code_has_a_name() {
    for code in 0..=0x1A {
        assert!(status_name(code).starts_with("ERR_") || code == 0);
    }
    assert_eq!(status_name(0x17), "ERR_NO_FLOW_CONTROL");
    assert_eq!(status_name(0x99), "an unknown status code");
}

#[test]
fn a_passthru_json_file_is_read() {
    let dir = std::env::temp_dir().join(format!("j2534-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib = dir.join("libfake.so");
    std::fs::write(&lib, b"x").unwrap();
    let text = serde_json::json!({
        "NAME": "Fake Cable",
        "VENDOR": "Nobody",
        "FUNCTION_LIB": lib.display().to_string(),
        "CAN": true,
        "ISO15765": true,
        "ISO9141": false,
    })
    .to_string();
    let path = dir.join("fake.json");
    let e = parse_json(&text, &path).expect("parses");
    assert_eq!(e.name, "Fake Cable");
    assert_eq!(e.vendor, "Nobody");
    assert_eq!(e.protocols, vec!["CAN", "ISO15765"]);
    assert_eq!(e.problem, None);
    std::fs::write(&path, &text).unwrap();
    std::fs::write(dir.join("broken.json"), "{").unwrap();
    let found = j2534::discover_in(std::slice::from_ref(&dir), None);
    assert_eq!(found.len(), 2);
    assert!(
        found[0]
            .problem
            .as_deref()
            .unwrap()
            .starts_with("could not read the file")
    );
    assert_eq!(found[1].name, "Fake Cable");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_passthru_toml_manifest_is_read_and_a_missing_library_reported() {
    let dir = std::env::temp_dir().join(format!("j2534-toml-{}", std::process::id()));
    let devices = dir.join("0404").join("devices");
    std::fs::create_dir_all(&devices).unwrap();
    let text = "name = \"OpenPort 2.0 J2534 ISO/CAN/VPW/PWM\"\nvendor = \"Tactrix Inc.\"\nlibrary = \"op20pt32.so\"\nprotocols = [\"CAN\", \"ISO15765\"]\n";
    std::fs::write(devices.join("tactrix.toml"), text).unwrap();
    let found = j2534::discover_in(&[], Some(&dir));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].vendor, "Tactrix Inc.");
    assert!(
        found[0]
            .problem
            .as_deref()
            .unwrap()
            .contains("op20pt32.so is not in")
    );
    let e = resolve_in("openport", &found).expect_err("library missing");
    assert!(e.to_string().contains("tactrix.toml"), "{e}");
    let parsed = parse_toml(text, &devices.join("tactrix.toml"), "0404").unwrap();
    assert_eq!(parsed.protocols, vec!["CAN", "ISO15765"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
