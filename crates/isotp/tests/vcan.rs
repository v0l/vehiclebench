#![cfg(all(feature = "socketcan", target_os = "linux"))]

use std::thread;
use std::time::Duration;

use isotp::{CanChannel, IsoTpConfig, SocketCanBus, Transport};

fn interface() -> Option<String> {
    let name = std::env::var("VEHICLEBENCH_VCAN").ok()?;
    if name.is_empty() {
        return None;
    }
    Some(name)
}

#[test]
fn round_trip_over_vcan() {
    let Some(ifname) = interface() else {
        eprintln!(
            "skipped: set VEHICLEBENCH_VCAN to an up vcan interface, for example with scripts/vcan-test.sh"
        );
        return;
    };
    let config = IsoTpConfig::obd_11bit(0);
    let ecu_bus = SocketCanBus::open(&ifname).unwrap();
    let mut ecu = CanChannel::new(ecu_bus, config.reversed());
    let peer = thread::spawn(move || {
        let got = ecu.recv(Duration::from_secs(5)).unwrap().unwrap();
        let mut answer = vec![0x62, 0xF1, 0x90];
        answer.extend_from_slice(b"1D4GP00R55B123456");
        ecu.send(&answer).unwrap();
        got.payload
    });
    let mut tester = CanChannel::new(SocketCanBus::open(&ifname).unwrap(), config);
    let long_request: Vec<u8> = (0..40).collect();
    tester.send(&long_request).unwrap();
    let answer = tester.recv(Duration::from_secs(5)).unwrap().unwrap();
    assert_eq!(peer.join().unwrap(), long_request);
    assert_eq!(&answer.payload[3..], b"1D4GP00R55B123456");
    assert!(tester.describe().contains(&format!("SocketCAN {ifname}")));
}

#[test]
fn round_trip_over_vcan_29_bit() {
    let Some(ifname) = interface() else {
        return;
    };
    let config = IsoTpConfig::obd_29bit(0x10);
    let mut ecu = CanChannel::new(SocketCanBus::open(&ifname).unwrap(), config.reversed());
    let peer = thread::spawn(move || {
        let got = ecu.recv(Duration::from_secs(5)).unwrap().unwrap();
        ecu.send(&got.payload).unwrap();
    });
    let mut tester = CanChannel::new(SocketCanBus::open(&ifname).unwrap(), config);
    let msg: Vec<u8> = (0..100).collect();
    tester.send(&msg).unwrap();
    let back = tester.recv(Duration::from_secs(5)).unwrap().unwrap();
    peer.join().unwrap();
    assert_eq!(back.payload, msg);
}

#[test]
fn missing_interface_says_how_to_check() {
    let err = match SocketCanBus::open("vehiclebenchnope0") {
        Err(e) => e.to_string(),
        Ok(_) => panic!("opened an interface that should not exist"),
    };
    assert!(err.contains("ip link show vehiclebenchnope0"), "{err}");
}
