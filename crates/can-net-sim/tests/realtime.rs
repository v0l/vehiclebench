use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, control, parse};
use isotp::{CanChannel, CanId, IsoTpConfig, Transport};

fn petrol() -> Runner {
    Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ))
}

fn wake_jitter() -> i128 {
    let step = Duration::from_millis(10);
    let mut worst = 0;
    for _ in 0..50 {
        let t = Instant::now();
        thread::sleep(step);
        worst = worst.max(t.elapsed().as_nanos() as i128 - step.as_nanos() as i128);
    }
    worst
}

#[test]
fn realtime_mode_keeps_broadcast_periods_against_the_wall_clock() {
    let runner = petrol();
    let port = runner.port("watch");
    let start = Instant::now();
    let mut seen = Vec::new();
    while start.elapsed() < Duration::from_millis(300) {
        if let Some((at, f)) = port.recv_frame(Duration::from_millis(50))
            && f.id == CanId::standard(0x0C9)
        {
            seen.push((at, start.elapsed()));
        }
    }
    let jitter = wake_jitter();
    runner.stop();
    assert!((25..=31).contains(&seen.len()), "{}", seen.len());
    for w in seen.windows(2) {
        let d = w[1].0 - w[0].0;
        assert!((9_990_000..=10_010_000).contains(&d), "{d}");
    }
    let mut lags: Vec<i128> = seen
        .iter()
        .map(|(sim, wall)| wall.as_nanos() as i128 - *sim as i128)
        .collect();
    lags.sort_unstable();
    let median = lags[lags.len() / 2];
    let worst = lags.last().copied().unwrap();
    let tolerance = 20_000_000i128.max(jitter * 2);
    assert!(
        median < tolerance,
        "median delivery lag {median} ns (worst {worst} ns) over {} frames is not under the {tolerance} ns tolerance, the larger of 20 ms and twice the {jitter} ns worst-case sleep jitter measured on this host with the runner live",
        seen.len()
    );
}

#[test]
fn an_isotp_channel_reads_a_did_through_the_realtime_network() {
    let runner = petrol();
    let port = runner.port("tester");
    let mut ch = CanChannel::new(port, IsoTpConfig::obd_11bit(1));
    ch.send(&[0x22, 0xF1, 0x87]).unwrap();
    let mut got = None;
    let start = Instant::now();
    while got.is_none() && start.elapsed() < Duration::from_secs(3) {
        if let Some(r) = ch.recv(Duration::from_millis(100)).unwrap()
            && !(r.payload.len() == 3 && r.payload[2] == 0x78)
        {
            got = Some(r);
        }
    }
    runner.stop();
    let got = got.expect("an answer");
    assert_eq!(got.from, CanId::standard(0x7E9));
    assert_eq!(&got.payload[3..], b"SIM-TCU-PART-01");
    let waited = start.elapsed();
    assert!(waited >= Duration::from_millis(400), "{waited:?}");
    assert!(waited < Duration::from_millis(600), "{waited:?}");
}

#[test]
fn the_control_protocol_drives_the_network() {
    let runner = petrol();
    let net_cmd = |l: &str| control::answer(&runner, l);
    assert!(net_cmd("modules").contains("ok gearbox transmission powertrain 7E1 7E9 online"));
    assert_eq!(net_cmd("set engine rpm 2500"), "ok engine rpm = 2500");
    assert!(net_cmd("set engine boost 1").starts_with("error engine has no signal \"boost\""));
    assert_eq!(
        net_cmd("dtc add gearbox P0715 08"),
        "ok gearbox P0715 status 08"
    );
    assert_eq!(net_cmd("offline engine"), "ok engine offline");
    assert!(net_cmd("modules").contains("engine engine powertrain 7E0 7E8 offline"));
    assert!(net_cmd("fly away").starts_with("error not understood"));
    assert!(net_cmd("load").starts_with("ok powertrain "));
    let r = runner.clone();
    let rpm = r.with(|n| n.module_mut("engine").unwrap().ecu.signals.value("rpm", 0));
    assert_eq!(rpm, Some(2500.0));
    let codes = r.with(|n| n.module("gearbox").unwrap().ecu.dtcs.len());
    assert_eq!(codes, 2);
    runner.stop();
}

#[test]
fn the_control_protocol_works_over_tcp() {
    let runner = petrol();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    control::serve(listener, runner.clone());
    let mut s = TcpStream::connect(addr).unwrap();
    let mut r = BufReader::new(s.try_clone().unwrap());
    writeln!(s, "offline gearbox").unwrap();
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    assert_eq!(line, "ok gearbox offline\n");
    assert!(!runner.with(|n| n.module("gearbox").unwrap().online));
    writeln!(s, "quit").unwrap();
    runner.stop();
}
