#![cfg_attr(not(unix), allow(unused))]

use std::time::{Duration, Instant};

use elm::{CanObdTiming, ObdReads};
use isotp::Transport;
use kwp::KwpService;
use link::Link;
use xtool::{
    CanSetup, Command, Header, KlineInit, KlineOptions, Vci, VciOptions, XtoolError, XtoolKwp,
    decode, hex, parse_batch,
};
use xtool_sim::{Faults, SimConfig, When, probe_frames, spawn, spawn_pty};

fn config(network: &str) -> SimConfig {
    SimConfig {
        network: Some(network.into()),
        ..SimConfig::default()
    }
}

fn vci(config: SimConfig) -> (xtool::SharedVci, xtool_sim::SimHandle) {
    let (link, handle) = spawn(config).unwrap();
    let vci = xtool::connect(Box::new(link), VciOptions::default()).unwrap();
    (vci, handle)
}

fn read_frame(link: &mut dyn Link) -> Vec<u8> {
    let mut d = xtool::Deframer::answers();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(f) = d.pop() {
            let f = f.unwrap();
            return xtool::encode_raw(f.header, f.seq, &f.payload).unwrap();
        }
        assert!(Instant::now() < deadline, "no frame");
        d.push(&link.read_some(Duration::from_millis(50)).unwrap());
    }
}

#[test]
fn the_three_probe_frames_get_an_acknowledge_then_data() {
    let (mut link, _h) = spawn(config("petrol")).unwrap();
    let mut answers = Vec::new();
    for (name, frame) in probe_frames() {
        link.send(&frame).unwrap();
        let ack = decode(&read_frame(&mut link)).unwrap();
        let data = decode(&read_frame(&mut link)).unwrap();
        assert_eq!(ack.header, Header::Answer, "{name}");
        assert_eq!(ack.seq, data.seq, "{name}");
        assert_eq!(data.seq, u16::from_be_bytes([frame[2], frame[3]]), "{name}");
        answers.push(parse_batch(&data.payload).unwrap());
    }
    assert_eq!(answers[0], vec![vec![0x00, 0x00]]);
    assert_eq!(answers[1].len(), 1);
    assert_eq!(answers[1][0].len(), 2);
    assert_eq!(answers[2].len(), 1);
    assert_eq!(answers[2][0].len(), 4);
}

#[test]
fn the_probe_fixtures_are_the_spec_frames() {
    let want = [
        "55 AA 00 01 00 05 FF FA 01 00 02 60 C9 54",
        "55 AA 00 02 00 05 FF FA 01 00 02 60 20 BE",
        "55 AA 00 03 00 05 FF FA 01 00 02 60 C0 5F",
    ];
    for ((_, f), w) in probe_frames().iter().zip(want) {
        assert_eq!(hex(f), w);
    }
}

#[test]
fn the_client_reads_firmware_and_voltage() {
    let (vci, _h) = vci(SimConfig {
        volts: 12.6,
        ..config("petrol")
    });
    let mut v = vci.lock().unwrap();
    assert_eq!(v.firmware().unwrap(), "02.15");
    let volts = v.voltage().unwrap();
    assert!((volts - 12.6).abs() < 0.01, "{volts}");
    assert_eq!(v.seq(), 2);
}

#[test]
fn a_lost_acknowledge_is_a_timeout_not_a_hang() {
    let (link, _h) = spawn(SimConfig {
        faults: Faults {
            lose_ack: When::Every,
            ..Faults::default()
        },
        ..config("petrol")
    })
    .unwrap();
    let mut v = Vci::new(Box::new(link) as Box<dyn Link>, VciOptions::default());
    let started = Instant::now();
    let e = v.run(&[Command::Voltage]).unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(5), "{e}");
    assert!(e.is_timeout(), "{e}");
    assert!(
        matches!(&e, XtoolError::NoAnswer { .. } | XtoolError::NoAck { .. }),
        "{e}"
    );
    let text = e.to_string();
    assert!(text.contains("60 20 (battery voltage)"), "{text}");
    assert!(text.contains("acknowledge"), "{text}");
}

#[test]
fn a_bad_check_byte_is_named_in_the_error() {
    let (link, _h) = spawn(SimConfig {
        faults: Faults {
            bad_check: When::Every,
            ..Faults::default()
        },
        ..config("petrol")
    })
    .unwrap();
    let mut v = Vci::new(Box::new(link) as Box<dyn Link>, VciOptions::default());
    let e = v.run(&[Command::FirmwareVersion]).unwrap_err();
    let text = e.to_string();
    assert!(text.contains("60 C0 (firmware version)"), "{text}");
    assert!(text.contains("check byte"), "{text}");
    assert!(text.contains("dropped"), "{text}");
}

#[test]
fn the_can_setup_asks_for_host_side_flow_control() {
    let (vci, h) = vci(config("petrol"));
    let setup = CanSetup {
        extended: false,
        bitrate: 250_000,
    };
    let _ch = xtool::channel(&vci, setup, isotp::IsoTpConfig::obd_11bit(0)).unwrap();
    let sent = h.stats().commands;
    assert!(
        sent.contains(&"60 0E (flow control)".to_string()),
        "{sent:?}"
    );
    const { assert!(!xtool::FLOW_CONTROL_BY_VCI) };
    let log = vci.lock().unwrap().log().join("\n");
    assert!(log.contains("60 0E 00"), "{log}");
    assert!(log.contains("60 12 00 03 D0 90 00 03 D0 90"), "{log}");
}

#[test]
fn the_probed_voltage_answer_reads_the_meter_value() {
    let v = xtool::voltage_volts(&[0x30, 0x83]).unwrap();
    assert!((v - 12.419).abs() < 0.001, "{v}");
}

#[test]
fn a_sequence_mismatch_is_skipped_and_named() {
    let (link, _h) = spawn(SimConfig {
        faults: Faults {
            wrong_seq: When::Frame(1),
            ..Faults::default()
        },
        ..config("petrol")
    })
    .unwrap();
    let mut v = Vci::new(Box::new(link) as Box<dyn Link>, VciOptions::default());
    let e = v.run(&[Command::Voltage]).unwrap_err();
    let text = e.to_string();
    assert!(text.contains("sequence mismatch"), "{text}");
    assert!(text.contains("0101"), "{text}");
    assert!(v.run(&[Command::Voltage]).is_ok());
}

#[test]
fn obd_over_can_reaches_every_module_of_the_ev() {
    let (vci, _h) = vci(config("ev"));
    let mut obd = xtool::open_obd(&vci, CanObdTiming::default()).unwrap();
    assert!(obd.protocol().name.contains("CAN 11/500"));
    let found = obd.find_modules().unwrap();
    assert_eq!(found.len(), 5, "{found:?}");
    let vin = obd.read_vin().unwrap();
    assert_eq!(vin, "SIMEVCAR000000001");
    let volts = obd.battery_volts().unwrap();
    assert!((volts - 12.6).abs() < 0.01);
}

#[test]
fn obd_finds_the_29_bit_car() {
    let (vci, _h) = vci(config("car29"));
    let mut obd = xtool::open_obd(&vci, CanObdTiming::default()).unwrap();
    assert!(
        obd.protocol().name.contains("CAN 29/500"),
        "{}",
        obd.protocol().name
    );
    assert_eq!(obd.read_vin().unwrap(), "SIMCAN29000000001");
}

#[test]
fn uds_multi_frame_over_the_vci() {
    let (vci, _h) = vci(config("petrol"));
    let setup = CanSetup {
        extended: false,
        bitrate: 500_000,
    };
    let ch = xtool::channel(&vci, setup, isotp::IsoTpConfig::obd_11bit(0)).unwrap();
    let mut client = uds_client(ch);
    let vin = client.read_did(0xF190).unwrap();
    assert_eq!(vin.len(), 17);
    assert!(client.transport().describe().contains("XTOOL"));
}

fn uds_client<T: Transport>(t: T) -> uds::UdsClient<T> {
    uds::UdsClient::new(t)
}

#[test]
fn kwp_fast_and_5_baud_init_through_the_vci() {
    for init in [KlineInit::Fast, KlineInit::FiveBaud] {
        let (vci, _h) = vci(config("petrol"));
        let mut k = XtoolKwp::connect(
            vci,
            KlineOptions {
                init,
                ..KlineOptions::default()
            },
        )
        .unwrap();
        assert_eq!(k.keys().kb2, 0x8F, "{init}");
        let id = k.read_ecu_identification(0x90).unwrap();
        assert_eq!(id, b"SIMKLINE000000001", "{init}");
        let slow = k.read_local_identifier(0x02).unwrap();
        assert_eq!(slow, vec![0x82]);
        assert!(k.pending_seen() >= 1);
        assert!(k.read_dtcs_by_status(0x00, 0xFF00).unwrap().len() == 3);
    }
}

#[test]
#[cfg(unix)]
fn the_simulator_serves_on_a_pseudo_terminal() {
    let (path, h) = spawn_pty(config("petrol")).unwrap();
    let link = link::open_serial(&path, 115200).unwrap();
    let vci = xtool::connect(Box::new(link), VciOptions::default()).unwrap();
    assert_eq!(vci.lock().unwrap().firmware().unwrap(), "02.15");
    assert!(h.stats().frames >= 2);
}

#[test]
fn the_simulator_refuses_firmware_writes_it_is_sent_raw() {
    let (mut link, h) = spawn(config("petrol")).unwrap();
    let payload = xtool::batch_raw(&[vec![0x60, 0xC8]]);
    link.send(&xtool::encode_raw(Header::Host, 1, &payload).unwrap())
        .unwrap();
    let _ack = read_frame(&mut link);
    let data = decode(&read_frame(&mut link)).unwrap();
    assert_eq!(parse_batch(&data.payload).unwrap(), vec![vec![0x01]]);
    assert!(h.stats().refused[0].contains("boot loader"));
}
