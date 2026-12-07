use std::time::{Duration, Instant};

use canif::SlcanBus;
use isotp::{CanBus, CanFrame, CanId};
use link::open_serial;

fn frames() -> Vec<CanFrame> {
    let mut out = Vec::new();
    for len in 0..=8usize {
        let data: Vec<u8> = (0..len as u8).map(|i| 0xA0 + i).collect();
        out.push(CanFrame::new(CanId::standard(0x100 + len as u32), &data));
        out.push(CanFrame::new(
            CanId::extended(0x18DA_F100 + len as u32),
            &data,
        ));
    }
    out
}

#[test]
fn raw_replies_of_the_real_slcan_port() {
    let Ok(port) = std::env::var("VEHICLEBENCH_SLCAN_PORT") else {
        eprintln!("skipped: VEHICLEBENCH_SLCAN_PORT is not set, no real slcan adapter to open");
        return;
    };
    use link::Link;
    let mut link = open_serial(&port, 115_200).expect("open the slcan port");
    for command in ["C\n", "S6\n", "Z0\r", "l\r\n", "t1002AABB\r\n", "C\r\n"] {
        link.discard_input().unwrap();
        link.send(command.as_bytes()).unwrap();
        let started = Instant::now();
        let mut got = Vec::new();
        while started.elapsed() < Duration::from_millis(2000) {
            got.extend(link.read_some(Duration::from_millis(50)).unwrap());
        }
        eprintln!(
            "{command:?} -> {got:02X?} {:?}",
            String::from_utf8_lossy(&got)
        );
    }
}

#[test]
fn loopback_on_the_real_slcan_port() {
    let Ok(port) = std::env::var("VEHICLEBENCH_SLCAN_PORT") else {
        eprintln!("skipped: VEHICLEBENCH_SLCAN_PORT is not set, no real slcan adapter to open");
        return;
    };
    let link = open_serial(&port, 115_200).expect("open the slcan port");
    let mut bus = SlcanBus::open_loopback(link, 500_000).expect("open in loopback mode");
    let version = bus.version();
    let firmware = bus.firmware_version();
    eprintln!("V -> {version:?}, v -> {firmware:?}");
    for frame in frames() {
        bus.send(&frame).expect("send");
        let started = Instant::now();
        let back = bus
            .recv(Duration::from_millis(500))
            .expect("recv")
            .expect("the frame loops back");
        eprintln!(
            "sent {:?} {:02X?} got {:?} {:02X?} in {:?}",
            frame.id,
            frame.data,
            back.id,
            back.data,
            started.elapsed()
        );
        assert_eq!(back.id, frame.id);
        assert_eq!(back.data, frame.data);
    }
}
