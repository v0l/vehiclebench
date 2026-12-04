#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use vehiclebench_app::target::Target;
use vehiclebench_app::ui::{App, Link, Saved, Tab};
use vehiclebench_app::worker::Timing;
use writes::coding::CodingOutcome;

const TABLET: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new(size: egui::Vec2) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let saved = Saved {
            target: Target::sim_network("coding"),
            timing: Timing {
                answer_ms: 1500,
                search_ms: 3000,
                live_ms: 30,
                ble_scan_s: 1,
            },
            live: Vec::new(),
            scrub: true,
            alert_sounds: true,
        };
        let mut app = App::new(saved);
        app.dir = dir.path().to_path_buf();
        let h = common::with_shared_device(Harness::builder())
            .with_size(size)
            .with_pixels_per_point(1.0)
            .build_ui_state(|ui, app: &mut App| app.show(ui), app);
        let mut rig = Rig { h, size, _dir: dir };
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
        self.frames(3);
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

    fn sees(&self, needle: &str) -> bool {
        self.text().contains(needle)
    }

    fn click(&mut self, label: &str) {
        self.h
            .query_all_by_label(label)
            .next()
            .unwrap_or_else(|| panic!("no {label:?} on\n{}", self.text()))
            .click_accesskit();
        self.frames(3);
    }

    fn disabled(&self, label: &str) -> bool {
        self.h
            .query_all_by_label(label)
            .next()
            .unwrap_or_else(|| panic!("no {label:?} on\n{}", self.text()))
            .accesskit_node()
            .is_disabled()
    }

    fn type_into(&mut self, label: &str, text: &str) {
        let node = self
            .h
            .query_all_by_label(label)
            .next()
            .unwrap_or_else(|| panic!("no {label:?} on\n{}", self.text()));
        node.focus();
        self.frames(1);
        self.h
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        self.frames(1);
        self.h.key_press(egui::Key::Backspace);
        self.frames(1);
        self.h
            .query_all_by_label(label)
            .next()
            .unwrap()
            .type_text(text);
        self.frames(3);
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

    fn connect_and_read(&mut self, writes: bool) {
        self.click("connect");
        self.until("the connect", |a| {
            matches!(a.link, Link::Connected(_) | Link::Failed(_))
        });
        assert!(self.h.state().connected().is_some(), "{}", self.text());
        if writes {
            self.h.state_mut().tab = Tab::Settings;
            self.frames(3);
            self.click("Allow writes to the car");
            assert!(self.h.state().allow_writes);
        }
        self.h.state_mut().tab = Tab::Coding;
        self.frames(3);
        self.click("read module");
        self.until("the module read", |a| {
            a.coding.read.is_some() || a.coding.read_problem.is_some()
        });
        assert!(self.h.state().coding.read.is_some(), "{}", self.text());
    }

    fn send(&mut self, key: &str, typed_value: Option<&str>) {
        self.send_to(key, "7E0", typed_value);
    }

    fn send_to(&mut self, key: &str, ecu: &str, typed_value: Option<&str>) {
        assert!(self.h.state().coding.dialog.is_some(), "{}", self.text());
        assert!(self.disabled(key), "send waits for the address");
        self.type_into("control unit address", ecu);
        if let Some(v) = typed_value {
            assert!(self.disabled(key), "a protection limit waits for the value");
            self.type_into("new value", v);
        }
        assert!(!self.disabled(key), "{}", self.text());
        let before = self.h.state().coding.reports.len();
        self.click(key);
        self.until("the write report", |a| {
            !a.coding.busy && a.coding.reports.len() > before
        });
    }
}

fn journey(size: egui::Vec2, name: &str) {
    let mut rig = Rig::new(size);
    rig.connect_and_read(true);
    let t = rig.text();
    assert!(t.contains("SIMENG-SW-0101"), "{t}");
    assert!(t.contains("known software"), "{t}");
    assert!(t.contains("800 rpm"), "{t}");
    assert!(t.contains("6500 rpm"), "{t}");
    assert!(t.contains("650 to 1000 rpm"), "{t}");
    assert!(t.contains("Backup of every value read"), "{t}");
    assert_eq!(rig.overflow(), None, "the coding view overflows {name}");
    rig.shot(&format!("coding-{name}"));

    rig.type_into("new idle speed", "850");
    rig.click("change idle speed");
    let t = rig.text();
    assert!(t.contains("850 rpm"), "{t}");
    assert!(t.contains("Type 7E0 to confirm"), "{t}");
    assert!(t.contains("never verified on a real car"), "{t}");
    assert_eq!(rig.overflow(), None, "the dialog overflows {name}");
    rig.shot(&format!("coding-dialog-{name}"));
    rig.send("send change", None);
    let r = rig.h.state().coding.reports[0].clone();
    assert!(r.done(), "{}", r.text());
    assert!(rig.sees("read back 850 rpm"), "{}", rig.text());
    rig.shot(&format!("coding-done-{name}"));

    rig.click("undo idle speed");
    assert!(rig.sees("800 rpm"), "{}", rig.text());
    rig.send("send undo", None);
    let r = rig.h.state().coding.reports[0].clone();
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.after_text.as_deref(), Some("800 rpm"));
    rig.shot(&format!("coding-undone-{name}"));

    rig.type_into("new speed limiter", "160");
    rig.click("change speed limiter");
    rig.send("send change", Some("160"));
    let r = rig.h.state().coding.reports[0].clone();
    assert_eq!(r.nrc(), Some(0x22), "{}", r.text());
    let t = rig.text();
    assert!(t.contains("NRC 22 conditionsNotCorrect"), "{t}");
    assert!(
        !rig.h
            .query_all_by_label("undo speed limiter")
            .next()
            .is_some()
    );

    rig.type_into("new idle speed", "1200");
    rig.click("change idle speed");
    rig.send("send change", None);
    let r = rig.h.state().coding.reports[0].clone();
    assert!(
        matches!(r.outcome, CodingOutcome::NotSent(_)),
        "{}",
        r.text()
    );
    assert!(r.gate.is_none(), "nothing reached the gate");
    assert!(rig.sees("outside the allowed"), "{}", rig.text());
    assert_eq!(rig.overflow(), None, "the reports overflow {name}");
    rig.shot(&format!("coding-refused-{name}"));
}

#[test]
fn the_coding_journey_on_a_tablet() {
    journey(TABLET, "tablet");
}

#[test]
fn the_coding_journey_on_a_phone() {
    journey(PHONE, "phone");
}

#[test]
fn with_writes_off_settings_are_read_but_not_changed() {
    let mut rig = Rig::new(TABLET);
    rig.connect_and_read(false);
    assert!(rig.sees("800 rpm"), "{}", rig.text());
    assert!(rig.disabled("change idle speed"));
    assert!(rig.disabled("run service reset"));
    assert!(rig.sees("writes are off"), "{}", rig.text());
}

#[test]
fn the_body_module_shows_its_long_coding_and_changes_one_bit() {
    let mut rig = Rig::new(TABLET);
    rig.h.state_mut().coding.picked = 1;
    rig.connect_and_read(true);
    let t = rig.text();
    assert!(t.contains("SIMBCM-SW-0300"), "{t}");
    assert!(t.contains("40 s"), "{t}");
    rig.h
        .state_mut()
        .coding
        .choices
        .insert("cornering_fog".into(), 1);
    rig.frames(2);
    rig.click("change fog lights as cornering lights");
    rig.send_to("send change", "7E2", None);
    let r = rig.h.state().coding.reports[0].clone();
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.after.as_deref(), Some(&[0x03, 0x04, 0x00, 0x00][..]));
    rig.shot("coding-body-tablet");
}

#[test]
fn a_protected_limit_waits_for_the_typed_value() {
    let mut rig = Rig::new(TABLET);
    rig.connect_and_read(true);
    rig.type_into("new rev limit", "6000");
    rig.click("change rev limit");
    assert!(rig.sees("protection limit"), "{}", rig.text());
    rig.type_into("control unit address", "7E0");
    rig.type_into("new value", "6500");
    assert!(rig.disabled("send change"));
    rig.type_into("new value", "6000");
    assert!(!rig.disabled("send change"));
    rig.click("send change");
    rig.until("the report", |a| {
        !a.coding.busy && !a.coding.reports.is_empty()
    });
    let r = rig.h.state().coding.reports[0].clone();
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.after_text.as_deref(), Some("6000 rpm"));
}
