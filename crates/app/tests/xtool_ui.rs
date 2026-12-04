mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vehiclebench_app::target::{Kind, Target};
use vehiclebench_app::ui::{App, Link, Saved, Tab};
use vehiclebench_app::worker::Timing;

const DESKTOP: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
}

impl Rig {
    fn new(port: &str, size: egui::Vec2) -> Rig {
        let saved = Saved {
            target: Target {
                kind: Kind::Serial,
                serial_path: port.into(),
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

fn journey(size: egui::Vec2, name: &str) {
    let mut rig = Rig::new("", size);
    let t = rig.text();
    assert!(t.contains("pick one of"), "{t}");
    assert!(t.contains("DETECTED"), "{t}");
    assert!(!t.contains("XTOOL A30M"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the empty serial form overflows {name}"
    );
    rig.h.state_mut().target.serial_path = "sim:ev".into();
    rig.frames(3);
    let t = rig.text();
    assert!(t.contains("simulated A30M on the ev car"), "{t}");
    assert!(t.contains("XTOOL A30M"), "{t}");
    assert_eq!(rig.overflow(), None, "the XTOOL form overflows {name}");
    rig.shot(&format!("xtool-connect-form-{name}"));
    rig.click("connect");
    rig.until("the connect to finish", |a| {
        matches!(a.link, Link::Connected(_) | Link::Failed(_))
    });
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    let t = rig.text();
    assert!(t.contains("XTOOL A30M, firmware 02.15"), "{t}");
    assert!(
        t.contains("ISO 15765-4 (CAN 11/500) through the XTOOL VCI"),
        "{t}"
    );
    assert!(t.contains("no clone checks"), "{t}");
    assert!(t.contains("12.6V"), "{t}");
    assert!(!t.contains("no clone sign"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the XTOOL adapter card overflows {name}"
    );
    rig.shot(&format!("xtool-connected-{name}"));
    rig.h.state_mut().tab = Tab::Vehicle;
    rig.frames(3);
    rig.until("vehicle", |a| a.vehicle.is_some() && !a.vehicle_busy);
    let t = rig.text();
    assert!(t.contains("SIMEVCAR000000001"), "{t}");
    for ecu in ["7E8", "7EA", "7EB", "7EC", "7ED"] {
        assert!(t.contains(ecu), "{ecu}\n{t}");
    }
    rig.h.state_mut().tab = Tab::Connect;
    rig.frames(3);
    rig.click("disconnect");
    rig.until("disconnect", |a| matches!(a.link, Link::Idle));
}

#[test]
fn the_xtool_a30m_connects_from_the_connect_page_on_desktop() {
    journey(DESKTOP, "desktop");
}

#[test]
fn the_xtool_a30m_connects_from_the_connect_page_on_a_phone() {
    journey(PHONE, "phone");
}

#[test]
fn a_lost_acknowledge_fails_the_connect_with_a_sentence() {
    let mut rig = Rig::new("/dev/vehiclebench-no-such-port", DESKTOP);
    rig.click("connect");
    rig.until("the connect to fail", |a| matches!(a.link, Link::Failed(_)));
    assert!(
        rig.text().contains("vehiclebench-no-such-port"),
        "{}",
        rig.text()
    );
}
