use std::path::{Path, PathBuf};

use isotp::CanId;
use j2534::{IsoTpChannel, J2534Error, Library, simulator_library};
use uds::UdsClient;

fn helper() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_j2534-helper"))
}

fn through_helper() -> Library {
    Library::load_via(
        &helper(),
        simulator_library().expect("built"),
        "simulator through the helper".into(),
    )
    .expect("helper loads the library")
}

#[test]
fn the_helper_reports_the_version_and_battery_of_the_library() {
    let dev = through_helper().open(None).expect("opens");
    let v = dev.version().expect("version");
    assert_eq!(v.api, "04.04");
    assert_eq!(v.firmware, "vehiclebench simulator");
    assert_eq!(dev.battery_millivolts().expect("battery"), 12_600);
}

#[test]
fn uds_read_did_f190_runs_through_the_helper() {
    let dev = through_helper().open(None).expect("opens");
    let channel = IsoTpChannel::open(
        &dev,
        CanId::standard(0x7E0),
        CanId::standard(0x7E8),
        Some(CanId::standard(0x7DF)),
        500_000,
    )
    .expect("ISO 15765 channel");
    let vin = UdsClient::new(channel).read_did(0xF190).expect("F190");
    assert_eq!(String::from_utf8(vin).unwrap(), "SIMPETROL00000001");
}

#[test]
fn a_status_error_from_the_library_keeps_its_code_through_the_helper() {
    let dev = through_helper().open(None).expect("opens");
    let e = dev
        .connect(0xFF, 0, 500_000)
        .map(|_| ())
        .expect_err("refused");
    assert!(matches!(e, J2534Error::Status { .. }), "{e}");
    assert_eq!(e.code(), Some(j2534::ffi::ERR_INVALID_PROTOCOL_ID));
}

#[test]
fn a_helper_that_cannot_load_the_library_says_why() {
    let e = Library::load_via(
        &helper(),
        Path::new("nowhere.dll").to_path_buf(),
        "x".into(),
    )
    .expect_err("refused");
    assert!(
        matches!(e, J2534Error::Missing { .. } | J2534Error::Load { .. }),
        "{e}"
    );
}

#[test]
fn a_missing_helper_is_an_error_naming_the_executable() {
    let e = Library::load_via(
        Path::new("no-such-helper"),
        simulator_library().expect("built"),
        "x".into(),
    )
    .expect_err("refused");
    assert!(e.to_string().contains("could not start"), "{e}");
}

#[test]
fn the_helper_goes_away_when_the_library_is_dropped() {
    let lib = through_helper();
    drop(lib);
}
