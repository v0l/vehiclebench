#![cfg(feature = "kline")]

use std::io::{Read, Write};
use std::time::Duration;

use serialport::SerialPort;

use kwp::{KLine, KwpError, SerialKLine};

#[test]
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
fn missing_cable_names_the_path() {
    let err = match SerialKLine::open("/dev/diagbench-no-kline") {
        Err(e) => e,
        Ok(_) => panic!("opened a path that does not exist"),
    };
    assert!(matches!(err, KwpError::Line(ref m) if m.contains("/dev/diagbench-no-kline")));
}
