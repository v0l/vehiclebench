#![cfg(unix)]

mod common;

use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use vehiclebench_app::tuning::{OpKind, Selection, index_of};
use vehiclebench_app::ui::tuning_view::View;
use vehiclebench_app::ui::{App, Saved, Tab};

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
        let mut app = App::new(Saved::default());
        app.dir = dir.path().to_path_buf();
        app.tab = Tab::Tuning;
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

    fn press(&mut self, label: &str) {
        self.h
            .query_all_by_label(label)
            .next()
            .unwrap_or_else(|| panic!("no {label:?} on\n{}", self.text()))
            .click_accesskit();
        self.frames(3);
    }

    fn op(&mut self, kind: OpKind) {
        self.h.state_mut().tuning.op = kind;
        self.frames(3);
    }

    fn type_into(&mut self, label: &str, text: &str) {
        let Some(node) = self.h.query_all_by_label(label).next() else {
            panic!("no {label:?} on\n{}", self.text());
        };
        node.focus();
        self.frames(1);
        self.h
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        self.frames(1);
        self.h.key_press(egui::Key::Backspace);
        self.frames(1);
        self.h.get_by_label(label).type_text(text);
        self.frames(3);
    }

    fn disabled(&self, label: &str) -> bool {
        self.h.get_by_label(label).accesskit_node().is_disabled()
    }

    fn texts(&self) -> Vec<(String, f32)> {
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
                        .right()
                        .min(c.clip_rect.right()),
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

    fn fuel(&self, x: usize, y: usize) -> f64 {
        let s = self.h.state().tuning.session.as_ref().unwrap();
        s.values("Fuel map").unwrap()[index_of(s.dims("Fuel map"), x, y, 0)]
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
    let mut rig = Rig::new(size);
    let t = rig.text();
    assert!(t.contains("PRACTICE ECU"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the empty tuning tab overflows {name}"
    );
    rig.shot(&format!("tuning-empty-{name}"));

    rig.press("practice ECU");
    assert!(rig.h.state().tuning.session.is_some(), "{}", rig.text());
    rig.type_into("search parameters", "ignition");
    let t = rig.text();
    assert!(t.contains("Ignition map"), "{t}");
    assert!(
        !t.contains("Wastegate duty"),
        "the search does not filter\n{t}"
    );
    assert_eq!(rig.overflow(), None, "the parameter tree overflows {name}");
    rig.shot(&format!("tuning-search-{name}"));
    rig.type_into("search parameters", "");
    rig.press("Fuel map");
    let t = rig.text().to_lowercase();
    for needle in ["fuel map", "modified", "stock", "load (%)", "rpm (1/min)"] {
        assert!(t.contains(needle), "missing {needle:?} on\n{t}");
    }

    let stock = rig.fuel(2, 1);
    rig.press("cell 3 2");
    assert_eq!(rig.h.state().tuning.sel, Selection::cell(2, 1, 0));
    rig.type_into("amount", "7.5");
    assert!(!rig.disabled("apply"), "{}", rig.text());
    rig.press("apply");
    assert_eq!(rig.fuel(2, 1), 7.5, "{}", rig.text());
    assert!(rig.text().contains("Fuel map: set to 7.5 on 1 cells"));
    rig.shot(&format!("tuning-edit-{name}"));

    rig.press("cell 1 1");
    rig.type_into("amount", "30");
    let t = rig.text();
    assert!(t.contains("refused, definition range"), "{t}");
    assert!(rig.disabled("apply"), "an out of limit edit can be applied");
    let before = rig.h.state().tuning.session.as_ref().unwrap().image.clone();
    rig.press("apply");
    assert_eq!(
        rig.h.state().tuning.session.as_ref().unwrap().image,
        before,
        "a refused edit changed the image"
    );
    rig.shot(&format!("tuning-refused-{name}"));

    rig.press("undo");
    assert_eq!(rig.fuel(2, 1), stock, "undo left the cell");
    assert!(rig.text().contains("undone: Fuel map: set to 7.5"));
    rig.press("redo");
    assert_eq!(rig.fuel(2, 1), 7.5);

    rig.press("row 6");
    assert_eq!(rig.h.state().tuning.sel.count(), 8);
    rig.type_into("amount", "19");
    assert!(rig.text().contains("allow Fuel map"), "{}", rig.text());
    rig.press("apply");
    assert_eq!(rig.fuel(7, 5), 19.0);

    rig.press("compare with stock");
    assert_eq!(rig.h.state().tuning.view, View::Compare);
    rig.press("compare Fuel map");
    let t = rig.text();
    assert!(t.contains("CHANGES AGAINST STOCK"), "{t}");
    assert!(t.contains("FUEL MAP, CHANGE PER CELL"), "{t}");
    assert!(t.contains(&format!("+{:.2}", 7.5 - stock)), "{t}");
    assert_eq!(rig.overflow(), None, "compare overflows {name}");
    rig.shot(&format!("tuning-compare-{name}"));

    rig.press("save tune");
    assert!(rig.h.state().tuning.save.is_some());
    assert!(
        rig.disabled("write tune file"),
        "save without the typed confirmation"
    );
    rig.shot(&format!("tuning-save-{name}"));
    rig.type_into("allow Fuel map", "allow Fuel map");
    assert!(!rig.disabled("write tune file"), "{}", rig.text());
    rig.press("write tune file");
    let tuning = &rig.h.state().tuning;
    assert!(tuning.save.is_none(), "{:?}", tuning.note);
    let saved = tuning.saved.clone().expect("a saved tune");
    let s = tuning.session.as_ref().unwrap();
    let image = std::fs::read(&saved.image).unwrap();
    calib::checksum::verify(&s.def, &image).unwrap();
    let record =
        calib::TuneRecord::from_toml(&std::fs::read_to_string(&saved.record).unwrap()).unwrap();
    assert_eq!(record.base_sha256, calib::sha256(&s.stock));
    assert_eq!(record.image_sha256, calib::sha256(&image));
    assert_eq!(record.confirmations, vec!["allow Fuel map".to_string()]);
    assert_eq!(record.changes[0].parameter, "Fuel map");
    assert_eq!(record.changes[0].cells.len(), 9);
    let t = rig.text();
    assert!(
        t.contains("2 checksum blocks corrected and verified"),
        "{t}"
    );
    assert_eq!(rig.overflow(), None, "the saved note overflows {name}");
    rig.shot(&format!("tuning-saved-{name}"));
}

#[test]
fn the_map_editor_journey_on_a_tablet() {
    journey(TABLET, "tablet");
}

#[test]
fn the_map_editor_journey_on_a_phone() {
    journey(PHONE, "phone");
}

#[test]
fn a_definition_and_an_image_open_from_files() {
    let mut rig = Rig::new(TABLET);
    let dir = rig.h.state().dir.clone();
    let def = calib::Definition::from_toml(vehiclebench_app::tuning::PRACTICE).unwrap();
    let mut image = vehiclebench_app::tuning::practice_image(&def);
    std::fs::write(
        dir.join("practice.toml"),
        vehiclebench_app::tuning::PRACTICE,
    )
    .unwrap();
    std::fs::write(dir.join("stock.bin"), &image).unwrap();
    image[..8].copy_from_slice(b"OTHERECU");
    std::fs::write(dir.join("other.bin"), &image).unwrap();
    let open = |rig: &mut Rig, key: &str, file: &str| {
        rig.press(key);
        assert!(rig.h.state().browsing(), "{}", rig.text());
        rig.type_into("path to a file or folder", file);
        rig.h.key_press(egui::Key::Enter);
        rig.frames(4);
        assert!(!rig.h.state().browsing(), "{}", rig.text());
    };
    open(&mut rig, "open definition", "practice.toml");
    assert!(rig.text().contains("now open the image"), "{}", rig.text());
    open(&mut rig, "open image", "other.bin");
    let t = rig.text();
    assert!(rig.h.state().tuning.session.is_none());
    assert!(t.contains("OTHERECU"), "{t}");
    open(&mut rig, "open image", "stock.bin");
    let t = rig.text();
    assert!(t.contains("opened stock.bin with practice.toml"), "{t}");
    let s = rig.h.state().tuning.session.as_ref().unwrap();
    assert_eq!(s.values("Rev limit").unwrap(), vec![6800.0]);
    rig.shot("tuning-opened-files-tablet");
}

#[test]
fn curves_scalars_and_3d_maps_show_stock_and_edits() {
    let mut rig = Rig::new(TABLET);
    rig.press("practice ECU");
    rig.press("Warm up enrichment");
    let t = rig.text();
    assert!(t.contains("CURVE"), "{t}");
    assert!(t.contains("coolant (C)"), "{t}");
    rig.press("cell 2 1");
    rig.type_into("amount", "-5");
    rig.op(OpKind::Add);
    rig.press("apply");
    let s = rig.h.state().tuning.session.as_ref().unwrap();
    assert_eq!(s.values("Warm up enrichment").unwrap()[1], 45.0);
    rig.shot("tuning-curve-tablet");

    rig.press("Rev limit");
    rig.op(OpKind::Set);
    rig.type_into("amount", "7400");
    assert!(rig.text().contains("allow Rev limit"), "{}", rig.text());
    rig.press("apply");
    let t = rig.text();
    assert!(t.contains("6800 1/min"), "{t}");
    assert!(t.contains("7400 1/min"), "{t}");
    rig.shot("tuning-scalar-tablet");

    rig.press("Boost target");
    rig.press("page sport");
    assert_eq!(rig.h.state().tuning.sel.z, 1);
    rig.press("select the whole map");
    assert_eq!(rig.h.state().tuning.sel.count(), 32);
    rig.op(OpKind::Smooth);
    rig.press("apply");
    let s = rig.h.state().tuning.session.as_ref().unwrap();
    let stock = s.stock_values("Boost target").unwrap();
    let now = s.values("Boost target").unwrap();
    assert_eq!(
        &now[..32],
        &stock[..32],
        "smoothing the sport page changed normal"
    );
    assert_ne!(&now[32..], &stock[32..]);
    rig.shot("tuning-3d-tablet");

    rig.press("Knock retard map");
    rig.press("select the whole map");
    rig.op(OpKind::Set);
    rig.type_into("amount", "0");
    rig.press("apply");
    rig.press("Lambda protection");
    rig.press("turn off");
    rig.press("save tune");
    let d = rig.h.state().tuning.save.as_ref().unwrap();
    let phrases: Vec<&str> = d.typed.iter().map(|(p, _)| p.as_str()).collect();
    for p in [
        "allow Rev limit",
        "disable Knock retard map",
        "disable Lambda protection",
    ] {
        assert!(phrases.contains(&p), "{phrases:?}");
    }
    assert!(rig.disabled("write tune file"));
    rig.shot("tuning-save-protection-tablet");
}
