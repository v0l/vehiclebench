#![cfg(target_os = "linux")]

mod common;

use std::time::{Duration, Instant};

use can_net_sim::shipped::shipped;
use can_net_sim::vcan::Bridge;
use can_net_sim::{Network, Runner, parse};
use egui_kittest::Harness;
use vehiclebench_app::target::{CanVia, Kind, Target};
use vehiclebench_app::ui::{App, Link, Saved, Tab};
use vehiclebench_app::worker::Timing;

#[test]
fn the_can_choice_lists_and_connects_to_a_real_vcan_through_the_desktop_devices() {
    let Some(name) = std::env::var("VEHICLEBENCH_VCAN")
        .ok()
        .filter(|s| !s.is_empty())
    else {
        eprintln!("skipped: set VEHICLEBENCH_VCAN, see scripts/vcan-test.sh");
        return;
    };
    let runner = Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ));
    let bridge = Bridge::open(&runner, &name).unwrap();
    let saved = Saved {
        target: Target {
            kind: Kind::Can,
            can_via: CanVia::Interface,
            can_iface: name.clone(),
            ..Target::default()
        },
        timing: Timing {
            answer_ms: 1000,
            search_ms: 3000,
            live_ms: 30,
            ble_scan_s: 1,
        },
        live: Vec::new(),
        scrub: true,
        alert_sounds: true,
    };
    let mut h = common::with_shared_device(Harness::builder())
        .with_size(egui::vec2(1280.0, 800.0))
        .with_pixels_per_point(1.0)
        .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(saved));
    for _ in 0..4 {
        h.step();
    }
    let listed = h.state().phone.can.iter().any(|(i, _)| i.name == name);
    assert!(listed, "{name} is not in the sysfs list");
    let start = Instant::now();
    h.state_mut().connect();
    while !matches!(h.state().link, Link::Connected(_) | Link::Failed(_)) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "connect timed out"
        );
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.state().connected().is_some(), "connect failed");
    h.state_mut().tab = Tab::Vehicle;
    let start = Instant::now();
    while h.state().vehicle.is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "vehicle timed out"
        );
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(bridge);
    runner.stop();
}
