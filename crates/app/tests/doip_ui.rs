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
    fn new(address: &str, size: egui::Vec2) -> Rig {
        let saved = Saved {
            target: Target {
                kind: Kind::Doip,
                doip: address.into(),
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

    fn until(&mut self, what: &str, secs: u64, mut done: impl FnMut(&App) -> bool) {
        let start = Instant::now();
        while !done(self.h.state()) {
            assert!(
                start.elapsed() < Duration::from_secs(secs),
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
    assert!(t.contains("DoIP Ethernet"), "{t}");
    assert!(t.contains("gateway IP, empty to find the car"), "{t}");
    assert!(t.contains("FIND VEHICLES"), "{t}");
    assert!(t.contains("0E80"), "{t}");
    assert_eq!(rig.overflow(), None, "the DoIP form overflows {name}");
    rig.shot(&format!("doip-connect-form-{name}"));
    rig.h.get_by_label("simulator").click();
    rig.frames(3);
    assert_eq!(rig.h.state().target.doip, "sim:workshop");
    assert!(rig.text().contains("sim:workshop"), "{}", rig.text());
    rig.h.get_by_label("connect").click();
    rig.frames(2);
    rig.until("the connect to finish", 20, |a| {
        matches!(a.link, Link::Connected(_) | Link::Failed(_))
    });
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    let t = rig.text();
    assert!(t.contains("DoIP gateway"), "{t}");
    assert!(t.contains("ISO 13400 DoIP over Ethernet"), "{t}");
    assert!(
        t.contains("routing active for tester 0E80 on gateway 1000"),
        "{t}"
    );
    assert!(!t.contains("XTOOL"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the DoIP adapter card overflows {name}"
    );
    rig.shot(&format!("doip-connected-{name}"));
    rig.h.state_mut().tab = Tab::Modules;
    rig.frames(3);
    rig.h.get_by_label("scan modules").click();
    rig.frames(2);
    rig.until("the module scan", 90, |a| {
        a.modules.is_some() && !a.modules_busy
    });
    let scan = rig.h.state().modules.clone().unwrap();
    let answered = scan.modules.iter().filter(|m| m.answered()).count();
    assert_eq!(answered, 28, "{:#?}", scan.notes);
    assert!(scan.modules.iter().any(|m| m.request.hex() == "DoIP 0730"));
    let t = rig.text();
    assert!(t.contains("DoIP 07E0") || t.contains("ECM-Engine"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the DoIP module list overflows {name}"
    );
    rig.shot(&format!("doip-modules-{name}"));
    rig.h.state_mut().tab = Tab::Connect;
    rig.frames(3);
    rig.h.get_by_label("disconnect").click();
    rig.frames(2);
    rig.until("disconnect", 20, |a| matches!(a.link, Link::Idle));
}

#[test]
fn doip_connects_and_scans_modules_on_a_tablet() {
    journey(DESKTOP, "desktop");
}

#[test]
fn doip_connects_and_scans_modules_on_a_phone() {
    journey(PHONE, "phone");
}

#[test]
fn a_refused_doip_activation_fails_with_its_code() {
    let sim = doip_sim::start_network(
        "petrol",
        doip_sim::Config {
            faults: doip_sim::Faults {
                refuse_activation: Some(0x00),
                ..doip_sim::Faults::default()
            },
            ..doip_sim::Config::default()
        },
    )
    .unwrap();
    let mut rig = Rig::new(&sim.tcp_addr().to_string(), DESKTOP);
    rig.h.get_by_label("connect").click();
    rig.frames(2);
    rig.until("the connect to fail", 20, |a| {
        matches!(a.link, Link::Failed(_))
    });
    let t = rig.text();
    assert!(t.contains("code 00"), "{t}");
    sim.stop();
}

#[test]
fn a_bad_tester_address_is_named_before_connecting() {
    let mut rig = Rig::new("sim:petrol", PHONE);
    rig.h.state_mut().target.doip_tester = "1234".into();
    rig.frames(3);
    assert!(rig.text().contains("0E00 to 0FFF"), "{}", rig.text());
}
