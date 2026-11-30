use std::path::PathBuf;

use egui::Ui;
use egui_bench::prelude::*;
use isotp::CanId;
use writes::{
    BatteryRange, Cancel, Family, FlashOutcome, FlashReport, NEVER_VERIFIED, RecoveryOption, Stage,
    Step, same_ecu,
};

use super::App;
use crate::worker::{Command, FlashCommand, FlashDone, FlashWhat};

pub const STAGES: &[(Stage, &str)] = &[
    (Stage::Identity, "identity"),
    (Stage::Checks, "checks"),
    (Stage::Unlock, "session"),
    (Stage::Read, "read"),
    (Stage::Erase, "erase"),
    (Stage::Transfer, "transfer"),
    (Stage::Check, "check"),
    (Stage::ReadBack, "read back"),
    (Stage::Reset, "reset"),
];

const VOLTS: &[f32] = &[11.5, 12.0, 12.4, 12.8, 13.2, 13.5];
const WIDE: f32 = 900.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlashKind {
    Read,
    Write,
    Restore,
}

pub struct FlashState {
    pub ecu: String,
    pub family: String,
    pub out: String,
    pub tune: String,
    pub min_volts: Option<f32>,
    pub running: Option<FlashKind>,
    pub step: Option<Step>,
    pub cancel: Cancel,
    pub cancel_note: Option<String>,
    pub dialog: Option<WriteDialog>,
    pub last: Option<(FlashKind, FlashDone)>,
}

pub struct WriteDialog {
    pub kind: FlashKind,
    pub typed: String,
}

impl Default for FlashState {
    fn default() -> Self {
        FlashState {
            ecu: "7E0".into(),
            family: "simflash".into(),
            out: String::new(),
            tune: String::new(),
            min_volts: None,
            running: None,
            step: None,
            cancel: Cancel::default(),
            cancel_note: None,
            dialog: None,
            last: None,
        }
    }
}

fn stage_index(stage: Stage) -> usize {
    STAGES.iter().position(|(s, _)| *s == stage).unwrap_or(0)
}

fn path_line(ui: &mut Ui, label: &str, path: &std::path::Path) {
    ui.label(legend(label));
    Line::new()
        .value(path.display().to_string())
        .size(11.0)
        .wrapped(ui);
}

impl App {
    pub fn backups_dir(&self) -> PathBuf {
        self.dir.join("backups")
    }

    pub fn flash_ecu(&self) -> Option<CanId> {
        CanId::parse(self.flash.ecu.trim())
    }

    pub fn flash_family(&self) -> Option<Family> {
        Family::by_name(&self.flash.family)
    }

    fn default_out(&self) -> PathBuf {
        let ecu = self.flash.ecu.trim();
        self.dir.join(format!(
            "read-{}-{}.bin",
            self.flash.family,
            if ecu.is_empty() { "ecu" } else { ecu }
        ))
    }

    fn send_flash(&mut self, kind: FlashKind, what: FlashWhat) {
        let Some(ecu) = self.flash_ecu() else {
            return;
        };
        if self.connected().is_none() || self.flash.running.is_some() {
            return;
        }
        self.flash.cancel = Cancel::default();
        self.flash.cancel_note = None;
        self.flash.step = None;
        self.flash.last = None;
        self.flash.running = Some(kind);
        self.live.running = false;
        self.worker.send(Command::Flash(Box::new(FlashCommand {
            ecu,
            family: self.flash.family.clone(),
            backups: self.backups_dir(),
            what,
            cancel: self.flash.cancel.clone(),
        })));
    }

    pub fn start_read(&mut self) {
        let out = match self.flash.out.trim() {
            "" => self.default_out(),
            p => PathBuf::from(p),
        };
        self.send_flash(FlashKind::Read, FlashWhat::Read { out });
    }

    fn battery_range(&self) -> Option<BatteryRange> {
        self.flash.min_volts.map(|min| BatteryRange {
            min,
            max: f32::INFINITY,
        })
    }

    pub fn open_write(&mut self, kind: FlashKind) {
        if !self.allow_writes || self.flash_ecu().is_none() {
            return;
        }
        self.flash.dialog = Some(WriteDialog {
            kind,
            typed: String::new(),
        });
    }

    pub fn write_confirmed(&self) -> bool {
        match (&self.flash.dialog, self.flash_ecu()) {
            (Some(d), Some(ecu)) => same_ecu(&d.typed, ecu),
            _ => false,
        }
    }

    pub fn send_write(&mut self) {
        if !self.allow_writes || !self.write_confirmed() {
            return;
        }
        let Some(d) = self.flash.dialog.take() else {
            return;
        };
        let battery = self.battery_range();
        let what = match d.kind {
            FlashKind::Restore => FlashWhat::Restore {
                typed: d.typed,
                battery,
            },
            _ => FlashWhat::Write {
                tune: PathBuf::from(self.flash.tune.trim()),
                typed: d.typed,
                battery,
            },
        };
        self.send_flash(d.kind, what);
    }

    pub fn cancel_flash(&mut self) {
        self.flash.cancel_note = Some(match self.flash.cancel.request() {
            Ok(()) => "cancel asked: the write stops before the erase".into(),
            Err(e) => e,
        });
    }

    pub(super) fn take_flash_step(&mut self, s: Step) {
        self.flash.step = Some(s);
    }

    pub(super) fn take_flashed(&mut self, done: FlashDone) {
        let kind = self.flash.running.take().unwrap_or(FlashKind::Read);
        self.flash.last = Some((kind, done));
        self.flash.cancel_note = None;
    }

    fn flash_target_section(&mut self, ui: &mut Ui) {
        let family = self.flash_family();
        section(ui, "control unit", "what is read and flashed", |ui| {
            row(ui, "address", |ui| {
                field(ui, &mut self.flash.ecu, "7E0");
            });
            if self.flash_ecu().is_none() {
                status(ui, false, "type a CAN id such as 7E0");
            }
            row(ui, "family", |ui| {
                choice(
                    ui,
                    "flash family",
                    &mut self.flash.family,
                    Family::shipped()
                        .into_iter()
                        .map(|f| (f.family.clone(), f.title.to_lowercase())),
                );
            });
            if let Some(f) = &family {
                reading(
                    ui,
                    "flash",
                    format!("{} bytes at {:08X}, blocks of {}", f.size, f.start, f.block),
                );
                hint(ui, &f.description);
                let verified = writes::flash_status(&self.verified, f, self.flash_ecu());
                let tint = if verified == NEVER_VERIFIED { WARN } else { OK };
                note(ui, format!("Flashing this family: {verified}."), tint);
            }
        });
    }

    fn flash_read_section(&mut self, ui: &mut Ui, idle: bool) {
        section(
            ui,
            "read",
            "the whole calibration area to a file, kept as the stock backup",
            |ui| {
                let hint_out = self.default_out().display().to_string();
                row(ui, "save to", |ui| {
                    field(ui, &mut self.flash.out, &hint_out);
                });
                hint(
                    ui,
                    &format!(
                        "The identity (hardware and software numbers, VIN) and the SHA-256 of the image are saved beside it. The first read of a control unit is kept as its stock backup in {}, and never replaced.",
                        self.backups_dir().display()
                    ),
                );
                if ui
                    .add(
                        Key::new("read the flash")
                            .solid(READOUT)
                            .min_width(140.0)
                            .enabled(idle && self.flash_ecu().is_some()),
                    )
                    .clicked()
                {
                    self.start_read();
                }
            },
        );
    }

    fn flash_write_section(&mut self, ui: &mut Ui, idle: bool) {
        section(
            ui,
            "write",
            "a saved tune, or the stock backup back",
            |ui| {
                row(ui, "tune file", |ui| {
                    field(
                        ui,
                        &mut self.flash.tune,
                        "a tune image saved with its .toml record",
                    );
                });
                let mut volts = self.flash.min_volts;
                row_help(
                    ui,
                    "lowest battery",
                    "A flash is refused below this voltage. There is no default: set it for your charger.",
                    |ui| {
                        choice(
                            ui,
                            "lowest battery",
                            &mut volts,
                            std::iter::once((None, "not set".to_string()))
                                .chain(VOLTS.iter().map(|v| (Some(*v), format!("{v:.1} V")))),
                        );
                    },
                );
                self.flash.min_volts = volts;
                if self.flash.min_volts.is_none() {
                    status(ui, false, "set the lowest battery voltage before a flash");
                }
                if !self.allow_writes {
                    status(
                        ui,
                        true,
                        "writes are off; turn on Allow writes to the car in settings",
                    );
                }
                let ready = idle && self.allow_writes && self.flash_ecu().is_some();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            Key::new("flash the tune")
                                .solid(FAULT)
                                .min_width(140.0)
                                .enabled(ready && !self.flash.tune.trim().is_empty()),
                        )
                        .clicked()
                    {
                        self.open_write(FlashKind::Write);
                    }
                    if ui
                        .add(
                            Key::new("restore the backup")
                                .outline(FAULT)
                                .min_width(140.0)
                                .enabled(ready),
                        )
                        .clicked()
                    {
                        self.open_write(FlashKind::Restore);
                    }
                });
                hint(
                    ui,
                    "Before the erase: the identity is checked against the backup, the tune against its record, the limits and the checksums, and the battery and session against the gate. After the transfer the control unit's check routine runs and the flash is read back byte for byte.",
                );
            },
        );
    }

    fn flash_progress(&mut self, ui: &mut Ui) {
        let Some(kind) = self.flash.running else {
            return;
        };
        let title = match kind {
            FlashKind::Read => "reading",
            FlashKind::Write => "flashing",
            FlashKind::Restore => "restoring",
        };
        card(
            ui,
            Some(TRACE),
            |ui| {
                Line::new().legend(title).elided(ui);
            },
            |ui| {
                let labels: Vec<&str> = STAGES.iter().map(|(_, l)| *l).collect();
                let at = self.flash.step.map(|s| stage_index(s.stage));
                stage_rail(ui, &labels, at, TRACE, 22.0, false);
                match self.flash.step {
                    Some(s) if s.total > 1 => progress(
                        ui,
                        s.stage.name(),
                        s.done as f32,
                        Some(s.total as f32),
                        &format!("{} of {} bytes", s.done, s.total),
                    ),
                    Some(s) => progress(ui, s.stage.name(), 0.0, None, ""),
                    None => progress(ui, "starting", 0.0, None, ""),
                }
                let erasing = self.flash.cancel.locked();
                if kind != FlashKind::Read {
                    if ui
                        .add(
                            Key::new("cancel")
                                .outline(FAULT)
                                .min_width(100.0)
                                .enabled(!erasing),
                        )
                        .clicked()
                    {
                        self.cancel_flash();
                    }
                    if erasing {
                        status(ui, false, writes::CANCEL_REFUSED);
                    }
                }
                if let Some(n) = &self.flash.cancel_note
                    && !erasing
                {
                    status(ui, true, n);
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            },
        );
    }

    fn flash_result(&mut self, ui: &mut Ui) {
        let Some((kind, done)) = &self.flash.last else {
            return;
        };
        let kind = *kind;
        match done.clone() {
            FlashDone::Read(Ok(saved), id) => {
                card(
                    ui,
                    Some(OK),
                    |ui| {
                        Line::new().legend("read").elided(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            chip(ui, "saved", OK, true);
                        });
                    },
                    |ui| {
                        if let Some(id) = id {
                            reading(ui, "hardware", id.hardware);
                            reading(ui, "software", id.software);
                            reading(ui, "VIN", id.vin);
                        }
                        path_line(ui, "image", &saved.image);
                        path_line(ui, "record", &saved.record);
                        let (ok, text) = match &saved.backup {
                            writes::BackupNote::Kept(d) => {
                                (true, format!("kept as the stock backup in {}", d.display()))
                            }
                            writes::BackupNote::AlreadyKept(d) => (
                                true,
                                format!(
                                    "the same image is already the stock backup in {}",
                                    d.display()
                                ),
                            ),
                            writes::BackupNote::Different(e) => {
                                (false, format!("the stock backup was not replaced: {e}"))
                            }
                        };
                        status(ui, ok, &text);
                    },
                );
            }
            FlashDone::Read(Err(e), _) | FlashDone::Failed(e) => {
                card(
                    ui,
                    Some(FAULT),
                    |ui| {
                        Line::new().legend("not done").elided(ui);
                    },
                    |ui| {
                        Line::new().note(&e).size(11.5).wrapped(ui);
                    },
                );
            }
            FlashDone::Write(r) => self.write_result(ui, kind, &r),
        }
    }

    fn write_result(&mut self, ui: &mut Ui, kind: FlashKind, r: &FlashReport) {
        let (tint, chip_text) = match &r.outcome {
            FlashOutcome::Done { .. } => (OK, "done"),
            FlashOutcome::NotDone { .. } => (FAULT, "not done"),
            FlashOutcome::Refused(_) => (WARN, "not sent"),
        };
        let mut retry = false;
        let mut restore = false;
        card(
            ui,
            Some(tint),
            |ui| {
                let what = if kind == FlashKind::Restore {
                    "restore"
                } else {
                    "flash"
                };
                Line::new()
                    .legend(&format!("{what} on control unit {}", r.ecu))
                    .elided(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    chip(ui, chip_text, tint, true);
                });
            },
            |ui| {
                let words = match &r.outcome {
                    FlashOutcome::Done { sha256 } => format!(
                        "Control unit {} confirmed the erase, every block, the transfer exit and its check routine, and the read back matches byte for byte (SHA-256 {}).",
                        r.ecu,
                        &sha256[..16]
                    ),
                    FlashOutcome::NotDone { stage, why, .. } => {
                        format!("Not done: stopped at {}: {why}.", stage.name())
                    }
                    FlashOutcome::Refused(why) => format!("Not sent: {why}."),
                };
                Line::new().note(&words).size(11.5).wrapped(ui);
                if let Some(v) = r.battery {
                    reading(ui, "battery", format!("{v:.1} V"));
                }
                for c in &r.confirmed {
                    hint(ui, &format!("confirmed {c}"));
                }
                for n in &r.notes {
                    hint(ui, n);
                }
                if let Some(rec) = r.recovery() {
                    note(
                        ui,
                        format!("{}.", rec.text(r.ecu)),
                        if rec.erased { FAULT } else { WARN },
                    );
                    if rec.erased {
                        ui.horizontal_wrapped(|ui| {
                            if rec.options.contains(&RecoveryOption::Retry)
                                && kind == FlashKind::Write
                                && ui
                                    .add(Key::new("retry the write").solid(FAULT).min_width(140.0))
                                    .clicked()
                            {
                                retry = true;
                            }
                            if rec.options.contains(&RecoveryOption::Restore)
                                && ui
                                    .add(
                                        Key::new("restore the backup")
                                            .outline(FAULT)
                                            .min_width(140.0),
                                    )
                                    .clicked()
                            {
                                restore = true;
                            }
                        });
                    }
                }
                if ui
                    .add(Key::new("dismiss").outline(VALUE).min_width(100.0))
                    .clicked()
                {
                    self.flash.last = None;
                }
            },
        );
        if retry {
            self.open_write(FlashKind::Write);
        }
        if restore {
            self.open_write(FlashKind::Restore);
        }
    }

    pub(super) fn flash_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "read or flash a control unit");
            return;
        }
        let idle = self.flash.running.is_none();
        if ui.available_width() >= WIDE {
            let gap = 8.0;
            let w = (ui.available_width() - gap) / 2.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    self.flash_target_section(ui);
                    self.flash_read_section(ui, idle);
                    self.flash_write_section(ui, idle);
                });
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    self.flash_progress(ui);
                    self.flash_result(ui);
                    if self.flash.running.is_none() && self.flash.last.is_none() {
                        section(ui, "result", "", |ui| {
                            hint(ui, "Nothing read or written yet in this session.");
                        });
                    }
                });
            });
            return;
        }
        self.flash_progress(ui);
        self.flash_result(ui);
        self.flash_target_section(ui);
        self.flash_read_section(ui, idle);
        self.flash_write_section(ui, idle);
    }

    pub(super) fn flash_dialog_view(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.flash.dialog.as_ref().map(|d| d.kind) else {
            return;
        };
        let Some(ecu) = self.flash_ecu() else {
            self.flash.dialog = None;
            return;
        };
        let family = self.flash_family();
        let function = family.as_ref().map(|f| f.function());
        let verified = family
            .as_ref()
            .map(|f| writes::flash_status(&self.verified, f, Some(ecu)))
            .unwrap_or_else(|| NEVER_VERIFIED.to_string());
        let tune = self.flash.tune.trim().to_string();
        let volts = self.flash.min_volts;
        let mut send = false;
        let mut cancel = false;
        let d = self.flash.dialog.as_mut().expect("checked");
        let modal = egui::Modal::new(egui::Id::unique("flash dialog"))
            .backdrop_color(egui::Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(520.0_f32.min((ctx.content_rect().width() - 48.0).max(200.0)));
                modal_title(
                    ui,
                    if kind == FlashKind::Restore {
                        "restore the stock backup"
                    } else {
                        "flash a tune"
                    },
                );
                Line::new()
                    .legend("control unit")
                    .column(ui, LABEL_W + 8.0)
                    .measured(ecu.to_string())
                    .size(13.0)
                    .wrapped(ui);
                if kind == FlashKind::Write {
                    reading(ui, "tune", tune.clone());
                }
                reading(
                    ui,
                    "lowest battery",
                    volts
                        .map(|v| format!("{v:.1} V"))
                        .unwrap_or_else(|| "not set, the flash is refused".into()),
                );
                if let Some(f) = &function {
                    for lost in f.loses() {
                        status(ui, false, lost);
                    }
                    for kept in f.keeps() {
                        hint(ui, &format!("Kept: {kept}."));
                    }
                }
                let tint = if verified == NEVER_VERIFIED { WARN } else { OK };
                note(ui, format!("Flashing this family: {verified}."), tint);
                note(
                    ui,
                    "Once the erase starts the write cannot be cancelled. Keep the ignition on and a charger connected.",
                    WARN,
                );
                Line::new()
                    .note(format!("Type {ecu} to confirm."))
                    .size(11.5)
                    .wrapped(ui);
                field(ui, &mut d.typed, "control unit address to flash");
                if !d.typed.trim().is_empty() && !same_ecu(&d.typed, ecu) {
                    status(ui, false, &format!("that is not {ecu}"));
                }
                let ok = same_ecu(&d.typed, ecu);
                footer(ui, |ui| {
                    if ui
                        .add(
                            Key::new(if kind == FlashKind::Restore {
                                "restore"
                            } else {
                                "flash"
                            })
                            .solid(FAULT)
                            .min_width(120.0)
                            .enabled(ok),
                        )
                        .clicked()
                    {
                        send = true;
                    }
                    if ui
                        .add(Key::new("keep it").outline(VALUE).min_width(100.0))
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        if cancel || (modal.should_close() && !send) {
            self.flash.dialog = None;
            return;
        }
        if send {
            self.send_write();
        }
    }
}
