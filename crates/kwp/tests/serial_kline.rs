#![cfg(all(feature = "kline", unix))]

use std::io::{Read, Write};
use std::time::Duration;

use serialport::SerialPort;

use kwp::{KLine, KwpClient, KwpError, SerialKLine, five_baud_segments};

#[test]
#[cfg(unix)]
fn bytes_cross_a_pty_through_the_serial_kline() {
    let (mut master, slave) = serialport::TTYPort::pair().expect("pty pair");
    let mut line = SerialKLine::from_port(Box::new(slave), "pty").with_echo(false);
    line.write_byte(0xC1).unwrap();
    let mut b = [0u8; 1];
    master.set_timeout(Duration::from_secs(1)).ok();
    master.read_exact(&mut b).unwrap();
    assert_eq!(b[0], 0xC1);
    master.write_all(&[0x55]).unwrap();
    assert_eq!(line.read_byte(Duration::from_secs(1)).unwrap(), Some(0x55));
    assert_eq!(line.read_byte(Duration::from_millis(20)).unwrap(), None);
    assert!(line.describe().contains("pty"));
}

#[test]
#[cfg(unix)]
fn a_cable_that_echoes_nothing_says_so() {
    let (_master, slave) = serialport::TTYPort::pair().expect("pty pair");
    let line = SerialKLine::from_port(Box::new(slave), "pty");
    let mut c = KwpClient::new(line, 0x10);
    c.init_timing.w5_min = Duration::from_millis(1);
    let err = c.fast_init().unwrap_err();
    assert!(matches!(err, KwpError::NoEcho { .. }), "{err}");
    assert!(err.to_string().contains("did not echo"), "{err}");
    assert_eq!(c.line().pulses().len(), 1);
}

#[test]
fn missing_cable_names_the_path() {
    let err = match SerialKLine::open("/dev/vehiclebench-no-kline") {
        Err(e) => e,
        Ok(_) => panic!("opened a path that does not exist"),
    };
    assert!(matches!(err, KwpError::Line(ref m) if m.contains("/dev/vehiclebench-no-kline")));
}

#[test]
fn five_baud_address_merges_equal_bits() {
    let bit = Duration::from_millis(200);
    let segs = five_baud_segments(0x33, bit);
    let levels: Vec<(bool, u128)> = segs.iter().map(|(l, d)| (*l, d.as_millis())).collect();
    assert_eq!(
        levels,
        vec![
            (true, 200),
            (false, 400),
            (true, 400),
            (false, 400),
            (true, 400),
            (false, 200)
        ]
    );
    let total: Duration = five_baud_segments(0x10, bit).iter().map(|s| s.1).sum();
    assert_eq!(total, Duration::from_millis(2000));
}

#[test]
#[cfg(unix)]
fn break_pulses_are_timed_and_reported_on_a_pty() {
    let (_master, slave) = serialport::TTYPort::pair().expect("pty pair");
    let mut line = SerialKLine::from_port(Box::new(slave), "pty")
        .with_echo(false)
        .with_five_baud_bit(Duration::from_millis(20));
    line.wake_up(Duration::from_millis(25), Duration::from_millis(50))
        .unwrap();
    line.send_5baud(0x33).unwrap();
    let pulses = line.take_pulses();
    assert_eq!(pulses.len(), 2);
    let wake = &pulses[0];
    assert_eq!(wake.pulses.len(), 2);
    assert!(wake.pulses[0].low);
    assert_eq!(wake.pulses[0].wanted, Duration::from_millis(25));
    assert!(wake.total >= Duration::from_millis(50), "{wake:?}");
    assert!(wake.worst_error() < Duration::from_millis(5), "{wake:?}");
    let addr = &pulses[1];
    assert_eq!(addr.pulses.len(), 6);
    assert_eq!(addr.wanted_total(), Duration::from_millis(200));
    assert!(addr.worst_error() < Duration::from_millis(5), "{addr:?}");
    assert!(
        wake.summary()
            .starts_with("fast init wake up: 2 edges, 50.0 ms wanted")
    );
    assert_eq!(addr.rows().len(), 6);
    assert!(line.pulses().is_empty());
}
