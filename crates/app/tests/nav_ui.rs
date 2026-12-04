mod common;

use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vehiclebench_app::nav::BAR_MAX;
use vehiclebench_app::target::Target;
use vehiclebench_app::ui::{App, MAP, Saved, Tab};
use vehiclebench_app::worker::Timing;

const TABLET: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);
const WIDE_PHONE: egui::Vec2 = egui::vec2(412.0, 900.0);

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
}

impl Rig {
    fn new(size: egui::Vec2) -> Rig {
        let saved = Saved {
            target: Target::sim("genuine"),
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

    fn texts(&self) -> Vec<(String, egui::Rect)> {
        self.h
            .output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                _ => None,
            })
            .collect()
    }

    fn sees(&self, needle: &str) -> bool {
        self.texts().iter().any(|(t, _)| t == needle)
    }

    fn overflow(&self) -> Option<String> {
        self.texts()
            .into_iter()
            .find(|(_, r)| r.right() > self.size.x + 1.0 || r.left() < -1.0)
            .map(|(t, _)| t)
    }

    fn open(&mut self, name: &str) {
        self.h.get_by_label(&format!("open {name}")).click();
        self.frames(8);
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

fn phone_shell(size: egui::Vec2, name: &str) {
    let mut rig = Rig::new(size);
    for (_, label) in MAP.bar_items() {
        assert!(
            rig.h.query_by_label(&format!("open {label}")).is_some(),
            "bar item {label} missing at {name}"
        );
    }
    assert!(rig.h.query_by_label("open more").is_some());
    assert!(MAP.bar_items().len() < BAR_MAX);
    assert!(!rig.sees("SETTINGS"), "the strip should be gone at {name}");
    assert!(!rig.sees("TUNING"), "the strip should be gone at {name}");
    assert_eq!(rig.overflow(), None, "shell overflows at {name}");
    rig.shot(&format!("shell-{name}"));

    rig.open("more");
    for (_, items) in MAP.sheet_groups() {
        for (_, label) in items {
            assert!(
                rig.h.query_by_label(&format!("open {label}")).is_some(),
                "{label} missing from the more sheet at {name}"
            );
        }
    }
    for (_, label) in MAP.bar_items() {
        assert!(rig.h.query_by_label(&format!("open {label}")).is_some());
    }
    assert_eq!(rig.overflow(), None, "sheet overflows at {name}");
    rig.shot(&format!("sheet-{name}"));

    rig.open("settings");
    assert_eq!(rig.h.state().tab, Tab::Settings);
    assert!(!rig.h.state().nav.sheet_open());
    assert!(rig.sees("SETTINGS"));
    assert_eq!(rig.overflow(), None, "settings overflows at {name}");
    rig.shot(&format!("settings-{name}"));

    rig.h.get_by_label("back").click();
    rig.frames(3);
    assert_eq!(rig.h.state().tab, Tab::Connect, "back at {name}");

    rig.open("codes");
    assert_eq!(rig.h.state().tab, Tab::Codes);
}

#[test]
fn the_phone_shell_has_a_bar_and_a_more_sheet() {
    phone_shell(PHONE, "phone");
}

#[test]
fn the_wider_phone_shell_has_a_bar_and_a_more_sheet() {
    phone_shell(WIDE_PHONE, "wide-phone");
}

#[test]
fn every_destination_is_reachable_on_a_phone() {
    let mut rig = Rig::new(PHONE);
    for (_, items) in MAP.groups.iter().map(|g| (g.label, g.items)) {
        for (tab, label) in items {
            if !MAP.on_bar(*tab) {
                rig.open("more");
            }
            rig.open(label);
            assert_eq!(rig.h.state().tab, *tab, "{label}");
            assert_eq!(rig.overflow(), None, "{label} overflows the phone");
        }
    }
}

#[test]
fn the_tablet_keeps_the_header_strip_and_no_bar() {
    let mut rig = Rig::new(TABLET);
    assert!(!vehiclebench_app::nav::narrow(TABLET.x));
    assert!(rig.sees("SETTINGS") && rig.sees("TUNING"));
    assert!(rig.h.query_by_label("open more").is_none());
    assert_eq!(rig.overflow(), None);
    rig.shot("shell-tablet");
}

#[test]
fn rotating_a_tablet_switches_the_shell_live() {
    let mut rig = Rig::new(TABLET);
    rig.h.state_mut().tab = Tab::Codes;
    rig.h.set_size(PHONE);
    rig.size = PHONE;
    rig.frames(4);
    assert!(rig.h.query_by_label("open more").is_some());
    assert_eq!(rig.h.state().tab, Tab::Codes);
    rig.h.set_size(TABLET);
    rig.size = TABLET;
    rig.frames(4);
    assert!(rig.h.query_by_label("open more").is_none());
    assert!(rig.sees("SETTINGS"));
    assert_eq!(rig.h.state().tab, Tab::Codes);
}
