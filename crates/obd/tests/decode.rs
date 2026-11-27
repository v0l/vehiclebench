use obd::{
    DecodeError, Dtc, bitmap_from_supported, decode_dtcs, decode_pid, decode_vin, encode_dtcs,
    supported_from_bitmap,
};

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|h| u8::from_str_radix(h, 16).unwrap())
        .collect()
}

#[test]
fn datasheet_rpm_example() {
    let r = decode_pid(0x0C, &hex("41 0C 1A F8")).unwrap();
    assert_eq!(r.value, 1726.0);
    assert_eq!(r.to_string(), "0C Engine speed: 1726 rpm");
}

#[test]
fn datasheet_coolant_example() {
    let r = decode_pid(0x05, &hex("41 05 46")).unwrap();
    assert_eq!(r.value, 30.0);
}

#[test]
fn speed_and_short_reply() {
    assert_eq!(decode_pid(0x0D, &hex("41 0D 32")).unwrap().value, 50.0);
    assert_eq!(
        decode_pid(0x0C, &hex("41 0C 1A")),
        Err(DecodeError::Short {
            pid: 0x0C,
            need: 2,
            got: 1
        })
    );
    assert!(matches!(
        decode_pid(0x0C, &hex("41 0D 32")),
        Err(DecodeError::WrongReply { .. })
    ));
    assert!(matches!(
        decode_pid(0x0C, &hex("7F 01 12")),
        Err(DecodeError::Negative {
            service: 1,
            code: 0x12
        })
    ));
}

#[test]
fn datasheet_bitmap_example() {
    let pids = supported_from_bitmap(0x00, &hex("BE 1F B8 10"));
    assert_eq!(
        pids,
        vec![
            0x01, 0x03, 0x04, 0x05, 0x06, 0x07, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x13, 0x14,
            0x15, 0x1C
        ]
    );
    assert_eq!(bitmap_from_supported(0x00, &pids), [0xBE, 0x1F, 0xB8, 0x10]);
}

#[test]
fn dtc_text_round_trip() {
    for code in ["P0133", "P1131", "U1016", "C0300", "B2AAA"] {
        assert_eq!(Dtc::parse(code).unwrap().to_string(), code);
    }
    assert_eq!(Dtc::from_bytes(0xD0, 0x16).to_string(), "U1016");
    assert_eq!(Dtc::parse("X0000"), None);
    assert_eq!(Dtc::parse("P4000"), None);
}

#[test]
fn datasheet_legacy_mode_03() {
    let d = decode_dtcs(0x03, &[hex("43 01 33 00 00 00 00")], false).unwrap();
    assert_eq!(d, vec![Dtc::parse("P0133").unwrap()]);
}

#[test]
fn can_mode_03_with_count_and_padding() {
    let dtcs = vec![Dtc::parse("P0133").unwrap(), Dtc::parse("P0420").unwrap()];
    let payload = encode_dtcs(0x03, &dtcs, true);
    assert_eq!(payload, hex("43 02 01 33 04 20"));
    assert_eq!(decode_dtcs(0x03, &[payload], true).unwrap(), dtcs);
    assert_eq!(decode_dtcs(0x07, &[hex("47 00")], true).unwrap(), vec![]);
}

#[test]
fn datasheet_vin_can_and_legacy() {
    let mut can = hex("49 02 01");
    can.extend_from_slice(b"1D4GP00R55B123456");
    assert_eq!(decode_vin(&[can]).unwrap(), "1D4GP00R55B123456");
    let legacy: Vec<Vec<u8>> = [
        "49 02 01 00 00 00 31",
        "49 02 02 44 34 47 50",
        "49 02 03 30 30 52 35",
        "49 02 04 35 42 31 32",
        "49 02 05 33 34 35 36",
    ]
    .iter()
    .map(|s| hex(s))
    .collect();
    assert_eq!(decode_vin(&legacy).unwrap(), "1D4GP00R55B123456");
    assert!(decode_vin(&[hex("49 02 01 31 32")]).is_err());
}
