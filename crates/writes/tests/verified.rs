use std::path::PathBuf;

use isotp::CanId;
use writes::*;

fn car(ecu: u32) -> VerifiedCar<'static> {
    VerifiedCar {
        ecu: Some(CanId::standard(ecu)),
        ..VerifiedCar::default()
    }
}

#[test]
fn shipped_records_cover_every_function_and_are_empty() {
    let v = Verified::shipped();
    for id in FUNCTION_IDS {
        assert_eq!(v.records(id).count(), 0, "{id}");
        assert_eq!(v.status(id, &car(0x7E0)), NEVER_VERIFIED);
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/verified");
    let mut on_disk: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".toml"))
        .collect();
    on_disk.sort();
    let mut shipped: Vec<String> = SHIPPED.iter().map(|(n, _)| n.to_string()).collect();
    shipped.sort();
    assert_eq!(on_disk, shipped);
}

const ONE: &str = r#"
function = "obd_clear"

[[records]]
ecu = "7E0"
make = "Example"
model = "Bench"
adapter = "OBDLink MX+"
date = "2027-01-02"
who = "a tester"
"#;

#[test]
fn a_matching_record_is_shown_and_others_are_not() {
    let v = Verified::from_texts(&[("one.toml", ONE)]).unwrap();
    let full = VerifiedCar {
        ecu: Some(CanId::standard(0x7E0)),
        make: Some("example"),
        model: Some("Bench"),
        ..VerifiedCar::default()
    };
    assert_eq!(
        v.status(OBD_CLEAR, &full),
        "verified on Example Bench ECU 7E0 with OBDLink MX+ on 2027-01-02 by a tester"
    );
    assert_eq!(v.status(OBD_CLEAR, &car(0x7E0)), NEVER_VERIFIED);
    let other = VerifiedCar {
        ecu: Some(CanId::standard(0x7E1)),
        ..full.clone()
    };
    assert_eq!(v.status(OBD_CLEAR, &other), NEVER_VERIFIED);
    assert_eq!(v.status(UDS_CLEAR, &full), NEVER_VERIFIED);
}

#[test]
fn an_ecu_only_record_matches_that_address() {
    let text = r#"
function = "uds_clear"
[[records]]
ecu = "7E0"
adapter = "vcan"
date = "2027-01-02"
who = "me"
"#;
    let v = Verified::from_texts(&[("a.toml", text)]).unwrap();
    assert!(
        v.status(UDS_CLEAR, &car(0x7E0))
            .starts_with("verified on ECU 7E0")
    );
    assert_eq!(v.status(UDS_CLEAR, &car(0x7E1)), NEVER_VERIFIED);
    assert_eq!(v.status(UDS_CLEAR, &VerifiedCar::default()), NEVER_VERIFIED);
}

#[test]
fn bad_records_are_refused() {
    for (text, want) in [
        ("function = \"flash\"\nrecords = []", "not one of"),
        (
            "function = \"obd_clear\"\n[[records]]\nadapter = \"x\"\ndate = \"2027-01-02\"\nwho = \"me\"",
            "names an ECU address, a make or a control unit family",
        ),
        (
            "function = \"obd_clear\"\n[[records]]\necu = \"7E0\"\nadapter = \"x\"\ndate = \"Jan 2\"\nwho = \"me\"",
            "YYYY-MM-DD",
        ),
        (
            "function = \"obd_clear\"\n[[records]]\necu = \"zz\"\nadapter = \"x\"\ndate = \"2027-01-02\"\nwho = \"me\"",
            "not a CAN id",
        ),
        (
            "function = \"obd_clear\"\n[[records]]\necu = \"7E0\"\nadapter = \"x\"\ndate = \"2027-01-02\"\nwho = \"\"",
            "needs who",
        ),
        (
            "function = \"obd_clear\"\n[[records]]\necu = \"7E0\"\nadapter = \"x\"\ndate = \"2027-01-02\"",
            "who",
        ),
    ] {
        let err = parse_verified("bad.toml", text).unwrap_err();
        assert!(err.contains(want), "{want:?} not in {err}");
    }
}
