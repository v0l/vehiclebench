use doip::codec::{
    HEADER_LEN, Header, Message, TYPE_ACTIVATION_REQUEST, TYPE_DIAGNOSTIC, VERSION_2012,
    VERSION_2019, frame_len,
};
use doip::{ACTIVATION_CODES, CodecError, activation_advice, activation_name, nack_name};
use isotp::CanId;

fn bytes(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

#[test]
fn routing_activation_request_matches_the_summary_example() {
    let want = bytes("02 FD 00 05 00 00 00 07 0E 00 00 00 00 00 00");
    let m = Message::ActivationRequest {
        source: 0x0E00,
        activation: 0,
        reserved: 0,
        oem: None,
    };
    assert_eq!(m.encode(VERSION_2012), want);
    let (h, back) = Message::decode(&want).unwrap();
    assert_eq!(
        h,
        Header {
            version: 2,
            payload_type: TYPE_ACTIVATION_REQUEST,
            length: 7
        }
    );
    assert_eq!(back, m);
}

#[test]
fn read_vin_diagnostic_message_matches_the_summary_example() {
    let want = bytes("02 FD 80 01 00 00 00 07 0E 00 02 01 22 F1 90");
    let m = Message::Diagnostic {
        source: 0x0E00,
        target: 0x0201,
        data: vec![0x22, 0xF1, 0x90],
    };
    assert_eq!(m.encode(VERSION_2012), want);
    let (h, back) = Message::decode(&want).unwrap();
    assert_eq!(h.payload_type, TYPE_DIAGNOSTIC);
    assert_eq!(h.length, 7);
    assert_eq!(back, m);
    let other = bytes("02 FD 80 01 00 00 00 07 0E 00 10 01 22 F1 90");
    let (_, m) = Message::decode(&other).unwrap();
    assert!(matches!(m, Message::Diagnostic { target: 0x1001, .. }));
}

#[test]
fn the_header_inverse_byte_is_checked() {
    let mut b = bytes("02 FD 00 01 00 00 00 00");
    assert!(Header::parse(&b).is_ok());
    b[1] = 0xFE;
    assert_eq!(
        Header::parse(&b),
        Err(CodecError::BadInverse {
            version: 2,
            inverse: 0xFE
        })
    );
    let v3 = Message::IdRequest.encode(VERSION_2019);
    assert_eq!(v3, bytes("03 FC 00 01 00 00 00 00"));
    assert_eq!(
        Header::parse(&bytes("07 F8 00 01 00 00 00 00")),
        Err(CodecError::UnknownVersion(7))
    );
    assert_eq!(Header::parse(&b[..5]), Err(CodecError::Short { got: 5 }));
}

#[test]
fn announcement_round_trips_with_and_without_the_sync_byte() {
    let a = doip::Announcement {
        vin: "WAUZZZF4XXX000001".into(),
        logical: 0x1000,
        eid: [2, 0, 0x5E, 0x13, 0x40, 1],
        gid: [2, 0, 0x5E, 0x13, 0x40, 1],
        further_action: 0,
        sync: None,
    };
    let b = Message::Announcement(a.clone()).encode(VERSION_2012);
    assert_eq!(b.len(), HEADER_LEN + 32);
    assert_eq!(&b[..8], &bytes("02 FD 00 04 00 00 00 20")[..]);
    assert_eq!(
        Message::decode(&b).unwrap().1,
        Message::Announcement(a.clone())
    );
    let with_sync = doip::Announcement { sync: Some(0), ..a };
    let b = Message::Announcement(with_sync.clone()).encode(VERSION_2012);
    assert_eq!(b.len(), HEADER_LEN + 33);
    assert_eq!(
        Message::decode(&b).unwrap().1,
        Message::Announcement(with_sync)
    );
}

#[test]
fn activation_response_and_acks_decode() {
    let b = bytes("02 FD 00 06 00 00 00 09 0E 80 10 00 10 00 00 00 00");
    assert_eq!(
        Message::decode(&b).unwrap().1,
        Message::ActivationResponse {
            tester: 0x0E80,
            entity: 0x1000,
            code: 0x10,
            reserved: 0,
            oem: None
        }
    );
    let ack = bytes("02 FD 80 02 00 00 00 05 07 E0 0E 80 00");
    assert!(matches!(
        Message::decode(&ack).unwrap().1,
        Message::DiagnosticAck {
            source: 0x07E0,
            target: 0x0E80,
            code: 0,
            ..
        }
    ));
    let nack = bytes("02 FD 80 03 00 00 00 05 07 E0 0E 80 03");
    assert!(matches!(
        Message::decode(&nack).unwrap().1,
        Message::DiagnosticNack { code: 3, .. }
    ));
    assert_eq!(nack_name(3), "unknown target address");
    let alive = bytes("02 FD 00 08 00 00 00 02 0E 80");
    assert_eq!(
        Message::decode(&alive).unwrap().1,
        Message::AliveResponse { source: 0x0E80 }
    );
}

#[test]
fn a_bad_payload_length_is_named() {
    let b = bytes("02 FD 00 05 00 00 00 03 0E 00 00");
    assert!(matches!(
        Message::decode(&b),
        Err(CodecError::BadLength {
            payload_type: 5,
            got: 3,
            ..
        })
    ));
}

#[test]
fn frames_split_on_the_length_field() {
    let mut stream = Message::AliveRequest.encode(VERSION_2012);
    stream.extend(Message::AliveResponse { source: 0x0E80 }.encode(VERSION_2012));
    assert_eq!(frame_len(&stream[..4]), Ok(None));
    assert_eq!(frame_len(&stream), Ok(Some(8)));
    assert_eq!(frame_len(&stream[8..]), Ok(Some(10)));
}

#[test]
fn every_activation_code_has_its_own_name_and_advice() {
    let mut names = Vec::new();
    for &code in ACTIVATION_CODES {
        let n = activation_name(code);
        assert!(!names.contains(&n), "{code:02X} {n}");
        names.push(n);
        assert!(!activation_advice(code, 0x0E80, 0).is_empty());
    }
    assert_eq!(activation_name(0x00), "unknown tester address");
    assert_eq!(activation_name(0x07), "secured connection required");
    assert_eq!(activation_name(0x10), "routing active");
    assert!(activation_advice(0x00, 0x0E80, 0).contains("0E80"));
    assert!(activation_advice(0x06, 0x0E80, 0xE0).contains("E0"));
}

#[test]
fn logical_addresses_ride_in_a_can_id_and_print_as_doip() {
    let id = CanId::logical(0x07E0);
    assert_eq!(id.logical_address(), Some(0x07E0));
    assert_eq!(id.hex(), "DoIP 07E0");
    assert_eq!(CanId::parse("doip:07e0"), Some(id));
    assert_eq!(CanId::parse("DoIP 07E0"), Some(id));
    assert_eq!(CanId::parse("7E0").unwrap().logical_address(), None);
    assert_eq!(CanId::extended(0x18DA_10F1).logical_address(), None);
    assert_eq!(
        isotp::logical_request(CanId::standard(0x7E4)),
        Some(CanId::logical(0x07E4))
    );
    assert_eq!(
        isotp::logical_request(CanId::extended(0x18DA_10F1)),
        Some(CanId::logical(0x0010))
    );
    assert_eq!(isotp::obd_partner(id), Some(id));
    assert_eq!(elm::EcuId::Can(id.raw()).to_string(), "DoIP 07E0");
}
