use std::time::SystemTime;

use datalog::{Limit, Log, Profile, Pull, Source, Threshold, find_pulls};
use egui::{Align2, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use egui_bench::prelude::*;

use super::{App, Pick};
use crate::export::file_stamp;
use crate::worker::Command;

const WIDE: f32 = 760.0;
const CHART_H: f32 = 104.0;
const MAX_ROWS: usize = 40000;

pub struct Logging {
    pub profile: Profile,
    pub profile_name: String,
    pub log: Option<Log>,
    pub running: bool,
    pub audible: bool,
    pub alerts_sounded: usize,
    pub pending: PendingThreshold,
    pub note: Option<Result<String, String>>,
}

pub struct PendingThreshold {
    pub channel: usize,
    pub limit: Limit,
    pub value: String,
    pub window: String,
}

impl Default for Logging {
    fn default() -> Self {
        let name = datalog::SHIPPED[0].name;
        Logging {
            profile: datalog::shipped(name).expect("shipped profile parses"),
            profile_name: name.to_string(),
            log: None,
            running: false,
            audible: false,
            alerts_sounded: 0,
            pending: PendingThreshold {
                channel: 0,
                limit: Limit::Above,
                value: String::new(),
                window: "1000".into(),
            },
            note: None,
        }
    }
}

impl Logging {
    pub fn choose(&mut self, name: &str) {
        if let Some(p) = datalog::shipped(name) {
            self.profile = p;
            self.profile_name = name.to_string();
            self.pending.channel = 0;
        }
    }

    pub fn import(&mut self, path: &std::path::Path) {
        let loaded = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))
            .and_then(|t| Profile::parse(&t).map_err(|e| e.to_string()));
        match loaded {
            Ok(p) => {
                self.profile_name = p.name.clone();
                self.profile = p;
                self.pending.channel = 0;
                self.note = Some(Ok(format!("loaded {}", path.display())));
            }
            Err(e) => self.note = Some(Err(e)),
        }
    }

    pub fn add_threshold(&mut self) -> Result<(), String> {
        let value: f64 = self
            .pending
            .value
            .trim()
            .parse()
            .map_err(|_| "the threshold value is not a number".to_string())?;
        let window_ms: u64 = self.pending.window.trim().parse().unwrap_or(1000);
        let channel = self
            .profile
            .channels
            .get(self.pending.channel)
            .ok_or("pick a channel")?
            .name
            .clone();
        if self.pending.limit == Limit::Drop && value <= 0.0 {
            return Err("a drop needs an amount above 0".into());
        }
        let t = Threshold {
            channel,
            limit: self.pending.limit,
            value,
            window_ms,
        };
        self.profile
            .check_threshold(&t)
            .map_err(|e| e.to_string())?;
        self.profile.thresholds.push(t);
        self.pending.value.clear();
        Ok(())
    }

    pub fn start(&mut self) {
        self.log = Some(Log::new(&self.profile));
        self.running = true;
        self.alerts_sounded = 0;
    }

    pub fn take_row(&mut self, t_ms: u64, values: Vec<Option<f64>>) {
        let Some(log) = self.log.as_mut() else {
            return;
        };
        if log.len() >= MAX_ROWS {
            return;
        }
        let found = log.push(t_ms, values);
        if !found.is_empty() && self.audible {
            self.alerts_sounded += found.len();
            sound_alert();
        }
    }

    pub fn pulls(&self) -> Vec<Pull> {
        self.log
            .as_ref()
            .map(|l| find_pulls(l, &self.profile.pulls))
            .unwrap_or_default()
    }
}

#[cfg(windows)]
fn sound_alert() {
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::Beep(1200, 150) };
}

#[cfg(not(windows))]
fn sound_alert() {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = out.write_all(b"\x07");
    let _ = out.flush();
}

fn number(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn seconds(ms: u64) -> String {
    format!("{:.1} s", ms as f64 / 1000.0)
}

fn limit_text(t: &Threshold) -> String {
    match t.limit {
        Limit::Drop => format!(
            "{}: drop of {} within {} ms",
            t.channel,
            number(t.value),
            t.window_ms
        ),
        l => format!("{}: {} {}", t.channel, l.word(), number(t.value)),
    }
}

struct Chart<'a> {
    name: &'a str,
    unit: &'a str,
    values: &'a [Option<f64>],
    times: &'a [u64],
    crossings: Vec<usize>,
    pulls: &'a [Pull],
}

impl Chart<'_> {
    fn show(self, ui: &mut Ui, width: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, CHART_H), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, WELL);
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, ETCH), StrokeKind::Inside);
        let inner = Rect::from_min_max(rect.min + vec2(44.0, 24.0), rect.max - vec2(8.0, 6.0));
        let seen: Vec<f64> = self.values.iter().flatten().copied().collect();
        let head = match seen.last() {
            Some(v) => format!("{}  {} {}", self.name, number(*v), self.unit),
            None => self.name.to_string(),
        };
        p.text(
            rect.left_top() + vec2(6.0, 3.0),
            Align2::LEFT_TOP,
            head,
            figure(11.0),
            VALUE,
        );
        if seen.len() < 2 || self.times.len() < 2 {
            return;
        }
        let lo = seen.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = seen.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let pad = ((hi - lo) * 0.08).max(0.5);
        let (lo, hi) = (lo - pad, hi + pad);
        let t0 = self.times[0] as f64;
        let span = (self.times[self.times.len() - 1] as f64 - t0).max(1.0);
        let px = |t: u64| inner.left() + inner.width() * ((t as f64 - t0) / span) as f32;
        let py = |v: f64| inner.bottom() - inner.height() * ((v - lo) / (hi - lo)) as f32;
        for pull in self.pulls {
            let band = Rect::from_min_max(
                Pos2::new(px(pull.start_ms), inner.top()),
                Pos2::new(px(pull.end_ms).max(px(pull.start_ms) + 1.0), inner.bottom()),
            );
            p.rect_filled(band, 0.0, TRACE.gamma_multiply(0.14));
        }
        for frac in [0.0, 1.0] {
            let v = lo + (hi - lo) * frac;
            p.text(
                Pos2::new(inner.left() - 4.0, py(v)),
                Align2::RIGHT_CENTER,
                number(v),
                figure(9.5),
                LEGEND,
            );
        }
        let mut run: Vec<Pos2> = Vec::new();
        for (i, v) in self.values.iter().enumerate() {
            match v {
                Some(v) => run.push(Pos2::new(px(self.times[i]), py(*v))),
                None => {
                    if run.len() > 1 {
                        p.add(egui::Shape::line(
                            std::mem::take(&mut run),
                            Stroke::new(1.5, READOUT),
                        ));
                    }
                    run.clear();
                }
            }
        }
        if run.len() > 1 {
            p.add(egui::Shape::line(run, Stroke::new(1.5, READOUT)));
        }
        for i in self.crossings {
            let x = px(self.times[i]);
            p.line_segment(
                [Pos2::new(x, inner.top()), Pos2::new(x, inner.bottom())],
                Stroke::new(1.5, FAULT),
            );
        }
    }
}

impl App {
    pub fn start_logging(&mut self) {
        if self.connected().is_none() || self.logging.running {
            return;
        }
        self.logging.start();
        self.worker
            .send(Command::StartLog(Box::new(self.logging.profile.clone())));
    }

    pub fn stop_logging(&mut self) {
        self.logging.running = false;
        self.worker.send(Command::StopLog);
    }

    pub fn export_log_csv(&mut self, dir: &std::path::Path) {
        let Some(log) = &self.logging.log else {
            return;
        };
        let path = dir.join(format!("tuninglog-{}.csv", file_stamp(SystemTime::now())));
        let result = std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(&path, log.csv()))
            .map(|_| format!("saved {}", path.display()))
            .map_err(|e| format!("could not write {}: {e}", path.display()));
        self.logging.note = Some(result);
    }

    pub(super) fn logging_view(&mut self, ui: &mut Ui) {
        if self.logging.log.is_some() {
            self.logging_run_section(ui);
            self.logging_charts(ui);
            self.logging_pulls(ui);
            self.logging_profile_section(ui);
            self.logging_threshold_section(ui);
            return;
        }
        self.logging_profile_section(ui);
        self.logging_threshold_section(ui);
        if self.connected().is_none() {
            self.not_connected(ui, "log data");
            return;
        }
        self.logging_run_section(ui);
    }

    fn logging_profile_section(&mut self, ui: &mut Ui) {
        section(ui, "logging profile", "what to sample and how fast", |ui| {
            let running = self.logging.running;
            ui.horizontal_wrapped(|ui| {
                for s in datalog::SHIPPED {
                    let on = self.logging.profile_name
                        == datalog::shipped(s.name).map_or(String::new(), |p| p.name);
                    let label = s.name.replace('-', " ");
                    let r = toggle(ui, &label, on);
                    let shown = label.clone();
                    r.widget_info(move || {
                        egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &shown)
                    });
                    if r.clicked() && !on && !running {
                        self.logging.choose(s.name);
                    }
                }
                if ui
                    .add(Key::new("import profile").outline(VALUE).enabled(!running))
                    .clicked()
                {
                    self.browser = Some((
                        Pick::LogProfile,
                        Browser::new("import a logging profile", self.dir.clone())
                            .suffixes(&["toml"]),
                    ));
                }
            });
            let p = &self.logging.profile;
            note(
                ui,
                format!(
                    "{}. {} channels every {} ms over {}.",
                    p.name,
                    p.channels.len(),
                    p.rate_ms,
                    p.link.name()
                ),
                LEGEND,
            );
            let names: Vec<String> = p
                .channels
                .iter()
                .map(|c| match c.source {
                    Source::Pid(id) => format!("{} (PID {id:02X})", c.name),
                    Source::Did { id, .. } => format!("{} (DID {id:04X})", c.name),
                })
                .collect();
            hint(ui, &names.join(", "));
        });
    }

    fn logging_threshold_section(&mut self, ui: &mut Ui) {
        section(
            ui,
            "safety monitor",
            "alerts when a channel crosses a limit you set",
            |ui| {
                let running = self.logging.running;
                if self.logging.profile.thresholds.is_empty() {
                    note(
                        ui,
                        "No limits are set. The monitor stays off until you add one or import a profile that has them.",
                        WARN,
                    );
                }
                let mut remove = None;
                for (i, t) in self.logging.profile.thresholds.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        note(ui, limit_text(t), VALUE);
                        if ui
                            .add(
                                Key::new("remove")
                                    .id_salt(("rm", i))
                                    .outline(FAULT)
                                    .enabled(!running),
                            )
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    self.logging.profile.thresholds.remove(i);
                }
                ui.add_space(4.0);
                let names: Vec<(usize, String)> = self
                    .logging
                    .profile
                    .channels
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (i, c.name.clone()))
                    .collect();
                let pending = &mut self.logging.pending;
                row(ui, "channel", |ui| {
                    choice(ui, "limit channel", &mut pending.channel, names);
                });
                row(ui, "limit", |ui| {
                    choice(
                        ui,
                        "limit kind",
                        &mut pending.limit,
                        [
                            (Limit::Above, "above".to_string()),
                            (Limit::Below, "below".to_string()),
                            (Limit::Drop, "drop within a window".to_string()),
                        ],
                    );
                });
                row(ui, "value", |ui| {
                    field(ui, &mut pending.value, "limit value");
                });
                if pending.limit == Limit::Drop {
                    row(ui, "window ms", |ui| {
                        field(ui, &mut pending.window, "window in ms");
                    });
                }
                let mut sound = self.logging.audible;
                switch(
                    ui,
                    "alert",
                    &mut sound,
                    "audible alert",
                    "Sound a beep on every crossing while logging.",
                );
                self.logging.audible = sound;
                if ui
                    .add(Key::new("add limit").solid(READOUT).enabled(!running))
                    .clicked()
                {
                    self.logging.note =
                        Some(self.logging.add_threshold().map(|_| "limit added".into()));
                }
            },
        );
    }

    fn logging_run_section(&mut self, ui: &mut Ui) {
        section(
            ui,
            "log",
            "read only, nothing is written to the car",
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.logging.running {
                        if ui
                            .add(Key::new("stop log").outline(FAULT).min_width(120.0))
                            .clicked()
                        {
                            self.stop_logging();
                        }
                    } else if ui
                        .add(
                            Key::new("start log")
                                .solid(READOUT)
                                .min_width(120.0)
                                .enabled(self.connected().is_some()),
                        )
                        .clicked()
                    {
                        self.start_logging();
                    }
                    let have = self.logging.log.as_ref().is_some_and(|l| !l.is_empty());
                    if ui
                        .add(
                            Key::new("export log csv")
                                .outline(VALUE)
                                .min_width(120.0)
                                .enabled(have),
                        )
                        .clicked()
                    {
                        self.browser = Some((
                            Pick::LogExport,
                            Browser::new("export the log to a folder", self.dir.clone())
                                .folders(true),
                        ));
                    }
                    let mut rec = self.record;
                    if ui
                        .checkbox(&mut rec, "record adapter session")
                        .on_hover_text("Same as the Record switch at the top")
                        .changed()
                    {
                        self.set_record(rec);
                    }
                });
                if let Some(log) = &self.logging.log {
                    let alerts = log.crossings.len();
                    note(
                        ui,
                        format!("{} samples, {} alerts", log.len(), alerts),
                        if alerts > 0 { FAULT } else { LEGEND },
                    );
                    for c in log.crossings.iter().rev().take(4) {
                        status(
                            ui,
                            false,
                            &format!("{} at {}", c.describe(), seconds(c.t_ms)),
                        );
                    }
                }
                match &self.logging.note {
                    Some(Ok(t)) => status(ui, true, t),
                    Some(Err(e)) => status(ui, false, e),
                    None => {}
                }
            },
        );
    }

    fn logging_charts(&mut self, ui: &mut Ui) {
        let pulls = self.logging.pulls();
        let Some(log) = &self.logging.log else {
            return;
        };
        section(
            ui,
            "charts",
            "red marks are crossings, blue bands are pulls",
            |ui| {
                let total = ui.available_width();
                let cols = if total >= WIDE { 2 } else { 1 };
                let gap = 8.0;
                let width = (total - gap * (cols - 1) as f32) / cols as f32;
                let series: Vec<Vec<Option<f64>>> =
                    (0..log.channels.len()).map(|c| log.series(c)).collect();
                for chunk in (0..log.channels.len()).collect::<Vec<_>>().chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &c in chunk {
                            let marks: Vec<usize> = log
                                .crossings
                                .iter()
                                .filter(|x| x.channel == c)
                                .map(|x| x.sample)
                                .collect();
                            Chart {
                                name: &log.channels[c].name,
                                unit: &log.channels[c].unit,
                                values: &series[c],
                                times: &log.times_ms,
                                crossings: marks,
                                pulls: &pulls,
                            }
                            .show(ui, width);
                        }
                    });
                }
            },
        );
    }

    fn logging_pulls(&mut self, ui: &mut Ui) {
        let pulls = self.logging.pulls();
        let Some(log) = &self.logging.log else {
            return;
        };
        section(
            ui,
            "pulls",
            "found where the throttle is wide open and rpm climbs",
            |ui| {
                if pulls.is_empty() {
                    note(ui, "No wide open pull found yet.", LEGEND);
                    return;
                }
                let wide = ui.available_width() >= WIDE;
                for (n, pull) in pulls.iter().enumerate() {
                    let title = format!(
                        "pull {}: {} to {}, {}",
                        n + 1,
                        seconds(pull.start_ms),
                        seconds(pull.end_ms),
                        format_args!("{:.1} s long", pull.seconds())
                    );
                    card(
                        ui,
                        Some(if pull.knock.is_empty() { TRACE } else { FAULT }),
                        |ui| {
                            Line::new().legend(&title).elided(ui);
                        },
                        |ui| {
                            let half = if wide {
                                ui.available_width() / 2.0
                            } else {
                                0.0
                            };
                            ui.horizontal_wrapped(|ui| {
                                for s in &pull.stats {
                                    let text = format!(
                                        "{} to {} {}",
                                        number(s.min),
                                        number(s.max),
                                        s.unit
                                    );
                                    ui.allocate_ui(
                                        vec2(
                                            if wide {
                                                half - 8.0
                                            } else {
                                                ui.available_width()
                                            },
                                            16.0,
                                        ),
                                        |ui| {
                                            Line::new().note(s.name.as_str()).hanging(
                                                ui,
                                                110.0_f32.min(ui.available_width() * 0.45),
                                                Line::new().value(text),
                                            );
                                        },
                                    );
                                }
                            });
                            if pull.knock.is_empty() {
                                note(ui, "no knock events", LEGEND);
                            }
                            for k in &pull.knock {
                                let at = match k.rpm {
                                    Some(r) => format!(" at {} rpm", number(r)),
                                    None => String::new(),
                                };
                                status(
                                    ui,
                                    false,
                                    &format!(
                                        "knock {} at {}{}",
                                        number(k.peak),
                                        seconds(k.t_ms),
                                        at
                                    ),
                                );
                            }
                            match &pull.lambda {
                                Some(l) => {
                                    let t = log.times_ms[l.worst_sample];
                                    note(
                                        ui,
                                        format!(
                                            "lambda against target over {} samples: leanest {} over at {}, richest {} under",
                                            l.compared,
                                            number(l.leanest_over),
                                            seconds(t),
                                            number(-l.richest_under)
                                        ),
                                        VALUE,
                                    );
                                }
                                None => note(ui, "no lambda target logged", LEGEND),
                            }
                        },
                    );
                }
            },
        );
    }
}
