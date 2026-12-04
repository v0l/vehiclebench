#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vehiclebench_app::target::Target;
use vehiclebench_app::ui::{App, Link, Saved, Tab};
use vehiclebench_app::worker::Timing;

const TABLET: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
}

impl Rig {
    fn new(network: &str, size: egui::Vec2) -> Rig {
        let saved = Saved {
            target: Target::sim_network(network),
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
        let h = common::with_shared_device(Harness::builder())
            .with_size(size)
            .with_pixels_per_point(1.0)
            .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(saved));
        let mut rig = Rig { h, size };
        rig.frames(3);
        rig
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&App) -> bool) {
        let start = Instant::now();
        while !done(self.h.state()) {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "timed out waiting for {what}; screen:\n{}",
                self.text()
            );
            self.h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frames(2);
    }

    fn texts(&self) -> Vec<(String, f32)> {
        self.h
            .output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()).right(),
                )),
                _ => None,
            })
            .collect()
    }

    fn text(&self) -> String {
        self.texts()
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn lowest(&self, label: &str) -> Option<f32> {
        self.h
            .output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text().to_lowercase() == label => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).bottom())
                }
                _ => None,
            })
            .reduce(f32::max)
    }

    fn overflow(&self) -> Option<(String, f32)> {
        self.texts()
            .into_iter()
            .filter(|(_, r)| *r > self.size.x + 1.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn shot(&mut self, name: &str) {
        self.frames(2);
        let img = self.h.render().expect("render");
        let dir = std::env::var_os("SCREENS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screens")
            });
        std::fs::create_dir_all(&dir).unwrap();
        img.save(dir.join(format!("{name}.png"))).unwrap();
    }
}

fn journey(network: &str, size: egui::Vec2, name: &str, expect: &[&str]) {
    let mut rig = Rig::new(network, size);
    rig.h.get_by_label("connect").click();
    rig.until("the connect to finish", |a| {
        matches!(a.link, Link::Connected(_) | Link::Failed(_))
    });
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    rig.h.state_mut().tab = Tab::Vehicle;
    rig.frames(3);
    rig.h.get_by_label("read vehicle").click();
    rig.until("vehicle", |a| a.vehicle.is_some() && !a.vehicle_busy);
    rig.h.state_mut().tab = Tab::Battery;
    rig.frames(3);
    assert!(rig.h.state().battery_car().is_some(), "{}", rig.text());
    rig.h.get_by_label("read battery").click();
    rig.until("battery", |a| a.battery.is_some() && !a.battery_busy);
    rig.frames(3);
    let t = rig.text();
    for needle in expect {
        assert!(t.contains(needle), "missing {needle:?} on\n{t}");
    }
    assert_eq!(rig.overflow(), None, "the battery view overflows {name}");
    if size.x >= 1000.0 {
        let lowest = rig.lowest("temperatures");
        assert!(
            lowest.is_some_and(|y| y < size.y - 40.0),
            "temperatures are below the fold at {size:?}: {lowest:?}\n{t}"
        );
        assert!(t.contains("updated 0 s ago"), "{t}");
    }
    rig.shot(&format!("battery-{network}-{name}"));
}

#[test]
fn kia_battery_view_reads_the_simulator_on_a_tablet() {
    journey(
        "kia-egmp",
        TABLET,
        "tablet",
        &[
            "89.0 %", "80.0 %", "86.8 %", "360.0 V", "3.980 V", "4.020 V", "40 mV",
        ],
    );
}

#[test]
fn a_slow_battery_read_does_not_block_the_ui_and_reports_its_time() {
    let mut rig = Rig::new("kia-egmp", TABLET);
    rig.h.state_mut().target.sim_profile = "slow".into();
    rig.h.state_mut().timing.answer_ms = 3000;
    rig.h.get_by_label("connect").click();
    rig.until("the connect to finish", |a| {
        matches!(a.link, Link::Connected(_) | Link::Failed(_))
    });
    rig.h.state_mut().tab = Tab::Battery;
    rig.h.state_mut().battery_pick = Some("kia-egmp".into());
    rig.frames(3);
    rig.h.get_by_label("read battery").click();
    rig.frames(2);
    assert!(rig.h.state().battery_busy);
    let started = Instant::now();
    let mut worst = Duration::ZERO;
    while rig.h.state().battery.is_none() {
        let t = Instant::now();
        rig.h.step();
        worst = worst.max(t.elapsed());
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "battery read never finished"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        worst < Duration::from_millis(250),
        "a frame took {worst:?} while the battery was read"
    );
    let took = rig.h.state().battery.as_ref().unwrap().took;
    assert!(
        took > Duration::from_secs(1),
        "slow read took only {took:?}"
    );
    println!("slow read took {took:?}");
    rig.frames(3);
    let t = rig.text();
    assert!(t.contains("the read took"), "{t}");
}

#[test]
fn kia_battery_view_fits_a_phone() {
    journey("kia-egmp", PHONE, "phone", &["89.0 %", "40 mV"]);
}

#[test]
fn meb_battery_view_reads_the_simulator_on_a_tablet() {
    journey(
        "vw-meb",
        TABLET,
        "tablet",
        &["78.0 %", "3.910 V", "3.950 V", "40 mV", "7716 km"],
    );
}

#[test]
fn meb_battery_view_fits_a_phone() {
    journey("vw-meb", PHONE, "phone", &["78.0 %", "40 mV"]);
}
