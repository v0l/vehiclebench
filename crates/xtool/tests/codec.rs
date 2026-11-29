use xtool::{
    Command, Deframer, FrameError, Header, MAX_ANSWER, batch, batch_raw, decode, encode,
    encode_raw, pack_can, parse_batch, refuse_payload, unpack_can,
};

fn bytes(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

#[test]
fn the_spec_link_test_frames_byte_for_byte() {
    let payload = batch(&[Command::LinkTest]);
    assert_eq!(payload, bytes("01 00 02 60 C9"));
    assert_eq!(
        encode(Header::Host, 0, &payload).unwrap(),
        bytes("55 AA 00 00 00 05 FF FA 01 00 02 60 C9 55")
    );
    assert_eq!(
        encode(Header::Host, 1, &payload).unwrap(),
        bytes("55 AA 00 01 00 05 FF FA 01 00 02 60 C9 54")
    );
}

#[test]
fn the_spec_probe_frames_byte_for_byte() {
    assert_eq!(
        encode(Header::Host, 2, &batch(&[Command::Voltage])).unwrap(),
        bytes("55 AA 00 02 00 05 FF FA 01 00 02 60 20 BE")
    );
    assert_eq!(
        encode(Header::Host, 3, &batch(&[Command::FirmwareVersion])).unwrap(),
        bytes("55 AA 00 03 00 05 FF FA 01 00 02 60 C0 5F")
    );
}

#[test]
fn the_spec_voltage_answer_decodes() {
    let f = decode(&bytes("AA 55 00 02 00 05 FF FA 01 00 02 0C 1C EE")).unwrap();
    assert_eq!(f.header, Header::Answer);
    assert_eq!(f.seq, 2);
    assert_eq!(parse_batch(&f.payload).unwrap(), vec![vec![0x0C, 0x1C]]);
    assert_eq!(
        encode(Header::Answer, 2, &batch_raw(&[vec![0x0C, 0x1C]])).unwrap(),
        bytes("AA 55 00 02 00 05 FF FA 01 00 02 0C 1C EE")
    );
}

#[test]
fn random_payloads_round_trip_under_every_header() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for header in [Header::Host, Header::HostNoAck, Header::Answer] {
        for _ in 0..500 {
            let seq = rng.next() as u16;
            let len = (rng.next() % 300) as usize;
            let payload: Vec<u8> = (0..len).map(|_| rng.byte()).collect();
            let frame = encode_raw(header, seq, &payload).unwrap();
            assert_eq!(frame.iter().fold(0, |a, b| a ^ b), 0);
            assert_eq!(&frame[..2], &header.start());
            let back = decode(&frame).unwrap();
            assert_eq!(
                (back.header, back.seq, back.payload),
                (header, seq, payload)
            );
        }
    }
}

#[test]
fn the_no_acknowledge_header_seeds_fc() {
    let frame = encode(Header::HostNoAck, 0x1234, &batch(&[Command::LinkTest])).unwrap();
    assert_eq!(&frame[..2], &[0xCF, 0x33]);
    let seeded = frame[8..frame.len() - 1]
        .iter()
        .fold(0xFC ^ 0x12 ^ 0x34, |a, b| a ^ b);
    assert_eq!(*frame.last().unwrap(), seeded);
}

#[test]
fn a_bad_check_byte_is_refused_with_both_values() {
    let mut f = bytes("AA 55 00 02 00 05 FF FA 01 00 02 0C 1C EE");
    *f.last_mut().unwrap() = 0xEF;
    let e = decode(&f).unwrap_err();
    assert_eq!(
        e,
        FrameError::CheckByte {
            expected: 0xEE,
            got: 0xEF
        }
    );
    assert_eq!(e.to_string(), "check byte EF where EE was due");
}

#[test]
fn a_wrong_length_complement_is_refused() {
    let f = bytes("AA 55 00 02 00 05 FF FB 01 00 02 0C 1C EE");
    let e = decode(&f).unwrap_err();
    assert!(matches!(e, FrameError::LengthComplement { .. }), "{e}");
    assert!(
        e.to_string().contains("0005 and its complement FFFB"),
        "{e}"
    );
}

#[test]
fn the_deframer_resyncs_on_aa_55_and_drops_bad_frames() {
    let mut d = Deframer::answers();
    let good = bytes("AA 55 00 02 00 05 FF FA 01 00 02 0C 1C EE");
    let mut bad = good.clone();
    bad[13] ^= 1;
    let mut stream = bytes("00 13 AA 37");
    stream.extend(&bad);
    stream.extend(bytes("AA"));
    d.push(&stream);
    let first = d.next().unwrap().unwrap_err();
    assert!(matches!(first.error, FrameError::CheckByte { .. }));
    assert!(d.next().is_none());
    assert_eq!(d.take_dropped(), bytes("00 13 AA 37"));
    d.push(&good[1..]);
    let f = d.next().unwrap().unwrap();
    assert_eq!(f.seq, 2);
}

#[test]
fn the_deframer_refuses_an_answer_over_6144_bytes() {
    let mut d = Deframer::answers();
    let payload = vec![0u8; MAX_ANSWER + 1];
    d.push(&encode_raw(Header::Answer, 1, &payload).unwrap());
    let e = d.next().unwrap().unwrap_err();
    assert_eq!(
        e.error,
        FrameError::TooLong {
            length: 6145,
            max: 6144
        }
    );
    let mut d = Deframer::answers();
    d.push(&encode_raw(Header::Answer, 1, &vec![0u8; MAX_ANSWER]).unwrap());
    assert!(d.next().unwrap().is_ok());
}

#[test]
fn firmware_and_mode_writes_are_refused_by_the_codec() {
    for (code, name) in [
        ([0x60, 0xC8], "boot loader"),
        ([0x60, 0xCA], "firmware block"),
        ([0x60, 0xFE], "work mode"),
    ] {
        let payload = batch_raw(&[vec![0x60, 0xC9], vec![code[0], code[1], 0, 0, 0, 0]]);
        for header in [Header::Host, Header::HostNoAck] {
            let e = encode(header, 1, &payload).unwrap_err();
            assert!(
                matches!(&e, FrameError::Refused(r) if r.contains(name) && r.contains("never sent")),
                "{e}"
            );
        }
        assert!(refuse_payload(&payload).is_err());
        assert!(Command::parse(&[code[0], code[1]]).is_err());
    }
    assert!(encode(Header::Host, 1, &[0x01, 0x00]).is_err());
    assert!(encode(Header::Answer, 1, &batch_raw(&[vec![0x60, 0xC8]])).is_ok());
}

#[test]
fn every_sub_command_parses_back() {
    let all = vec![
        Command::LinkTest,
        Command::Voltage,
        Command::FirmwareVersion,
        Command::SelectProtocol {
            protocol: 7,
            flag: 0,
        },
        Command::SerialSpeed {
            baud: 10400,
            parity: 0,
            format: 0,
        },
        Command::CanSpeed {
            nominal: 500_000,
            data: 500_000,
        },
        Command::Timing(xtool::CommTimes {
            t1: 20,
            t2: 50,
            t3: 55,
            t4: 5,
        }),
        Command::FlowControl(true),
        Command::Termination(true),
        Command::KlinePin(1),
        Command::FiveBaudInit {
            address: 0x33,
            timeout_ms: 6000,
        },
        Command::SendFrame {
            frame: vec![3, 7, 0xDF, 2, 1, 0],
            control: 0,
        },
    ];
    for c in &all {
        assert_eq!(&Command::parse(&c.encode()).unwrap(), c, "{c}");
    }
    assert_eq!(
        Command::CanSpeed {
            nominal: 500_000,
            data: 500_000
        }
        .encode(),
        bytes("60 12 00 07 A1 20 00 07 A1 20")
    );
    assert_eq!(
        Command::Timing(xtool::CommTimes {
            t1: 1,
            t2: 2,
            t3: 50,
            t4: 10
        })
        .encode(),
        bytes("60 03 00 0A 00 32 00 02 00 01")
    );
    assert_eq!(
        Command::SelectProtocol {
            protocol: 0x23,
            flag: 1
        }
        .encode(),
        bytes("60 05 1A 01")
    );
    let items = parse_batch(&batch(&all)).unwrap();
    assert_eq!(items.len(), all.len());
}

#[test]
fn a_batch_ends_early_on_ffff_and_names_a_short_item() {
    assert_eq!(
        parse_batch(&bytes("03 00 01 AA FF FF")).unwrap(),
        vec![vec![0xAA]]
    );
    let e = parse_batch(&bytes("02 00 01 AA 00 05 01")).unwrap_err();
    assert!(e.contains("item 2 of 2 says 5 bytes but 1 are left"), "{e}");
}

#[test]
fn can_frames_pack_in_the_11_and_29_bit_layouts() {
    let std = isotp::CanId::standard(0x7DF);
    assert_eq!(pack_can(std, &[2, 1, 0]), bytes("03 07 DF 02 01 00"));
    let ext = isotp::CanId::extended(0x18DB_33F1);
    assert_eq!(pack_can(ext, &[2, 1, 0]), bytes("83 18 DB 33 F1 02 01 00"));
    assert_eq!(
        unpack_can(&bytes("83 18 DB 33 F1 02 01 00")).unwrap(),
        (ext, vec![2, 1, 0])
    );
    assert_eq!(
        unpack_can(&bytes("03 07 DF 02 01 00")).unwrap(),
        (std, vec![2, 1, 0])
    );
    assert!(
        unpack_can(&bytes("05 07 DF 02"))
            .unwrap_err()
            .contains("says 5")
    );
}

#[test]
fn the_bluetooth_names_of_the_family_are_known() {
    assert!(xtool::is_xtool_name("A30M-1234"));
    assert!(xtool::is_xtool_name("A30-ABCD"));
    assert!(!xtool::is_xtool_name("A30M"));
    assert!(!xtool::is_xtool_name("OBDII"));
    assert!(xtool::BLUETOOTH_NAME_PREFIX == "A30M-");
}
