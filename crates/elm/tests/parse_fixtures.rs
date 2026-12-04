use elm::{EcuId, Fault, HeaderFormat, Message, Notice, parse_messages, parse_reply};

struct Block {
    name: String,
    command: String,
    raw: Vec<u8>,
}

fn fixtures() -> Vec<Block> {
    let text = include_str!("fixtures/elm327_datasheet.txt");
    let mut blocks = Vec::new();
    let mut current: Option<Block> = None;
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix("=== ") {
            blocks.extend(current.take());
            current = Some(Block {
                name: name.split_whitespace().next().unwrap().to_string(),
                command: String::new(),
                raw: Vec::new(),
            });
            continue;
        }
        let block = current.as_mut().expect("line before first block");
        if let Some(cmd) = line.strip_prefix("> ") {
            block.command = cmd.to_string();
            block.raw.extend_from_slice(cmd.as_bytes());
            block.raw.push(b'\r');
        } else {
            block.raw.extend_from_slice(line.as_bytes());
            block.raw.push(b'\r');
        }
    }
    blocks.extend(current);
    for b in &mut blocks {
        b.raw.push(b'\r');
    }
    blocks
}

fn block(name: &str) -> Block {
    fixtures()
        .into_iter()
        .find(|b| b.name == name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
}

fn reply(name: &str) -> elm::Reply {
    let b = block(name);
    parse_reply(&b.raw, &b.command)
}

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|h| u8::from_str_radix(h, 16).unwrap())
        .collect()
}

#[test]
fn every_fixture_parses_without_panic() {
    let all = fixtures();
    assert!(all.len() >= 30, "only {} fixtures", all.len());
    for b in all {
        let r = parse_reply(&b.raw, &b.command);
        assert!(
            !r.lines.iter().any(|l| l == &b.command),
            "{}: echo kept",
            b.name
        );
    }
}

#[test]
fn echo_is_dropped_and_banner_kept() {
    let r = reply("reset_banner");
    assert_eq!(r.lines, vec!["ELM327 v2.1"]);
    assert_eq!(r.fault, None);
}

#[test]
fn searching_is_a_notice_not_data() {
    let r = reply("searching_then_data");
    assert_eq!(r.notices, vec![Notice::Searching]);
    assert_eq!(r.lines, vec!["41 00 BE 1F B8 10"]);
    let m = parse_messages(&r.lines, HeaderFormat::None).unwrap();
    assert_eq!(m[0].payload, hex("41 00 BE 1F B8 10"));
}

#[test]
fn bus_init_ok_and_error() {
    let ok = reply("bus_init_ok");
    assert_eq!(ok.notices, vec![Notice::BusInitOk]);
    assert_eq!(ok.lines, vec!["41 00 BE 1F B8 10"]);
    assert_eq!(reply("bus_init_error").fault, Some(Fault::BusInitError));
}

#[test]
fn error_words_become_faults() {
    let cases = [
        ("unknown_command", Fault::NotUnderstood),
        ("can_error", Fault::CanError),
        ("buffer_full", Fault::BufferFull),
        ("bus_busy", Fault::BusBusy),
        ("bus_error", Fault::BusError),
        ("data_error", Fault::DataError),
        ("fatal_can_error", Fault::Internal("ERR94".into())),
        ("lv_reset", Fault::LowVoltageReset),
        ("no_data", Fault::NoData),
        ("stopped", Fault::Stopped),
        ("rx_error", Fault::RxError),
    ];
    for (name, fault) in cases {
        let r = reply(name);
        assert_eq!(r.fault, Some(fault.clone()), "{name}");
        assert!(!fault.to_string().is_empty());
    }
    assert_eq!(reply("rx_error").lines, vec!["7E8 06 41 00 BE 3F"]);
}

#[test]
fn unable_to_connect_after_searching() {
    let r = reply("unable_to_connect");
    assert_eq!(r.notices, vec![Notice::Searching]);
    assert_eq!(r.fault, Some(Fault::UnableToConnect));
    assert!(r.lines.is_empty());
}

#[test]
fn a_clone_that_dots_its_fault_lines_is_still_a_fault() {
    let reply = parse_reply(b"0100\rSEARCHING...\r..UNABLE TO CONNECT\r\r", "0100");
    assert_eq!(reply.fault, Some(Fault::UnableToConnect));
    assert!(reply.lines.is_empty());
    let reply = parse_reply(b"0100\r..NO DATA\r\r", "0100");
    assert_eq!(reply.fault, Some(Fault::NoData));
    assert!(reply.lines.is_empty());
}

#[test]
fn can_header_single_frames() {
    let r = reply("can_headers_single_frame");
    let m = parse_messages(&r.lines, HeaderFormat::Can11).unwrap();
    assert_eq!(
        m,
        vec![Message {
            ecu: EcuId::Can(0x7E8),
            payload: hex("41 00 BE 3F B8 13")
        }]
    );
    let r = reply("can_headers_coolant");
    let m = parse_messages(&r.lines, HeaderFormat::Can11).unwrap();
    assert_eq!(m[0].payload, hex("41 05 46"));
}

#[test]
fn can_formatted_multi_frame_vin() {
    let r = reply("vin_can_formatted");
    let m = parse_messages(&r.lines, HeaderFormat::None).unwrap();
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].payload.len(), 0x14);
    assert_eq!(&m[0].payload[..3], &[0x49, 0x02, 0x01]);
    assert_eq!(
        String::from_utf8_lossy(&m[0].payload[3..]),
        "1D4GP00R55B123456"
    );
}

#[test]
fn can_formatted_multi_pid_ignores_padding() {
    let r = reply("multi_pid_formatted");
    let m = parse_messages(&r.lines, HeaderFormat::None).unwrap();
    assert_eq!(m[0].payload, hex("41 04 3F 05 44 0B 21 0C 17 B8"));
}

#[test]
fn interleaved_multi_frame_from_two_ecus_with_headers() {
    let r = reply("calibration_two_ecus_headers");
    let m = parse_messages(&r.lines, HeaderFormat::Can11).unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!(m[0].ecu, EcuId::Can(0x7E8));
    assert_eq!(m[1].ecu, EcuId::Can(0x7E9));
    assert_eq!(m[0].payload.len(), 0x13);
    assert_eq!(&m[0].payload[3..13], b"56028949AC");
    assert_eq!(&m[1].payload[3..13], b"56028954AC");
}

#[test]
fn two_ecus_without_headers_are_two_messages() {
    let r = reply("two_ecus_no_headers");
    let m = parse_messages(&r.lines, HeaderFormat::None).unwrap();
    assert_eq!(m.len(), 2);
    assert_ne!(m[0].ecu, m[1].ecu);
}

#[test]
fn legacy_headers_drop_checksum() {
    let r = reply("two_ecus_legacy_headers");
    let m = parse_messages(&r.lines, HeaderFormat::Legacy).unwrap();
    assert_eq!(m[0].ecu, EcuId::Legacy(0x10));
    assert_eq!(m[0].payload, hex("41 00 BE 3E B8 11"));
    assert_eq!(m[1].ecu, EcuId::Legacy(0x18));
}

#[test]
fn legacy_vin_lines_are_one_message_each() {
    let r = reply("vin_legacy_lines");
    let m = parse_messages(&r.lines, HeaderFormat::None).unwrap();
    assert_eq!(m.len(), 5);
    assert_eq!(m[4].payload, hex("49 02 05 33 34 35 36"));
}

#[test]
fn version_strings_against_the_release_list() {
    use elm::{CheckResult, check_version, parse_elm_version};
    assert_eq!(parse_elm_version("ELM327 v2.1").as_deref(), Some("2.1"));
    assert_eq!(parse_elm_version("ELM327 v1.4b").as_deref(), Some("1.4b"));
    assert_eq!(parse_elm_version("OBDII to RS232 Interpreter"), None);
    for v in ["1.0", "1.4b", "2.1", "2.3"] {
        assert_eq!(check_version(v).result, CheckResult::Pass, "{v}");
    }
    for v in ["1.4a", "1.5", "2.2"] {
        assert_eq!(check_version(v).result, CheckResult::Fail, "{v}");
    }
}

#[test]
fn missing_consecutive_frame_is_an_error_not_a_panic() {
    let lines = vec![
        "7E8 10 14 49 02 01 31 44 34".to_string(),
        "7E8 22 42 31 32 33 34 35 36".to_string(),
    ];
    let err = parse_messages(&lines, HeaderFormat::Can11).unwrap_err();
    assert!(err.reason.contains("missing"), "{err}");
    let lines: Vec<String> = ["014", "0: 49 02 01 31 44 34"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let err = parse_messages(&lines, HeaderFormat::None).unwrap_err();
    assert!(err.reason.contains("6 of 20"), "{err}");
}

#[test]
fn garbage_lines_are_errors_not_panics() {
    for line in ["ZZ", "7E", "7E8 1", "0: 41", "7E8 F0 00", "1"] {
        let lines = vec![line.to_string()];
        for f in [
            HeaderFormat::None,
            HeaderFormat::Can11,
            HeaderFormat::Can29,
            HeaderFormat::Legacy,
        ] {
            let _ = parse_messages(&lines, f);
        }
    }
}
