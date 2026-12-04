mod common;

use std::cell::Cell;

use datalog::{Limit, Threshold};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vehiclebench_app::ui::{App, Saved, Tab};

thread_local! {
    static BEEPS: Cell<usize> = const { Cell::new(0) };
}

fn beeps() -> usize {
    BEEPS.with(Cell::get)
}

fn recording_player(_: u32, _: u32) -> bool {
    BEEPS.with(|b| b.set(b.get() + 1));
    true
}

fn crossing_row(app: &mut App) {
    let channel = app.logging.profile.channels[0].name.clone();
    app.logging.profile.thresholds = vec![Threshold {
        channel,
        limit: Limit::Above,
        value: -1.0e9,
        window_ms: 0,
    }];
    app.logging.start();
    let width = app.logging.profile.channels.len();
    app.logging.take_row(0, vec![Some(1.0); width]);
}

fn rig(size: egui::Vec2, saved: Saved) -> Harness<'static, App> {
    let app = App::new(saved);
    let mut h = common::with_shared_device(Harness::builder())
        .with_size(size)
        .with_pixels_per_point(1.0)
        .build_ui_state(|ui, app: &mut App| app.show(ui), app);
    h.state_mut().tab = Tab::Logging;
    for _ in 0..3 {
        h.step();
    }
    h
}

fn switch_journey(size: egui::Vec2) {
    datalog::set_tone_player(recording_player);
    let mut h = rig(size, Saved::default());
    assert!(h.state().logging.audible);
    assert!(h.state().saved().alert_sounds);
    h.get_by_label("play alert sounds");

    let before = beeps();
    crossing_row(h.state_mut());
    assert!(beeps() > before);

    h.state_mut().logging.running = false;
    for _ in 0..3 {
        h.step();
    }
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "play alert sounds")
        .scroll_to_me();
    for _ in 0..40 {
        let at = h
            .get_by_role_and_label(egui::accesskit::Role::CheckBox, "play alert sounds")
            .rect();
        if at.max.y < size.y {
            break;
        }
        h.get_by_label("start log").scroll_down();
        h.step();
        h.step();
    }
    let at = h
        .get_by_role_and_label(egui::accesskit::Role::CheckBox, "play alert sounds")
        .rect();
    assert!(at.max.y < size.y, "{at:?}");
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "play alert sounds")
        .click();
    for _ in 0..3 {
        h.step();
    }
    assert!(!h.state().logging.audible);
    assert!(!h.state().saved().alert_sounds);

    let before = beeps();
    crossing_row(h.state_mut());
    assert_eq!(beeps(), before);
}

#[test]
fn the_alert_switch_gates_the_beep_on_the_tablet() {
    switch_journey(egui::vec2(1280.0, 800.0));
}

#[test]
fn the_alert_switch_gates_the_beep_on_a_phone() {
    switch_journey(egui::vec2(390.0, 844.0));
}

#[test]
fn a_saved_off_switch_is_remembered() {
    let saved = Saved {
        alert_sounds: false,
        ..Saved::default()
    };
    let text = toml::to_string(&saved).unwrap();
    let back: Saved = toml::from_str(&text).unwrap();
    assert!(!back.alert_sounds);
    assert!(!App::new(back).logging.audible);
    let old: Saved = toml::from_str("scrub = true").unwrap();
    assert!(old.alert_sounds);
}
