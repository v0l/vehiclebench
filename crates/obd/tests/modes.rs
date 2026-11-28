use obd::{
    DecodeError, Dtc, Ignition, LimitKind, MonitorId, decode_drive_cycle, decode_freeze_dtc,
    decode_freeze_pid, decode_legacy_tests, decode_readiness, decode_tests, encode_monitors,
    encode_pid_value, encode_tests, uas,
};

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|h| u8::from_str_radix(h, 16).unwrap())
        .collect()
}

#[test]
fn freeze_pid_keeps_its_frame_number() {
    let r = decode_freeze_pid(0x0C, 0, &hex("42 0C 00 1A F8")).unwrap();
    assert_eq!(r.value, 1726.0);
    assert_eq!(r.to_string(), "0C Engine speed: 1726 rpm");
    let r = decode_freeze_pid(0x05, 1, &hex("42 05 01 7D")).unwrap();
    assert_eq!(r.value, 85.0);
    assert!(matches!(
        decode_freeze_pid(0x05, 0, &hex("42 05 01 7D")),
        Err(DecodeError::WrongReply { .. })
    ));
    assert!(matches!(
        decode_freeze_pid(0x05, 0, &hex("41 05 7D")),
        Err(DecodeError::WrongReply { .. })
    ));
    assert_eq!(
        decode_freeze_pid(0x0C, 0, &hex("42 0C 00 1A")),
        Err(DecodeError::Short {
            pid: 0x0C,
            need: 2,
            got: 1
        })
    );
}

#[test]
fn freeze_dtc_names_the_code_that_stored_the_frame() {
    assert_eq!(
        decode_freeze_dtc(0, &hex("42 02 00 01 33")).unwrap(),
        Some(Dtc::parse("P0133").unwrap())
    );
    assert_eq!(decode_freeze_dtc(0, &hex("42 02 00 00 00")).unwrap(), None);
    assert!(matches!(
        decode_freeze_dtc(0, &hex("7F 02 12")),
        Err(DecodeError::Negative { .. })
    ));
}

#[test]
fn pid_values_encode_back_to_their_bytes() {
    assert_eq!(encode_pid_value(0x0C, 1726.0), Some(hex("1A F8")));
    assert_eq!(encode_pid_value(0x05, 85.0), Some(hex("7D")));
    assert_eq!(encode_pid_value(0x06, -100.0), Some(hex("00")));
    assert_eq!(encode_pid_value(0x42, 13.834), Some(hex("36 0A")));
    assert_eq!(encode_pid_value(0x99, 1.0), None);
}

#[test]
fn datasheet_monitor_status_example() {
    let r = decode_readiness(&hex("41 01 81 07 65 04")).unwrap();
    assert!(r.mil);
    assert_eq!(r.dtc_count, 1);
    assert_eq!(r.ignition, Ignition::Spark);
    let not: Vec<MonitorId> = r
        .monitors
        .iter()
        .filter(|m| m.supported && !m.complete)
        .map(|m| m.id)
        .collect();
    assert_eq!(not, vec![MonitorId::Evap]);
}

#[test]
fn spark_monitor_map() {
    let r = decode_readiness(&hex("41 01 82 07 E5 21")).unwrap();
    assert!(r.mil);
    assert_eq!(r.dtc_count, 2);
    assert_eq!(r.ignition, Ignition::Spark);
    let shown: Vec<(MonitorId, bool)> = r
        .monitors
        .iter()
        .filter(|m| m.supported)
        .map(|m| (m.id, m.complete))
        .collect();
    assert_eq!(
        shown,
        vec![
            (MonitorId::Misfire, true),
            (MonitorId::FuelSystem, true),
            (MonitorId::Components, true),
            (MonitorId::Catalyst, false),
            (MonitorId::Evap, true),
            (MonitorId::OxygenSensor, false),
            (MonitorId::OxygenHeater, true),
            (MonitorId::EgrVvt, true),
        ]
    );
    let unsupported: Vec<MonitorId> = r
        .monitors
        .iter()
        .filter(|m| !m.supported)
        .map(|m| m.id)
        .collect();
    assert_eq!(
        unsupported,
        vec![
            MonitorId::HeatedCatalyst,
            MonitorId::SecondaryAir,
            MonitorId::AcRefrigerant
        ]
    );
    assert_eq!(MonitorId::Catalyst.name(), "catalyst");
    assert_eq!(r.not_complete(), 2);
}

#[test]
fn compression_monitor_map() {
    let r = decode_readiness(&hex("41 01 00 2F E3 41")).unwrap();
    assert!(!r.mil);
    assert_eq!(r.dtc_count, 0);
    assert_eq!(r.ignition, Ignition::Compression);
    let shown: Vec<(MonitorId, bool)> = r
        .monitors
        .iter()
        .filter(|m| m.supported)
        .map(|m| (m.id, m.complete))
        .collect();
    assert_eq!(
        shown,
        vec![
            (MonitorId::Misfire, true),
            (MonitorId::FuelSystem, false),
            (MonitorId::Components, true),
            (MonitorId::NmhcCatalyst, false),
            (MonitorId::NoxScr, true),
            (MonitorId::ExhaustSensor, true),
            (MonitorId::PmFilter, false),
            (MonitorId::EgrVvt, true),
        ]
    );
    assert!(
        r.monitors
            .iter()
            .all(|m| m.id.ignition().is_none_or(|i| i == Ignition::Compression))
    );
}

#[test]
fn monitor_setup_default_matches_the_old_simulator_bytes_and_clear_resets() {
    let mut s = obd::MonitorSetup::default();
    assert_eq!(s.pid01(true, 2), [0x82, 0x07, 0xE5, 0x00]);
    assert_eq!(s.pid41(), None);
    s.this_cycle = Some(vec![]);
    s.after_clear();
    let r = decode_readiness(&[&[0x41, 0x01][..], &s.pid01(false, 0)].concat()).unwrap();
    let not: Vec<MonitorId> = r
        .monitors
        .iter()
        .filter(|m| m.supported && !m.complete)
        .map(|m| m.id)
        .collect();
    assert_eq!(
        not,
        vec![
            MonitorId::Catalyst,
            MonitorId::Evap,
            MonitorId::OxygenSensor,
            MonitorId::OxygenHeater,
            MonitorId::EgrVvt
        ]
    );
    assert_eq!(s.pid41(), Some([0x00, 0x07, 0xE5, 0xE5]));
    assert!(s.fits(MonitorId::Catalyst));
    assert!(!s.fits(MonitorId::PmFilter));
    assert_eq!(MonitorId::from_key("pm_filter"), Some(MonitorId::PmFilter));
}

#[test]
fn monitor_bytes_round_trip() {
    let spark = encode_monitors(
        Ignition::Spark,
        &[
            MonitorId::Misfire,
            MonitorId::FuelSystem,
            MonitorId::Components,
            MonitorId::Catalyst,
            MonitorId::Evap,
            MonitorId::OxygenSensor,
            MonitorId::OxygenHeater,
            MonitorId::EgrVvt,
        ],
        &[MonitorId::Catalyst, MonitorId::OxygenSensor],
    );
    assert_eq!(spark, [0x07, 0xE5, 0x21]);
    let diesel = encode_monitors(
        Ignition::Compression,
        &[
            MonitorId::Misfire,
            MonitorId::FuelSystem,
            MonitorId::Components,
            MonitorId::NmhcCatalyst,
            MonitorId::NoxScr,
            MonitorId::ExhaustSensor,
            MonitorId::PmFilter,
            MonitorId::EgrVvt,
        ],
        &[
            MonitorId::FuelSystem,
            MonitorId::NmhcCatalyst,
            MonitorId::PmFilter,
        ],
    );
    assert_eq!(diesel, [0x2F, 0xE3, 0x41]);
}

#[test]
fn drive_cycle_uses_the_ignition_from_pid_01() {
    let m = decode_drive_cycle(&hex("41 41 00 07 E5 01"), Ignition::Spark).unwrap();
    let cat = m.iter().find(|m| m.id == MonitorId::Catalyst).unwrap();
    assert!(cat.supported && !cat.complete);
    let o2 = m.iter().find(|m| m.id == MonitorId::OxygenSensor).unwrap();
    assert!(o2.supported && o2.complete);
    assert!(matches!(
        decode_drive_cycle(&hex("41 01 00 07 E5 01"), Ignition::Spark),
        Err(DecodeError::WrongReply { .. })
    ));
}

#[test]
fn mode_06_unsigned_unit_scaling() {
    let u = uas(0x0A).unwrap();
    assert_eq!(u.unit, "mV");
    assert!(!u.signed);
    let results = decode_tests(&hex("46 01 01 0A 0E 6A 0C CD 13 33")).unwrap();
    assert_eq!(results.len(), 1);
    let t = &results[0];
    assert_eq!((t.mid, t.tid, t.uas), (0x01, 0x01, 0x0A));
    assert!((t.value - 450.18).abs() < 1e-6, "{}", t.value);
    assert!((t.min - 399.794).abs() < 1e-6);
    assert!((t.max - 599.63).abs() < 1e-6);
    assert_eq!(t.unit, "mV");
    assert!(t.passed());
    assert_eq!(
        obd::mid_name(0x01).as_deref(),
        Some("O2 sensor bank 1 sensor 1")
    );
    assert_eq!(obd::mid_name(0xA3).as_deref(), Some("misfire cylinder 2"));
    assert_eq!(obd::tid_name(0x01), Some("rich to lean threshold voltage"));
    assert_eq!(obd::tid_name(0x85), None);
}

#[test]
fn mode_06_signed_unit_and_offset() {
    let results = decode_tests(&hex("46 21 85 96 FF 38 FE 0C 03 E8")).unwrap();
    let t = &results[0];
    assert_eq!(t.unit, "C");
    assert!((t.value - -20.0).abs() < 1e-9, "{}", t.value);
    assert!((t.min - -50.0).abs() < 1e-9);
    assert!((t.max - 100.0).abs() < 1e-9);
    assert!(t.passed());
    let results = decode_tests(&hex("46 21 86 16 03 E8 01 90 02 58")).unwrap();
    let t = &results[0];
    assert!((t.value - 60.0).abs() < 1e-9, "{}", t.value);
    assert!((t.min - 0.0).abs() < 1e-9);
    assert!((t.max - 20.0).abs() < 1e-9);
    assert!(!t.passed());
}

#[test]
fn mode_06_several_results_in_one_answer_and_unknown_unit() {
    let results = decode_tests(&hex(
        "46 A2 0B 24 00 05 00 00 00 0A A2 0C 2E 00 01 00 00 00 01",
    ))
    .unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].value, 5.0);
    assert!(results[0].passed());
    assert_eq!(results[1].uas, 0x2E);
    assert_eq!(results[1].unit, "raw");
    assert_eq!(results[1].value, 1.0);
    assert!(decode_tests(&hex("46 A2 0B 24 00")).is_err());
}

#[test]
fn mode_06_encode_round_trips_signed_values() {
    let spec = |uas| obd::TestSpec {
        mid: 0x21,
        tid: 0x85,
        uas,
        value: -20.0,
        min: -50.0,
        max: 100.0,
    };
    let payload = encode_tests(0x21, &[spec(0x96)]);
    assert_eq!(payload, Some(hex("46 21 85 96 FF 38 FE 0C 03 E8")));
    assert_eq!(encode_tests(0x21, &[spec(0x2E)]), None);
    assert_eq!(encode_tests(0x22, &[spec(0x96)]), None);
}

#[test]
fn mode_06_legacy_tid_results_stay_raw() {
    let results =
        decode_legacy_tests(&[hex("46 01 11 01 C2 02 58"), hex("46 01 82 00 10 00 20")]).unwrap();
    assert_eq!(results.len(), 2);
    let a = &results[0];
    assert_eq!(
        (a.tid, a.cid, a.value, a.limit),
        (0x01, 0x11, 0x01C2, 0x0258)
    );
    assert_eq!(a.limit_kind, LimitKind::Max);
    assert!(a.passed());
    let b = &results[1];
    assert_eq!(b.cid, 0x02);
    assert_eq!(b.limit_kind, LimitKind::Min);
    assert!(!b.passed());
    assert!(obd::LEGACY_TEST_NOTE.contains("maker"));
    assert!(decode_legacy_tests(&[hex("46 01 11 01")]).is_err());
}
