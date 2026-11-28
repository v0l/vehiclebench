use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use can_net_sim::shipped::{SHIPPED, shipped};
use egui::{Align, Layout, Stroke, Ui};
use egui_bench::browser::{Browser, Picked};
use egui_bench::prelude::*;
use elm::{CheckResult, EcuDtcs, EcuId, EcuInfo, HeaderFormat};
use elm_sim::PROFILE_NAMES;
use isotp::CanId;
use obd::{Reading, dtc_meaning, pid_info};
use serde::{Deserialize, Serialize};
use writes::{
    Function, NEVER_VERIFIED, Outcome, Report, Verified, VerifiedCar, request_id_of, same_ecu,
};

use crate::explain::{Problem, chip_words, clone_warning, verdict_words};
use crate::target::{BAUDS, Kind, Port, SIM_BUSES, Target, list_j2534, list_ports};
use crate::wmi;
use crate::worker::{Codes, Command, Connected, Event, STAGES, Timing, Vehicle, Worker};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Connect,
    Codes,
    Live,
    Vehicle,
    Settings,
}

pub const TABS: &[(Tab, &str)] = &[
    (Tab::Connect, "connect"),
    (Tab::Codes, "codes"),
    (Tab::Live, "live data"),
    (Tab::Vehicle, "vehicle"),
    (Tab::Settings, "settings"),
];

const HISTORY: usize = 120;
const ANSWER_MS: &[u64] = &[100, 250, 500, 1000, 2000, 3000, 5000, 10000];
const SEARCH_MS: &[u64] = &[2000, 5000, 10000, 15000, 30000];
const LIVE_MS: &[u64] = &[0, 100, 250, 500, 1000, 2000];
const BLE_SCAN_S: &[u64] = &[3, 5, 10, 20];

#[cfg(target_os = "android")]
const TOP_INSET: i8 = 40;
#[cfg(not(target_os = "android"))]
const TOP_INSET: i8 = 8;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub target: Target,
    pub timing: Timing,
    pub live: Vec<u8>,
}

#[derive(Clone, Debug)]
pub enum Link {
    Idle,
    Connecting(usize),
    Connected(Box<Connected>),
    Failed(Problem),
}

#[derive(Default)]
pub struct Live {
    pub picked: BTreeSet<u8>,
    pub running: bool,
    pub latest: BTreeMap<u8, Result<Reading, Problem>>,
    pub history: BTreeMap<u8, Vec<f32>>,
}

pub struct ClearDialog {
    pub ecus: Vec<CanId>,
    pub picked: usize,
    pub typed: String,
}

impl ClearDialog {
    pub fn ecu(&self) -> Option<CanId> {
        self.ecus.get(self.picked).copied()
    }

    pub fn confirmed(&self) -> bool {
        self.ecu().is_some_and(|e| same_ecu(&self.typed, e))
    }
}

pub struct App {
    installed: bool,
    wake: Arc<OnceLock<egui::Context>>,
    worker: Worker,
    pub tab: Tab,
    pub target: Target,
    pub timing: Timing,
    pub ports: Vec<Port>,
    pub j2534_devices: Vec<j2534::DeviceEntry>,
    pub link: Link,
    pub supported_problem: Option<Problem>,
    pub codes: Option<Codes>,
    pub codes_busy: bool,
    pub vehicle: Option<Vehicle>,
    pub vehicle_busy: bool,
    pub live: Live,
    pub details: bool,
    pub live_on_connect: bool,
    pub allow_writes: bool,
    pub clear_dialog: Option<ClearDialog>,
    pub clearing: bool,
    pub clear_report: Option<Report>,
    verified: Verified,
    browser: Option<Browser>,
}

fn ecu_name(ecu: &EcuId) -> String {
    match ecu {
        EcuId::Unknown(n) => format!("control unit {}", n + 1),
        other => format!("control unit {other}"),
    }
}

fn network_dir() -> std::path::PathBuf {
    if let Ok(here) = std::env::current_dir() {
        for dir in here.ancestors() {
            let sim = dir.join("data/sim");
            if sim.is_dir() {
                return sim;
            }
        }
    }
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

fn shown_value(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn pick(ui: &mut Ui, id: &str, value: &mut u64, list: &[u64], unit: &str) {
    let mut options = list.to_vec();
    if !options.contains(value) {
        options.push(*value);
        options.sort_unstable();
    }
    choice(
        ui,
        id,
        value,
        options.into_iter().map(|m| (m, format!("{m} {unit}"))),
    );
}

fn live_pid(pid: u8) -> bool {
    pid_info(pid).is_some()
}

impl App {
    pub fn new(saved: Saved) -> Self {
        let wake: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
        let w = wake.clone();
        let worker = Worker::spawn(Arc::new(move || {
            if let Some(ctx) = w.get() {
                ctx.request_repaint();
            }
        }));
        let live = Live {
            picked: saved.live.into_iter().collect(),
            ..Live::default()
        };
        App {
            installed: false,
            wake,
            worker,
            tab: Tab::Connect,
            target: saved.target,
            timing: saved.timing,
            ports: list_ports(),
            j2534_devices: list_j2534(),
            link: Link::Idle,
            supported_problem: None,
            codes: None,
            codes_busy: false,
            vehicle: None,
            vehicle_busy: false,
            live,
            details: false,
            live_on_connect: false,
            allow_writes: false,
            clear_dialog: None,
            clearing: false,
            clear_report: None,
            verified: Verified::shipped(),
            browser: None,
        }
    }

    pub fn browsing(&self) -> bool {
        self.browser.is_some()
    }

    pub fn set_allow_writes(&mut self, on: bool) {
        self.allow_writes = on;
        self.worker.send(Command::AllowWrites(on));
        if !on {
            self.clear_dialog = None;
        }
    }

    pub fn clear_targets(&self) -> Vec<CanId> {
        let Some(c) = self.connected() else {
            return Vec::new();
        };
        let mut ecus: Vec<CanId> = Vec::new();
        if let Some(codes) = &self.codes {
            for list in [&codes.stored, &codes.pending].into_iter().flatten() {
                for g in list {
                    if let Some(id) = request_id_of(&g.ecu)
                        && !ecus.contains(&id)
                    {
                        ecus.push(id);
                    }
                }
            }
        }
        if ecus.is_empty() {
            match c.protocol.header_format() {
                HeaderFormat::Can11 => ecus.push(CanId::standard(0x7E0)),
                HeaderFormat::Can29 => ecus.push(CanId::extended(0x18DA_10F1)),
                _ => {}
            }
        }
        ecus.sort_by_key(|e| e.raw());
        ecus
    }

    pub fn open_clear(&mut self) {
        let ecus = self.clear_targets();
        if !self.allow_writes || ecus.is_empty() {
            return;
        }
        self.clear_dialog = Some(ClearDialog {
            ecus,
            picked: 0,
            typed: String::new(),
        });
    }

    pub fn send_clear(&mut self) {
        let Some(d) = &self.clear_dialog else {
            return;
        };
        let Some(ecu) = d.ecu() else {
            return;
        };
        if !self.allow_writes || !d.confirmed() || self.clearing {
            return;
        }
        let typed = d.typed.clone();
        self.clear_dialog = None;
        self.clearing = true;
        self.clear_report = None;
        self.worker.send(Command::Clear { ecu, typed });
    }

    pub fn saved(&self) -> Saved {
        Saved {
            target: self.target.clone(),
            timing: self.timing,
            live: self.live.picked.iter().copied().collect(),
        }
    }

    pub fn connected(&self) -> Option<&Connected> {
        match &self.link {
            Link::Connected(c) => Some(c),
            _ => None,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.link, Link::Connecting(_))
            || self.codes_busy
            || self.vehicle_busy
            || self.clearing
    }

    pub fn connect(&mut self) {
        self.link = Link::Connecting(0);
        self.supported_problem = None;
        self.codes = None;
        self.vehicle = None;
        self.live.running = false;
        self.live.latest.clear();
        self.live.history.clear();
        self.clear_dialog = None;
        self.clear_report = None;
        self.worker
            .send(Command::Connect(Box::new(self.target.clone()), self.timing));
    }

    pub fn disconnect(&mut self) {
        self.worker.send(Command::Disconnect);
        self.link = Link::Idle;
        self.live.running = false;
        self.clear_dialog = None;
    }

    pub fn read_codes(&mut self) {
        if self.connected().is_some() {
            self.codes_busy = true;
            self.worker.send(Command::ReadCodes);
        }
    }

    pub fn read_vehicle(&mut self) {
        if self.connected().is_some() {
            self.vehicle_busy = true;
            self.worker.send(Command::ReadVehicle);
        }
    }

    pub fn start_live(&mut self) {
        let pids: Vec<u8> = self.live.picked.iter().copied().collect();
        if self.connected().is_none() || pids.is_empty() {
            return;
        }
        self.live.running = true;
        self.worker
            .send(Command::SetLiveInterval(self.timing.live_ms));
        self.worker.send(Command::StartLive(pids));
    }

    pub fn stop_live(&mut self) {
        self.live.running = false;
        self.worker.send(Command::StopLive);
    }

    fn apply(&mut self, e: Event) {
        match e {
            Event::Stage(n) => {
                if matches!(self.link, Link::Connecting(_)) {
                    self.link = Link::Connecting(n);
                }
            }
            Event::Connected(c) => {
                if self.live.picked.is_empty() {
                    self.live.picked = c
                        .supported
                        .iter()
                        .copied()
                        .filter(|p| [0x0C, 0x0D, 0x05].contains(p))
                        .collect();
                }
                self.live
                    .picked
                    .retain(|p| c.supported.contains(p) && live_pid(*p));
                self.link = Link::Connected(c);
                self.read_codes();
                self.read_vehicle();
                if self.live_on_connect {
                    self.start_live();
                }
            }
            Event::ConnectFailed(p) => {
                self.link = Link::Failed(p);
            }
            Event::SupportedFailed(p) => self.supported_problem = Some(p),
            Event::Disconnected => {
                if !matches!(self.link, Link::Connecting(_)) {
                    self.link = Link::Idle;
                }
            }
            Event::Codes(c) => {
                self.codes = Some(*c);
                self.codes_busy = false;
            }
            Event::Vehicle(v) => {
                self.vehicle = Some(*v);
                self.vehicle_busy = false;
            }
            Event::Reading(pid, r) => {
                if let Ok(reading) = &r {
                    let h = self.live.history.entry(pid).or_default();
                    h.push(reading.value as f32);
                    if h.len() > HISTORY {
                        h.remove(0);
                    }
                }
                self.live.latest.insert(pid, r);
            }
            Event::LiveStopped => self.live.running = false,
            Event::Cleared(r) => {
                self.clearing = false;
                let done = r.done();
                self.clear_report = Some(*r);
                if done {
                    self.read_codes();
                }
            }
        }
    }

    pub fn pump(&mut self) {
        for e in self.worker.poll() {
            self.apply(e);
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.installed {
            install(ui.ctx());
            let _ = self.wake.set(ui.ctx().clone());
            self.installed = true;
        }
        self.pump();
        if self.live.running {
            ui.ctx()
                .request_repaint_after(Duration::from_millis(self.timing.live_ms.max(50)));
        }
        egui::Panel::top("header")
            .frame(egui::Frame::NONE.fill(CHASSIS).inner_margin(egui::Margin {
                left: 12,
                right: 12,
                top: TOP_INSET,
                bottom: 6,
            }))
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("notice")
            .frame(egui::Frame::NONE.fill(CHASSIS).inner_margin(egui::Margin {
                left: 12,
                right: 12,
                top: 4,
                bottom: 6,
            }))
            .show(ui, |ui| self.notice(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().rect_filled(r, 0.0, CHASSIS);
            ui.painter()
                .line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, ETCH));
            egui::Frame::NONE
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 8.0;
                            let width = ui.available_width().min(900.0);
                            ui.set_max_width(width);
                            match self.tab {
                                Tab::Connect => self.connect_view(ui),
                                Tab::Codes => self.codes_view(ui),
                                Tab::Live => self.live_view(ui),
                                Tab::Vehicle => self.vehicle_view(ui),
                                Tab::Settings => self.settings_view(ui),
                            }
                        });
                });
        });
        self.clear_dialog_view(ui.ctx());
        self.browser_view(ui.ctx());
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("DIAGBENCH")
                    .font(legend_font(16.0))
                    .color(VALUE)
                    .extra_letter_spacing(2.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (text, on, fault) = match &self.link {
                    Link::Idle => ("offline", false, false),
                    Link::Connecting(_) => ("connecting", false, false),
                    Link::Connected(c) if c.adapter.is_suspect() => ("clone adapter", true, true),
                    Link::Connected(_) => ("connected", true, false),
                    Link::Failed(_) => ("failed", false, true),
                };
                lamp(ui, text, on, fault);
            });
        });
        ui.add_space(4.0);
        tabs(ui, &mut self.tab, TABS);
    }

    fn notice(&mut self, ui: &mut Ui) {
        match &self.link {
            Link::Idle => status(ui, true, "not connected"),
            Link::Connecting(n) => status(
                ui,
                true,
                &format!("connecting: {}", STAGES.get(*n).copied().unwrap_or("")),
            ),
            Link::Connected(c) => status(
                ui,
                !c.adapter.is_suspect(),
                &format!("{} on {}", c.adapter.title(), c.link),
            ),
            Link::Failed(p) => status(ui, false, &p.summary),
        }
    }

    fn problem(ui: &mut Ui, p: &Problem, details: bool) {
        status(ui, false, &p.summary);
        if details && !p.detail.is_empty() {
            hint(ui, &p.detail);
        }
    }

    fn not_connected(&mut self, ui: &mut Ui, what: &str) {
        section(ui, "not connected", "", |ui| {
            note(ui, format!("Connect to an adapter to {what}."), LEGEND);
            if ui
                .add(Key::new("go to connect").outline(VALUE).min_width(120.0))
                .clicked()
            {
                self.tab = Tab::Connect;
            }
        });
    }

    fn connect_view(&mut self, ui: &mut Ui) {
        let connecting = matches!(self.link, Link::Connecting(_));
        section(ui, "adapter link", "how the adapter is reached", |ui| {
            row(ui, "link", |ui| {
                choice(
                    ui,
                    "link",
                    &mut self.target.kind,
                    [
                        (Kind::Sim, "simulator".to_string()),
                        (Kind::Serial, "USB or Bluetooth serial".to_string()),
                        (Kind::Wifi, "Wi-Fi".to_string()),
                        (Kind::Ble, "Bluetooth LE".to_string()),
                        (Kind::J2534, "J2534 pass-thru".to_string()),
                    ],
                );
            });
            match self.target.kind {
                Kind::Sim => self.sim_rows(ui),
                Kind::Serial => self.serial_rows(ui),
                Kind::Wifi => {
                    row(ui, "address", |ui| {
                        field(ui, &mut self.target.wifi_host, "192.168.0.10");
                    });
                    row(ui, "port", |ui| {
                        field(ui, &mut self.target.wifi_port, "35000");
                    });
                    hint(ui, "Join the adapter's own Wi-Fi network first.");
                }
                Kind::Ble => {
                    row(ui, "name", |ui| {
                        field(ui, &mut self.target.ble, "address or part of the name");
                    });
                    hint(ui, "The adapter's service layout is found on its own.");
                }
                Kind::J2534 => self.j2534_rows(ui),
            }
            if let Some(p) = self.target.problem() {
                status(ui, false, &p);
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let ready = self.target.problem().is_none() && !connecting;
                if ui
                    .add(
                        Key::new("connect")
                            .solid(READOUT)
                            .min_width(120.0)
                            .enabled(ready),
                    )
                    .clicked()
                {
                    self.connect();
                }
                let open = !matches!(self.link, Link::Idle | Link::Failed(_));
                if ui
                    .add(
                        Key::new("disconnect")
                            .outline(VALUE)
                            .min_width(120.0)
                            .enabled(open),
                    )
                    .clicked()
                {
                    self.disconnect();
                }
            });
        });
        match self.link.clone() {
            Link::Idle => {}
            Link::Connecting(n) => {
                section(
                    ui,
                    "connecting",
                    "the session runs on its own thread",
                    |ui| {
                        stage_rail(ui, STAGES, Some(n), READOUT, 22.0, false);
                    },
                );
            }
            Link::Failed(p) => {
                card(
                    ui,
                    Some(FAULT),
                    |ui| {
                        Line::new().legend("could not connect").show(ui);
                    },
                    |ui| {
                        Self::problem(ui, &p, true);
                    },
                );
            }
            Link::Connected(c) => self.adapter_cards(ui, &c),
        }
    }

    fn sim_rows(&mut self, ui: &mut Ui) {
        row(ui, "car", |ui| {
            let mut options: Vec<(String, String)> =
                vec![(String::new(), "built in car (one control unit)".to_string())];
            for s in SHIPPED {
                options.push((s.name.to_string(), format!("{} network", s.name)));
            }
            let current = self.target.sim_network.trim().to_string();
            if !current.is_empty() && shipped(&current).is_none() {
                let name = std::path::Path::new(&current)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or(current.clone());
                options.push((current, format!("file {name}")));
            }
            ui.allocate_ui(
                egui::vec2((ui.available_width() - 110.0).max(120.0), KEY_H),
                |ui| {
                    choice(ui, "simulated car", &mut self.target.sim_network, options);
                },
            );
            if ui
                .add(Key::new("open file").outline(VALUE).min_width(100.0))
                .clicked()
            {
                self.browser =
                    Some(Browser::new("open a network file", network_dir()).suffixes(&["toml"]));
            }
        });
        if self.target.on_network() {
            let spec = self.target.sim_network.trim();
            match shipped(spec) {
                Some(s) => {
                    if let Ok(f) = can_net_sim::parse(s.text) {
                        hint(ui, &f.network.description);
                    }
                }
                None => hint(ui, spec),
            }
        }
        row(ui, "adapter", |ui| {
            choice(
                ui,
                "simulator profile",
                &mut self.target.sim_profile,
                PROFILE_NAMES.iter().map(|p| (p.to_string(), p.to_string())),
            );
        });
        row(ui, "car bus", |ui| {
            ui.add_enabled_ui(!self.target.on_network(), |ui| {
                choice(
                    ui,
                    "simulator bus",
                    &mut self.target.sim_bus,
                    SIM_BUSES.iter().map(|b| (b.to_string(), b.to_string())),
                );
            });
        });
        switch(
            ui,
            "moving",
            &mut self.target.sim_moving,
            "engine speed changes",
            "The simulated car changes engine speed, speed, load and throttle on every read.",
        );
        switch(
            ui,
            "accepts clear",
            &mut self.target.sim_accepts_clear,
            "the car accepts a clear",
            "Off: the simulated car refuses mode 04 with NRC 22, like a car with the engine running. On: it clears its codes.",
        );
        hint(
            ui,
            "The built in ELM327 simulator. clone is a fake v2.1 chip, slow answers after 300 ms. A network puts several control units on one CAN bus with real frame timing, from a TOML file.",
        );
    }

    fn browser_view(&mut self, ctx: &egui::Context) {
        let Some(b) = self.browser.as_mut() else {
            return;
        };
        match b.show(ctx) {
            Picked::Browsing => {}
            Picked::File(path) => {
                self.target.sim_network = path.display().to_string();
                self.browser = None;
            }
            Picked::Cancelled | Picked::Folder(_) => self.browser = None,
        }
    }

    fn modules_section(&self, ui: &mut Ui, v: &Vehicle) {
        section(
            ui,
            "control units",
            "found by a functional scan (01 00 and 3E 00)",
            |ui| {
                let found = match &v.modules {
                    Err(p) => {
                        Self::problem(ui, p, self.details);
                        return;
                    }
                    Ok(f) => f,
                };
                if found.is_empty() {
                    status(ui, false, "no control unit answered");
                }
                for f in found {
                    let named = v
                        .expected
                        .iter()
                        .find(|m| f.ecu == EcuId::Can(m.response.raw()));
                    let title = match named {
                        Some(m) => format!("{} ({})", m.name, m.kind),
                        None => ecu_name(&f.ecu),
                    };
                    Line::new()
                        .legend(&f.ecu.to_string())
                        .column(ui, LABEL_W + 8.0)
                        .measured(title)
                        .size(12.0)
                        .gap(8.0)
                        .note(f.speaks())
                        .size(11.0)
                        .wrapped(ui);
                }
                for m in &v.expected {
                    if !found.iter().any(|f| f.ecu == EcuId::Can(m.response.raw())) {
                        status(
                            ui,
                            false,
                            &format!(
                                "missing: {} {} ({}) did not answer",
                                m.response, m.name, m.kind
                            ),
                        );
                    }
                }
            },
        );
    }

    fn j2534_rows(&mut self, ui: &mut Ui) {
        row(ui, "device", |ui| {
            let mut options: Vec<(String, String)> = self
                .j2534_devices
                .iter()
                .map(|d| (d.name.clone(), d.label()))
                .collect();
            if options.is_empty() {
                options.push((String::new(), "no J2534 device found".into()));
            }
            let mut picked = self.target.j2534.clone();
            ui.allocate_ui(
                egui::vec2((ui.available_width() - 100.0).max(120.0), KEY_H),
                |ui| {
                    choice(ui, "j2534 device", &mut picked, options);
                },
            );
            if picked != self.target.j2534 && !picked.is_empty() {
                self.target.j2534 = picked;
            }
            if ui
                .add(Key::new("refresh").outline(VALUE).min_width(90.0))
                .clicked()
            {
                self.j2534_devices = list_j2534();
            }
        });
        row(ui, "library", |ui| {
            field(ui, &mut self.target.j2534, "name, or path to the .so");
        });
        let picked = self.target.j2534.trim();
        if let Some(d) = self.j2534_devices.iter().find(|d| d.name == picked) {
            hint(ui, &format!("{} ({})", d.library.display(), d.source));
            if !d.protocols.is_empty() {
                hint(ui, &format!("protocols: {}", d.protocols.join(", ")));
            }
            if let Some(p) = &d.problem {
                status(ui, false, p);
            }
            if d.name == j2534::SIM_NAME {
                switch(
                    ui,
                    "accepts clear",
                    &mut self.target.sim_accepts_clear,
                    "the car accepts a clear",
                    "Off: the simulated car refuses mode 04. On: it clears its codes.",
                );
            }
        }
        hint(
            ui,
            "Devices come from ~/.passthru/*.json and /usr/share/passthru. sim is the built in J2534 simulator library on the petrol network.",
        );
    }

    fn serial_rows(&mut self, ui: &mut Ui) {
        row(ui, "port", |ui| {
            let mut options: Vec<(String, String)> = self
                .ports
                .iter()
                .map(|p| (p.path.clone(), p.label.clone()))
                .collect();
            if options.is_empty() {
                options.push((String::new(), "no ports found".into()));
            }
            let mut picked = self.target.serial_path.clone();
            ui.allocate_ui(
                egui::vec2((ui.available_width() - 90.0).max(120.0), KEY_H),
                |ui| {
                    choice(ui, "serial port", &mut picked, options);
                },
            );
            if picked != self.target.serial_path && !picked.is_empty() {
                self.target.serial_path = picked;
            }
            if ui
                .add(Key::new("refresh").outline(VALUE).min_width(80.0))
                .clicked()
            {
                self.ports = list_ports();
            }
        });
        row(ui, "path", |ui| {
            field(
                ui,
                &mut self.target.serial_path,
                "/dev/ttyUSB0 or /dev/rfcomm0",
            );
        });
        row(ui, "baud", |ui| {
            choice(
                ui,
                "baud",
                &mut self.target.baud,
                BAUDS.iter().map(|b| (*b, b.to_string())),
            );
        });
        hint(
            ui,
            "Bluetooth classic: pair the adapter (PIN 1234), then sudo rfcomm bind 0 ADDRESS 1 and pick /dev/rfcomm0. Cheap adapters run at 38400 baud.",
        );
    }

    fn adapter_cards(&mut self, ui: &mut Ui, c: &Connected) {
        let a = &c.adapter;
        let suspect = a.is_suspect();
        card(
            ui,
            Some(if suspect { WARN } else { OK }),
            |ui| {
                Line::new().legend("adapter").show(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if suspect {
                        chip(ui, "likely clone", WARN, true);
                    } else if matches!(a.chip, elm::Chip::PassThru { .. }) {
                        chip(ui, "J2534", OK, true);
                    } else {
                        chip(ui, "no clone sign", OK, true);
                    }
                });
            },
            |ui| {
                reading(ui, "chip", chip_words(a));
                if !a.id_string.is_empty() {
                    reading(ui, "says", a.id_string.clone());
                }
                if let Some(d) = &a.description {
                    reading(ui, "description", d.clone());
                }
                if let Some(m) = &a.maker {
                    reading(ui, "maker", m.clone());
                }
                if let Some(v) = &a.voltage {
                    Line::new()
                        .legend("battery")
                        .column(ui, LABEL_W + 8.0)
                        .measured(v.clone())
                        .size(11.0)
                        .show(ui);
                }
                reading(ui, "link", c.link.clone());
                reading(ui, "protocol", c.protocol.to_string());
                ui.add_space(4.0);
                match clone_warning(a) {
                    Some(w) => note(ui, w, WARN),
                    None => note(ui, verdict_words(a), LEGEND),
                }
            },
        );
        section(
            ui,
            "checks",
            "what the adapter was asked at connect",
            |ui| {
                for check in &a.checks {
                    let ok = check.result != CheckResult::Fail;
                    status(ui, ok, &format!("{}: {}", check.name, check.detail));
                }
                for n in &c.notes {
                    hint(ui, n);
                }
            },
        );
        if let Some(p) = &self.supported_problem {
            card(
                ui,
                Some(FAULT),
                |ui| {
                    Line::new().legend("supported data").show(ui);
                },
                |ui| Self::problem(ui, p, true),
            );
        }
    }

    fn code_list(ui: &mut Ui, groups: &Result<Vec<EcuDtcs>, Problem>, details: bool) {
        match groups {
            Err(p) => Self::problem(ui, p, details),
            Ok(groups) => {
                let total: usize = groups.iter().map(|g| g.codes.len()).sum();
                if total == 0 {
                    status(ui, true, "no codes");
                    return;
                }
                let many = groups.iter().filter(|g| !g.codes.is_empty()).count() > 1;
                for g in groups.iter().filter(|g| !g.codes.is_empty()) {
                    if many {
                        Line::new().legend(&ecu_name(&g.ecu)).show(ui);
                    }
                    for code in &g.codes {
                        let m = dtc_meaning(*code);
                        Line::new()
                            .measured(code.to_string())
                            .size(13.0)
                            .gap(10.0)
                            .note(m.summary())
                            .size(11.0)
                            .wrapped(ui);
                    }
                }
            }
        }
    }

    fn codes_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "read trouble codes");
            return;
        }
        let can_clear = self.allow_writes
            && !self.clearing
            && !self.codes_busy
            && !self.clear_targets().is_empty();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    Key::new("read again")
                        .solid(READOUT)
                        .min_width(120.0)
                        .enabled(!self.codes_busy),
                )
                .clicked()
            {
                self.read_codes();
            }
            if ui
                .add(
                    Key::new("clear codes")
                        .outline(FAULT)
                        .min_width(120.0)
                        .enabled(can_clear),
                )
                .on_disabled_hover_text("Turn on Allow writes to the car in settings first.")
                .clicked()
            {
                self.open_clear();
            }
        });
        if self.allow_writes {
            hint(
                ui,
                "Clearing is a write to the car. It asks you to type the control unit's address first.",
            );
        } else {
            hint(
                ui,
                "Clearing codes is a write to the car. Writes are off: turn on Allow writes to the car in settings.",
            );
        }
        if self.clearing {
            status(ui, true, "clearing: waiting for the control unit's reply");
        }
        if let Some(r) = self.clear_report.clone() {
            self.clear_result(ui, &r);
        }
        if self.codes_busy {
            status(ui, true, "reading codes");
        }
        let Some(codes) = self.codes.clone() else {
            return;
        };
        let details = self.details;
        section(ui, "stored", "mode 03, confirmed faults", |ui| {
            Self::code_list(ui, &codes.stored, details)
        });
        section(ui, "pending", "mode 07, seen once, not confirmed", |ui| {
            Self::code_list(ui, &codes.pending, details)
        });
        section(ui, "permanent", "mode 0A, cleared only by the car", |ui| {
            Self::code_list(ui, &codes.permanent, details)
        });
        hint(
            ui,
            "The meaning shown comes from the code's own structure: system, standard or maker range, and group. Text for each single code is not shipped, as no source we may copy holds it.",
        );
    }

    fn verified_status(&self, function: &str, ecu: Option<CanId>) -> String {
        let make = self
            .vehicle
            .as_ref()
            .and_then(|v| v.vin.as_ref().ok())
            .and_then(|vin| wmi::lookup(vin))
            .map(|w| w.maker);
        let car = VerifiedCar {
            ecu,
            make,
            model: None,
        };
        self.verified.status(function, &car)
    }

    fn clear_result(&mut self, ui: &mut Ui, r: &Report) {
        let (tint, title) = match &r.outcome {
            Outcome::Done { .. } => (OK, "cleared"),
            Outcome::NotDone(_) => (FAULT, "not done"),
            Outcome::Refused(_) => (WARN, "not sent"),
        };
        card(
            ui,
            Some(tint),
            |ui| {
                Line::new()
                    .legend(&format!("clear on control unit {}", r.ecu))
                    .elided(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    chip(ui, title, tint, true);
                });
            },
            |ui| {
                let words = match &r.outcome {
                    Outcome::Done { reply } => format!(
                        "Control unit {} confirmed the clear with the positive reply {}.",
                        r.ecu,
                        writes::hex(reply)
                    ),
                    Outcome::NotDone(n) => format!("Not done: {n}."),
                    Outcome::Refused(why) => format!("Not sent: {why}."),
                };
                Line::new().note(&words).size(11.5).wrapped(ui);
                if let Some(v) = r.battery {
                    reading(ui, "battery", format!("{v:.1} V"));
                }
                if self.details
                    && let Some(sent) = &r.sent
                {
                    reading(ui, "sent", writes::hex(sent));
                }
                if ui
                    .add(Key::new("dismiss").outline(VALUE).min_width(100.0))
                    .clicked()
                {
                    self.clear_report = None;
                }
            },
        );
    }

    fn clear_dialog_view(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.clear_dialog.take() else {
            return;
        };
        let function = Function::ObdClear;
        let mut send = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("clear codes dialog")).show(ctx, |ui| {
            ui.set_width(520.0_f32.min((ctx.content_rect().width() - 48.0).max(200.0)));
            modal_title(ui, "clear trouble codes");
            if d.ecus.len() > 1 {
                row(ui, "control unit", |ui| {
                    choice(
                        ui,
                        "control unit",
                        &mut d.picked,
                        d.ecus.iter().enumerate().map(|(i, e)| (i, e.to_string())),
                    );
                });
            }
            let ecu = d.ecu().expect("a dialog has a control unit");
            let answers = writes::response_id(ecu)
                .map(|r| format!(" (answers as {r})"))
                .unwrap_or_default();
            Line::new()
                .legend("control unit")
                .column(ui, LABEL_W + 8.0)
                .measured(format!("{ecu}{answers}"))
                .size(13.0)
                .wrapped(ui);
            Line::new()
                .note(format!(
                    "This sends OBD mode 04 to control unit {ecu} only. What is lost there:"
                ))
                .size(11.5)
                .wrapped(ui);
            for lost in function.loses() {
                status(ui, false, lost);
            }
            for kept in function.keeps() {
                hint(ui, &format!("Kept: {kept}."));
            }
            let verified = self.verified_status(function.id(), Some(ecu));
            let tint = if verified == NEVER_VERIFIED { WARN } else { OK };
            note(ui, format!("This function is {verified}."), tint);
            ui.add_space(4.0);
            Line::new()
                .note(format!("Type {ecu} to confirm."))
                .size(11.5)
                .wrapped(ui);
            let typed = field(ui, &mut d.typed, "control unit address");
            if !d.typed.trim().is_empty() && !d.confirmed() {
                status(ui, false, &format!("that is not {ecu}"));
            }
            let enter = typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            footer(ui, |ui| {
                if ui
                    .add(
                        Key::new("send clear")
                            .solid(FAULT)
                            .min_width(120.0)
                            .enabled(d.confirmed()),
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
            if enter && d.confirmed() {
                send = true;
            }
        });
        if cancel || (modal.should_close() && !send) {
            return;
        }
        self.clear_dialog = Some(d);
        if send {
            self.send_clear();
        }
    }

    fn live_view(&mut self, ui: &mut Ui) {
        let Some(c) = self.connected() else {
            self.not_connected(ui, "read live data");
            return;
        };
        let supported: Vec<u8> = c
            .supported
            .iter()
            .copied()
            .filter(|p| live_pid(*p))
            .collect();
        section(ui, "values", "pick what to read", |ui| {
            if supported.is_empty() {
                match &self.supported_problem {
                    Some(p) => Self::problem(ui, p, self.details),
                    None => note(
                        ui,
                        "The car reported no values this build can decode.",
                        LEGEND,
                    ),
                }
            }
            ui.horizontal_wrapped(|ui| {
                for pid in &supported {
                    let info = pid_info(*pid).expect("filtered");
                    let on = self.live.picked.contains(pid);
                    let label = format!("{pid:02X} {}", info.name);
                    let r = toggle(ui, &label.to_lowercase(), on);
                    let name = label.clone();
                    r.widget_info(move || {
                        egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &name)
                    });
                    if r.clicked() {
                        if on {
                            self.live.picked.remove(pid);
                        } else {
                            self.live.picked.insert(*pid);
                        }
                        if self.live.running {
                            self.start_live();
                        }
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if self.live.running {
                    if ui
                        .add(Key::new("stop").outline(FAULT).min_width(120.0))
                        .clicked()
                    {
                        self.stop_live();
                    }
                } else if ui
                    .add(
                        Key::new("start")
                            .solid(READOUT)
                            .min_width(120.0)
                            .enabled(!self.live.picked.is_empty()),
                    )
                    .clicked()
                {
                    self.start_live();
                }
            });
        });
        let picked: Vec<u8> = self.live.picked.iter().copied().collect();
        for pid in picked {
            let Some(info) = pid_info(pid) else { continue };
            let latest = self.live.latest.get(&pid).cloned();
            let history = self.live.history.get(&pid).cloned().unwrap_or_default();
            let rail = match &latest {
                Some(Ok(_)) => Some(TRACE),
                Some(Err(_)) => Some(FAULT),
                None => None,
            };
            card(
                ui,
                rail,
                |ui| {
                    Line::new()
                        .legend(&format!("{pid:02X} {}", info.name))
                        .elided(ui);
                },
                |ui| {
                    match &latest {
                        Some(Ok(r)) => {
                            Line::new()
                                .measured(shown_value(r.value))
                                .size(20.0)
                                .gap(6.0)
                                .note(r.unit)
                                .size(11.0)
                                .show(ui);
                        }
                        Some(Err(p)) => Self::problem(ui, p, self.details),
                        None => {
                            Line::new().note("press start to read").size(11.0).show(ui);
                        }
                    }
                    if history.len() > 1 {
                        let lo = history.iter().copied().fold(f32::INFINITY, f32::min);
                        let hi = history.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                        let pad = ((hi - lo) * 0.1).max(1.0);
                        ui.add(
                            Trace::new(&history)
                                .size(egui::vec2(ui.available_width(), 44.0))
                                .range(lo - pad, hi + pad)
                                .filled(true),
                        );
                    }
                },
            );
        }
    }

    fn info_list(ui: &mut Ui, label: &str, list: &Result<Vec<EcuInfo>, Problem>, details: bool) {
        match list {
            Err(p) => {
                Line::new().legend(label).show(ui);
                Self::problem(ui, p, details);
            }
            Ok(list) if list.iter().all(|e| e.values.is_empty()) => {
                reading(ui, label, "not reported");
            }
            Ok(list) => {
                let many = list.len() > 1;
                for e in list {
                    for v in &e.values {
                        let text = if many {
                            format!("{v} ({})", ecu_name(&e.ecu))
                        } else {
                            v.clone()
                        };
                        Line::new()
                            .legend(label)
                            .column(ui, LABEL_W + 8.0)
                            .measured(text)
                            .size(11.0)
                            .wrapped(ui);
                    }
                }
            }
        }
    }

    fn vehicle_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "read the vehicle information");
            return;
        }
        if ui
            .add(
                Key::new("read vehicle")
                    .solid(READOUT)
                    .min_width(120.0)
                    .enabled(!self.vehicle_busy),
            )
            .clicked()
        {
            self.read_vehicle();
        }
        if self.vehicle_busy {
            status(ui, true, "reading vehicle information");
        }
        let Some(v) = self.vehicle.clone() else {
            return;
        };
        let details = self.details;
        let suspect = self.connected().is_some_and(|c| c.adapter.is_suspect());
        let damaged = [
            v.vin.as_ref().err(),
            v.calibration_ids.as_ref().err(),
            v.cvns.as_ref().err(),
        ]
        .into_iter()
        .flatten()
        .any(|p| p.summary.contains("damaged or incomplete"));
        if suspect && damaged {
            note(
                ui,
                "This adapter is probably a clone, and clones often cut long answers short. A genuine ELM327 or an STN adapter should read these.",
                WARN,
            );
        }
        section(ui, "identity", "mode 09 PID 02", |ui| match &v.vin {
            Ok(vin) => {
                Line::new()
                    .legend("vin")
                    .column(ui, LABEL_W + 8.0)
                    .measured(vin.clone())
                    .size(14.0)
                    .wrapped(ui);
                match wmi::lookup(vin) {
                    Some(w) => {
                        reading(ui, "maker", w.maker);
                        reading(ui, "country", w.country);
                    }
                    None => hint(
                        ui,
                        &format!(
                            "Maker unknown: {} is not in the {} entry sample of the NHTSA vPIC table shipped so far.",
                            vin.get(..3).unwrap_or(vin),
                            wmi::table_size()
                        ),
                    ),
                }
            }
            Err(p) => Self::problem(ui, p, details),
        });
        section(ui, "calibration", "mode 09 PIDs 04 and 06", |ui| {
            Self::info_list(ui, "cal id", &v.calibration_ids, details);
            Self::info_list(ui, "cvn", &v.cvns, details);
        });
        self.modules_section(ui, &v);
    }

    fn settings_view(&mut self, ui: &mut Ui) {
        section(ui, "timing", "how long to wait for the adapter", |ui| {
            row_help(
                ui,
                "answer timeout",
                "How long to wait for each answer. Slow K-line cars and clones need more. A clone found at connect gets twice this.",
                |ui| {
                    pick(
                        ui,
                        "answer timeout",
                        &mut self.timing.answer_ms,
                        ANSWER_MS,
                        "ms",
                    );
                },
            );
            row_help(
                ui,
                "search timeout",
                "How long the adapter may search for the car's protocol on connect.",
                |ui| {
                    pick(
                        ui,
                        "search timeout",
                        &mut self.timing.search_ms,
                        SEARCH_MS,
                        "ms",
                    );
                },
            );
            let before = self.timing.live_ms;
            row_help(
                ui,
                "live pause",
                "The pause between rounds of live data. Every value is read once per round.",
                |ui| {
                    pick(ui, "live pause", &mut self.timing.live_ms, LIVE_MS, "ms");
                },
            );
            if before != self.timing.live_ms {
                self.worker
                    .send(Command::SetLiveInterval(self.timing.live_ms));
            }
            row_help(
                ui,
                "LE scan",
                "How long to look for a Bluetooth LE adapter.",
                |ui| {
                    pick(ui, "LE scan", &mut self.timing.ble_scan_s, BLE_SCAN_S, "s");
                },
            );
            hint(ui, "Timeouts apply from the next connect.");
        });
        section(ui, "messages", "", |ui| {
            switch(
                ui,
                "details",
                &mut self.details,
                "show the adapter's own words",
                "Errors show the command and the raw answer under the plain message.",
            );
        });
        section(ui, "writes", "clearing codes and tests", |ui| {
            let mut on = self.allow_writes;
            switch(
                ui,
                "writes",
                &mut on,
                "Allow writes to the car",
                "Off by default and off again at every start. Even when on, each write asks you to type the control unit's address, and the battery must read 11.5 V or more.",
            );
            if on != self.allow_writes {
                self.set_allow_writes(on);
            }
            if self.allow_writes {
                status(
                    ui,
                    false,
                    "on: clearing codes can be sent, after a confirmation per control unit",
                );
            } else {
                status(ui, true, "off: nothing is written to the car");
            }
            hint(
                ui,
                &format!(
                    "Clear codes (OBD mode 04): {}.",
                    self.verified_status(Function::ObdClear.id(), None)
                ),
            );
        });
        section(ui, "data", "what this build ships", |ui| {
            hint(
                ui,
                "Generic OBD-II only: service 01 formulas, the code structure, and a small sample of the NHTSA vPIC maker table. No maker data.",
            );
        });
    }
}
