use std::time::{Duration, Instant};

use egui::{Align2, Sense, Stroke, Ui, vec2};
use egui_bench::prelude::*;

use super::App;
use crate::worker::{BatteryRead, Command};

const WIDE: f32 = 760.0;

fn fmt(v: Option<f64>, digits: usize, unit: &str) -> String {
    match v {
        Some(v) => format!("{v:.digits$} {unit}"),
        None => "not answered".to_string(),
    }
}

pub fn age_text(took: Duration, age: Duration) -> String {
    format!(
        "updated {} s ago, the read took {:.1} s",
        age.as_secs(),
        took.as_secs_f64()
    )
}

fn rows(ui: &mut Ui, items: &[(&str, String)], size: f32) {
    for (name, text) in items {
        Line::new().note(*name).hanging(
            ui,
            110.0_f32.min(ui.available_width() * 0.5),
            Line::new().value(text.as_str()).size(size),
        );
    }
}

impl App {
    pub fn battery_car(&self) -> Option<String> {
        if let Some(car) = &self.battery_pick {
            return Some(car.clone());
        }
        let vin = self.vehicle.as_ref()?.vin.as_ref().ok()?;
        battery::by_vin(vin).map(|p| p.vehicle.id)
    }

    pub fn read_battery(&mut self) {
        if self.connected().is_none() {
            return;
        }
        if let Some(car) = self.battery_car() {
            self.battery_busy = true;
            self.worker.send(Command::ReadBattery(car));
        }
    }

    pub(super) fn take_battery(&mut self, b: BatteryRead) {
        self.battery = Some(b);
        self.battery_busy = false;
        self.battery_at = Some(Instant::now());
    }

    fn battery_car_section(&mut self, ui: &mut Ui) {
        let profiles = battery::shipped();
        let auto = self
            .vehicle
            .as_ref()
            .and_then(|v| v.vin.as_ref().ok())
            .and_then(|vin| battery::by_vin(vin))
            .map(|p| p.vehicle.id);
        section(ui, "car", "pick the battery layout", |ui| {
            match (&auto, &self.battery_pick) {
                (Some(id), None) => note(ui, format!("The VIN matches the {id} profile."), LEGEND),
                (None, None) => note(
                    ui,
                    "Read the vehicle tab for the VIN, or pick a car here.",
                    LEGEND,
                ),
                _ => {}
            }
            ui.horizontal_wrapped(|ui| {
                for p in &profiles {
                    let on = self.battery_car().as_deref() == Some(p.vehicle.id.as_str());
                    if toggle(ui, &p.vehicle.name.to_lowercase(), on).clicked() {
                        self.battery_pick = Some(p.vehicle.id.clone());
                        self.battery = None;
                        self.battery_at = None;
                    }
                }
                let ready = self.battery_car().is_some() && !self.battery_busy;
                if ui
                    .add(
                        Key::new("read battery")
                            .solid(READOUT)
                            .min_width(120.0)
                            .enabled(ready),
                    )
                    .clicked()
                {
                    self.read_battery();
                }
            });
            if self.battery_busy {
                status(
                    ui,
                    true,
                    "reading the battery, the cells take a few seconds",
                );
            } else if let (Some(read), Some(at)) = (&self.battery, self.battery_at) {
                note(ui, age_text(read.took, at.elapsed()), LEGEND);
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
        });
    }

    pub(super) fn battery_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "read the battery");
            return;
        }
        self.battery_car_section(ui);
        let Some(read) = self.battery.clone() else {
            return;
        };
        let Some(profile) = battery::by_id(&read.car) else {
            return;
        };
        if !profile.vehicle.confirmed {
            note(
                ui,
                "This layout has not been checked on a real car yet. Treat the numbers as unverified.",
                WARN,
            );
        }
        let s = read.snapshot.summary();
        let wide = ui.available_width() >= WIDE;
        let charge = |ui: &mut Ui| {
            section(ui, "charge", &profile.vehicle.name, |ui| {
                rows(
                    ui,
                    &[
                        ("displayed", fmt(s.soc_display, 1, "%")),
                        ("real (BMS)", fmt(s.soc_real, 1, "%")),
                        ("health", fmt(s.soh, 1, "%")),
                    ],
                    14.0,
                );
            });
        };
        let pack = |ui: &mut Ui| {
            section(ui, "pack", "voltage, current and energy", |ui| {
                rows(
                    ui,
                    &[
                        ("voltage", fmt(s.pack_voltage, 1, "V")),
                        ("current", fmt(s.pack_current, 1, "A")),
                        ("power", fmt(s.power_kw, 1, "kW")),
                        ("charged", fmt(s.charged_kwh, 1, "kWh")),
                        ("discharged", fmt(s.discharged_kwh, 1, "kWh")),
                        ("odometer", fmt(s.odometer_km, 0, "km")),
                    ],
                    12.0,
                );
            });
        };
        let temps = |ui: &mut Ui| {
            section(ui, "temperatures", "battery pack, C", |ui| {
                if s.temperatures.is_empty() {
                    note(ui, "No temperatures answered.", LEGEND);
                }
                ui.horizontal_wrapped(|ui| {
                    for (n, v) in &s.temperatures {
                        Line::new()
                            .note(n.trim_start_matches("temp_"))
                            .value(format!("{v:.1}"))
                            .size(12.0)
                            .show(ui);
                    }
                });
            });
        };
        let cells = |ui: &mut Ui, height: f32| {
            section(ui, "cells", &format!("{} read", s.cell_count), |ui| {
                rows(
                    ui,
                    &[
                        ("min", fmt(s.cell_min, 3, "V")),
                        ("max", fmt(s.cell_max, 3, "V")),
                        ("spread", fmt(s.cell_spread.map(|v| v * 1000.0), 0, "mV")),
                    ],
                    12.0,
                );
                cell_chart(ui, &read.snapshot.cells, height);
            });
        };
        if wide {
            let total = ui.available_width();
            let left = 330.0_f32.min(total * 0.4);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(left);
                    charge(ui);
                    pack(ui);
                });
                ui.vertical(|ui| {
                    ui.set_width(total - left - 12.0);
                    cells(ui, 190.0);
                    temps(ui);
                });
            });
        } else {
            charge(ui);
            pack(ui);
            cells(ui, 140.0);
            temps(ui);
        }
        if !read.snapshot.failures.is_empty() {
            section(ui, "problems", "answers that did not decode", |ui| {
                for f in &read.snapshot.failures {
                    note(ui, f, WARN);
                }
            });
        }
    }
}

fn cell_chart(ui: &mut Ui, cells: &[Option<f64>], height: f32) {
    let seen: Vec<(usize, f64)> = cells
        .iter()
        .enumerate()
        .filter_map(|(i, v)| v.map(|v| (i, v)))
        .collect();
    if seen.is_empty() {
        note(ui, "No cell voltages answered by this profile.", LEGEND);
        return;
    }
    let lo = seen.iter().map(|c| c.1).fold(f64::MAX, f64::min);
    let hi = seen.iter().map(|c| c.1).fold(f64::MIN, f64::max);
    let floor = (lo - 0.05).max(0.0);
    let ceiling = hi + 0.02;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 0.0, CHASSIS);
    let slot = rect.width() / cells.len() as f32;
    let bar = (slot * 0.8).max(1.0);
    let span = (ceiling - floor).max(0.001);
    let top = rect.top() + 14.0;
    let plot = rect.bottom() - top;
    for (i, v) in &seen {
        let h = (((v - floor) / span) as f32 * plot).max(1.0);
        let x = rect.left() + slot * *i as f32 + (slot - bar) / 2.0;
        let tint = if (*v - lo).abs() < 1e-9 {
            WARN
        } else if (*v - hi).abs() < 1e-9 {
            READOUT
        } else {
            VALUE
        };
        p.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x, rect.bottom() - h),
                egui::pos2(x + bar, rect.bottom()),
            ),
            0.0,
            tint,
        );
    }
    let font = egui::FontId::monospace(10.0);
    p.text(
        rect.left_top() + vec2(2.0, 0.0),
        Align2::LEFT_TOP,
        format!("max {hi:.3} V"),
        font.clone(),
        READOUT,
    );
    p.text(
        rect.right_top() + vec2(-2.0, 0.0),
        Align2::RIGHT_TOP,
        format!("min {lo:.3} V"),
        font,
        WARN,
    );
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, LEGEND),
        egui::StrokeKind::Inside,
    );
}
