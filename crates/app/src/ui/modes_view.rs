use egui::Ui;
use egui_bench::prelude::*;
use elm::{EcuReadiness, EcuTests, FreezeFrame};
use obd::{LEGACY_TEST_NOTE, LimitKind, Monitor, Reading};

use super::{App, ecu_name};
use crate::explain::Problem;

pub fn number(v: f64) -> String {
    let t = format!("{v:.3}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0".into() } else { t.into() }
}

fn reading_text(r: &Reading) -> String {
    let v = format!("{:.2}", r.value);
    let v = v.trim_end_matches('0').trim_end_matches('.');
    format!("{v} {}", r.unit)
}

fn monitor_rows(ui: &mut Ui, monitors: &[Monitor]) {
    for m in monitors.iter().filter(|m| m.supported) {
        let (text, tint) = if m.complete {
            ("complete", OK)
        } else {
            ("not complete", WARN)
        };
        Line::new().value(m.id.name()).size(12.0).hanging(
            ui,
            190.0_f32.min(ui.available_width() * 0.55),
            Line::new().value(text).size(12.0).tint(tint),
        );
    }
    let unsupported: Vec<&str> = monitors
        .iter()
        .filter(|m| !m.supported)
        .map(|m| m.id.name())
        .collect();
    if !unsupported.is_empty() {
        hint(ui, &format!("Not on this car: {}.", unsupported.join(", ")));
    }
}

fn pass_text(passed: bool) -> (&'static str, egui::Color32) {
    if passed {
        ("pass", OK)
    } else {
        ("FAIL", FAULT)
    }
}

impl App {
    pub(super) fn freeze_rows(ui: &mut Ui, f: &FreezeFrame) {
        ui.indent(("freeze", f.ecu, f.frame), |ui| {
            Line::new()
                .legend(&format!("freeze frame {}", f.frame))
                .show(ui);
            for r in &f.readings {
                Line::new().note(r.name).hanging(
                    ui,
                    200.0_f32.min(ui.available_width() * 0.6),
                    Line::new().value(reading_text(r)).size(12.0),
                );
            }
            for pid in &f.unread {
                hint(ui, &format!("PID {pid:02X}: no formula in this build"));
            }
        });
    }

    fn not_read(ui: &mut Ui, p: &Problem, details: bool) {
        Self::problem(ui, p, details);
    }

    pub(super) fn readiness_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "read the readiness monitors");
            return;
        }
        if ui
            .add(
                Key::new("read readiness")
                    .solid(READOUT)
                    .min_width(120.0)
                    .enabled(!self.readiness_busy),
            )
            .clicked()
        {
            self.read_readiness();
        }
        if self.readiness_busy {
            status(ui, true, "reading readiness monitors");
        }
        let Some(r) = self.readiness.clone() else {
            return;
        };
        let details = self.details;
        let list: Vec<EcuReadiness> = match r {
            Err(p) => return Self::not_read(ui, &p, details),
            Ok(l) => l,
        };
        for e in &list {
            let s = &e.status;
            let supported = s.monitors.iter().filter(|m| m.supported).count();
            let ready = supported - s.not_complete();
            let title = format!("{} ignition", s.ignition.name());
            section(ui, &ecu_name(&e.ecu), &title, |ui| {
                readouts(
                    ui,
                    &[
                        (
                            "MIL",
                            if s.mil { "on" } else { "off" }.to_string(),
                            if s.mil { FAULT } else { OK },
                        ),
                        ("stored codes", s.dtc_count.to_string(), VALUE),
                        (
                            "ready",
                            format!("{ready} of {supported}"),
                            if ready == supported { OK } else { WARN },
                        ),
                    ],
                );
                Line::new()
                    .legend("since codes were cleared, PID 01")
                    .show(ui);
                monitor_rows(ui, &s.monitors);
                if let Some(c) = &e.this_cycle {
                    Line::new().legend("this drive cycle, PID 41").show(ui);
                    monitor_rows(ui, c);
                }
            });
        }
        hint(
            ui,
            "A monitor that is not complete has not finished its self test since the codes were last cleared. Inspections often refuse a car with too many of them.",
        );
    }

    pub(super) fn tests_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "read the on-board test results");
            return;
        }
        if ui
            .add(
                Key::new("read tests")
                    .solid(READOUT)
                    .min_width(120.0)
                    .enabled(!self.tests_busy),
            )
            .clicked()
        {
            self.read_tests();
        }
        if self.tests_busy {
            status(ui, true, "reading on-board test results");
        }
        let Some(r) = self.tests.clone() else {
            return;
        };
        let details = self.details;
        let list: Vec<EcuTests> = match r {
            Err(p) => return Self::not_read(ui, &p, details),
            Ok(l) => l,
        };
        if list.is_empty() {
            status(ui, true, "no control unit reports mode 06 results");
            return;
        }
        for e in &list {
            let total = e.results.len() + e.legacy.len();
            let failed = e.results.iter().filter(|r| !r.passed()).count()
                + e.legacy.iter().filter(|l| !l.passed()).count();
            let title = format!("mode 06, {failed} of {total} outside their limits");
            section(ui, &ecu_name(&e.ecu), &title, |ui| {
                if total == 0 {
                    status(ui, true, "no results");
                }
                for r in &e.results {
                    let (verdict, tint) = pass_text(r.passed());
                    Line::new()
                        .legend(&format!("MID {:02X} TID {:02X}", r.mid, r.tid))
                        .gap(10.0)
                        .note(format!("{}, {}", r.monitor(), r.test()))
                        .wrapped(ui);
                    Line::new()
                        .measured(format!("{} {}", number(r.value), r.unit))
                        .size(13.0)
                        .gap(10.0)
                        .note(format!("min {} max {}", number(r.min), number(r.max)))
                        .gap(10.0)
                        .value(verdict)
                        .tint(tint)
                        .wrapped(ui);
                }
                for l in &e.legacy {
                    let (verdict, tint) = pass_text(l.passed());
                    let kind = match l.limit_kind {
                        LimitKind::Min => "min",
                        LimitKind::Max => "max",
                    };
                    Line::new()
                        .legend(&format!("TID {:02X} CID {:02X}", l.tid, l.cid))
                        .gap(10.0)
                        .measured(l.value.to_string())
                        .gap(10.0)
                        .note(format!("{kind} {}, raw", l.limit))
                        .gap(10.0)
                        .value(verdict)
                        .tint(tint)
                        .wrapped(ui);
                }
                if !e.legacy.is_empty() {
                    hint(ui, &format!("Note: {LEGACY_TEST_NOTE}."));
                }
            });
        }
        hint(
            ui,
            "Units and scaling come from the unit and scaling id each result carries. Test ids from 80 up are set by the maker and are shown by number only.",
        );
    }
}
