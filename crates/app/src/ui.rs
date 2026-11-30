use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use can_net_sim::shipped::{SHIPPED, shipped};
use egui::{Align, Layout, Stroke, Ui};
use egui_bench::browser::{Browser, Picked};
use egui_bench::prelude::*;
use elm::{CheckResult, EcuDtcs, EcuId, EcuInfo, EcuReadiness, EcuTests, HeaderFormat};
use elm_sim::PROFILE_NAMES;
use isotp::CanId;
use link::{BluetoothState, BtDevice, UsbDeviceInfo};
use obd::{Reading, dtc_meaning, pid_info};
use serde::{Deserialize, Serialize};
use writes::{
    Function, NEVER_VERIFIED, Outcome, Report, Verified, VerifiedCar, request_id_of, same_ecu,
};

use crate::devices::{self, SharedDevices, bt_label, usb_label};
use crate::explain::{Problem, chip_words, clone_warning, verdict_words};
use crate::export::{Sample, csv, file_stamp, header, row as csv_row};
use crate::store::Store;
use crate::target::{
    BAUDS, CAN_BITRATES, J2534_SIM_NAME, J2534Entry, Kind, Port, SIM_BUSES, Target,
    XTOOL_SIM_PREFIX, list_j2534, list_ports,
};
use crate::wmi;
use crate::worker::{Codes, Command, Connected, Event, STAGES, Timing, Vehicle, Worker};

mod battery_view;
pub mod coding_view;
mod flash_view;
mod logging_view;
mod modes_view;
mod modules_view;
pub mod tuning_view;

pub use flash_view::{FlashKind, FlashState};
pub use logging_view::Logging;
pub use modules_view::{AUTO_PROFILE, ModulesView};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Connect,
    Modules,
    Codes,
    Readiness,
    Tests,
    Live,
    Logging,
    Battery,
    Tuning,
    Flash,
    Coding,
    Log,
    Vehicle,
    Settings,
}

pub const TABS: &[(Tab, &str)] = &[
    (Tab::Connect, "connect"),
    (Tab::Modules, "modules"),
    (Tab::Codes, "codes"),
    (Tab::Readiness, "readiness"),
    (Tab::Tests, "tests"),
    (Tab::Live, "live data"),
    (Tab::Logging, "logging"),
    (Tab::Battery, "battery"),
    (Tab::Tuning, "tuning"),
    (Tab::Flash, "flash"),
    (Tab::Coding, "coding"),
    (Tab::Log, "export"),
    (Tab::Vehicle, "vehicle"),
    (Tab::Settings, "settings"),
];

const HISTORY: usize = 120;
const ANSWER_MS: &[u64] = &[100, 250, 500, 1000, 2000, 3000, 5000, 10000];
const SEARCH_MS: &[u64] = &[2000, 5000, 10000, 15000, 30000];
const LIVE_MS: &[u64] = &[0, 100, 250, 500, 1000, 2000];
const BLE_SCAN_S: &[u64] = &[3, 5, 10, 20];
const TRIP_MS: &[u64] = &[100, 500, 1000, 2000, 5000, 10000, 30000, 60000];
const MAX_SAMPLES: usize = 5000;
pub const J2534_NOT_RECORDED: &str =
    "Record covers ELM327 adapters and recordings only. A J2534 session is not recorded.";
pub const XTOOL_NOT_RECORDED: &str =
    "Record covers ELM327 adapters and recordings only. An XTOOL A30M session is not recorded.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Network,
    Recording,
    ExportFolder,
    ModuleExport,
    LogExport,
    LogProfile,
    Definition,
    Image,
    Coding,
}

pub struct Trip {
    pub path: PathBuf,
    pub pids: Vec<u8>,
    pub started: Instant,
    pub last: Option<Instant>,
    pub rows: usize,
    pub bytes: usize,
    file: std::fs::File,
}

impl Trip {
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

fn size_words(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} kB", bytes as f64 / 1024.0)
    }
}

fn data_dir() -> PathBuf {
    let home = crate::legacy::data_base_here().unwrap_or_else(std::env::temp_dir);
    crate::legacy::data_dir_in(&home)
}

#[cfg(target_os = "android")]
const TOP_INSET: i8 = 40;
#[cfg(not(target_os = "android"))]
const TOP_INSET: i8 = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub target: Target,
    pub timing: Timing,
    pub live: Vec<u8>,
    pub scrub: bool,
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            target: Target::default(),
            timing: Timing::default(),
            live: Vec::new(),
            scrub: true,
        }
    }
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
    pub j2534_devices: Vec<J2534Entry>,
    pub link: Link,
    pub supported_problem: Option<Problem>,
    pub codes: Option<Codes>,
    pub codes_busy: bool,
    pub vehicle: Option<Vehicle>,
    pub vehicle_busy: bool,
    pub battery: Option<crate::worker::BatteryRead>,
    pub battery_busy: bool,
    pub battery_at: Option<Instant>,
    pub battery_pick: Option<String>,
    pub readiness: Option<Result<Vec<EcuReadiness>, Problem>>,
    pub readiness_busy: bool,
    pub tests: Option<Result<Vec<EcuTests>, Problem>>,
    pub tests_busy: bool,
    pub live: Live,
    pub details: bool,
    pub live_on_connect: bool,
    pub scan_on_connect: bool,
    pub allow_writes: bool,
    pub clear_dialog: Option<ClearDialog>,
    pub clearing: bool,
    pub clear_report: Option<Report>,
    verified: Verified,
    browser: Option<(Pick, Browser)>,
    devices: SharedDevices,
    pub phone: PhoneDevices,
    store: Option<Store>,
    pub record: bool,
    pub scrub: bool,
    pub dir: PathBuf,
    pub saved_note: Option<Result<(PathBuf, usize), String>>,
    pub samples: Vec<Sample>,
    pub export_note: Option<Result<PathBuf, String>>,
    pub trip: Option<Trip>,
    pub trip_ms: u64,
    pub trip_note: Option<Result<PathBuf, String>>,
    pub modules: Option<modules::Scan>,
    pub modules_busy: bool,
    pub modules_progress: Option<modules::Progress>,
    pub modules_profile: String,
    pub modules_sort: modules::Sort,
    pub modules_view_kind: ModulesView,
    pub modules_note: Option<Result<(PathBuf, PathBuf), String>>,
    pub module_open: Option<CanId>,
    pub module_detail: Option<crate::worker::ModuleDetail>,
    pub module_detail_busy: bool,
    pub tuning: tuning_view::Tuning,
    pub logging: Logging,
    pub coding: coding_view::Coding,
    pub flash: FlashState,
    pub doip_found: Option<Result<Vec<doip::Vehicle>, String>>,
    doip_scan: Option<mpsc::Receiver<Result<Vec<doip::Vehicle>, String>>>,
}

pub struct PhoneDevices {
    pub bluetooth: BluetoothState,
    pub paired: Result<Vec<BtDevice>, String>,
    pub usb: Vec<UsbDeviceInfo>,
    pub seen: Option<Result<Vec<BtDevice>, String>>,
    scan: Option<mpsc::Receiver<Result<Vec<BtDevice>, String>>>,
    checked: Option<Instant>,
    asked: bool,
}

impl Default for PhoneDevices {
    fn default() -> Self {
        PhoneDevices {
            bluetooth: BluetoothState::NoAdapter,
            paired: Ok(Vec::new()),
            usb: Vec::new(),
            seen: None,
            scan: None,
            checked: None,
            asked: false,
        }
    }
}

const DEVICE_REFRESH: Duration = Duration::from_secs(1);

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
        .or_else(|| std::env::var_os("USERPROFILE"))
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

pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Sim => "simulator",
        Kind::Serial => "USB or Bluetooth serial",
        Kind::Wifi => "Wi-Fi",
        Kind::Ble => "Bluetooth LE",
        Kind::Bluetooth => "Bluetooth classic",
        Kind::Usb => "USB",
        Kind::J2534 => "J2534 pass-thru",
        Kind::Xtool => "XTOOL A30M",
        Kind::Slcan => "CAN serial (slcan)",
        Kind::GsUsb => "CAN USB (gs_usb)",
        Kind::Doip => "DoIP Ethernet",
        Kind::Replay => "recording",
    }
}

impl App {
    pub fn new(saved: Saved) -> Self {
        Self::with_devices(saved, devices::platform())
    }

    pub fn with_devices(saved: Saved, devices: SharedDevices) -> Self {
        let wake: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
        let w = wake.clone();
        let worker = Worker::spawn(
            Arc::new(move || {
                if let Some(ctx) = w.get() {
                    ctx.request_repaint();
                }
            }),
            devices.clone(),
        );
        let saved_scrub = saved.scrub;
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
            battery: None,
            battery_busy: false,
            battery_at: None,
            battery_pick: None,
            readiness: None,
            readiness_busy: false,
            tests: None,
            tests_busy: false,
            live,
            details: false,
            live_on_connect: false,
            scan_on_connect: false,
            allow_writes: false,
            clear_dialog: None,
            clearing: false,
            clear_report: None,
            verified: Verified::shipped(),
            browser: None,
            record: false,
            scrub: saved_scrub,
            dir: data_dir(),
            saved_note: None,
            samples: Vec::new(),
            export_note: None,
            trip: None,
            trip_ms: 1000,
            trip_note: None,
            modules: None,
            modules_busy: false,
            modules_progress: None,
            modules_profile: AUTO_PROFILE.to_string(),
            modules_sort: modules::Sort::Address,
            modules_view_kind: ModulesView::List,
            modules_note: None,
            module_open: None,
            module_detail: None,
            module_detail_busy: false,
            tuning: tuning_view::Tuning::default(),
            logging: Logging::default(),
            coding: coding_view::Coding::default(),
            flash: FlashState::default(),
            doip_found: None,
            doip_scan: None,
            devices,
            phone: PhoneDevices::default(),
            store: None,
        }
    }

    pub fn set_record(&mut self, on: bool) {
        self.record = on;
        self.send_record();
    }

    fn send_record(&self) {
        self.worker.send(Command::Record {
            on: self.record,
            scrub: self.scrub,
            dir: self.dir.clone(),
        });
    }

    pub fn export_csv(&mut self, dir: &std::path::Path) {
        let pids: Vec<u8> = self.live.picked.iter().copied().collect();
        let path = dir.join(format!("livedata-{}.csv", file_stamp(SystemTime::now())));
        let result = std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(&path, csv(&pids, &self.samples)))
            .map(|_| path.clone())
            .map_err(|e| format!("could not write {}: {e}", path.display()));
        self.export_note = Some(result);
    }

    pub fn start_trip(&mut self) {
        if self.connected().is_none() || self.live.picked.is_empty() || self.trip.is_some() {
            return;
        }
        let pids: Vec<u8> = self.live.picked.iter().copied().collect();
        let path = self
            .dir
            .join(format!("trip-{}.csv", file_stamp(SystemTime::now())));
        let head = format!("{}\n", header(&pids));
        let opened = std::fs::create_dir_all(&self.dir)
            .and_then(|_| std::fs::File::create(&path))
            .and_then(|mut f| f.write_all(head.as_bytes()).map(|_| f));
        match opened {
            Ok(file) => {
                self.trip = Some(Trip {
                    path,
                    pids,
                    started: Instant::now(),
                    last: None,
                    rows: 0,
                    bytes: head.len(),
                    file,
                });
                self.trip_note = None;
                if !self.live.running {
                    self.start_live();
                }
            }
            Err(e) => {
                self.trip_note = Some(Err(format!("could not write {}: {e}", path.display())));
            }
        }
    }

    pub fn stop_trip(&mut self) {
        if let Some(t) = self.trip.take() {
            let _ = t.file.sync_all();
            self.trip_note = Some(Ok(t.path));
        }
    }

    fn log_trip(&mut self, s: &Sample) {
        let Some(t) = &mut self.trip else {
            return;
        };
        let due = t
            .last
            .is_none_or(|l| l.elapsed() >= Duration::from_millis(self.trip_ms));
        if !due {
            return;
        }
        let line = format!("{}\n", csv_row(s.at, &t.pids, &s.values));
        match t.file.write_all(line.as_bytes()) {
            Ok(()) => {
                t.last = Some(Instant::now());
                t.rows += 1;
                t.bytes += line.len();
            }
            Err(e) => {
                let path = t.path.display().to_string();
                self.trip = None;
                self.trip_note = Some(Err(format!("could not write {path}: {e}")));
            }
        }
    }

    pub fn with_store(mut self, store: Store) -> Self {
        self.store = Some(store);
        self
    }

    fn keep_settings(&mut self) {
        let saved = self.saved();
        if let Some(s) = self.store.as_mut()
            && let Err(e) = s.keep(&saved)
        {
            log::warn!("could not keep settings in {}: {e}", s.path().display());
        }
    }

    pub fn refresh_devices(&mut self) {
        let d = &self.devices;
        self.phone.bluetooth = d.bluetooth();
        self.phone.paired = d.paired();
        self.phone.usb = d.usb();
        self.phone.checked = Some(Instant::now());
    }

    fn refresh_devices_now_and_then(&mut self) {
        let wanted = matches!(
            self.target.kind,
            Kind::Bluetooth | Kind::Usb | Kind::Ble | Kind::Xtool | Kind::Slcan | Kind::GsUsb
        ) && self.tab == Tab::Connect;
        let stale = self
            .phone
            .checked
            .is_none_or(|t| t.elapsed() >= DEVICE_REFRESH);
        if wanted && stale {
            self.refresh_devices();
        }
        if wanted
            && matches!(self.target.kind, Kind::Bluetooth | Kind::Ble)
            && self.phone.bluetooth == BluetoothState::Denied
            && !self.phone.asked
        {
            self.phone.asked = true;
            self.devices.ask_bluetooth();
        }
    }

    pub fn link_problem(&self) -> Option<String> {
        match self.target.kind {
            Kind::Ble => self.devices.ble_missing(),
            _ => None,
        }
        .or_else(|| match self.target.kind {
            Kind::Bluetooth | Kind::Ble
                if self.devices.lists_ble()
                    && self.phone.checked.is_some()
                    && self.phone.bluetooth == BluetoothState::NoAdapter =>
            {
                Some("this phone has no Bluetooth: use USB or Wi-Fi".into())
            }
            Kind::Xtool if self.devices.lists_ble() && self.target.xtool.trim().is_empty() => {
                Some(crate::target::XTOOL_PICK_PAIRED.into())
            }
            Kind::Usb
                if self.phone.checked.is_some()
                    && !self.target.usb.is_empty()
                    && !self.phone.usb.iter().any(|d| d.name == self.target.usb) =>
            {
                Some("the picked USB adapter is not plugged in".into())
            }
            Kind::Usb => self
                .phone
                .usb
                .iter()
                .find(|d| d.name == self.target.usb)
                .filter(|d| link::chip_for(d.vid, d.pid, d.cdc).is_none())
                .map(|_| "pick a USB serial adapter".to_string()),
            _ => None,
        })
        .or_else(|| self.target.problem())
    }

    pub fn start_ble_scan(&mut self) {
        if self.phone.scan.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let devices = self.devices.clone();
        let scan = Duration::from_secs(self.timing.ble_scan_s);
        let wake = self.wake.clone();
        std::thread::Builder::new()
            .name("vehiclebench-ble-scan".into())
            .spawn(move || {
                let _ = tx.send(devices.ble_scan(scan));
                if let Some(ctx) = wake.get() {
                    ctx.request_repaint();
                }
            })
            .expect("spawn scan thread");
        self.phone.scan = Some(rx);
    }

    pub fn scanning(&self) -> bool {
        self.phone.scan.is_some()
    }

    fn poll_scan(&mut self) {
        let Some(rx) = &self.phone.scan else {
            return;
        };
        match rx.try_recv() {
            Ok(r) => {
                self.phone.seen = Some(r);
                self.phone.scan = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.phone.scan = None,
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
            self.coding.dialog = None;
            self.flash.dialog = None;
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
            scrub: self.scrub,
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
            || self.coding.busy
            || self.flash.running.is_some()
    }

    pub fn connect(&mut self) {
        self.link = Link::Connecting(0);
        self.supported_problem = None;
        self.codes = None;
        self.vehicle = None;
        self.battery = None;
        self.battery_busy = false;
        self.live.running = false;
        self.live.latest.clear();
        self.live.history.clear();
        self.samples.clear();
        self.clear_dialog = None;
        self.clear_report = None;
        self.coding.reset();
        self.worker
            .send(Command::Connect(Box::new(self.target.clone()), self.timing));
    }

    pub fn disconnect(&mut self) {
        self.worker.send(Command::Disconnect);
        self.link = Link::Idle;
        self.live.running = false;
        self.clear_dialog = None;
        self.coding.reset();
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

    pub fn read_readiness(&mut self) {
        if self.connected().is_some() {
            self.readiness_busy = true;
            self.worker.send(Command::ReadReadiness);
        }
    }

    pub fn read_tests(&mut self) {
        if self.connected().is_some() {
            self.tests_busy = true;
            self.worker.send(Command::ReadTests);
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
                self.read_readiness();
                self.read_tests();
                if self.live_on_connect {
                    self.start_live();
                }
                if self.scan_on_connect {
                    self.scan_modules();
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
            Event::Battery(b) => self.take_battery(*b),
            Event::Vehicle(v) => {
                self.vehicle = Some(*v);
                self.vehicle_busy = false;
            }
            Event::Readiness(r) => {
                self.readiness = Some(r);
                self.readiness_busy = false;
            }
            Event::Tests(t) => {
                self.tests = Some(t);
                self.tests_busy = false;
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
            Event::LogRow(t, values) => self.logging.take_row(t, values),
            Event::LogStopped => self.logging.running = false,
            Event::LiveStopped => {
                self.live.running = false;
                self.stop_trip();
            }
            Event::Sample(s) => {
                self.log_trip(&s);
                self.samples.push(s);
                if self.samples.len() > MAX_SAMPLES {
                    self.samples.remove(0);
                }
            }
            Event::Saved(r) => self.saved_note = Some(r),
            Event::CodingRead(r) => self.take_coding_read(*r),
            Event::CodingWritten(r) => self.take_coding_report(*r),
            Event::ScanProgress(p) => self.modules_progress = Some(p),
            Event::Modules(s) => {
                self.modules = Some(*s);
                self.modules_busy = false;
                self.modules_progress = None;
            }
            Event::ModuleDetail(d) => self.take_module_detail(*d),
            Event::FlashStep(s) => self.take_flash_step(s),
            Event::Flashed(d) => {
                self.take_flashed(*d);
            }
            Event::Cleared(r) => {
                self.clearing = false;
                let done = r.done();
                self.clear_report = Some(*r);
                if done {
                    self.read_codes();
                    self.read_readiness();
                    self.read_tests();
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
        self.poll_scan();
        self.refresh_devices_now_and_then();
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
                            let width = if matches!(
                                self.tab,
                                Tab::Battery
                                    | Tab::Modules
                                    | Tab::Tuning
                                    | Tab::Logging
                                    | Tab::Flash
                                    | Tab::Coding
                            ) {
                                ui.available_width()
                            } else {
                                ui.available_width().min(900.0)
                            };
                            ui.set_max_width(width);
                            match self.tab {
                                Tab::Connect => self.connect_view(ui),
                                Tab::Modules => self.modules_view(ui),
                                Tab::Codes => self.codes_view(ui),
                                Tab::Readiness => self.readiness_view(ui),
                                Tab::Tests => self.tests_view(ui),
                                Tab::Live => self.live_view(ui),
                                Tab::Battery => self.battery_view(ui),
                                Tab::Tuning => self.tuning_tab(ui),
                                Tab::Logging => self.logging_view(ui),
                                Tab::Coding => self.coding_view(ui),
                                Tab::Flash => self.flash_view(ui),
                                Tab::Log => self.log_view(ui),
                                Tab::Vehicle => self.vehicle_view(ui),
                                Tab::Settings => self.settings_view(ui),
                            }
                        });
                });
        });
        self.clear_dialog_view(ui.ctx());
        self.coding_dialog_view(ui.ctx());
        self.module_dialog(ui.ctx());
        self.tuning.save_modal(ui.ctx(), &self.dir.clone());
        self.flash_dialog_view(ui.ctx());
        self.browser_view(ui.ctx());
        self.keep_settings();
        if matches!(self.target.kind, Kind::Bluetooth | Kind::Usb) && self.tab == Tab::Connect {
            ui.ctx().request_repaint_after(DEVICE_REFRESH);
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("VEHICLEBENCH")
                    .font(legend_font(16.0))
                    .color(VALUE)
                    .extra_letter_spacing(2.0),
            );
            let mut on = self.record;
            ui.checkbox(&mut on, "Record")
                .on_hover_text("Write every line sent to and read from the adapter to a log file");
            if on != self.record {
                self.set_record(on);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (text, on, fault) = match &self.link {
                    Link::Idle => ("offline", false, false),
                    Link::Connecting(_) => ("connecting", false, false),
                    Link::Connected(c) if c.adapter.is_suspect() => ("clone adapter", true, true),
                    Link::Connected(_) => ("connected", true, false),
                    Link::Failed(_) => ("failed", false, true),
                };
                lamp(ui, text, on, fault);
                if self.record {
                    lamp(ui, "recording", true, true);
                }
            });
        });
        if self.record && self.target.kind == Kind::J2534 {
            status(ui, false, J2534_NOT_RECORDED);
        }
        if self.record && self.target.kind == Kind::Xtool {
            status(ui, false, XTOOL_NOT_RECORDED);
        }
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
                let kinds = self.devices.kinds();
                choice(
                    ui,
                    "link",
                    &mut self.target.kind,
                    kinds
                        .into_iter()
                        .chain([Kind::Replay])
                        .map(|k| (k, kind_name(k).to_string())),
                );
            });
            match self.target.kind {
                Kind::Sim => self.sim_rows(ui),
                Kind::Serial => self.serial_rows(ui),
                Kind::Bluetooth => self.bluetooth_rows(ui),
                Kind::Usb => self.usb_rows(ui),
                Kind::Wifi => {
                    row(ui, "address", |ui| {
                        field(ui, &mut self.target.wifi_host, "192.168.0.10");
                    });
                    row(ui, "port", |ui| {
                        field(ui, &mut self.target.wifi_port, "35000");
                    });
                    hint(ui, "Join the adapter's own Wi-Fi network first.");
                }
                Kind::Replay => {
                    row(ui, "file", |ui| {
                        ui.allocate_ui(
                            egui::vec2((ui.available_width() - 110.0).max(120.0), KEY_H),
                            |ui| {
                                field(ui, &mut self.target.replay_path, "path to a recording");
                            },
                        );
                        if ui
                            .add(Key::new("open a recording").outline(VALUE).min_width(100.0))
                            .clicked()
                        {
                            self.browser = Some((
                                Pick::Recording,
                                Browser::new("open a recording", self.dir.clone())
                                    .suffixes(&["log", "txt"]),
                            ));
                        }
                    });
                    hint(
                        ui,
                        "A log made by Record or by --record. It answers like the car did, and never writes to anything.",
                    );
                }
                Kind::Ble => self.ble_rows(ui),
                Kind::J2534 => self.j2534_rows(ui),
                Kind::Xtool => self.xtool_rows(ui),
                Kind::Slcan => self.slcan_rows(ui),
                Kind::GsUsb => self.gsusb_rows(ui),
                Kind::Doip => self.doip_rows(ui),
            }
            let problem = self.link_problem();
            if let Some(p) = &problem {
                status(ui, false, p);
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let ready = problem.is_none() && !connecting;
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
                self.browser = Some((
                    Pick::Network,
                    Browser::new("open a network file", network_dir()).suffixes(&["toml"]),
                ));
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

    fn tuning_tab(&mut self, ui: &mut Ui) {
        let want = self.tuning.view(ui);
        let (pick, title, suffixes): (Pick, &str, &[&str]) = match want {
            Some(tuning_view::Want::Definition) => (
                Pick::Definition,
                "open a definition",
                &["toml", "xdf", "xml"],
            ),
            Some(tuning_view::Want::Image) => (
                Pick::Image,
                "open a calibration image",
                &["bin", "ori", "rom", "mod"],
            ),
            None => return,
        };
        self.browser = Some((
            pick,
            Browser::new(title, self.dir.clone()).suffixes(suffixes),
        ));
    }

    fn browser_view(&mut self, ctx: &egui::Context) {
        let Some((pick, b)) = self.browser.as_mut() else {
            return;
        };
        let pick = *pick;
        match b.show(ctx) {
            Picked::Browsing => {}
            Picked::File(path) => {
                match pick {
                    Pick::Network => self.target.sim_network = path.display().to_string(),
                    Pick::Recording => self.target.replay_path = path.display().to_string(),
                    Pick::ExportFolder | Pick::ModuleExport | Pick::LogExport => {}
                    Pick::LogProfile => self.logging.import(&path),
                    Pick::Definition => self.tuning.take(tuning_view::Want::Definition, &path),
                    Pick::Image => self.tuning.take(tuning_view::Want::Image, &path),
                    Pick::Coding => self.coding.import(&path),
                }
                self.browser = None;
            }
            Picked::Folder(dir) => {
                if pick == Pick::ExportFolder {
                    self.export_csv(&dir);
                }
                if pick == Pick::LogExport {
                    self.export_log_csv(&dir);
                }
                if pick == Pick::ModuleExport {
                    self.export_modules(&dir);
                }
                self.browser = None;
            }
            Picked::Cancelled => self.browser = None,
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
                .map(|d| (d.name.clone(), d.label.clone()))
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
            field(
                ui,
                &mut self.target.j2534,
                "name, or path to the .dll or .so",
            );
        });
        let picked = self.target.j2534.trim();
        if let Some(d) = self.j2534_devices.iter().find(|d| d.name == picked) {
            hint(ui, &format!("{} ({})", d.library, d.source));
            if !d.protocols.is_empty() {
                hint(ui, &format!("protocols: {}", d.protocols.join(", ")));
            }
            if let Some(p) = &d.problem {
                status(ui, false, p);
            }
            if d.name == J2534_SIM_NAME {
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

    fn can_bitrate_row(&mut self, ui: &mut Ui) {
        row(ui, "bit rate", |ui| {
            choice(
                ui,
                "can bit rate",
                &mut self.target.can_bitrate,
                CAN_BITRATES
                    .iter()
                    .map(|b| (*b, format!("{} kbit/s", b / 1000))),
            );
        });
    }

    fn slcan_rows(&mut self, ui: &mut Ui) {
        if self.devices.lists_ble() {
            self.usb_rows_for_can(ui);
        } else {
            row(ui, "port", |ui| {
                let mut options: Vec<(String, String)> = self
                    .ports
                    .iter()
                    .map(|p| (p.path.clone(), p.label.clone()))
                    .collect();
                if options.is_empty() {
                    options.push((String::new(), "no ports found".into()));
                }
                let mut picked = self.target.can_port.clone();
                ui.allocate_ui(
                    egui::vec2((ui.available_width() - 110.0).max(120.0), KEY_H),
                    |ui| {
                        choice(ui, "can serial port", &mut picked, options);
                    },
                );
                if picked != self.target.can_port && !picked.is_empty() {
                    self.target.can_port = picked;
                }
                if ui
                    .add(Key::new("refresh").outline(VALUE).min_width(100.0))
                    .clicked()
                {
                    self.ports = list_ports();
                }
            });
            row(ui, "path", |ui| {
                field(
                    ui,
                    &mut self.target.can_port,
                    if cfg!(windows) {
                        "COM5 or \\\\.\\COM10"
                    } else {
                        "/dev/ttyACM0"
                    },
                );
            });
        }
        self.can_bitrate_row(ui);
        hint(
            ui,
            "A CANable or WiCAN with slcan firmware shows up as a serial port. A CANable with candleLight firmware is a gs_usb board instead.",
        );
    }

    fn usb_rows_for_can(&mut self, ui: &mut Ui) {
        let list = self.phone.usb.clone();
        row(ui, "adapter", |ui| {
            let mut options: Vec<(String, String)> = list
                .iter()
                .map(|d| (d.name.clone(), usb_label(d)))
                .collect();
            if options.is_empty() {
                options.push((String::new(), "no USB adapter plugged in".into()));
            }
            let mut picked = self.target.can_port.clone();
            choice(ui, "can usb adapter", &mut picked, options);
            if !picked.is_empty() {
                self.target.can_port = picked;
            }
        });
        if let Some(d) = list.iter().find(|d| d.name == self.target.can_port)
            && !d.allowed
        {
            status(ui, false, "Vehiclebench may not use this USB device yet");
            let name = d.name.clone();
            if ui
                .add(Key::new("allow USB").outline(VALUE).min_width(160.0))
                .clicked()
            {
                self.devices.ask_usb(&name);
                self.phone.checked = None;
            }
        }
    }

    fn gsusb_rows(&mut self, ui: &mut Ui) {
        row(ui, "board", |ui| {
            let boards = self.devices.gs_usb_boards();
            let mut options: Vec<(String, String)> = vec![(
                String::new(),
                if boards.is_empty() {
                    "no board found".into()
                } else {
                    "first board".into()
                },
            )];
            options.extend(boards.into_iter().map(|b| (b.id, b.label)));
            let mut picked = self.target.gsusb.clone();
            choice(ui, "gs_usb board", &mut picked, options);
            self.target.gsusb = picked;
        });
        self.can_bitrate_row(ui);
        hint(
            ui,
            if cfg!(windows) {
                "A CANable or candleLight board with gs_usb firmware. On Windows it needs the WinUSB driver: run Zadig once and install WinUSB for the board."
            } else if cfg!(target_os = "android") {
                "A CANable or candleLight board with gs_usb firmware, plugged in through a USB OTG cable. Accept the USB prompt."
            } else {
                "A CANable or candleLight board with gs_usb firmware. If the kernel gs_usb driver holds it, use a SocketCAN link instead, or add a udev rule for the board."
            },
        );
    }

    fn xtool_rows(&mut self, ui: &mut Ui) {
        let mut options: Vec<(String, String)> = Vec::new();
        if self.devices.lists_ble() {
            self.bluetooth_state_rows(ui);
        }
        let paired = self.phone.paired.clone().unwrap_or_default();
        let (ours, others): (Vec<&BtDevice>, Vec<&BtDevice>) =
            paired.iter().partition(|d| xtool::is_xtool_name(&d.name));
        for d in ours.iter().chain(others.iter()) {
            options.push((d.address.clone(), bt_label(d)));
        }
        if !self.devices.lists_ble() {
            for p in &self.ports {
                let label = if p.path.contains("rfcomm") {
                    format!("{} (bind the A30M here)", p.label)
                } else {
                    p.label.clone()
                };
                options.push((p.path.clone(), label));
            }
        }
        for network in ["ev", "petrol", "car29"] {
            options.push((
                format!("{XTOOL_SIM_PREFIX}{network}"),
                format!("simulated A30M on the {network} car"),
            ));
        }
        let current = self.target.xtool.trim().to_string();
        if !current.is_empty() && !options.iter().any(|(v, _)| *v == current) {
            options.insert(0, (current.clone(), self.target.describe()));
        } else if current.is_empty() {
            let found = ours.len();
            let label = match found {
                0 => "pick the A30M".to_string(),
                1 => "pick it: one A30M is paired".to_string(),
                n => format!("pick one of {n} A30M adapters"),
            };
            options.insert(0, (String::new(), label));
        }
        row(ui, "adapter", |ui| {
            let mut picked = current.clone();
            if self.devices.lists_ble() {
                choice(ui, "xtool adapter", &mut picked, options.clone());
            } else {
                ui.allocate_ui(
                    egui::vec2((ui.available_width() - 110.0).max(120.0), KEY_H),
                    |ui| {
                        choice(ui, "xtool adapter", &mut picked, options.clone());
                    },
                );
                if ui
                    .add(Key::new("refresh").outline(VALUE).min_width(100.0))
                    .clicked()
                {
                    self.ports = list_ports();
                }
            }
            if !picked.is_empty() && picked != current {
                self.target.xtool = picked;
            }
        });
        self.target.xtool_name = paired
            .iter()
            .find(|d| d.address == self.target.xtool)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        if !self.devices.lists_ble() {
            row(ui, "port", |ui| {
                field(
                    ui,
                    &mut self.target.xtool,
                    if cfg!(windows) {
                        "COM3, ble:A30M- or sim:ev"
                    } else {
                        "/dev/rfcomm0, ble:A30M- or sim:ev"
                    },
                );
            });
        }
        if self.devices.lists_ble() && ours.is_empty() && !paired.is_empty() {
            note(
                ui,
                "No paired adapter is named A30M-. Pair the A30M in the phone's Bluetooth settings, or pick it from the other paired adapters.",
                LEGEND,
            );
        }
        let how = if self.devices.lists_ble() {
            "Pair the A30M in the phone's Bluetooth settings first. Its name starts A30M-. Vehiclebench talks XTOOL's own frames to it, not ELM327 commands."
        } else if cfg!(windows) {
            "Pair the A30M in Windows Bluetooth settings (its name starts A30M-). Windows adds a COM port for it, shown under More Bluetooth settings, COM Ports (Outgoing). Pick that port. Vehiclebench talks XTOOL's own frames to it, not ELM327 commands."
        } else {
            "Pair the A30M (its name starts A30M-), then sudo rfcomm bind 0 ADDRESS 1 and pick /dev/rfcomm0. Vehiclebench talks XTOOL's own frames to it, not ELM327 commands."
        };
        hint(ui, how);
        hint(
            ui,
            "Untested on a real A30M so far: the battery voltage scale is a guess, and the serial number is not read.",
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
                if cfg!(windows) {
                    "COM3 or \\\\.\\COM10"
                } else {
                    "/dev/ttyUSB0 or /dev/rfcomm0"
                },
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
            if cfg!(windows) {
                "USB adapters and KKL cables show up as COM ports once their driver is installed. For Bluetooth classic, pair the adapter (PIN 1234) in Windows settings: it gets a COM port under More Bluetooth settings, COM Ports. Ports above COM9 work as COM10 too. Cheap adapters run at 38400 baud."
            } else {
                "Bluetooth classic: pair the adapter (PIN 1234), then sudo rfcomm bind 0 ADDRESS 1 and pick /dev/rfcomm0. Cheap adapters run at 38400 baud."
            },
        );
    }

    fn bluetooth_state_rows(&mut self, ui: &mut Ui) -> bool {
        let (text, key) = match self.phone.bluetooth {
            BluetoothState::Ready => return true,
            BluetoothState::NoAdapter => ("this phone has no Bluetooth", None),
            BluetoothState::Denied => (
                "Vehiclebench may not use Bluetooth yet. Allow Nearby devices to list and connect adapters.",
                Some("allow Bluetooth"),
            ),
            BluetoothState::Off => ("Bluetooth is off", Some("turn Bluetooth on")),
        };
        status(ui, false, text);
        if let Some(label) = key
            && ui
                .add(Key::new(label).outline(VALUE).min_width(160.0))
                .clicked()
        {
            self.devices.ask_bluetooth();
            self.phone.checked = None;
        }
        false
    }

    fn bluetooth_rows(&mut self, ui: &mut Ui) {
        let ready = self.bluetooth_state_rows(ui);
        let paired = match &self.phone.paired {
            Ok(p) => p.clone(),
            Err(e) => {
                status(ui, false, &format!("could not list paired adapters: {e}"));
                Vec::new()
            }
        };
        row(ui, "adapter", |ui| {
            let mut options: Vec<(String, String)> = paired
                .iter()
                .map(|d| (d.address.clone(), bt_label(d)))
                .collect();
            let current = self.target.bluetooth.trim().to_string();
            if !current.is_empty() && !paired.iter().any(|d| d.address == current) {
                options.push((current.clone(), self.target.describe()));
            }
            if options.is_empty() {
                options.push((String::new(), "no paired adapters".into()));
            } else if current.is_empty() {
                options.insert(
                    0,
                    (
                        String::new(),
                        format!("pick one of {} paired", paired.len()),
                    ),
                );
            }
            let mut picked = current;
            choice(ui, "paired adapter", &mut picked, options);
            if !picked.is_empty() {
                self.target.bluetooth = picked;
            }
            if let Some(d) = paired.iter().find(|d| d.address == self.target.bluetooth) {
                self.target.bluetooth_name = d.name.clone();
            }
        });
        if ready && paired.is_empty() {
            note(ui, "No adapter is paired with this phone yet.", LEGEND);
        }
        hint(
            ui,
            "Pair the adapter in the phone's Bluetooth settings first (the PIN is usually 1234 or 0000), then pick it here. Vehiclebench talks to it over the serial port profile.",
        );
    }

    fn usb_rows(&mut self, ui: &mut Ui) {
        let list = self.phone.usb.clone();
        row(ui, "adapter", |ui| {
            let mut options: Vec<(String, String)> = list
                .iter()
                .map(|d| (d.name.clone(), usb_label(d)))
                .collect();
            if !self.target.usb.is_empty() && !list.iter().any(|d| d.name == self.target.usb) {
                let name = if self.target.usb_name.is_empty() {
                    self.target.usb.clone()
                } else {
                    self.target.usb_name.clone()
                };
                options.push((self.target.usb.clone(), format!("{name} (not plugged in)")));
            } else if options.is_empty() {
                options.push((String::new(), "no USB adapter plugged in".into()));
            } else if self.target.usb.is_empty() {
                options.insert(
                    0,
                    (
                        String::new(),
                        format!("pick one of {} plugged in", list.len()),
                    ),
                );
            }
            let mut picked = self.target.usb.clone();
            choice(ui, "usb adapter", &mut picked, options);
            if !picked.is_empty() {
                self.target.usb = picked;
            }
            if let Some(d) = list.iter().find(|d| d.name == self.target.usb) {
                self.target.usb_name = if d.product.is_empty() {
                    usb_label(d)
                } else {
                    d.product.clone()
                };
            }
        });
        if let Some(d) = list.iter().find(|d| d.name == self.target.usb) {
            if link::chip_for(d.vid, d.pid, d.cdc).is_none() {
                note(ui, link::unknown_chip_reason(d.vid, d.pid), LEGEND);
            } else if !d.allowed {
                status(ui, false, "Vehiclebench may not use this USB device yet");
                let name = d.name.clone();
                if ui
                    .add(Key::new("allow USB").outline(VALUE).min_width(160.0))
                    .clicked()
                {
                    self.devices.ask_usb(&name);
                    self.phone.checked = None;
                }
            }
        } else if !self.target.usb.is_empty() {
            note(ui, "Plug it in, or pick another adapter.", LEGEND);
        }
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
            "Plug the adapter in through a USB OTG cable. CDC ACM, FTDI, CH340 and CP210x chips work. Cheap adapters run at 38400 baud.",
        );
    }

    fn ble_rows(&mut self, ui: &mut Ui) {
        if self.devices.lists_ble() {
            let ready = self.bluetooth_state_rows(ui);
            let scanning = self.scanning();
            ui.horizontal_wrapped(|ui| {
                let label = if scanning { "scanning" } else { "scan" };
                if ui
                    .add(
                        Key::new(label)
                            .outline(VALUE)
                            .min_width(100.0)
                            .enabled(!scanning && ready),
                    )
                    .clicked()
                {
                    self.start_ble_scan();
                }
            });
            match self.phone.seen.clone() {
                None => {}
                Some(Err(e)) => status(ui, false, &format!("the scan failed: {e}")),
                Some(Ok(seen)) if seen.is_empty() => {
                    note(ui, "No Bluetooth LE adapter answered the scan.", LEGEND)
                }
                Some(Ok(seen)) => {
                    row(ui, "found", |ui| {
                        let mut options: Vec<(String, String)> = seen
                            .iter()
                            .map(|d| (d.address.clone(), bt_label(d)))
                            .collect();
                        let mut picked = self.target.ble.trim().to_string();
                        if !seen.iter().any(|d| d.address == picked) {
                            options.insert(0, (picked.clone(), "pick one".into()));
                        }
                        choice(ui, "found adapter", &mut picked, options);
                        if !picked.is_empty() {
                            self.target.ble = picked;
                        }
                    });
                }
            }
        }
        row(ui, "name", |ui| {
            field(ui, &mut self.target.ble, "address or part of the name");
        });
        hint(ui, "The adapter's service layout is found on its own.");
    }

    pub fn start_doip_discovery(&mut self) {
        if self.doip_scan.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let wake = self.wake.clone();
        std::thread::Builder::new()
            .name("vehiclebench-doip-find".into())
            .spawn(move || {
                let _ = tx.send(crate::target::discover_doip(doip::A_DOIP_CTRL));
                if let Some(ctx) = wake.get() {
                    ctx.request_repaint();
                }
            })
            .expect("spawn DoIP discovery thread");
        self.doip_scan = Some(rx);
    }

    pub fn finding_doip(&self) -> bool {
        self.doip_scan.is_some()
    }

    fn poll_doip(&mut self) {
        let Some(rx) = &self.doip_scan else {
            return;
        };
        match rx.try_recv() {
            Ok(r) => {
                if let Ok(found) = &r
                    && found.len() == 1
                {
                    self.target.doip = found[0].addr.ip().to_string();
                }
                self.doip_found = Some(r);
                self.doip_scan = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.doip_scan = None,
        }
    }

    fn doip_rows(&mut self, ui: &mut Ui) {
        self.poll_doip();
        row(ui, "address", |ui| {
            field(
                ui,
                &mut self.target.doip,
                "gateway IP, empty to find the car",
            );
        });
        row(ui, "tester", |ui| {
            field(ui, &mut self.target.doip_tester, "0E80");
        });
        let finding = self.finding_doip();
        ui.horizontal_wrapped(|ui| {
            let label = if finding { "finding" } else { "find vehicles" };
            if ui
                .add(
                    Key::new(label)
                        .outline(VALUE)
                        .min_width(140.0)
                        .enabled(!finding),
                )
                .clicked()
            {
                self.start_doip_discovery();
            }
            if ui
                .add(Key::new("simulator").outline(VALUE).min_width(120.0))
                .clicked()
            {
                self.target.doip = format!("{}workshop", crate::target::DOIP_SIM_PREFIX);
            }
        });
        match self.doip_found.clone() {
            None => {}
            Some(Err(e)) => status(ui, false, &e),
            Some(Ok(found)) => {
                row(ui, "found", |ui| {
                    let mut options: Vec<(String, String)> = found
                        .iter()
                        .map(|v| {
                            (
                                v.addr.ip().to_string(),
                                format!("{} {} {:04X}", v.addr.ip(), v.vin, v.logical),
                            )
                        })
                        .collect();
                    let mut picked = self.target.doip.trim().to_string();
                    if !found.iter().any(|v| v.addr.ip().to_string() == picked) {
                        options.insert(0, (picked.clone(), "pick one".into()));
                    }
                    choice(ui, "found vehicle", &mut picked, options);
                    if !picked.is_empty() {
                        self.target.doip = picked;
                    }
                });
                for v in &found {
                    note(ui, v.line(), LEGEND);
                }
            }
        }
        hint(
            ui,
            "A DoIP cable or VCI on the car's Ethernet pins, with the activation line on. vehiclebench finds the gateway on UDP port 13400, activates routing on TCP and only reads over DoIP. Type sim:workshop for the simulator.",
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
                    } else if matches!(&a.chip, elm::Chip::Vci { device, .. } if device.ends_with("CAN interface")) {
                        chip(ui, "CAN", OK, true);
                    } else if matches!(&a.chip, elm::Chip::Vci { device, .. } if device == "DoIP gateway") {
                        chip(ui, "DoIP", OK, true);
                    } else if matches!(a.chip, elm::Chip::Vci { .. }) {
                        chip(ui, "XTOOL", OK, true);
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

    fn code_list(
        ui: &mut Ui,
        groups: &Result<Vec<EcuDtcs>, Problem>,
        frames: Option<&Codes>,
        details: bool,
    ) {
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
                            .note(m.text())
                            .size(11.0)
                            .wrapped(ui);
                        if let Some(f) = frames.and_then(|c| c.frame_for(&g.ecu, *code)) {
                            Self::freeze_rows(ui, f);
                        }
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
        section(
            ui,
            "stored",
            "mode 03, confirmed faults, with the freeze frame from mode 02",
            |ui| {
                Self::code_list(ui, &codes.stored, Some(&codes), details);
                if let Err(p) = &codes.freeze {
                    Line::new().legend("freeze frames").show(ui);
                    Self::problem(ui, p, details);
                }
            },
        );
        section(ui, "pending", "mode 07, seen once, not confirmed", |ui| {
            Self::code_list(ui, &codes.pending, None, details)
        });
        section(ui, "permanent", "mode 0A, cleared only by the car", |ui| {
            Self::code_list(ui, &codes.permanent, None, details)
        });
        hint(
            ui,
            "Generic codes confirmed in SAE J2012 get a description in our own words, built from the part, the fault and the place. Other codes show their system, standard or maker range, and group.",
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
            ..VerifiedCar::default()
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
        self.live_cards(ui, picked);
    }

    fn live_cards(&mut self, ui: &mut Ui, picked: Vec<u8>) {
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

    fn log_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "export live data");
            return;
        }
        self.export_section(ui);
        self.trip_section(ui);
    }

    fn export_section(&mut self, ui: &mut Ui) {
        section(ui, "export", "the values read so far, as CSV", |ui| {
            hint(
                ui,
                &format!(
                    "{} rows kept. One column per picked value, with its unit in the header.",
                    self.samples.len()
                ),
            );
            let ready = !self.samples.is_empty() && !self.live.picked.is_empty();
            if ui
                .add(
                    Key::new("export csv")
                        .outline(VALUE)
                        .min_width(120.0)
                        .enabled(ready),
                )
                .clicked()
            {
                self.browser = Some((
                    Pick::ExportFolder,
                    Browser::new("export to a folder", self.dir.clone()).folders(true),
                ));
            }
            match &self.export_note {
                Some(Ok(p)) => status(ui, true, &format!("saved {}", p.display())),
                Some(Err(e)) => status(ui, false, e),
                None => {}
            }
        });
    }

    fn trip_section(&mut self, ui: &mut Ui) {
        section(
            ui,
            "trip log",
            "write a row at each interval until stopped",
            |ui| {
                row(ui, "interval", |ui| {
                    pick(ui, "trip interval", &mut self.trip_ms, TRIP_MS, "ms");
                });
                if let Some(t) = &self.trip {
                    let text = format!(
                        "{} rows, {}, {}",
                        t.rows,
                        clock(t.elapsed()),
                        size_words(t.bytes)
                    );
                    status(ui, true, &format!("logging: {text}"));
                    hint(ui, &t.path.display().to_string());
                    ui.ctx().request_repaint_after(Duration::from_millis(250));
                    if ui
                        .add(Key::new("stop trip").outline(FAULT).min_width(120.0))
                        .clicked()
                    {
                        self.stop_trip();
                    }
                } else if ui
                    .add(
                        Key::new("start trip")
                            .solid(READOUT)
                            .min_width(120.0)
                            .enabled(!self.live.picked.is_empty()),
                    )
                    .clicked()
                {
                    self.start_trip();
                }
                match &self.trip_note {
                    Some(Ok(p)) => status(ui, true, &format!("saved {}", p.display())),
                    Some(Err(e)) => status(ui, false, e),
                    None => {}
                }
            },
        );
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
        section(ui, "writes", "clearing codes, tests and flashing", |ui| {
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
                    "on: clearing codes and flashing can be sent, after a confirmation per control unit",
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
        section(ui, "recordings", "the Record switch in the header", |ui| {
            let before = self.scrub;
            switch(
                ui,
                "scrub",
                &mut self.scrub,
                "scrub VINs and serial numbers",
                "On by default. A VIN or serial number in a recording is replaced with X before it is saved. Turn it off to keep them.",
            );
            if before != self.scrub && self.record {
                self.send_record();
            }
            hint(
                ui,
                &format!("Recordings and trip logs go to {}.", self.dir.display()),
            );
            match &self.saved_note {
                Some(Ok((path, n))) => {
                    status(ui, true, &format!("saved {n} lines to {}", path.display()))
                }
                Some(Err(e)) => status(ui, false, e),
                None => {}
            }
        });
        section(ui, "data", "what this build ships", |ui| {
            hint(
                ui,
                "Generic OBD-II only: service 01 formulas, the code structure, and a small sample of the NHTSA vPIC maker table. No maker data.",
            );
        });
    }
}
