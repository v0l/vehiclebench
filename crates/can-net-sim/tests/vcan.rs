#![cfg(all(feature = "socketcan", target_os = "linux"))]

use std::time::{Duration, Instant};

use can_net_sim::shipped::shipped;
use can_net_sim::vcan::Bridge;
use can_net_sim::{Network, Runner, parse};
use isotp::{CanBus, CanChannel, CanId, IsoTpConfig, SocketCanBus, Transport};

fn interface() -> Option<String> {
    std::env::var("VEHICLEBENCH_VCAN")
        .ok()
        .filter(|s| !s.is_empty())
}

#[test]
fn the_network_runs_on_vcan_in_realtime_within_tolerance() {
    let Some(ifname) = interface() else {
        eprintln!("skipped: set VEHICLEBENCH_VCAN, see scripts/vcan-test.sh");
        return;
    };
    let runner = Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ));
    let bridge = Bridge::open(&runner, &ifname).unwrap();
    let mut watch = SocketCanBus::open(&ifname).unwrap();
    let start = Instant::now();
    let mut seen = Vec::new();
    while start.elapsed() < Duration::from_millis(500) {
        if let Ok(Some(f)) = watch.recv(Duration::from_millis(20))
            && f.id == CanId::standard(0x0C9)
        {
            seen.push(start.elapsed());
        }
    }
    assert!((45..=52).contains(&seen.len()), "{}", seen.len());
    let gaps: Vec<i128> = seen
        .windows(2)
        .map(|w| (w[1] - w[0]).as_micros() as i128 - 10_000)
        .collect();
    let worst = gaps.iter().map(|g| g.abs()).max().unwrap();
    assert!(worst < 5_000, "worst period error {worst} us: {gaps:?}");
    let mean: i128 = gaps.iter().sum::<i128>() / gaps.len() as i128;
    assert!(mean.abs() < 300, "mean period error {mean} us");

    let mut ch = CanChannel::new(
        SocketCanBus::open(&ifname).unwrap(),
        IsoTpConfig::obd_11bit(0),
    );
    ch.send(&[0x22, 0xF1, 0x87]).unwrap();
    let asked = Instant::now();
    let got = loop {
        let r = ch
            .recv(Duration::from_secs(2))
            .unwrap()
            .expect("an answer over vcan");
        if r.from == CanId::standard(0x7E8) {
            break r;
        }
    };
    let waited = asked.elapsed();
    assert_eq!(&got.payload[3..], b"SIM-ENG-PART-01");
    assert!(waited >= Duration::from_millis(2), "{waited:?}");
    assert!(waited < Duration::from_millis(60), "{waited:?}");
    drop(bridge);
    runner.stop();
}
