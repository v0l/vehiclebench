use std::time::{Duration, Instant};

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use elm_sim::{Profile, spawn_network};
use link::Link;

fn ask(link: &mut impl Link, cmd: &str) -> String {
    link.set_timeout(Duration::from_secs(10));
    link.send(format!("{cmd}\r").as_bytes()).unwrap();
    String::from_utf8(link.read_until(b'>').unwrap()).unwrap()
}

fn on(name: &str) -> (link::PipeLink, Runner) {
    let runner = Runner::start(Network::new(parse(shipped(name).unwrap().text).unwrap()));
    let (mut l, _sim) = spawn_network(Profile::genuine(), runner.port("elm"));
    for c in ["ATZ", "ATE0", "ATL0", "ATS0", "ATSP0"] {
        ask(&mut l, c);
    }
    (l, runner)
}

#[test]
fn a_functional_request_shows_every_module_with_headers() {
    let (mut l, runner) = on("petrol");
    ask(&mut l, "ATH1");
    let r = ask(&mut l, "0100");
    let lines: Vec<&str> = r
        .split('\r')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    assert!(lines.contains(&"7E8064100981A8001AA"), "{r:?}");
    assert!(lines.iter().any(|s| s.starts_with("7E906410088")), "{r:?}");
    assert_eq!(ask(&mut l, "ATDPN"), "A6\r\r");
    runner.stop();
}

#[test]
fn the_header_picks_one_module() {
    let (mut l, runner) = on("petrol");
    ask(&mut l, "ATH1");
    ask(&mut l, "0100");
    assert_eq!(ask(&mut l, "ATSH7E1"), "OK\r\r");
    let r = ask(&mut l, "0100");
    assert!(r.starts_with("7E906410088"), "{r:?}");
    assert!(!r.contains("7E8"), "{r:?}");
    runner.stop();
}

#[test]
fn the_receive_filter_hides_other_modules() {
    let (mut l, runner) = on("petrol");
    ask(&mut l, "ATH1");
    ask(&mut l, "0100");
    assert_eq!(ask(&mut l, "ATCRA7E8"), "OK\r\r");
    let r = ask(&mut l, "0100");
    assert!(r.starts_with("7E8064100"), "{r:?}");
    assert!(!r.contains("7E9"), "{r:?}");
    runner.stop();
}

#[test]
fn a_long_answer_is_reassembled_without_headers() {
    let (mut l, runner) = on("petrol");
    ask(&mut l, "0100");
    let r = ask(&mut l, "0902");
    assert_eq!(
        r,
        "014\r0:49020153494D\r1:504554524F4C30\r2:30303030303031\r\r"
    );
    runner.stop();
}

#[test]
fn atma_shows_the_broadcast_traffic_until_a_key() {
    let (mut l, runner) = on("petrol");
    ask(&mut l, "0100");
    ask(&mut l, "ATH1");
    l.send(b"ATMA\r").unwrap();
    let start = Instant::now();
    let mut got = Vec::new();
    let mut first = None;
    l.set_timeout(Duration::from_millis(50));
    while start.elapsed() < Duration::from_millis(1000) && first.is_none() {
        if let Err(link::LinkError::Timeout { partial, .. }) = l.read_until(b'>') {
            got.extend(partial);
            if String::from_utf8_lossy(&got).contains("0C9") {
                first = Some(start.elapsed());
            }
        }
    }
    let first = first.expect("the ATMA monitor streamed no 0C9 traffic within a second");
    let window_end = first + Duration::from_millis(250);
    while start.elapsed() < window_end {
        if let Err(link::LinkError::Timeout { partial, .. }) = l.read_until(b'>') {
            got.extend(partial);
        }
    }
    let key_sent = Instant::now();
    l.send(b"\r").unwrap();
    l.set_timeout(Duration::from_secs(2));
    got.extend(l.read_until(b'>').unwrap());
    let stopped = Instant::now();
    let text = String::from_utf8(got).unwrap();
    let c9 = text.split('\r').filter(|s| s.starts_with("0C9")).count();
    let window_ms = stopped.duration_since(start).as_millis() as f64;
    let pre_ms = first.as_millis() as f64;
    let tail_ms = stopped.duration_since(key_sent).as_millis() as f64;
    let expected = window_ms / 10.0;
    let margin = (pre_ms + tail_ms) / 10.0 + 3.0;
    assert!(
        (c9 as f64 - expected).abs() <= margin,
        "{c9} 0C9 frames in the measured {window_ms} ms ATMA session (first frame at {pre_ms:.0} ms, stop read {tail_ms:.0} ms after the key) against the expected {expected:.1} at the 10 ms period: {text}"
    );
    assert!(text.split('\r').any(|s| s.starts_with("1F5")), "{text}");
    assert!(text.trim_end().ends_with("STOPPED"), "{text}");
    assert_eq!(ask(&mut l, "ATI"), "ELM327 v2.1\r\r");
    runner.stop();
}

#[test]
fn atcf_and_atcm_filter_the_monitor() {
    let (mut l, runner) = on("petrol");
    ask(&mut l, "0100");
    ask(&mut l, "ATH1");
    ask(&mut l, "ATCF1F5");
    ask(&mut l, "ATCM7FF");
    l.send(b"ATMA\r").unwrap();
    std::thread::sleep(Duration::from_millis(120));
    l.send(b"\r").unwrap();
    l.set_timeout(Duration::from_secs(2));
    let text = String::from_utf8(l.read_until(b'>').unwrap()).unwrap();
    let ids: Vec<&str> = text
        .split('\r')
        .filter(|s| s.len() > 3 && !s.starts_with("STOP") && !s.starts_with("ATMA"))
        .map(|s| &s[..3])
        .collect();
    assert!(!ids.is_empty() && ids.iter().all(|i| *i == "1F5"), "{text}");
    runner.stop();
}

#[test]
fn an_offline_module_is_missing_from_the_answer() {
    let (mut l, runner) = on("petrol");
    ask(&mut l, "ATH1");
    ask(&mut l, "0100");
    runner.with(|n| n.set_online("gearbox", false)).unwrap();
    let r = ask(&mut l, "0100");
    assert!(r.contains("7E8"), "{r:?}");
    assert!(!r.contains("7E9"), "{r:?}");
    runner.stop();
}

#[test]
fn the_29_bit_car_is_found_on_protocol_7() {
    let (mut l, runner) = on("car29");
    ask(&mut l, "ATH1");
    let r = ask(&mut l, "0100");
    assert!(r.contains("18DAF110"), "{r:?}");
    assert!(r.contains("18DAF118"), "{r:?}");
    assert_eq!(ask(&mut l, "ATDPN"), "A7\r\r");
    runner.stop();
}
