#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vehiclebench_app::target::{Kind, Target};
use vehiclebench_app::ui::{App, Link, Saved, Tab};
use vehiclebench_app::worker::Timing;

const TABLET: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
}

impl Rig {
    fn new(target: Target, size: egui::Vec2) -> Rig {
        let saved = Saved {
            target,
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
                start.elapsed() < Duration::from_secs(20),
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

    fn overflow(&self) -> Option<(String, f32)> {
        self.texts()
            .into_iter()
            .filter(|(_, r)| *r > self.size.x + 1.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.frames(2);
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

fn petrol() -> Runner {
    Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ))
}

fn journey(size: egui::Vec2, name: &str) {
    let runner = petrol();
    let (path, sim) = canif_sim::spawn_pty(runner.port("slcan adapter")).unwrap();
    let mut rig = Rig::new(
        Target {
            kind: Kind::Slcan,
            ..Target::default()
        },
        size,
    );
    let t = rig.text();
    assert!(t.contains("slcan serial adapter"), "{t}");
    assert!(t.contains("pick the CANable's"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the empty slcan form overflows {name}"
    );
    rig.h.state_mut().target.can_port = path.clone();
    rig.frames(3);
    assert!(rig.text().contains("500 kbit/s"), "{}", rig.text());
    assert_eq!(rig.overflow(), None, "the slcan form overflows {name}");
    rig.shot(&format!("slcan-connect-form-{name}"));
    rig.click("connect");
    rig.until("the connect to finish", |a| {
        matches!(a.link, Link::Connected(_) | Link::Failed(_))
    });
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    let t = rig.text();
    assert!(t.contains("ISO 15765-4 (CAN 11/500) through slcan"), "{t}");
    assert!(t.contains("slcan"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the slcan adapter card overflows {name}"
    );
    rig.shot(&format!("slcan-connected-{name}"));
    rig.h.state_mut().tab = Tab::Vehicle;
    rig.frames(3);
    rig.until("vehicle", |a| a.vehicle.is_some() && !a.vehicle_busy);
    assert!(rig.text().contains("SIMPETROL00000001"), "{}", rig.text());
    assert!(!sim.stats().transmitted.is_empty());
    rig.h.state_mut().tab = Tab::Connect;
    rig.frames(3);
    rig.click("disconnect");
    rig.until("disconnect", |a| matches!(a.link, Link::Idle));
    sim.stop();
    runner.stop();
}

#[test]
fn slcan_connects_from_the_connect_page_on_a_tablet() {
    journey(TABLET, "tablet");
}

#[test]
fn slcan_connects_from_the_connect_page_on_a_phone() {
    journey(PHONE, "phone");
}

#[test]
fn the_gs_usb_form_fits_both_sizes_and_says_what_is_missing() {
    for (size, name) in [(TABLET, "tablet"), (PHONE, "phone")] {
        let mut rig = Rig::new(
            Target {
                kind: Kind::GsUsb,
                ..Target::default()
            },
            size,
        );
        let t = rig.text();
        assert!(t.contains("gs_usb adapter"), "{t}");
        assert!(t.contains("BIT RATE"), "{t}");
        assert_eq!(rig.overflow(), None, "the gs_usb form overflows {name}");
        rig.shot(&format!("gsusb-connect-form-{name}"));
        rig.click("connect");
        rig.until("the connect to fail", |a| matches!(a.link, Link::Failed(_)));
        assert!(
            rig.text().contains("no gs_usb or candleLight device"),
            "{}",
            rig.text()
        );
        assert_eq!(rig.overflow(), None, "the gs_usb error overflows {name}");
    }
}
