mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vehiclebench_app::target::Target;
use vehiclebench_app::ui::{App, Link, ModulesView, Saved, Tab};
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
        self.frames(3);
    }

    fn texts(&self) -> Vec<(String, egui::Rect)> {
        self.h
            .output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.galley
                        .rect
                        .translate(t.pos.to_vec2())
                        .intersect(c.clip_rect),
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
            .filter(|(_, r)| r.width() > 0.0 && r.right() > self.size.x + 1.0)
            .map(|(t, r)| (t, r.right()))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn tab(&mut self, tab: Tab) {
        self.h.state_mut().tab = tab;
        self.frames(3);
    }

    fn connect(&mut self) {
        self.h.get_by_label("connect").click();
        self.frames(2);
        self.until("connect", 20, |a| {
            matches!(a.link, Link::Connected(_) | Link::Failed(_))
        });
        assert!(self.h.state().connected().is_some(), "{}", self.text());
    }

    fn scan(&mut self) {
        self.tab(Tab::Modules);
        self.h.get_by_label("scan modules").click();
        self.frames(2);
        assert!(self.h.state().modules_busy);
        self.until("the module scan", 60, |a| {
            a.modules.is_some() && !a.modules_busy
        });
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

fn uds_only_car(size: egui::Vec2, name: &str) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/sim/uds-only.toml");
    let mut rig = Rig::new(path, size);
    rig.h.get_by_label("connect").click();
    rig.frames(2);
    rig.until("connect", 20, |a| {
        matches!(a.link, Link::Connected(_) | Link::Failed(_))
    });
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    rig.until("the module scan to run by itself", 60, |a| {
        a.modules.is_some() && !a.modules_busy
    });
    let scan = rig.h.state().modules.clone().unwrap();
    assert_eq!(scan.answered(), 2, "{:?}", scan.notes);
    rig.tab(Tab::Modules);
    let t = rig.text();
    assert!(t.contains("7E4"), "{t}");
    assert_eq!(rig.overflow(), None, "the module list overflows {name}");
    rig.shot(&format!("uds-only-modules-{name}"));
}

#[test]
fn a_car_that_ignores_the_functional_request_lists_its_modules_by_itself_on_a_tablet() {
    uds_only_car(TABLET, "tablet");
}

#[test]
fn a_car_that_ignores_the_functional_request_lists_its_modules_by_itself_on_a_phone() {
    uds_only_car(PHONE, "phone");
}

fn workshop(size: egui::Vec2, name: &str) {
    let mut rig = Rig::new("workshop", size);
    rig.connect();
    rig.scan();
    let scan = rig.h.state().modules.clone().unwrap();
    assert_eq!(scan.profile.as_deref(), Some("workshop-example"));
    assert_eq!(scan.answered(), 28);
    assert_eq!(scan.silent(), 2);
    let t = rig.text();
    for needle in [
        "ECM-Engine",
        "TCU-Automatic",
        "7E0 > 7E8",
        "WS-ENG-1001",
        "ANSWERED",
        "28",
    ] {
        assert!(t.contains(needle), "{needle} missing:\n{t}");
    }
    if size.x >= 1000.0 {
        assert!(t.contains("10.2.1"), "{t}");
    }
    assert_eq!(rig.overflow(), None, "the list overflows at {name}");
    rig.shot(&format!("modules-list-{name}"));

    rig.h.state_mut().modules_sort = modules::Sort::Faults;
    rig.frames(3);
    let order: Vec<String> = modules::sorted(&scan.modules, modules::Sort::Faults)
        .iter()
        .take(2)
        .map(|m| m.name.clone())
        .collect();
    assert_eq!(order[0], "ECM-Engine");
    rig.shot(&format!("modules-list-by-faults-{name}"));

    for _ in 0..20 {
        rig.h.get_by_label("scan again").scroll_down();
    }
    rig.frames(3);
    let t = rig.text();
    assert!(t.contains("sunroof") && t.contains("no answer"), "{t}");
    rig.shot(&format!("modules-list-end-{name}"));

    rig.h.state_mut().modules_view_kind = ModulesView::Map;
    rig.frames(3);
    for _ in 0..20 {
        rig.h.get_by_label("scan again").scroll_up();
    }
    rig.frames(3);
    let t = rig.text();
    for needle in ["DIAGNOSTIC", "CHASSIS", "chassis gateway", "BCM-Body"] {
        assert!(t.contains(needle), "{needle} missing on the map:\n{t}");
    }
    assert_eq!(rig.overflow(), None, "the map overflows at {name}");
    rig.shot(&format!("modules-map-{name}"));
    for _ in 0..30 {
        rig.h.get_by_label("scan again").scroll_down();
    }
    rig.frames(3);
    assert_eq!(rig.overflow(), None, "the map end overflows at {name}");
    rig.shot(&format!("modules-map-end-{name}"));
}

#[test]
fn the_module_list_and_map_of_thirty_modules_fit_a_tablet() {
    workshop(TABLET, "tablet");
}

#[test]
fn the_module_list_and_map_of_thirty_modules_fit_a_phone() {
    workshop(PHONE, "phone");
}

fn detail(size: egui::Vec2, name: &str) {
    let mut rig = Rig::new("petrol", size);
    rig.connect();
    rig.scan();
    rig.h.get_by_label("open 7E0").click();
    rig.frames(2);
    rig.until("the module detail", 20, |a| {
        a.module_detail.is_some() && !a.module_detail_busy
    });
    let t = rig.text();
    for needle in [
        "ECM-ENGINECONTROL AT 7E0 > 7E8",
        "SIM-SUPPLIER-A",
        "SIM-ENG-HW-03",
        "P0301",
        "status 2F",
    ] {
        assert!(t.contains(needle), "{needle} missing:\n{t}");
    }
    assert!(t.to_lowercase().contains("engine speed"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the module dialog overflows at {name}"
    );
    rig.shot(&format!("modules-detail-{name}"));
    rig.h.get_by_label("close").click();
    rig.frames(3);
    assert!(rig.h.state().module_open.is_none());
}

#[test]
fn tapping_a_module_shows_its_identity_codes_and_live_data_on_a_tablet() {
    detail(TABLET, "tablet");
}

#[test]
fn tapping_a_module_shows_its_identity_codes_and_live_data_on_a_phone() {
    detail(PHONE, "phone");
}

#[test]
fn the_scan_can_be_stopped_from_the_app() {
    let mut rig = Rig::new("car29", TABLET);
    rig.connect();
    rig.tab(Tab::Modules);
    rig.h.get_by_label("scan modules").click();
    rig.frames(2);
    rig.until("the sweep", 20, |a| {
        a.modules_progress
            .as_ref()
            .is_some_and(|p| p.stage == modules::Stage::Sweep && p.done > 3)
    });
    let t = rig.text();
    assert!(t.contains("address sweep"), "{t}");
    rig.shot("modules-progress-tablet");
    rig.h.get_by_label("stop scan").click();
    rig.frames(2);
    rig.until("the stop", 20, |a| !a.modules_busy);
    let scan = rig.h.state().modules.clone().unwrap();
    assert!(scan.cancelled);
    assert!(
        rig.text().contains("stopped before the end"),
        "{}",
        rig.text()
    );
    rig.h.get_by_label("scan again").click();
    rig.frames(2);
    rig.until("a second scan", 90, |a| {
        a.modules.as_ref().is_some_and(|s| !s.cancelled) && !a.modules_busy
    });
    assert_eq!(rig.h.state().modules.as_ref().unwrap().answered(), 3);
}

#[test]
fn fourteen_tabs_fit_the_header_on_the_tablet() {
    for (size, name) in [(TABLET, "tablet")] {
        let mut rig = Rig::new("petrol", size);
        rig.tab(Tab::Modules);
        let labels = [
            "CONNECT",
            "MODULES",
            "CODES",
            "READINESS",
            "TESTS",
            "LIVE DATA",
            "LOGGING",
            "BATTERY",
            "TUNING",
            "FLASH",
            "CODING",
            "EXPORT",
            "VEHICLE",
            "SETTINGS",
        ];
        let texts = rig.texts();
        let mut rows: Vec<i32> = Vec::new();
        for l in labels {
            let (_, r) = texts
                .iter()
                .find(|(t, _)| t == l)
                .unwrap_or_else(|| panic!("tab {l} missing at {name}"));
            assert!(
                r.left() >= 0.0 && r.right() <= size.x,
                "{l} cut off at {name}: {r:?}"
            );
            let y = r.top().round() as i32;
            if !rows.contains(&y) {
                rows.push(y);
            }
        }
        let most = if size.x >= 1000.0 { 1 } else { 3 };
        assert!(rows.len() <= most, "{name}: tabs in {} rows", rows.len());
        assert_eq!(rig.overflow(), None, "{name}");
        rig.shot(&format!("tabs-{name}"));
    }
}

#[test]
fn the_coding_network_scans_and_a_module_opens_in_the_coding_tab() {
    for (size, name) in [(TABLET, "tablet"), (PHONE, "phone")] {
        let mut rig = Rig::new("coding", size);
        rig.connect();
        rig.scan();
        let t = rig.text();
        assert!(t.contains("ENGINE-SIM"), "{t}");
        assert!(t.contains("BODY-SIM"), "{t}");
        rig.h.get_by_label("open 7E2").click();
        rig.frames(2);
        rig.until("the module detail", 20, |a| {
            a.module_detail.is_some() && !a.module_detail_busy
        });
        let t = rig.text();
        for needle in [
            "SIMSUPPLIER",
            "SIM-BCM-HW-01",
            "SIM-BCM-0001",
            "0300",
            "body and lights has 4 settings",
        ] {
            assert!(t.contains(needle), "{needle} missing at {name}:\n{t}");
        }
        assert_eq!(
            rig.overflow(),
            None,
            "the module dialog overflows at {name}"
        );
        rig.shot(&format!("modules-coding-link-{name}"));
        rig.h.get_by_label("open in coding").click();
        rig.frames(3);
        let a = rig.h.state();
        assert_eq!(a.tab, Tab::Coding);
        assert!(a.module_open.is_none());
        assert_eq!(a.coding.module().unwrap().name, "sim-body");
    }
}

#[test]
fn the_module_list_exports_csv_and_a_job_sheet() {
    let mut rig = Rig::new("ev", TABLET);
    rig.connect();
    rig.scan();
    let dir = std::env::temp_dir().join(format!("vehiclebench-modules-app-{}", std::process::id()));
    rig.h.state_mut().export_modules(&dir);
    rig.frames(3);
    let (csv, report) = match rig.h.state().modules_note.clone().unwrap() {
        Ok(p) => p,
        Err(e) => panic!("{e}"),
    };
    let csv = std::fs::read_to_string(csv).unwrap();
    assert_eq!(csv.lines().count(), 6, "{csv}");
    let report = std::fs::read_to_string(report).unwrap();
    assert!(report.contains("| VIN | SIMEVCAR000000001 |"), "{report}");
    assert!(report.contains("ELM327 v2.1 on simulator"), "{report}");
    assert!(rig.text().contains("saved "), "{}", rig.text());
}
