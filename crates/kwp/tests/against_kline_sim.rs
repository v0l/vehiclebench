use std::time::Duration;

use kline_sim::{InitSupport, KlineEcu, SIM_KLINE_ADDRESS, SIM_KLINE_VIN, SimKLine};
use kwp::*;

fn client(
    ecu: KlineEcu,
) -> (
    KwpClient<SimKLine>,
    std::sync::Arc<std::sync::Mutex<KlineEcu>>,
) {
    let (line, shared) = SimKLine::new(ecu);
    let mut c = KwpClient::new(line, SIM_KLINE_ADDRESS);
    c.init_timing.w5_min = Duration::from_millis(5);
    shared.lock().unwrap().w5_min = Duration::from_millis(5);
    (c, shared)
}

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

#[test]
fn start_communication_frame_matches_the_freediag_capture() {
    let keys = KeyBytes {
        kb1: 0x8F,
        kb2: 0x8F,
    };
    let f = encode(&[0x81], Some((Addressing::Functional, 0x33, 0xF1)), keys).unwrap();
    assert_eq!(f, hex("C1 33 F1 81 66"));
    let f = encode(&[0x3E], Some((Addressing::Functional, 0x33, 0xF1)), keys).unwrap();
    assert_eq!(f, hex("C1 33 F1 3E 23"));
}

#[test]
fn decode_a_length_byte_frame_and_a_short_frame() {
    let f = decode(&hex("C0 F1 01 03 C1 EA 8F EF")).unwrap();
    assert_eq!(f.target, Some(0xF1));
    assert_eq!(f.source, Some(0x01));
    assert_eq!(f.data, hex("C1 EA 8F"));
    let f = decode(&hex("02 1A 90 AC")).unwrap();
    assert_eq!(f.target, None);
    assert_eq!(f.data, hex("1A 90"));
    assert!(matches!(
        decode(&hex("02 1A 90 AD")),
        Err(KwpError::Checksum { expected: 0xAC, .. })
    ));
    assert!(matches!(
        decode(&hex("83 F1 10 5A")),
        Err(KwpError::Truncated { .. })
    ));
}

#[test]
fn long_message_uses_the_length_byte() {
    let keys = KeyBytes {
        kb1: 0x8F,
        kb2: 0x8F,
    };
    let data: Vec<u8> = (0..100).collect();
    let f = encode(&data, Some((Addressing::Physical, 0x10, 0xF1)), keys).unwrap();
    assert_eq!(&f[..4], &[0x80, 0x10, 0xF1, 100]);
    assert_eq!(decode(&f).unwrap().data, data);
    let no_len_byte = KeyBytes {
        kb1: 0x01,
        kb2: 0x8F,
    };
    assert!(matches!(
        encode(&data, None, no_len_byte),
        Err(KwpError::KeyBytes { .. })
    ));
    assert!(matches!(
        encode(&[0u8; 256], None, keys),
        Err(KwpError::TooLong { length: 256 })
    ));
}

#[test]
fn key_bytes_text() {
    let k = KeyBytes {
        kb1: 0x6B,
        kb2: 0x8F,
    };
    assert!(k.is_kwp2000());
    assert_eq!(
        k.describe(),
        "KB1 6B KB2 8F (length in format byte, extra length byte, address header)"
    );
}

#[test]
fn five_baud_init_reads_the_key_bytes() {
    let (mut c, ecu) = client(KlineEcu::default());
    let conn = c.five_baud_init().unwrap().clone();
    assert_eq!(conn.kind, InitKind::FiveBaud);
    assert_eq!(
        conn.keys,
        KeyBytes {
            kb1: 0x6B,
            kb2: 0x8F
        }
    );
    assert!(ecu.lock().unwrap().ignored.is_empty());
}

#[test]
fn five_baud_init_to_the_obd_address_answers_with_its_inverse() {
    let (mut c, ecu) = client(KlineEcu::default());
    c.set_five_baud_address(Some(OBD_FUNCTIONAL_ADDRESS));
    let conn = c.five_baud_init().unwrap().clone();
    assert_eq!(conn.kind, InitKind::FiveBaud);
    assert_eq!(c.read_ecu_identification(0x91).unwrap(), b"SIM-HW-01");
    assert!(ecu.lock().unwrap().ignored.is_empty());
    c.set_five_baud_address(Some(0x7A));
    assert!(c.five_baud_init().is_err());
}

#[test]
fn fast_init_gets_start_communication_answer() {
    let (mut c, _ecu) = client(KlineEcu::default());
    let conn = c.fast_init().unwrap().clone();
    assert_eq!(conn.kind, InitKind::Fast);
    assert_eq!(conn.keys.kb2, 0x8F);
    assert_eq!(conn.ecu, SIM_KLINE_ADDRESS);
}

#[test]
fn fast_init_on_a_five_baud_only_ecu_times_out() {
    let ecu = KlineEcu {
        init: InitSupport::FiveBaudOnly,
        ..KlineEcu::default()
    };
    let (mut c, _ecu) = client(ecu);
    let err = c.fast_init().unwrap_err();
    assert!(
        matches!(err, KwpError::NoResponse { service: 0x81, .. }),
        "{err}"
    );
    c.five_baud_init().unwrap();
}

#[test]
fn five_baud_init_to_a_fast_only_ecu_has_no_sync() {
    let ecu = KlineEcu {
        init: InitSupport::FastOnly,
        ..KlineEcu::default()
    };
    let (mut c, _ecu) = client(ecu);
    let err = c.five_baud_init().unwrap_err();
    assert!(
        err.to_string()
            .starts_with("sync byte after the 5 baud address: nothing"),
        "{err}"
    );
}

#[test]
fn five_baud_init_without_the_inverted_address() {
    let ecu = KlineEcu {
        drop_inverted_address: true,
        ..KlineEcu::default()
    };
    let (mut c, _ecu) = client(ecu);
    let err = c.five_baud_init().unwrap_err();
    assert!(err.to_string().starts_with("inverted address"), "{err}");
}

#[test]
fn wake_up_too_soon_after_traffic_is_ignored() {
    let (mut c, ecu) = client(KlineEcu::default());
    ecu.lock().unwrap().w5_min = Duration::from_millis(400);
    assert!(c.fast_init().is_err());
    assert!(
        ecu.lock().unwrap().ignored[0].contains("before the bus was idle for W5"),
        "{:?}",
        ecu.lock().unwrap().ignored
    );
}

#[test]
fn requests_before_init_are_refused() {
    let (mut c, _ecu) = client(KlineEcu::default());
    assert!(matches!(
        c.read_ecu_identification(0x90),
        Err(KwpError::NotConnected)
    ));
}

#[test]
fn read_ecu_identification_vin() {
    let (mut c, _ecu) = client(KlineEcu::default());
    c.fast_init().unwrap();
    assert_eq!(
        c.read_ecu_identification(0x90).unwrap(),
        SIM_KLINE_VIN.as_bytes()
    );
    let err = c.read_ecu_identification(0x99).unwrap_err();
    assert_eq!(err.nrc(), Some(0x31));
    assert_eq!(
        err.to_string(),
        "ECU 10 refused service 1A: NRC 31 requestOutOfRange"
    );
}

#[test]
fn read_local_identifier_with_response_pending() {
    let (mut c, _ecu) = client(KlineEcu::default());
    c.five_baud_init().unwrap();
    assert_eq!(c.read_local_identifier(0x01).unwrap(), hex("1A F8 32"));
    assert_eq!(c.read_local_identifier(0x02).unwrap(), hex("82"));
    assert_eq!(c.pending_seen(), 1);
}

#[test]
fn read_dtcs_by_status() {
    let (mut c, ecu) = client(KlineEcu::default());
    c.fast_init().unwrap();
    let all = c.read_dtcs_by_status(0x00, 0xFF00).unwrap();
    let shown: Vec<String> = all
        .iter()
        .map(|d| format!("{} {}", d.code, d.status_text()))
        .collect();
    assert_eq!(shown, vec!["P0133 E0", "P0420 20", "P0300 60"]);
    let some = c.read_dtcs_by_status(0x40, 0xFF00).unwrap();
    assert_eq!(some.len(), 2);
    assert_eq!(
        ecu.lock().unwrap().requests.last().unwrap(),
        &hex("18 40 FF 00")
    );
}

#[test]
fn busy_repeat_request_is_retried() {
    let (mut c, ecu) = client(KlineEcu::default());
    c.fast_init().unwrap();
    ecu.lock().unwrap().busy_once = true;
    assert_eq!(c.read_ecu_identification(0x94).unwrap(), b"SIM-SW-0.1");
    assert_eq!(ecu.lock().unwrap().requests.len(), 2);
}

#[test]
fn p3_min_is_respected_between_requests() {
    let (mut c, ecu) = client(KlineEcu::default());
    c.fast_init().unwrap();
    for _ in 0..3 {
        c.tester_present().unwrap();
    }
    assert!(
        ecu.lock().unwrap().ignored.is_empty(),
        "{:?}",
        ecu.lock().unwrap().ignored
    );
}

#[test]
fn too_short_p3_is_caught_by_the_simulator() {
    let (mut c, ecu) = client(KlineEcu::default());
    c.fast_init().unwrap();
    c.timing.p3_min = Duration::ZERO;
    let err = c.tester_present().unwrap_err();
    assert!(matches!(err, KwpError::NoResponse { .. }), "{err}");
    assert!(
        ecu.lock()
            .unwrap()
            .ignored
            .iter()
            .any(|m| m.contains("P3 min"))
    );
}

#[test]
fn connection_drops_after_p3_max() {
    let (mut c, ecu) = client(KlineEcu::default());
    ecu.lock().unwrap().p3_max = Duration::from_millis(100);
    c.fast_init().unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert!(c.tester_present().is_err());
    c.fast_init().unwrap();
    c.tester_present().unwrap();
}

#[test]
fn bad_checksum_from_the_ecu_is_reported() {
    let (mut c, ecu) = client(KlineEcu::default());
    c.fast_init().unwrap();
    ecu.lock().unwrap().corrupt_checksum = true;
    assert!(matches!(
        c.read_ecu_identification(0x90),
        Err(KwpError::Checksum { .. })
    ));
}

#[test]
fn clear_and_writes_are_not_offered_and_refused() {
    let (mut c, ecu) = client(KlineEcu::default());
    c.fast_init().unwrap();
    for req in [
        &[0x14, 0xFF, 0x00][..],
        &[0x3B, 0x01, 0x00],
        &[0x30, 0x01, 0x00],
    ] {
        let err = c.request(req).unwrap_err();
        assert!(
            matches!(err, KwpError::WriteNotAllowed { service } if service == req[0]),
            "{err}"
        );
        assert!(err.to_string().contains("write gate"), "{err}");
    }
    assert!(ecu.lock().unwrap().requests.is_empty());
    assert!(KWP_WRITE_SERVICES.contains(&0x14));
    assert_eq!(
        c.request_write(&[0x14, 0xFF, 0x00]).unwrap_err().nrc(),
        Some(0x22)
    );
}

#[test]
fn stop_communication_closes_the_session() {
    let (mut c, _ecu) = client(KlineEcu::default());
    c.fast_init().unwrap();
    c.stop_communication().unwrap();
    assert!(c.connection().is_none());
    assert!(matches!(c.tester_present(), Err(KwpError::NotConnected)));
}

#[test]
fn a_cable_without_echo() {
    let (line, _shared) = SimKLine::new(KlineEcu::default());
    let mut c = KwpClient::new(line.without_echo(), SIM_KLINE_ADDRESS);
    c.init_timing.w5_min = Duration::from_millis(5);
    _shared.lock().unwrap().w5_min = Duration::from_millis(5);
    c.fast_init().unwrap();
    assert_eq!(c.read_ecu_identification(0x91).unwrap(), b"SIM-HW-01");
}

#[test]
fn dtc_list_parser_edges() {
    assert!(parse_dtcs_by_status(&[]).is_err());
    assert!(parse_dtcs_by_status(&hex("02 01 33 E0")).is_err());
    assert!(parse_dtcs_by_status(&hex("00")).unwrap().is_empty());
}

#[test]
fn kwp_nrc_names() {
    assert_eq!(
        kwp_nrc_name(0x78),
        "requestCorrectlyReceivedResponsePending"
    );
    assert_eq!(
        kwp_nrc_name(0x80),
        "serviceNotSupportedInActiveDiagnosticMode"
    );
    assert_eq!(kwp_nrc_name(0x90), "manufacturerSpecific");
}

#[test]
fn default_timing_values() {
    let t = KwpTiming::default();
    assert_eq!(t.p2_max, Duration::from_millis(50));
    assert_eq!(t.p3_min, Duration::from_millis(55));
    assert_eq!(t.p3_max, Duration::from_millis(5000));
    let i = InitTiming::default();
    assert_eq!(i.tini_l, Duration::from_millis(25));
    assert_eq!(i.t_wup, Duration::from_millis(50));
    assert_eq!(i.w5_min, Duration::from_millis(300));
}
