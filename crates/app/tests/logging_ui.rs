mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use datalog::{Limit, Threshold};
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
    dir: tempfile::TempDir,
}

impl Rig {
    fn new(size: egui::Vec2) -> Rig {
        let saved = Saved {
            target: Target::sim_network("pull"),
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
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(saved);
        app.dir = dir.path().to_path_buf();
        let h = common::with_shared_device(Harness::builder())
            .with_size(size)
            .with_pixels_per_point(1.0)
            .build_ui_state(|ui, app: &mut App| app.show(ui), app);
        let mut rig = Rig { h, size, dir };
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

    fn text(&self) -> String {
        self.texts()
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join("\n")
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

    fn overflow(&self) -> Option<(String, f32)> {
        self.texts()
            .into_iter()
            .filter(|(_, r)| r.width() > 0.0 && r.right() > self.size.x + 1.0)
            .map(|(t, r)| (t, r.right()))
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

fn limit(channel: &str, l: Limit, value: f64, window_ms: u64) -> Threshold {
    Threshold {
        channel: channel.into(),
        limit: l,
        value,
        window_ms,
    }
}

fn journey(size: egui::Vec2, name: &str) {
    let mut rig = Rig::new(size);
    rig.h.get_by_label("connect").click();
    rig.frames(2);
    rig.until("connect", 20, |a| {
        matches!(a.link, Link::Connected(_) | Link::Failed(_))
    });
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());

    rig.h.state_mut().tab = Tab::Logging;
    rig.frames(3);
    let t = rig.text();
    assert!(t.to_lowercase().contains("no limits are set"), "{t}");
    rig.h.get_by_label("sim pull").click();
    rig.frames(3);
    assert_eq!(rig.h.state().logging.profile.channels.len(), 11);
    assert!(rig.h.state().logging.profile.thresholds.is_empty());
    rig.shot(&format!("logging-profile-{name}"));

    rig.h.state_mut().logging.profile.thresholds = vec![
        limit("knock retard", Limit::Above, 1.0, 0),
        limit("lambda", Limit::Above, 1.05, 0),
        limit("fuel pressure", Limit::Drop, 50.0, 2000),
    ];
    rig.frames(3);
    assert!(
        rig.text().contains("knock retard: above 1"),
        "{}",
        rig.text()
    );
    rig.h.get_by_label("start log").click();
    rig.frames(2);
    assert!(rig.h.state().logging.running);
    rig.until("the second pull to end", 60, |a| {
        a.logging
            .log
            .as_ref()
            .is_some_and(|l| l.times_ms.last().copied().unwrap_or(0) >= 19000)
    });
    rig.h.get_by_label("stop log").click();
    rig.until("the log to stop", 10, |a| !a.logging.running);

    let (alerts, pulls, samples) = {
        let l = &rig.h.state().logging;
        let log = l.log.as_ref().unwrap();
        (log.crossings.len(), l.pulls(), log.len())
    };
    assert!(samples > 20, "{samples}");
    assert!(
        alerts >= 3,
        "{alerts}: {:?}",
        rig.h.state().logging.log.as_ref().unwrap().crossings
    );
    assert_eq!(pulls.len(), 2);
    assert_eq!(pulls[0].knock.len(), 1);
    rig.shot(&format!("logging-charts-{name}"));
    rig.shot(&format!("logging-pulls-{name}"));
    rig.h.get_by_label("export log csv").click();
    rig.frames(3);
    rig.shot(&format!("logging-export-{name}"));
    if let Some(o) = rig.overflow() {
        panic!("text runs off the screen: {o:?}");
    }

    let dir = rig.dir.path().to_path_buf();
    rig.h.state_mut().export_log_csv(&dir);
    let file = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("tuninglog-"))
        .expect("csv written");
    let csv = std::fs::read_to_string(file.path()).unwrap();
    assert!(csv.starts_with("time_ms,rpm (rpm)"), "{}", &csv[..80]);
    assert!(csv.contains("knock retard"), "alerts column");
    assert_eq!(csv.lines().count(), samples + 1);
}

#[test]
fn logging_journey_on_the_tablet() {
    journey(TABLET, "tablet");
}

#[test]
fn logging_journey_on_a_phone() {
    journey(PHONE, "phone");
}
