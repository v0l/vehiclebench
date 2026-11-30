use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{Align, Layout, Ui, vec2};
use egui_bench::prelude::*;
use writes::coding::{
    Ask, CodingOutcome, CodingReport, Kind, Module, ModuleRead, Setting, Wanted, parse_module,
    shipped_modules,
};
use writes::{hex, same_ecu};

use super::App;
use crate::export::file_stamp;
use crate::worker::Command;

const WIDE: f32 = 760.0;
const KEPT_REPORTS: usize = 8;

pub struct CodingDialog {
    pub module: usize,
    pub setting: String,
    pub title: String,
    pub wanted: Wanted,
    pub now: String,
    pub new: String,
    pub undo: bool,
    pub typed: String,
    pub typed_value: String,
}

impl CodingDialog {
    fn needs_value(&self, m: &Module) -> bool {
        !self.undo && m.setting(&self.setting).is_some_and(|s| s.protection)
    }

    fn value_text(&self) -> String {
        match self.wanted {
            Wanted::Number(v) => {
                let s = format!("{v:.3}");
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            }
            _ => self.new.clone(),
        }
    }

    pub fn confirmed(&self, m: &Module) -> bool {
        let value_ok = !self.needs_value(m)
            || self.typed_value.trim() == self.value_text()
            || self
                .typed_value
                .trim()
                .eq_ignore_ascii_case(self.new.trim());
        same_ecu(&self.typed, m.ecu) && value_ok
    }
}

pub struct Coding {
    pub modules: Vec<Module>,
    pub picked: usize,
    pub read: Option<ModuleRead>,
    pub read_problem: Option<String>,
    pub busy: bool,
    pub inputs: BTreeMap<String, String>,
    pub choices: BTreeMap<String, u32>,
    pub dialog: Option<CodingDialog>,
    pub reports: Vec<CodingReport>,
    pub backup: Option<Result<PathBuf, String>>,
    pub import_problem: Option<Vec<String>>,
}

impl Default for Coding {
    fn default() -> Self {
        Coding {
            modules: shipped_modules(),
            picked: 0,
            read: None,
            read_problem: None,
            busy: false,
            inputs: BTreeMap::new(),
            choices: BTreeMap::new(),
            dialog: None,
            reports: Vec::new(),
            backup: None,
            import_problem: None,
        }
    }
}

impl Coding {
    pub fn module(&self) -> Option<&Module> {
        self.modules.get(self.picked)
    }

    pub fn reset(&mut self) {
        self.read = None;
        self.read_problem = None;
        self.busy = false;
        self.dialog = None;
        self.backup = None;
    }

    pub fn import(&mut self, path: &Path) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.import_problem = Some(vec![format!("could not read {}: {e}", path.display())]);
                return;
            }
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match parse_module(&name, &text) {
            Ok(m) => {
                self.import_problem = None;
                match self.modules.iter().position(|x| x.name == m.name) {
                    Some(i) => {
                        self.modules[i] = m;
                        self.picked = i;
                    }
                    None => {
                        self.modules.push(m);
                        self.picked = self.modules.len() - 1;
                    }
                }
                self.reset();
            }
            Err(errors) => self.import_problem = Some(errors),
        }
    }

    fn current(&self, s: &Setting) -> Option<Result<String, String>> {
        let read = self.read.as_ref()?;
        Some(read.value(&s.id))
    }
}

fn save_backup(dir: &Path, read: &ModuleRead) -> Result<PathBuf, String> {
    let path = dir.join(format!(
        "coding-backup-{}-{}.toml",
        read.module.name,
        file_stamp(SystemTime::now())
    ));
    std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(&path, read.backup()))
        .map(|_| path.clone())
        .map_err(|e| format!("could not write {}: {e}", path.display()))
}

fn parse_number(text: &str) -> Option<f64> {
    let t = text.trim().replace(',', ".");
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn kind_words(s: &Setting) -> &'static str {
    match s.kind {
        Kind::Number { .. } => "adaptation value",
        Kind::Choice { .. } => "adaptation option",
        Kind::Bits { .. } => "long coding",
        Kind::Routine { .. } => "routine",
    }
}

impl App {
    pub fn read_coding(&mut self) {
        let Some(m) = self.coding.module().cloned() else {
            return;
        };
        if self.connected().is_none() || self.coding.busy {
            return;
        }
        self.coding.busy = true;
        self.coding.read_problem = None;
        self.worker.send(Command::CodingRead(Box::new(m)));
    }

    pub fn open_coding_change(&mut self, id: &str) {
        let Some(m) = self.coding.module() else {
            return;
        };
        let Some(s) = m.setting(id).cloned() else {
            return;
        };
        let wanted = match &s.kind {
            Kind::Number { .. } => {
                let text = self.coding.inputs.get(id).cloned().unwrap_or_default();
                match parse_number(&text) {
                    Some(v) => Wanted::Number(v),
                    None => return,
                }
            }
            Kind::Choice { .. } | Kind::Bits { .. } => match self.coding.choices.get(id) {
                Some(c) => Wanted::Choice(*c),
                None => return,
            },
            Kind::Routine { .. } => Wanted::Run,
        };
        let new = match (&s.kind, &wanted) {
            (Kind::Number { .. }, Wanted::Number(v)) => {
                let t = format!("{v:.3}");
                let t = t.trim_end_matches('0').trim_end_matches('.').to_string();
                if s.units.is_empty() {
                    t
                } else {
                    format!("{t} {}", s.units)
                }
            }
            (Kind::Choice { options, .. } | Kind::Bits { options, .. }, Wanted::Choice(c)) => {
                options
                    .iter()
                    .find(|o| o.value == *c)
                    .map(|o| o.text.clone())
                    .unwrap_or_default()
            }
            _ => "run".into(),
        };
        let now = match self.coding.current(&s) {
            Some(Ok(t)) => t,
            Some(Err(e)) => e,
            None => "not read".into(),
        };
        self.coding.dialog = Some(CodingDialog {
            module: self.coding.picked,
            setting: s.id.clone(),
            title: s.title.clone(),
            wanted,
            now,
            new,
            undo: false,
            typed: String::new(),
            typed_value: String::new(),
        });
    }

    pub fn open_coding_undo(&mut self, report: usize) {
        let Some(r) = self.coding.reports.get(report) else {
            return;
        };
        let Some(ask) = r.undo() else {
            return;
        };
        let Some(module) = self.coding.modules.iter().position(|m| m.name == r.module) else {
            return;
        };
        self.coding.dialog = Some(CodingDialog {
            module,
            setting: ask.setting,
            title: r.title.clone(),
            wanted: ask.wanted,
            now: r.after_text.clone().unwrap_or_default(),
            new: r.before_text.clone().unwrap_or_default(),
            undo: true,
            typed: String::new(),
            typed_value: String::new(),
        });
    }

    pub fn send_coding(&mut self) {
        let Some(d) = &self.coding.dialog else {
            return;
        };
        let Some(m) = self.coding.modules.get(d.module).cloned() else {
            return;
        };
        if !self.allow_writes || !d.confirmed(&m) || self.coding.busy {
            return;
        }
        let ask = Ask {
            setting: d.setting.clone(),
            wanted: d.wanted.clone(),
            typed_ecu: d.typed.clone(),
            typed_value: d.typed_value.clone(),
        };
        self.coding.dialog = None;
        self.coding.busy = true;
        self.worker
            .send(Command::CodingWrite(Box::new(m), Box::new(ask)));
    }

    pub(super) fn take_coding_read(&mut self, r: Result<ModuleRead, String>) {
        self.coding.busy = false;
        match r {
            Ok(read) => {
                self.coding.backup = Some(save_backup(&self.dir, &read));
                for s in &read.module.settings {
                    if let Some(Ok(bytes)) = read.raw(s.did) {
                        let decoded = s.decode(bytes);
                        match &s.kind {
                            Kind::Number { .. } => {
                                if let Ok(t) = decoded {
                                    let n = t.split(' ').next().unwrap_or("").to_string();
                                    self.coding.inputs.insert(s.id.clone(), n);
                                }
                            }
                            Kind::Choice { options, .. } | Kind::Bits { options, .. } => {
                                if let Ok(t) = decoded
                                    && let Some(o) = options.iter().find(|o| o.text == t)
                                {
                                    self.coding.choices.insert(s.id.clone(), o.value);
                                }
                            }
                            Kind::Routine { .. } => {}
                        }
                    }
                }
                self.coding.read = Some(read);
                self.coding.read_problem = None;
            }
            Err(e) => {
                self.coding.read = None;
                self.coding.read_problem = Some(e);
            }
        }
    }

    pub(super) fn take_coding_report(&mut self, r: Result<CodingReport, String>) {
        self.coding.busy = false;
        match r {
            Ok(report) => {
                if let (Some(read), Some(after)) = (&mut self.coding.read, &report.after)
                    && read.module.name == report.module
                    && let Some(s) = read.module.setting(&report.setting)
                {
                    let did = s.did;
                    read.store(did, after.clone());
                }
                self.coding.reports.insert(0, report);
                self.coding.reports.truncate(KEPT_REPORTS);
            }
            Err(e) => self.coding.read_problem = Some(e),
        }
    }

    fn coding_module_section(&mut self, ui: &mut Ui) {
        let writes_on = self.allow_writes;
        section(
            ui,
            "control unit",
            "pick the module, read it, then change a setting",
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut picked = None;
                    for (i, m) in self.coding.modules.iter().enumerate() {
                        let label = format!("{} {}", m.title, m.ecu);
                        if toggle(ui, &label, i == self.coding.picked).clicked() {
                            picked = Some(i);
                        }
                    }
                    if let Some(i) = picked
                        && i != self.coding.picked
                    {
                        self.coding.picked = i;
                        self.coding.reset();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            Key::new("read module")
                                .solid(READOUT)
                                .min_width(120.0)
                                .enabled(!self.coding.busy),
                        )
                        .clicked()
                    {
                        self.read_coding();
                    }
                    if ui
                        .add(Key::new("import a file").outline(VALUE).min_width(120.0))
                        .clicked()
                    {
                        self.open_coding_import();
                    }
                });
                if let Some(m) = self.coding.module() {
                    reading(ui, "address", format!("{} answers as {}", m.ecu, m.answers));
                    reading(ui, "made for", m.software.join(", "));
                    if !m.source.is_empty() {
                        hint(ui, &format!("Source: {}.", m.source));
                    }
                }
                if self.coding.busy {
                    status(ui, true, "talking to the control unit");
                }
                if let Some(p) = &self.coding.read_problem {
                    status(ui, false, p);
                }
                if let Some(errors) = &self.coding.import_problem {
                    status(ui, false, "the file was not loaded");
                    for e in errors {
                        hint(ui, e);
                    }
                }
                if let Some(read) = &self.coding.read {
                    match &read.software {
                        Ok(s) if read.known => {
                            Line::new()
                                .legend("software")
                                .column(ui, LABEL_W + 8.0)
                                .measured(s.as_str())
                                .size(11.0)
                                .wrapped(ui);
                            status(
                                ui,
                                true,
                                if writes_on {
                                    "known software: settings can be changed"
                                } else {
                                    "known software: the file was made for it"
                                },
                            );
                        }
                        Ok(s) => {
                            Line::new()
                                .legend("software")
                                .column(ui, LABEL_W + 8.0)
                                .measured(s.as_str())
                                .size(11.0)
                                .wrapped(ui);
                            status(
                                ui,
                                false,
                                "unknown software: this file was not made for it, so nothing is written",
                            );
                        }
                        Err(e) => status(ui, false, &format!("software not read: {e}")),
                    }
                }
                match &self.coding.backup {
                    Some(Ok(p)) => {
                        hint(ui, &format!("Backup of every value read: {}", p.display()))
                    }
                    Some(Err(e)) => status(ui, false, e),
                    None => {}
                }
            },
        );
    }

    fn open_coding_import(&mut self) {
        self.browser = Some((
            super::Pick::Coding,
            egui_bench::browser::Browser::new("import a coding file", self.dir.clone())
                .suffixes(&["toml"]),
        ));
    }

    fn setting_row(&mut self, ui: &mut Ui, s: &Setting, can_write: bool) {
        let now = self.coding.current(s);
        let (now_text, read_ok) = match &now {
            Some(Ok(t)) => (t.clone(), true),
            Some(Err(e)) => (format!("not read: {e}"), false),
            None => ("not read".into(), false),
        };
        let routine = matches!(s.kind, Kind::Routine { .. });
        let mut line = Line::new()
            .legend(&s.title)
            .column(ui, 150.0_f32.min(ui.available_width() * 0.45));
        line = if read_ok {
            line.measured(now_text.as_str())
        } else {
            line.note(now_text.as_str())
        };
        line.size(12.0).wrapped(ui);
        let mut words = format!("{}, allowed {}", kind_words(s), s.allowed());
        if s.protection {
            words.push_str(", protection limit");
        }
        if s.session != 1 {
            words.push_str(&format!(", session {:02X}", s.session));
        }
        hint(ui, &words);
        if !s.note.is_empty() {
            hint(ui, &s.note);
        }
        let mut open = false;
        ui.horizontal_wrapped(|ui| {
            match &s.kind {
                Kind::Number { .. } => {
                    let text = self.coding.inputs.entry(s.id.clone()).or_default();
                    ui.allocate_ui(vec2(140.0, KEY_H), |ui| {
                        field(ui, text, &format!("new {}", s.title));
                    });
                    if !s.units.is_empty() {
                        Line::new().note(&s.units).size(11.0).show(ui);
                    }
                }
                Kind::Choice { options, .. } | Kind::Bits { options, .. } => {
                    let first = options.first().map(|o| o.value).unwrap_or(0);
                    let picked = self.coding.choices.entry(s.id.clone()).or_insert(first);
                    ui.allocate_ui(vec2(150.0, KEY_H), |ui| {
                        choice(
                            ui,
                            format!("coding {}", s.id),
                            picked,
                            options.iter().map(|o| (o.value, o.text.clone())),
                        );
                    });
                }
                Kind::Routine { .. } => {}
            }
            let label = if routine {
                format!("run {}", s.title)
            } else {
                format!("change {}", s.title)
            };
            let ready = can_write
                && read_ok
                && match &s.kind {
                    Kind::Number { .. } => self
                        .coding
                        .inputs
                        .get(&s.id)
                        .and_then(|t| parse_number(t))
                        .is_some(),
                    _ => true,
                };
            let tint = if s.protection { WARN } else { READOUT };
            if ui
                .add(
                    Key::new(label)
                        .outline(tint)
                        .min_width(100.0)
                        .enabled(ready),
                )
                .clicked()
            {
                open = true;
            }
        });
        if open {
            self.open_coding_change(&s.id);
        }
    }

    fn coding_groups(&mut self, ui: &mut Ui) {
        let Some(m) = self.coding.module().cloned() else {
            return;
        };
        let known = self
            .coding
            .read
            .as_ref()
            .is_some_and(|r| r.known && r.module.name == m.name);
        let can_write = self.allow_writes && known && !self.coding.busy;
        let groups = m.groups();
        let group = |app: &mut App, ui: &mut Ui, g: &str| {
            let name = if g.is_empty() { "settings" } else { g };
            section(ui, name, "current value read from the control unit", |ui| {
                for (n, s) in m.settings.iter().filter(|s| s.group == g).enumerate() {
                    if n > 0 {
                        ui.add_space(6.0);
                    }
                    app.setting_row(ui, s, can_write);
                }
            });
        };
        if ui.available_width() >= WIDE && groups.len() > 1 {
            let total = ui.available_width();
            let half = (total - 12.0) / 2.0;
            let split = groups.len().div_ceil(2);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(half);
                    for g in &groups[..split] {
                        group(self, ui, g);
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(half);
                    for g in &groups[split..] {
                        group(self, ui, g);
                    }
                });
            });
        } else {
            for g in &groups {
                group(self, ui, g);
            }
        }
    }

    fn coding_reports(&mut self, ui: &mut Ui) {
        let mut undo = None;
        let mut dismiss = None;
        for (i, r) in self.coding.reports.iter().enumerate() {
            let (tint, chip_text) = match &r.outcome {
                CodingOutcome::Done => (OK, "done"),
                CodingOutcome::NotDone { .. } => (FAULT, "not done"),
                CodingOutcome::NotSent(_) => (WARN, "not sent"),
            };
            card(
                ui,
                Some(tint),
                |ui| {
                    Line::new()
                        .legend(&format!("{} on {}", r.title, r.ecu))
                        .elided(ui);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        chip(ui, chip_text, tint, true);
                    });
                },
                |ui| {
                    let mut words = r.text();
                    if let Some(first) = words.get(..1) {
                        words = format!("{}{}.", first.to_uppercase(), &words[1..]);
                    }
                    Line::new().note(&words).size(11.5).wrapped(ui);
                    if let Some(b) = &r.before_text {
                        reading(ui, "before", b.clone());
                    }
                    if let Some(a) = &r.after_text {
                        reading(ui, "read back", a.clone());
                    }
                    if let Some(g) = &r.gate
                        && let Some(v) = g.battery
                    {
                        reading(ui, "battery", format!("{v:.1} V"));
                    }
                    if self.details
                        && let Some(sent) = r.gate.as_ref().and_then(|g| g.sent.as_ref())
                    {
                        reading(ui, "sent", hex(sent));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if r.undo().is_some()
                            && ui
                                .add(
                                    Key::new(format!("undo {}", r.title))
                                        .solid(READOUT)
                                        .min_width(100.0)
                                        .enabled(self.allow_writes && !self.coding.busy),
                                )
                                .clicked()
                        {
                            undo = Some(i);
                        }
                        if ui
                            .add(Key::new("dismiss").outline(VALUE).min_width(100.0))
                            .clicked()
                        {
                            dismiss = Some(i);
                        }
                    });
                },
            );
        }
        if let Some(i) = undo {
            self.open_coding_undo(i);
        }
        if let Some(i) = dismiss {
            self.coding.reports.remove(i);
        }
    }

    pub(super) fn coding_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "read and change settings");
            return;
        }
        if self.allow_writes {
            hint(
                ui,
                "Each change is a write to the car. It asks you to type the control unit's address, is read back after, and keeps the value from before so you can undo it.",
            );
        } else {
            status(
                ui,
                false,
                "writes are off: settings can be read, not changed. Turn on Allow writes to the car in settings.",
            );
        }
        self.coding_module_section(ui);
        self.coding_reports(ui);
        if self.coding.read.is_some() {
            self.coding_groups(ui);
        }
    }

    pub(super) fn coding_dialog_view(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.coding.dialog.take() else {
            return;
        };
        let Some(m) = self.coding.modules.get(d.module).cloned() else {
            return;
        };
        let setting = m.setting(&d.setting).cloned();
        let mut send = false;
        let mut cancel = false;
        let title = if d.undo {
            format!("undo {}", d.title)
        } else if setting
            .as_ref()
            .is_some_and(|s| matches!(s.kind, Kind::Routine { .. }))
        {
            format!("run {}", d.title)
        } else {
            format!("change {}", d.title)
        };
        let modal = egui::Modal::new(egui::Id::unique("coding change dialog"))
            .backdrop_color(egui::Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(520.0_f32.min((ctx.content_rect().width() - 48.0).max(200.0)));
                modal_title(ui, &title);
                Line::new()
                    .legend("module")
                    .column(ui, LABEL_W + 8.0)
                    .measured(format!("{} {} (answers as {})", m.title, m.ecu, m.answers))
                    .size(12.0)
                    .wrapped(ui);
                Line::new()
                    .legend("now")
                    .column(ui, LABEL_W + 8.0)
                    .measured(d.now.as_str())
                    .size(13.0)
                    .wrapped(ui);
                Line::new()
                    .legend(if d.undo { "restore" } else { "new" })
                    .column(ui, LABEL_W + 8.0)
                    .set(d.new.as_str())
                    .size(13.0)
                    .wrapped(ui);
                if let Some(s) = &setting {
                    reading(ui, "allowed", s.allowed());
                    reading(
                        ui,
                        "session",
                        format!("{:02X} ({})", s.session, uds::session_name(s.session)),
                    );
                    let what = match s.kind {
                        Kind::Routine { .. } => format!(
                            "This starts the routine with UDS 31 on {} only, then reads {:04X} back.",
                            m.ecu, s.did
                        ),
                        _ => format!(
                            "This writes {:04X} with UDS 2E on {} only, then reads it back. The value from before is kept for undo.",
                            s.did, m.ecu
                        ),
                    };
                    Line::new().note(what).size(11.5).wrapped(ui);
                }
                let verified = self.verified_status(
                    setting
                        .as_ref()
                        .map(|s| s.function(Vec::new()).id())
                        .unwrap_or(writes::UDS_WRITE_DID),
                    Some(m.ecu),
                );
                let tint = if verified == writes::NEVER_VERIFIED { WARN } else { OK };
                note(ui, format!("This function is {verified}."), tint);
                ui.add_space(4.0);
                Line::new()
                    .note(format!("Type {} to confirm.", m.ecu))
                    .size(11.5)
                    .wrapped(ui);
                field(ui, &mut d.typed, "control unit address");
                if !d.typed.trim().is_empty() && !same_ecu(&d.typed, m.ecu) {
                    status(ui, false, &format!("that is not {}", m.ecu));
                }
                if d.needs_value(&m) {
                    note(
                        ui,
                        format!(
                            "This is a protection limit. Type the new value {} as well.",
                            d.value_text()
                        ),
                        WARN,
                    );
                    field(ui, &mut d.typed_value, "new value");
                }
                footer(ui, |ui| {
                    let key = if d.undo { "send undo" } else { "send change" };
                    if ui
                        .add(
                            Key::new(key)
                                .solid(WARN)
                                .min_width(120.0)
                                .enabled(d.confirmed(&m)),
                        )
                        .clicked()
                    {
                        send = true;
                    }
                    if ui
                        .add(Key::new("cancel").outline(VALUE).min_width(100.0))
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if cancel {
            return;
        }
        self.coding.dialog = Some(d);
        if send {
            self.send_coding();
        }
    }
}
