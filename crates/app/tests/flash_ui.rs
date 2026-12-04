#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use vehiclebench_app::target::Target;
use vehiclebench_app::ui::{App, FlashKind, Link, Saved, Tab};
use vehiclebench_app::worker::{FlashDone, Timing};

const TABLET: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new(size: egui::Vec2) -> Rig {
        let saved = Saved {
            target: Target::sim_network("flash"),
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
                start.elapsed() < Duration::from_secs(60),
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
        self.h.get_by_label(label).scroll_to_me();
        self.frames(12);
        self.h.get_by_label(label).click();
        self.frames(2);
    }

    fn disabled(&self, label: &str) -> bool {
        self.h.get_by_label(label).accesskit_node().is_disabled()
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

    fn connect(&mut self) {
        self.click("connect");
        self.until("the connect to finish", |a| {
            matches!(a.link, Link::Connected(_) | Link::Failed(_))
        });
        assert!(self.h.state().connected().is_some(), "{}", self.text());
        self.until("the first reads", |a| {
            a.codes.is_some() && !a.codes_busy && a.vehicle.is_some() && !a.vehicle_busy
        });
    }

    fn tab(&mut self, tab: Tab) {
        self.h.state_mut().tab = tab;
        self.frames(3);
    }

    fn finished(&mut self, what: &str) {
        self.until(what, |a| {
            a.flash.running.is_none() && a.flash.last.is_some()
        });
    }

    fn type_into(&mut self, label: &str, text: &str) {
        let field = self.h.get_by_label(label);
        field.focus();
        self.frames(1);
        self.h
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        self.frames(1);
        self.h.get_by_label(label).type_text(text);
        self.frames(2);
    }
}

fn make_tune(stock: &std::path::Path, backups: &std::path::Path, out: &std::path::Path) {
    let family = writes::Family::by_name("simflash").unwrap();
    let def = family.calibration().unwrap();
    let image = std::fs::read(stock).unwrap();
    let id = calib::EcuIdentity {
        hardware: "SIMFLASH-HW-0001".into(),
        software: "SIMFLASH-SW-0100".into(),
        vin: "SIMFLASH000000001".into(),
    };
    let (backup, kept) = calib::BackupStore::new(backups).load(&id).unwrap();
    assert_eq!(kept, image);
    let mut new = image.clone();
    calib::write(&def, &mut new, "Idle target", &[900.0]).unwrap();
    let record = calib::save_tune(
        &def,
        &calib::LimitSet::builtin(),
        &backup,
        &image,
        &mut new,
        &[],
    )
    .unwrap();
    std::fs::write(out, &new).unwrap();
    std::fs::write(writes::record_path(out), record.to_toml().unwrap()).unwrap();
}

fn journey(size: egui::Vec2, name: &str) {
    let mut rig = Rig::new(size);
    rig.connect();
    rig.tab(Tab::Flash);
    let t = rig.text();
    assert!(t.contains("4096 bytes at 00080000, blocks of 256"), "{t}");
    assert!(
        t.contains("Flashing this family: never verified on a real car."),
        "{t}"
    );
    assert!(
        t.contains("writes are off; turn on Allow writes to the car in settings"),
        "{t}"
    );
    assert!(
        t.contains("set the lowest battery voltage before a flash"),
        "{t}"
    );
    assert!(rig.disabled("flash the tune"));
    assert!(rig.disabled("restore the backup"));
    assert_eq!(rig.overflow(), None, "the flash tab overflows {name}");
    rig.shot(&format!("flash-tab-{name}"));

    rig.click("read the flash");
    rig.until("progress", |a| {
        a.flash.step.is_some() || a.flash.last.is_some()
    });
    rig.finished("the read");
    let t = rig.text();
    assert!(t.contains("SIMFLASH-HW-0001"), "{t}");
    assert!(t.contains("SIMFLASH000000001"), "{t}");
    assert!(t.contains("kept as the stock backup in"), "{t}");
    assert_eq!(rig.overflow(), None, "the read result overflows {name}");
    rig.shot(&format!("flash-read-{name}"));
    let Some((FlashKind::Read, FlashDone::Read(Ok(saved), _))) = &rig.h.state().flash.last else {
        panic!("{}", rig.text());
    };
    let stock = saved.image.clone();
    let backups = rig.h.state().backups_dir();
    let tune = stock.with_file_name("tune.bin");
    make_tune(&stock, &backups, &tune);

    rig.h.state_mut().set_allow_writes(true);
    rig.h.state_mut().flash.tune = tune.display().to_string();
    rig.frames(3);
    assert!(!rig.disabled("flash the tune"));
    rig.click("flash the tune");
    assert!(rig.h.state().flash.dialog.is_some(), "{}", rig.text());
    let t = rig.text();
    assert!(t.contains("Type 7E0 to confirm."), "{t}");
    assert!(t.contains("not set, the flash is refused"), "{t}");
    assert!(
        t.contains("Once the erase starts the write cannot be cancelled"),
        "{t}"
    );
    assert!(
        rig.disabled("flash"),
        "flash must wait for the typed address"
    );
    rig.type_into("control unit address to flash", "7E1");
    assert!(rig.text().contains("that is not 7E0"), "{}", rig.text());
    assert!(rig.disabled("flash"));
    rig.type_into("control unit address to flash", "7E0");
    assert!(!rig.disabled("flash"));
    assert_eq!(rig.overflow(), None, "the flash dialog overflows {name}");
    rig.shot(&format!("flash-dialog-{name}"));
    rig.click("flash");
    rig.finished("the refused flash");
    let t = rig.text();
    assert!(t.contains("no battery range is set for flashing"), "{t}");
    assert!(
        matches!(
            &rig.h.state().flash.last,
            Some((FlashKind::Write, FlashDone::Write(r))) if r.headline() == "not sent"
        ),
        "{t}"
    );

    rig.h.state_mut().flash.min_volts = Some(12.0);
    rig.frames(2);
    rig.click("flash the tune");
    rig.type_into("control unit address to flash", "7E0");
    rig.click("flash");
    rig.until("the erase", |a| {
        a.flash.cancel.locked() || a.flash.last.is_some()
    });
    if rig.h.state().flash.running.is_some() {
        rig.frames(2);
        let t = rig.text();
        assert!(t.contains(writes::CANCEL_REFUSED), "{t}");
        assert!(rig.disabled("cancel"));
        assert_eq!(rig.overflow(), None, "the progress card overflows {name}");
        rig.shot(&format!("flash-progress-{name}"));
        rig.h.state_mut().cancel_flash();
        rig.frames(2);
    }
    rig.finished("the flash");
    let t = rig.text();
    let Some((FlashKind::Write, FlashDone::Write(r))) = &rig.h.state().flash.last else {
        panic!("{t}");
    };
    assert!(r.done(), "{}", r.text());
    assert!(t.contains("confirmed the erase, every block"), "{t}");
    assert!(t.contains("confirmed check routine: 71 01 02 02 00"), "{t}");
    assert_eq!(rig.overflow(), None, "the flash result overflows {name}");
    rig.shot(&format!("flash-done-{name}"));
    assert_eq!(std::fs::read(&tune).unwrap()[0x10], 90);
}

#[test]
fn read_and_flash_from_the_flash_tab_on_a_tablet() {
    journey(TABLET, "tablet");
}

#[test]
fn read_and_flash_from_the_flash_tab_on_a_phone() {
    journey(PHONE, "phone");
}

#[test]
fn a_cancel_before_the_erase_leaves_the_control_unit_unchanged() {
    let mut rig = Rig::new(TABLET);
    rig.connect();
    rig.tab(Tab::Flash);
    rig.click("read the flash");
    rig.finished("the read");
    rig.h.state_mut().set_allow_writes(true);
    rig.h.state_mut().flash.min_volts = Some(12.0);
    rig.frames(2);
    rig.click("restore the backup");
    rig.type_into("control unit address to flash", "7E0");
    rig.h.state_mut().send_write();
    rig.h.state_mut().cancel_flash();
    rig.finished("the cancelled restore");
    let t = rig.text();
    assert!(
        t.contains("cancelled before anything was erased; the control unit is unchanged"),
        "{t}"
    );
}
