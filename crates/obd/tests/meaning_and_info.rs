use obd::{
    Dtc, Range, decode_calibration_ids, decode_cvns, decode_dtcs, dtc_meaning,
    encode_calibration_ids, encode_cvns, encode_dtcs,
};

fn code(s: &str) -> Dtc {
    Dtc::parse(s).unwrap()
}

#[test]
fn generic_powertrain_codes_get_their_group() {
    let m = dtc_meaning(code("P0133"));
    assert_eq!(m.system, "powertrain");
    assert_eq!(m.range, Range::Standard);
    assert_eq!(m.group, Some("fuel and air metering"));
    assert_eq!(
        m.summary(),
        "powertrain, standard code: fuel and air metering"
    );
    assert_eq!(
        dtc_meaning(code("P0300")).group,
        Some("ignition system or misfire")
    );
    assert_eq!(
        dtc_meaning(code("P0420")).group,
        Some("auxiliary emission controls")
    );
    assert_eq!(dtc_meaning(code("P0700")).group, Some("transmission"));
}

#[test]
fn maker_ranges_are_named_as_maker_defined() {
    for c in ["P1131", "P3000", "C1234", "B2AAA", "U1016"] {
        assert_eq!(dtc_meaning(code(c)).range, Range::Maker, "{c}");
        assert_eq!(dtc_meaning(code(c)).group, None, "{c}");
    }
    for c in ["P2000", "P3400", "C0300", "B0001", "U0100"] {
        assert_eq!(dtc_meaning(code(c)).range, Range::Standard, "{c}");
    }
    assert_eq!(dtc_meaning(code("U3000")).range, Range::Reserved);
    assert_eq!(
        dtc_meaning(code("U0100")).summary(),
        "network, standard code"
    );
}

#[test]
fn permanent_codes_decode_like_stored_ones() {
    let codes = vec![code("P0420")];
    let payload = encode_dtcs(0x0A, &codes, true);
    assert_eq!(payload, vec![0x4A, 0x01, 0x04, 0x20]);
    assert_eq!(decode_dtcs(0x0A, &[payload], true).unwrap(), codes);
}

#[test]
fn calibration_ids_on_can_and_legacy() {
    let ids = ["JMB*36761500", "JMB*47872611"];
    let can = encode_calibration_ids(&ids, true);
    assert_eq!(can.len(), 1);
    assert_eq!(&can[0][..3], &[0x49, 0x04, 0x02]);
    assert_eq!(decode_calibration_ids(&can, true).unwrap(), ids);
    let legacy = encode_calibration_ids(&ids[..1], false);
    assert_eq!(legacy.len(), 4);
    assert_eq!(decode_calibration_ids(&legacy, false).unwrap(), &ids[..1]);
}

#[test]
fn cvns_are_hex_groups_of_four_bytes() {
    let cvns = [[0x17, 0x91, 0xBC, 0x82], [0x16, 0xE0, 0x62, 0xBE]];
    let can = encode_cvns(&cvns, true);
    assert_eq!(
        decode_cvns(&can, true).unwrap(),
        vec!["1791BC82".to_string(), "16E062BE".to_string()]
    );
    let legacy = encode_cvns(&cvns, false);
    assert_eq!(legacy.len(), 2);
    assert_eq!(decode_cvns(&legacy, false).unwrap().len(), 2);
}

#[test]
fn vehicle_info_refusal_is_a_negative_answer() {
    assert!(decode_cvns(&[vec![0x7F, 0x09, 0x12]], true).is_err());
    assert!(decode_calibration_ids(&[vec![0x49, 0x02, 0x01]], true).is_err());
}
