use std::time::Duration;

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use canif::{SlcanBus, SlcanConfig};
use canif_sim::spawn_on;
use elm::{CanObd, ObdReads, Protocol};
use isotp::{CanBus, CanChannel, CanFrame, CanId, IsoTpConfig, TransportError};
use link::pipe_links;
use uds::UdsClient;

fn petrol() -> Runner {
    Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ))
}

fn rig(config: SlcanConfig) -> (SlcanBus<link::PipeLink>, canif_sim::SlcanSim, Runner) {
    let runner = petrol();
    let (host, device) = pipe_links("slcan pipe");
    let sim = spawn_on(device, runner.port("slcan adapter"));
    let bus = SlcanBus::open(host, config).unwrap();
    (bus, sim, runner)
}

#[test]
fn opening_sets_the_rate_then_opens_the_channel() {
    let (bus, sim, runner) = rig(SlcanConfig::default());
    let stats = sim.stats();
    assert_eq!(stats.bitrate_code, Some(6));
    assert_eq!(stats.commands, ["C", "S6", "O"]);
    assert!(bus.describe().contains("500000 bit/s, normal"));
    drop(bus);
    runner.stop();
}

#[test]
fn listen_only_opens_with_l_and_never_transmits() {
    let (mut bus, sim, runner) = rig(SlcanConfig {
        bitrate: 500_000,
        listen_only: true,
    });
    assert_eq!(sim.stats().commands, ["C", "S6", "L"]);
    let err = bus
        .send(&CanFrame::new(CanId::standard(0x7DF), &[2, 1, 0]))
        .unwrap_err();
    assert!(matches!(err, TransportError::Unsupported(_)), "{err}");
    let mut seen = 0;
    for _ in 0..40 {
        if bus.recv(Duration::from_millis(25)).unwrap().is_some() {
            seen += 1;
        }
    }
    assert!(seen > 5, "{seen} broadcast frames heard");
    assert!(sim.stats().transmitted.is_empty());
    assert!(bus.describe().contains("listen only"));
    drop(bus);
    runner.stop();
}

#[test]
fn an_unsupported_rate_is_refused_before_anything_is_sent() {
    let (host, _device) = pipe_links("slcan pipe");
    let err = SlcanBus::open(
        host,
        SlcanConfig {
            bitrate: 33_333,
            listen_only: false,
        },
    )
    .err()
    .expect("refused");
    assert!(err.to_string().contains("33333"), "{err}");
}

#[test]
fn a_silent_port_says_what_to_check() {
    let (host, _device) = pipe_links("slcan pipe");
    let err = SlcanBus::open(host, SlcanConfig::default())
        .err()
        .expect("no answer");
    assert!(err.to_string().contains("candleLight"), "{err}");
}

#[test]
fn uds_reads_a_did_through_slcan() {
    let (bus, _sim, runner) = rig(SlcanConfig::default());
    let mut client = UdsClient::new(CanChannel::new(bus, IsoTpConfig::obd_11bit(0)));
    let vin = client.read_did(0xF190).unwrap();
    assert_eq!(&vin[..], b"SIMPETROL00000001".as_slice());
    drop(client);
    runner.stop();
}

#[test]
fn obd_scans_and_reads_the_vin_through_slcan() {
    let (bus, _sim, runner) = rig(SlcanConfig::default());
    let channel = CanChannel::new(bus, IsoTpConfig::obd_11bit(0));
    let protocol = Protocol {
        number: 6,
        name: "ISO 15765-4 (CAN 11/500) through slcan".into(),
        auto: true,
    };
    let mut obd = CanObd::new(channel, protocol);
    let pids = obd.supported_pids().unwrap();
    assert!(pids.contains(&0x0C), "{pids:?}");
    assert_eq!(obd.read_vin().unwrap(), "SIMPETROL00000001");
    drop(obd);
    runner.stop();
}

#[cfg(unix)]
#[test]
fn uds_works_over_a_pseudo_terminal_serial_port() {
    let runner = petrol();
    let (path, sim) = canif_sim::spawn_pty(runner.port("slcan adapter")).unwrap();
    let port = link::open_serial(&path, 115_200).unwrap();
    let bus = SlcanBus::open(port, SlcanConfig::default()).unwrap();
    let mut client = UdsClient::new(CanChannel::new(bus, IsoTpConfig::obd_11bit(0)));
    let vin = client.read_did(0xF190).unwrap();
    assert_eq!(&vin[..], b"SIMPETROL00000001".as_slice());
    drop(client);
    sim.stop();
    runner.stop();
}
