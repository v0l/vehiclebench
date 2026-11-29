#![cfg_attr(not(unix), allow(unused))]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use link::{Link, LinkError, open_tcp, pipe_links, serial_from_port};

#[test]
fn pipe_reads_until_prompt_and_keeps_the_rest() {
    let (mut host, mut dev) = pipe_links("test");
    dev.send(b"ELM327 v2.1\r\r>OK\r\r>").unwrap();
    assert_eq!(host.read_until(b'>').unwrap(), b"ELM327 v2.1\r\r");
    assert_eq!(host.read_until(b'>').unwrap(), b"OK\r\r");
}

#[test]
fn pipe_times_out_with_the_partial_reply() {
    let (mut host, mut dev) = pipe_links("test");
    host.set_timeout(Duration::from_millis(60));
    dev.send(b"SEARCHING...\r").unwrap();
    let start = Instant::now();
    match host.read_until(b'>') {
        Err(LinkError::Timeout { partial, waited }) => {
            assert_eq!(partial, b"SEARCHING...\r");
            assert!(waited >= Duration::from_millis(60));
        }
        other => panic!("expected timeout, got {other:?}"),
    }
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[test]
fn pipe_reports_close() {
    let (mut host, mut dev) = pipe_links("test");
    dev.send(b"half").unwrap();
    dev.close().unwrap();
    drop(dev);
    match host.read_until(b'>') {
        Err(LinkError::Closed { partial }) => assert_eq!(partial, b"half"),
        other => panic!("expected closed, got {other:?}"),
    }
}

#[test]
fn discard_input_drops_stale_bytes() {
    let (mut host, mut dev) = pipe_links("test");
    dev.send(b"stale\r>").unwrap();
    thread::sleep(Duration::from_millis(10));
    assert_eq!(host.discard_input().unwrap(), b"stale\r>");
    dev.send(b"fresh>").unwrap();
    assert_eq!(host.read_until(b'>').unwrap(), b"fresh");
}

#[test]
fn tcp_round_trip_on_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0u8; 16];
        let n = s.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"ATI\r");
        s.write_all(b"ELM327 v2.1\r\r>").unwrap();
    });
    let mut link = open_tcp("127.0.0.1", port).unwrap();
    assert!(link.describe().contains("127.0.0.1"));
    link.send(b"ATI\r").unwrap();
    assert_eq!(link.read_until(b'>').unwrap(), b"ELM327 v2.1\r\r");
    server.join().unwrap();
    link.close().unwrap();
}

#[test]
fn tcp_open_failure_names_the_target() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let err = open_tcp("127.0.0.1", port).err().unwrap().to_string();
    assert!(err.contains(&format!("127.0.0.1:{port}")), "{err}");
}

#[test]
#[cfg(unix)]
fn serial_round_trip_on_a_pty_pair() {
    let (a, b) = serialport::TTYPort::pair().expect("pty pair");
    let mut host = serial_from_port(Box::new(a), "pty host");
    let mut dev = serial_from_port(Box::new(b), "pty device");
    host.set_timeout(Duration::from_millis(500));
    dev.send(b"OK\r\r>").unwrap();
    assert_eq!(host.read_until(b'>').unwrap(), b"OK\r\r");
    host.set_timeout(Duration::from_millis(50));
    assert!(matches!(
        host.read_until(b'>'),
        Err(LinkError::Timeout { .. })
    ));
}

#[test]
fn serial_open_failure_names_the_path() {
    let err = link::open_serial("/dev/vehiclebench-does-not-exist", 38400)
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("/dev/vehiclebench-does-not-exist"), "{err}");
}
