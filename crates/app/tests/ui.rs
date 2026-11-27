use std::path::PathBuf;
use std::time::{Duration, Instant};

use diagbench_app::target::Target;
use diagbench_app::ui::{App, Link, Saved, Tab};
use diagbench_app::worker::Timing;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

const DESKTOP: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

fn fast() -> Timing {
    Timing {
        answer_ms: 1000,
        search_ms: 3000,
        live_ms: 30,
        ble_scan_s: 1,
    }
}

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
    slowest: Duration,
}

impl Rig {
    fn new(profile: &str, timing: Timing, size: egui::Vec2) -> Rig {
        let saved = Saved {
            target: Target::sim(profile),
            timing,
            live: Vec::new(),
        };
        let h = Harness::builder()
            .with_size(size)
            .with_pixels_per_point(1.0)
            .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(saved));
        let mut rig = Rig {
            h,
            size,
            slowest: Duration::ZERO,
        };
        rig.frames(3);
        rig
    }

    fn frame(&mut self) {
        let start = Instant::now();
        self.h.step();
        self.slowest = self.slowest.max(start.elapsed());
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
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
            self.frame();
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

    fn sees(&self, needle: &str) -> bool {
        self.text().contains(needle)
    }

    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.frames(2);
    }

    fn tab(&mut self, tab: Tab) {
        self.h.state_mut().tab = tab;
        self.frames(3);
    }

    fn connect(&mut self) {
        self.click("connect");
        self.until("the connect to finish", |a| {
            matches!(a.link, Link::Connected(_) | Link::Failed(_))
        });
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

fn connected(profile: &str, size: egui::Vec2) -> Rig {
    let mut rig = Rig::new(profile, fast(), size);
    rig.connect();
    assert!(
        rig.h.state().connected().is_some(),
        "connect failed:\n{}",
        rig.text()
    );
    rig
}

#[test]
fn connect_to_the_simulator_shows_the_adapter() {
    let mut rig = connected("genuine", DESKTOP);
    assert!(rig.sees("ELM327 v2.1"), "{}", rig.text());
    assert!(rig.sees("No sign of a clone was found"), "{}", rig.text());
    assert!(rig.sees("ISO 15765-4 (CAN 11/500)"), "{}", rig.text());
    assert!(rig.sees("12.6V"), "{}", rig.text());
    rig.shot("connect-desktop");
}

#[test]
fn codes_show_stored_pending_and_permanent_with_their_meaning() {
    let mut rig = connected("genuine", DESKTOP);
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    let t = rig.text();
    for code in ["P0133", "P0420", "P0300"] {
        assert!(t.contains(code), "{code} missing:\n{t}");
    }
    assert!(
        t.contains("powertrain, standard code: fuel and air metering"),
        "{t}"
    );
    assert!(
        t.contains("powertrain, standard code: ignition system or misfire"),
        "{t}"
    );
    assert_eq!(t.matches("P0420").count(), 2, "{t}");
    assert!(t.contains("writes come later"), "{t}");
    let clear = rig.h.get_by_label("clear codes");
    assert!(
        clear.accesskit_node().is_disabled(),
        "clear must be disabled"
    );
    rig.shot("codes-desktop");
}

#[test]
fn live_data_values_change_and_draw_a_chart() {
    let mut rig = connected("genuine", DESKTOP);
    rig.tab(Tab::Live);
    assert!(rig.sees("press start to read"), "{}", rig.text());
    rig.click("start");
    assert!(rig.h.state().live.running);
    rig.until("engine speed to change", |a| {
        a.live
            .history
            .get(&0x0C)
            .is_some_and(|h| h.len() >= 4 && h.iter().any(|v| *v != h[0]))
    });
    let first = rig.h.state().live.history[&0x0C][0];
    assert!(first >= 1726.0, "{first}");
    let t = rig.text();
    assert!(t.contains("RPM") || t.contains("rpm"), "{t}");
    assert!(t.contains("km/h") || t.contains("KM/H"), "{t}");
    rig.shot("live-desktop");
    rig.click("stop");
    rig.until("live to stop", |a| !a.live.running);
    assert!(
        rig.slowest < Duration::from_millis(500),
        "a frame took {:?}",
        rig.slowest
    );
}

#[test]
fn clone_profile_shows_the_clone_warning() {
    let mut rig = connected("clone", DESKTOP);
    let t = rig.text();
    assert!(t.contains("This adapter is probably a clone"), "{t}");
    assert!(t.contains("refuses AT@1"), "{t}");
    assert!(t.contains("refuses ATCTM1"), "{t}");
    assert!(t.contains("cut a long answer short"), "{t}");
    assert!(
        t.contains("CLONE ADAPTER") || t.contains("clone adapter"),
        "{t}"
    );
    rig.shot("clone-desktop");
}

#[test]
fn slow_profile_shows_a_timeout_without_freezing() {
    let timing = Timing {
        answer_ms: 100,
        search_ms: 3000,
        live_ms: 30,
        ble_scan_s: 1,
    };
    let mut rig = Rig::new("slow", timing, DESKTOP);
    rig.click("connect");
    assert!(matches!(rig.h.state().link, Link::Connecting(_)));
    let start = Instant::now();
    let mut frames_while_busy = 0;
    while matches!(rig.h.state().link, Link::Connecting(_))
        || rig.h.state().supported_problem.is_none()
    {
        assert!(start.elapsed() < Duration::from_secs(20), "{}", rig.text());
        rig.frame();
        frames_while_busy += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.frames(2);
    assert!(
        frames_while_busy > 20,
        "only {frames_while_busy} frames ran while connecting"
    );
    assert!(
        rig.slowest < Duration::from_millis(250),
        "a frame took {:?}",
        rig.slowest
    );
    let t = rig.text();
    assert!(t.contains("No answer to 0100 within 100 ms"), "{t}");
    assert!(t.contains("raise the answer timeout in settings"), "{t}");
    rig.shot("slow-desktop");
}

#[test]
fn unknown_device_gives_a_plain_message() {
    let mut rig = Rig::new("unknown", fast(), DESKTOP);
    rig.connect();
    let t = rig.text();
    assert!(t.contains("does not answer like an ELM327"), "{t}");
    assert!(t.contains("ATZ"), "{t}");
}

#[test]
fn vehicle_shows_vin_calibration_ids_and_cvns() {
    let mut rig = connected("genuine", DESKTOP);
    rig.tab(Tab::Vehicle);
    rig.until("vehicle info", |a| a.vehicle.is_some() && !a.vehicle_busy);
    let t = rig.text();
    assert!(t.contains("1D4GP00R55B123456"), "{t}");
    assert!(t.contains("SIMCAL0001") && t.contains("SIMCAL0002"), "{t}");
    assert!(t.contains("1234ABCD") && t.contains("0F1E2D3C"), "{t}");
    assert!(t.contains("Maker unknown"), "{t}");
    rig.shot("vehicle-desktop");
}

#[test]
fn settings_page_shows_timeouts_and_writes_off() {
    let mut rig = Rig::new("genuine", fast(), DESKTOP);
    rig.tab(Tab::Settings);
    let t = rig.text();
    assert!(
        t.contains("ANSWER TIMEOUT") || t.contains("answer timeout"),
        "{t}"
    );
    assert!(t.contains("never writes to the car"), "{t}");
    rig.shot("settings-desktop");
}

#[test]
fn settings_show_a_saved_value_that_is_not_in_the_list() {
    let mut rig = Rig::new("genuine", fast(), PHONE);
    rig.tab(Tab::Settings);
    let t = rig.text();
    assert!(t.contains("3000 ms"), "{t}");
    assert!(t.contains("30 ms"), "{t}");
    assert!(t.contains("1 s"), "{t}");
}

#[test]
fn every_view_fits_a_phone() {
    let mut rig = connected("clone", PHONE);
    for (tab, name) in [
        (Tab::Connect, "connect"),
        (Tab::Codes, "codes"),
        (Tab::Live, "live"),
        (Tab::Vehicle, "vehicle"),
        (Tab::Settings, "settings"),
    ] {
        rig.tab(tab);
        if tab == Tab::Codes {
            rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
        }
        if tab == Tab::Vehicle {
            rig.until("vehicle", |a| a.vehicle.is_some() && !a.vehicle_busy);
            assert!(
                rig.sees("clones often cut long answers short"),
                "{}",
                rig.text()
            );
        }
        if tab == Tab::Live {
            rig.click("start");
            rig.until("two readings", |a| {
                a.live.history.get(&0x0C).is_some_and(|h| h.len() >= 3)
            });
        }
        assert_eq!(rig.overflow(), None, "{name} overflows the phone width");
        rig.shot(&format!("{name}-phone"));
        if tab == Tab::Live {
            rig.click("stop");
        }
    }
}
