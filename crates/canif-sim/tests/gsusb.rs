use std::time::Duration;

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use canif::{GsUsbBus, GsUsbConfig};
use canif_sim::gsusb::{CANABLE_G431, CANDLELIGHT_F042, GsDevice, GsHandle, Recording, Replay};
use elm::{CanObd, ObdReads, Protocol};
use isotp::{CanBus, CanChannel, CanFrame, CanId, IsoTpConfig, TransportError};
use uds::UdsClient;

fn petrol() -> Runner {
    Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ))
}

type Bus = GsUsbBus<GsDevice<can_net_sim::NetPort>>;

fn rig(config: GsUsbConfig, constants: canif::BitTimingConst) -> (Bus, GsHandle, Runner) {
    let runner = petrol();
    let (device, handle) = GsDevice::new(runner.port("gs_usb adapter"), constants);
    let bus = GsUsbBus::open(device, config).unwrap();
    (bus, handle, runner)
}

#[test]
fn opening_sets_host_format_timing_and_starts_the_channel() {
    let (bus, handle, runner) = rig(GsUsbConfig::default(), CANABLE_G431);
    let s = handle.stats();
    assert!(s.host_format && s.started);
    assert_eq!(s.mode_flags, Some(0));
    let t = s.bit_timing.unwrap();
    assert_eq!(t.brp, 5);
    assert_eq!(1 + t.phase_seg1 + t.phase_seg2, 68);
    assert!(bus.describe().contains("500000 bit/s, normal"));
    assert_eq!(bus.device().channels, 1);
    drop(bus);
    assert!(!handle.stats().started);
    runner.stop();
}

#[test]
fn the_timing_follows_the_clock_of_a_48_mhz_candlelight() {
    let (bus, handle, runner) = rig(GsUsbConfig::default(), CANDLELIGHT_F042);
    let t = handle.stats().bit_timing.unwrap();
    let tq = 1 + t.phase_seg1 + t.phase_seg2;
    assert_eq!(48_000_000 / (t.brp * tq), 500_000);
    drop(bus);
    runner.stop();
}

#[test]
fn listen_only_sets_the_mode_flag_and_never_transmits() {
    let config = GsUsbConfig {
        listen_only: true,
        ..GsUsbConfig::default()
    };
    let (mut bus, handle, runner) = rig(config, CANABLE_G431);
    assert_eq!(handle.stats().mode_flags, Some(canif::FEATURE_LISTEN_ONLY));
    let err = bus
        .send(&CanFrame::new(CanId::standard(0x7DF), &[2, 1, 0]))
        .unwrap_err();
    assert!(matches!(err, TransportError::Unsupported(_)), "{err}");
    let mut heard = 0;
    for _ in 0..40 {
        if bus.recv(Duration::from_millis(25)).unwrap().is_some() {
            heard += 1;
        }
    }
    assert!(heard > 5, "{heard}");
    assert!(handle.stats().transmitted.is_empty());
    assert!(bus.describe().contains("listen only"));
    drop(bus);
    runner.stop();
}

#[test]
fn can_fd_needs_a_device_that_offers_it() {
    let runner = petrol();
    let (device, _h) = GsDevice::new(runner.port("gs_usb adapter"), CANDLELIGHT_F042);
    let err = GsUsbBus::open(
        device,
        GsUsbConfig {
            data_bitrate: Some(2_000_000),
            ..GsUsbConfig::default()
        },
    )
    .err()
    .expect("refused");
    assert!(err.to_string().contains("CAN FD"), "{err}");
    runner.stop();
}

#[test]
fn can_fd_sets_the_data_timing_from_the_extended_constants() {
    let config = GsUsbConfig {
        data_bitrate: Some(2_000_000),
        ..GsUsbConfig::default()
    };
    let (bus, handle, runner) = rig(config, CANABLE_G431);
    let s = handle.stats();
    let d = s.data_bit_timing.unwrap();
    let tq = 1 + d.phase_seg1 + d.phase_seg2;
    assert_eq!(170_000_000 / (d.brp * tq), 2_000_000);
    assert_eq!(s.mode_flags, Some(canif::FEATURE_FD));
    assert!(bus.describe().contains("CAN FD data 2000000"));
    drop(bus);
    runner.stop();
}

#[test]
fn a_rate_the_clock_cannot_make_is_reported() {
    let runner = petrol();
    let (device, _h) = GsDevice::new(runner.port("gs_usb adapter"), CANDLELIGHT_F042);
    let err = GsUsbBus::open(
        device,
        GsUsbConfig {
            bitrate: 333_333,
            ..GsUsbConfig::default()
        },
    )
    .err()
    .expect("refused");
    assert!(err.to_string().contains("48000000"), "{err}");
    runner.stop();
}

#[test]
fn uds_reads_a_did_through_gs_usb() {
    let (bus, handle, runner) = rig(GsUsbConfig::default(), CANABLE_G431);
    let mut client = UdsClient::new(CanChannel::new(bus, IsoTpConfig::obd_11bit(0)));
    let vin = client.read_did(0xF190).unwrap();
    assert_eq!(&vin[..], b"SIMPETROL00000001".as_slice());
    assert!(!handle.stats().transmitted.is_empty());
    drop(client);
    runner.stop();
}

#[test]
fn obd_scans_and_reads_the_vin_through_gs_usb() {
    let (bus, _h, runner) = rig(GsUsbConfig::default(), CANABLE_G431);
    let channel = CanChannel::new(bus, IsoTpConfig::obd_11bit(0));
    let protocol = Protocol {
        number: 6,
        name: "ISO 15765-4 (CAN 11/500) through gs_usb".into(),
        auto: true,
    };
    let mut obd = CanObd::new(channel, protocol);
    assert!(obd.supported_pids().unwrap().contains(&0x0C));
    assert_eq!(obd.read_vin().unwrap(), "SIMPETROL00000001");
    drop(obd);
    runner.stop();
}

#[test]
fn loopback_hears_its_own_frames_with_nothing_on_the_wire() {
    let config = GsUsbConfig {
        loopback: true,
        ..GsUsbConfig::default()
    };
    let (mut bus, handle, runner) = rig(config, CANABLE_G431);
    let frame = CanFrame::new(CanId::standard(0x321), &[1, 2, 3]);
    bus.send(&frame).unwrap();
    let mut got = None;
    for _ in 0..20 {
        if let Some(f) = bus.recv(Duration::from_millis(25)).unwrap()
            && f.id == frame.id
        {
            got = Some(f);
            break;
        }
    }
    assert_eq!(got, Some(frame));
    assert_eq!(handle.stats().transmitted.len(), 1);
    drop(bus);
    runner.stop();
}

const OPEN_500K: &str = include_str!("../../../tests/fixtures/gsusb_open_500k.txt");

#[test]
fn the_recorded_open_sequence_replays_and_matches_byte_for_byte() {
    let mut replay = Replay::from_text(OPEN_500K);
    let bus = GsUsbBus::open(&mut replay, GsUsbConfig::default()).unwrap();
    drop(bus);
    assert!(replay.mismatches.is_empty(), "{:?}", replay.mismatches);
    assert!(replay.finished());
}

#[test]
#[ignore]
fn print_the_open_sequence_for_the_fixture() {
    let runner = petrol();
    let (device, _h) = GsDevice::new(runner.port("gs_usb adapter"), CANABLE_G431);
    let (rec, lines) = Recording::new(device);
    let bus = GsUsbBus::open(rec, GsUsbConfig::default()).unwrap();
    drop(bus);
    for l in lines.lock().unwrap().iter() {
        println!("{l}");
    }
    runner.stop();
}
