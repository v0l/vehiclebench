use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, SystemTime};

use can_net_sim::{ModuleInfo, Runner};
use elm::{
    AdapterReport, EcuDtcs, EcuInfo, EcuReadiness, EcuTests, Elm, ElmError, FoundModule,
    FreezeFrame, ObdReads, Protocol, Timeouts,
};
#[cfg(not(target_os = "android"))]
use elm::{CanObd, CanObdTiming};
use elm_sim::SimHandle;
use isotp::CanId;
#[cfg(not(target_os = "android"))]
use j2534::IsoTpChannel;
use link::{Link, Recording, RecordingLink, log_text};
use obd::Reading;
#[cfg(not(target_os = "android"))]
use writes::ObdCanTarget;
use writes::coding::{self, Ask, CodingReport, CodingTarget, Module, ModuleRead};
use writes::{Function, Gate, ObdTarget, Refusal, Report, UdsTarget};

use crate::devices::SharedDevices;
use crate::explain::{Problem, explain, open_problem};
use crate::export::{Sample, file_stamp};
use crate::target::{Carrier, Target, open};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Timing {
    pub answer_ms: u64,
    pub search_ms: u64,
    pub live_ms: u64,
    pub ble_scan_s: u64,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            answer_ms: 3000,
            search_ms: 15000,
            live_ms: 250,
            ble_scan_s: 5,
        }
    }
}

impl Timing {
    fn timeouts(&self) -> Timeouts {
        Timeouts {
            command: Duration::from_millis(self.answer_ms),
            reset: Duration::from_millis(self.answer_ms.max(5000)),
            search: Duration::from_millis(self.search_ms),
            recover: Duration::from_millis(self.answer_ms.clamp(200, 1000)),
        }
    }
}

pub const STAGES: &[&str] = &["link", "adapter", "protocol", "long answer", "data"];

pub enum Command {
    Connect(Box<Target>, Timing),
    Disconnect,
    ReadCodes,
    ReadVehicle,
    ReadBattery(String),
    ReadReadiness,
    ReadTests,
    StartLive(Vec<u8>),
    StopLive,
    StartLog(Box<datalog::Profile>),
    StopLog,
    SetLiveInterval(u64),
    AllowWrites(bool),
    Clear { ecu: CanId, typed: String },
    CodingRead(Box<Module>),
    CodingWrite(Box<Module>, Box<Ask>),
    Record { on: bool, scrub: bool, dir: PathBuf },
    ScanModules { profile: Option<String> },
    ModuleDetail(Box<modules::Module>),
    Flash(Box<FlashCommand>),
}

#[derive(Clone, Debug)]
pub struct FlashCommand {
    pub ecu: CanId,
    pub family: String,
    pub backups: PathBuf,
    pub what: FlashWhat,
    pub cancel: writes::Cancel,
}

#[derive(Clone, Debug)]
pub enum FlashWhat {
    Read {
        out: PathBuf,
    },
    Write {
        tune: PathBuf,
        typed: String,
        battery: Option<writes::BatteryRange>,
    },
    Restore {
        typed: String,
        battery: Option<writes::BatteryRange>,
    },
}

#[derive(Clone, Debug)]
pub enum FlashDone {
    Read(
        Result<writes::SavedRead, String>,
        Option<calib::EcuIdentity>,
    ),
    Write(Box<writes::FlashReport>),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Connected {
    pub link: String,
    pub adapter: AdapterReport,
    pub protocol: Protocol,
    pub supported: Vec<u8>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Codes {
    pub stored: Result<Vec<EcuDtcs>, Problem>,
    pub pending: Result<Vec<EcuDtcs>, Problem>,
    pub permanent: Result<Vec<EcuDtcs>, Problem>,
    pub freeze: Result<Vec<FreezeFrame>, Problem>,
}

pub const MAX_FREEZE_FRAMES: u8 = 8;

impl Codes {
    pub fn frame_for(&self, ecu: &elm::EcuId, code: obd::Dtc) -> Option<&FreezeFrame> {
        self.freeze
            .as_ref()
            .ok()?
            .iter()
            .find(|f| f.ecu == *ecu && f.dtc == Some(code))
    }
}

#[derive(Clone, Debug)]
pub struct BatteryRead {
    pub car: String,
    pub took: Duration,
    pub snapshot: battery::Snapshot,
}

#[derive(Clone, Debug)]
pub struct Vehicle {
    pub vin: Result<String, Problem>,
    pub calibration_ids: Result<Vec<EcuInfo>, Problem>,
    pub cvns: Result<Vec<EcuInfo>, Problem>,
    pub modules: Result<Vec<FoundModule>, Problem>,
    pub expected: Vec<ModuleInfo>,
}

#[derive(Clone, Debug)]
pub struct ModuleDetail {
    pub request: CanId,
    pub codes: Result<Vec<modules::ModuleCode>, String>,
    pub live: Result<Vec<modules::ModuleReading>, String>,
}

#[derive(Clone, Debug)]
pub enum Event {
    Stage(usize),
    Connected(Box<Connected>),
    ConnectFailed(Problem),
    SupportedFailed(Problem),
    Disconnected,
    Codes(Box<Codes>),
    Vehicle(Box<Vehicle>),
    Battery(Box<BatteryRead>),
    Readiness(Result<Vec<EcuReadiness>, Problem>),
    Tests(Result<Vec<EcuTests>, Problem>),
    Reading(u8, Result<Reading, Problem>),
    LiveStopped,
    LogRow(u64, Vec<Option<f64>>),
    LogStopped,
    Cleared(Box<Report>),
    CodingRead(Box<Result<ModuleRead, String>>),
    CodingWritten(Box<Result<CodingReport, String>>),
    Sample(Sample),
    Saved(Result<(PathBuf, usize), String>),
    ScanProgress(modules::Progress),
    Modules(Box<modules::Scan>),
    ModuleDetail(Box<ModuleDetail>),
    FlashStep(writes::Step),
    Flashed(Box<FlashDone>),
}

pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub struct Worker {
    tx: Sender<Command>,
    rx: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}

impl Worker {
    pub fn spawn(wake: Waker, devices: SharedDevices) -> Self {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        thread::Builder::new()
            .name("vehiclebench-session".into())
            .spawn(move || Session::new(commands, events, wake, devices, flag).run())
            .expect("spawn session thread");
        Worker { tx, rx, cancel }
    }

    pub fn send(&self, c: Command) {
        if matches!(c, Command::ScanModules { .. }) {
            self.cancel.store(false, Ordering::Relaxed);
        }
        let _ = self.tx.send(c);
    }

    pub fn cancel_scan(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn poll(&self) -> Vec<Event> {
        self.rx.try_iter().collect()
    }
}

struct Live {
    pids: Vec<u8>,
    interval: Duration,
}

struct LogRun {
    profile: datalog::Profile,
    started: std::time::Instant,
}

struct LogReader<'a> {
    dids: BackendDids<'a>,
}

impl datalog::Reader for LogReader<'_> {
    fn read_pid(&mut self, pid: u8) -> Option<f64> {
        self.dids
            .backend
            .reads()
            .read_pid(pid)
            .ok()
            .map(|r| r.value)
    }

    fn read_did(&mut self, did: u16) -> Option<Vec<u8>> {
        use battery::DidReader;
        DidReader::read_did(&mut self.dids, did).ok()
    }
}

enum Backend {
    Elm(Box<Elm<Box<dyn Link>>>),
    #[cfg(not(target_os = "android"))]
    J2534(CanObd<IsoTpChannel>),
    Xtool(Box<elm::CanObd<xtool::XtoolChannel>>, xtool::SharedVci),
    Can(Box<elm::CanObd<canif::BoxedChannel>>),
    Doip(Box<elm::CanObd<doip::DoipChannel>>),
}

pub const DOIP_READ_ONLY: &str = "over DoIP vehiclebench only reads in this release: clear, coding writes and flashing go through a CAN link and the write gate";

impl Backend {
    fn reads(&mut self) -> &mut dyn ObdReads {
        match self {
            Backend::Elm(e) => e.as_mut(),
            #[cfg(not(target_os = "android"))]
            Backend::J2534(o) => o,
            Backend::Xtool(o, _) => o.as_mut(),
            Backend::Can(o) => o.as_mut(),
            Backend::Doip(o) => o.as_mut(),
        }
    }

    fn close(&mut self) {
        match self {
            Backend::Elm(e) => {
                let _ = e.close();
            }
            #[cfg(not(target_os = "android"))]
            Backend::J2534(_) => {}
            Backend::Xtool(_, vci) => {
                let _ = vci.lock().unwrap_or_else(|e| e.into_inner()).close();
            }
            Backend::Can(_) => {}
            Backend::Doip(_) => {}
        }
    }
}

struct Session {
    commands: Receiver<Command>,
    events: Sender<Event>,
    wake: Waker,
    elm: Option<Backend>,
    sim: Option<SimHandle>,
    vci_sim: Option<xtool_sim::SimHandle>,
    doip_sim: Option<doip_sim::SimHandle>,
    network: Option<Runner>,
    live: Option<Live>,
    logging: Option<LogRun>,
    interval: Duration,
    gate: Gate,
    switch: Arc<AtomicBool>,
    lines: Option<Recording>,
    prefix: usize,
    record: Option<(bool, PathBuf)>,
    devices: SharedDevices,
    cancel: Arc<AtomicBool>,
}

struct BackendDids<'a> {
    backend: &'a mut Backend,
    tx: CanId,
    rx: CanId,
}

impl BackendDids<'_> {
    fn select(&mut self) {
        if let Backend::Elm(e) = self.backend {
            let _ = e.command(&format!("ATSH{}", self.tx.hex()));
        }
    }

    fn restore(&mut self) {
        if let Backend::Elm(e) = self.backend {
            let _ = e.command("ATSH7DF");
        }
    }
}

impl battery::DidReader for BackendDids<'_> {
    fn read_did(&mut self, did: u16) -> Result<Vec<u8>, String> {
        let request = [0x22, (did >> 8) as u8, did as u8];
        let payload = match self.backend {
            Backend::Elm(e) => {
                let messages = e.request(&request).map_err(|e| e.to_string())?;
                let want = elm::EcuId::Can(self.rx.raw());
                messages
                    .into_iter()
                    .find(|m| m.ecu == want)
                    .map(|m| m.payload)
            }
            #[cfg(not(target_os = "android"))]
            Backend::J2534(o) => o
                .physical_request(self.tx, self.rx, &request)
                .map_err(|e| e.to_string())?
                .map(|r| r.payload),
            Backend::Xtool(o, _) => o
                .physical_request(self.tx, self.rx, &request)
                .map_err(|e| e.to_string())?
                .map(|r| r.payload),
            Backend::Can(o) => o
                .physical_request(self.tx, self.rx, &request)
                .map_err(|e| e.to_string())?
                .map(|r| r.payload),
            Backend::Doip(o) => {
                let id = isotp::logical_request(self.tx)
                    .ok_or_else(|| format!("{} has no DoIP logical address", self.tx))?;
                o.physical_request(id, id, &request)
                    .map_err(|e| e.to_string())?
                    .map(|r| r.payload)
            }
        };
        match payload {
            Some(p) => battery::did_data(did, &p),
            None => Err("no answer".to_string()),
        }
    }
}

fn problem_or<T>(r: Result<T, ElmError>) -> Result<T, Problem> {
    r.map_err(|e| explain(&e))
}

fn obd_headers(twenty_nine: bool) -> &'static [&'static str] {
    if twenty_nine {
        &["ATCAF1", "ATFCSM0", "ATCRA", "ATCP18", "ATSHDB33F1"]
    } else {
        &["ATCAF1", "ATFCSM0", "ATCRA", "ATSH7DF"]
    }
}

fn can_coding<T: isotp::Retarget, R>(
    obd: &mut elm::CanObd<T>,
    tx: CanId,
    rx: CanId,
    work: impl FnOnce(&mut dyn CodingTarget) -> R,
) -> Result<R, String> {
    let volts = obd.battery_volts().map_err(|e| e.to_string());
    obd.physical(tx, rx, |t| {
        let mut client = uds::UdsClient::new(t);
        let mut target = match volts {
            Ok(v) => UdsTarget::with_volts(&mut client, Ok(v)),
            Err(_) => UdsTarget::reading_voltage_from_the_ecu(&mut client),
        };
        work(&mut target)
    })
    .map_err(|e| e.to_string())
}

fn with_coding<R>(
    slot: &mut Option<Backend>,
    tx: CanId,
    rx: CanId,
    work: impl FnOnce(&mut dyn CodingTarget) -> R,
) -> Result<R, String> {
    match slot.take() {
        None => Err("not connected".into()),
        Some(Backend::Elm(elm)) => {
            let twenty_nine = elm.header_format() == elm::HeaderFormat::Can29;
            let config = isotp::IsoTpConfig::physical(tx, rx);
            match elm::ElmTransport::new(*elm, config) {
                Err(setup) => {
                    let mut elm = setup.elm;
                    for cmd in obd_headers(twenty_nine) {
                        let _ = elm.command(cmd);
                    }
                    *slot = Some(Backend::Elm(Box::new(elm)));
                    Err(setup.error.to_string())
                }
                Ok(t) => {
                    let mut client = uds::UdsClient::new(t);
                    let out = work(&mut UdsTarget::through_elm(&mut client));
                    let mut elm = client.into_transport().into_elm();
                    for cmd in obd_headers(twenty_nine) {
                        let _ = elm.command(cmd);
                    }
                    *slot = Some(Backend::Elm(Box::new(elm)));
                    Ok(out)
                }
            }
        }
        Some(mut backend) => {
            let out = match &mut backend {
                Backend::Elm(_) => unreachable!(),
                #[cfg(not(target_os = "android"))]
                Backend::J2534(o) => can_coding(o, tx, rx, work),
                Backend::Xtool(o, _) => can_coding(o.as_mut(), tx, rx, work),
                Backend::Can(o) => can_coding(o.as_mut(), tx, rx, work),
                Backend::Doip(o) => match isotp::logical_request(tx) {
                    Some(id) => can_coding(o.as_mut(), id, id, work),
                    None => Err(format!("{tx} has no DoIP logical address")),
                },
            };
            *slot = Some(backend);
            out
        }
    }
}

fn flash_timing() -> uds::Timing {
    uds::Timing {
        p2: Duration::from_millis(500),
        p2_star: Duration::from_millis(5000),
        max_pending: Duration::from_secs(60),
    }
}

fn run_flash<T: isotp::Transport>(
    client: &mut uds::UdsClient<T>,
    battery: writes::Battery<T>,
    gate: &mut Gate,
    family: &writes::Family,
    c: &FlashCommand,
    progress: &mut dyn FnMut(writes::Step),
) -> FlashDone {
    let store = calib::BackupStore::new(&c.backups);
    let (typed, range, image, source) = match &c.what {
        FlashWhat::Read { out } => {
            return match writes::read_ecu(client, family, progress) {
                Ok(read) => {
                    let id = read.identity.clone();
                    FlashDone::Read(writes::save_read(&read, out, &c.backups), Some(id))
                }
                Err(e) => FlashDone::Read(Err(e), None),
            };
        }
        FlashWhat::Write {
            tune,
            typed,
            battery,
        } => match load_tune(family, tune) {
            Ok((image, source)) => (typed, *battery, image, source),
            Err(e) => return FlashDone::Failed(e),
        },
        FlashWhat::Restore { typed, battery } => {
            let stock = writes::read_identity(client, family)
                .and_then(|id| store.load(&id).map(|(_, s)| s).map_err(|e| e.to_string()));
            match stock {
                Ok(s) => (typed, *battery, s, writes::Source::Restore),
                Err(e) => return FlashDone::Failed(e),
            }
        }
    };
    let function = family.function();
    let allow = match gate.allow(c.ecu, &function, typed) {
        Ok(a) => Some(a),
        Err(r) => {
            return FlashDone::Write(Box::new(writes::FlashReport::refused(c.ecu, function, r)));
        }
    };
    let mut flasher = writes::Flasher {
        client,
        battery,
        gate,
    };
    let report = flasher.write(
        allow.as_ref(),
        writes::FlashJob {
            family,
            store: &store,
            store_root: &c.backups,
            image: &image,
            source,
            battery: range,
            cancel: c.cancel.clone(),
        },
        progress,
    );
    FlashDone::Write(Box::new(report))
}

pub fn load_tune(
    family: &writes::Family,
    tune: &std::path::Path,
) -> Result<(Vec<u8>, writes::Source), String> {
    let image = std::fs::read(tune).map_err(|e| format!("{}: {e}", tune.display()))?;
    let rec = writes::record_path(tune);
    let text = std::fs::read_to_string(&rec).map_err(|e| {
        format!(
            "{}: {e}. A tune is flashed only with the record saved with it",
            rec.display()
        )
    })?;
    let record = calib::TuneRecord::from_toml(&text).map_err(|e| e.to_string())?;
    let def = family
        .calibration()
        .ok_or_else(|| format!("no calibration definition is shipped for {}", family.family))?;
    Ok((
        image,
        writes::Source::tune(record, def, calib::LimitSet::builtin()),
    ))
}

fn read_frames(elm: &mut dyn ObdReads) -> Result<Vec<FreezeFrame>, ElmError> {
    let mut out = Vec::new();
    for frame in 0..MAX_FREEZE_FRAMES {
        let got = elm.read_freeze_frames(frame)?;
        if got.is_empty() {
            break;
        }
        out.extend(got);
    }
    Ok(out)
}

impl Session {
    fn new(
        commands: Receiver<Command>,
        events: Sender<Event>,
        wake: Waker,
        devices: SharedDevices,
        cancel: Arc<AtomicBool>,
    ) -> Self {
        Session {
            commands,
            events,
            wake,
            devices,
            cancel,
            elm: None,
            sim: None,
            vci_sim: None,
            doip_sim: None,
            network: None,
            live: None,
            logging: None,
            interval: Duration::from_millis(Timing::default().live_ms),
            gate: Gate::off(),
            switch: Arc::new(AtomicBool::new(true)),
            lines: None,
            prefix: 0,
            record: None,
        }
    }

    fn emit(&self, e: Event) {
        let _ = self.events.send(e);
        (self.wake)();
    }

    fn run(mut self) {
        loop {
            let wait = match (&self.live, &self.logging) {
                (Some(l), _) => Some(l.interval),
                (None, Some(g)) => Some(Duration::from_millis(g.profile.rate_ms)),
                _ => None,
            };
            let next = match wait {
                Some(interval) => match self.commands.recv_timeout(interval) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match self.commands.recv() {
                    Ok(c) => Some(c),
                    Err(_) => break,
                },
            };
            match next {
                Some(c) => self.handle(c),
                None if self.logging.is_some() => self.log_round(),
                None => self.live_round(),
            }
        }
        self.close();
    }

    fn handle(&mut self, c: Command) {
        match c {
            Command::Connect(target, timing) => self.connect(&target, timing),
            Command::Disconnect => {
                self.close();
                self.emit(Event::Disconnected);
            }
            Command::ReadCodes => self.read_codes(),
            Command::ReadVehicle => self.read_vehicle(),
            Command::ReadBattery(car) => self.read_battery(&car),
            Command::ReadReadiness => {
                if let Some(elm) = &mut self.elm {
                    let r = problem_or(elm.reads().read_readiness());
                    self.emit(Event::Readiness(r));
                }
            }
            Command::ReadTests => {
                if let Some(elm) = &mut self.elm {
                    let r = problem_or(elm.reads().read_tests());
                    self.emit(Event::Tests(r));
                }
            }
            Command::StartLive(pids) => {
                if self.elm.is_some() && !pids.is_empty() {
                    self.live = Some(Live {
                        pids,
                        interval: self.interval,
                    });
                    self.live_round();
                } else {
                    self.emit(Event::LiveStopped);
                }
            }
            Command::StopLive => {
                self.live = None;
                self.emit(Event::LiveStopped);
            }
            Command::StartLog(profile) => {
                if self.elm.is_some() {
                    self.live = None;
                    self.logging = Some(LogRun {
                        profile: *profile,
                        started: std::time::Instant::now(),
                    });
                    self.log_round();
                } else {
                    self.emit(Event::LogStopped);
                }
            }
            Command::StopLog => {
                self.logging = None;
                self.emit(Event::LogStopped);
            }
            Command::SetLiveInterval(ms) => {
                self.interval = Duration::from_millis(ms.max(20));
                if let Some(l) = &mut self.live {
                    l.interval = self.interval;
                }
            }
            Command::AllowWrites(on) => self.gate.set_enabled(on),
            Command::Clear { ecu, typed } => self.clear(ecu, &typed),
            Command::CodingRead(module) => {
                let r = with_coding(&mut self.elm, module.ecu, module.answers, |t| {
                    coding::read_module(t, &module)
                });
                self.emit(Event::CodingRead(Box::new(r)));
            }
            Command::CodingWrite(module, ask) => {
                let gate = &mut self.gate;
                let r = with_coding(&mut self.elm, module.ecu, module.answers, |t| {
                    coding::write(gate, t, &module, &ask)
                });
                self.emit(Event::CodingWritten(Box::new(r)));
            }
            Command::Record { on, scrub, dir } => self.set_record(on, scrub, dir),
            Command::ScanModules { profile } => self.scan_modules(profile.as_deref()),
            Command::ModuleDetail(m) => self.module_detail(&m),
            Command::Flash(c) => {
                let done = self.flash(&c);
                self.emit(Event::Flashed(Box::new(done)));
            }
        }
    }

    fn flash(&mut self, c: &FlashCommand) -> FlashDone {
        let Some(family) = writes::Family::by_name(&c.family) else {
            return FlashDone::Failed(format!("no flash family {:?} is shipped", c.family));
        };
        self.live = None;
        let events = self.events.clone();
        let wake = self.wake.clone();
        let mut progress = move |s: writes::Step| {
            let _ = events.send(Event::FlashStep(s));
            wake();
        };
        let gate = &mut self.gate;
        let rx = writes::answers_from(c.ecu);
        match self.elm.take() {
            None => FlashDone::Failed("not connected".into()),
            Some(Backend::Elm(elm)) => {
                let config = isotp::IsoTpConfig {
                    functional_id: Some(isotp::OBD_FUNCTIONAL_11),
                    ..isotp::IsoTpConfig::physical(c.ecu, rx)
                };
                match elm::ElmTransport::new(*elm, config) {
                    Err(setup) => {
                        let msg = setup.error.to_string();
                        self.elm = Some(Backend::Elm(Box::new(setup.elm)));
                        FlashDone::Failed(msg)
                    }
                    Ok(transport) => {
                        let mut client = uds::UdsClient::with_timing(transport, flash_timing());
                        let done = run_flash(
                            &mut client,
                            writes::adapter_battery::<Box<dyn Link>>,
                            gate,
                            &family,
                            c,
                            &mut progress,
                        );
                        let elm = match client.into_transport().into_obd_elm() {
                            Ok(e) => e,
                            Err(setup) => setup.elm,
                        };
                        self.elm = Some(Backend::Elm(Box::new(elm)));
                        done
                    }
                }
            }
            Some(mut backend) => {
                let done = match &mut backend {
                    Backend::Elm(_) => unreachable!("matched above"),
                    #[cfg(not(target_os = "android"))]
                    Backend::J2534(obd) => obd.with_target(c.ecu, rx, |t| {
                        let mut client = uds::UdsClient::with_timing(t, flash_timing());
                        run_flash(
                            &mut client,
                            writes::ecu_battery,
                            gate,
                            &family,
                            c,
                            &mut progress,
                        )
                    }),
                    Backend::Xtool(obd, _) => obd.with_target(c.ecu, rx, |t| {
                        let mut client = uds::UdsClient::with_timing(t, flash_timing());
                        run_flash(
                            &mut client,
                            writes::ecu_battery,
                            gate,
                            &family,
                            c,
                            &mut progress,
                        )
                    }),
                    Backend::Can(obd) => obd.with_target(c.ecu, rx, |t| {
                        let mut client = uds::UdsClient::with_timing(t, flash_timing());
                        run_flash(
                            &mut client,
                            writes::ecu_battery,
                            gate,
                            &family,
                            c,
                            &mut progress,
                        )
                    }),
                    Backend::Doip(_) => Ok(FlashDone::Failed(DOIP_READ_ONLY.into())),
                };
                self.elm = Some(backend);
                done.unwrap_or_else(|e| FlashDone::Failed(e.to_string()))
            }
        }
    }

    fn network_name(&self) -> Option<String> {
        self.network
            .as_ref()
            .map(|n| n.with(|n| n.file.network.name.clone()))
    }

    fn scan_modules(&mut self, picked: Option<&str>) {
        let net = self.network_name();
        let cancel = self.cancel.clone();
        let events = self.events.clone();
        let wake = self.wake.clone();
        let Some(backend) = &mut self.elm else {
            return;
        };
        let vin = backend.reads().read_vin().ok();
        let profile = match picked {
            Some("none") => None,
            Some(id) => modules::by_id(id),
            None => net
                .as_deref()
                .and_then(modules::by_network)
                .or_else(|| vin.as_deref().and_then(modules::by_vin)),
        };
        let opts = modules::Options::default();
        let mut progress = |p: modules::Progress| {
            let _ = events.send(Event::ScanProgress(p));
            wake();
        };
        let scan = with_probe(backend, |probe| {
            modules::discover(probe, profile.as_ref(), opts, &cancel, &mut progress)
        });
        self.emit(Event::Modules(Box::new(scan)));
    }

    fn module_detail(&mut self, m: &modules::Module) {
        let Some(backend) = &mut self.elm else {
            return;
        };
        let wait = Duration::from_millis(1000);
        let codes = with_probe(backend, |p| modules::read_codes(p, m, wait));
        let live = with_probe(backend, |p| modules::read_live(p, m, wait, 8));
        self.emit(Event::ModuleDetail(Box::new(ModuleDetail {
            request: m.request,
            codes,
            live,
        })));
    }
}

fn with_probe<R>(backend: &mut Backend, f: impl FnOnce(&mut dyn modules::Probe) -> R) -> R {
    match backend {
        Backend::Elm(e) => f(&mut modules::ElmProbe::new(e.as_mut())),
        #[cfg(not(target_os = "android"))]
        Backend::J2534(o) => f(&mut modules::CanProbe::new(o)),
        Backend::Xtool(o, _) => f(&mut modules::CanProbe::new(o.as_mut())),
        Backend::Can(o) => f(&mut modules::CanProbe::new(o.as_mut())),
        Backend::Doip(o) => f(&mut modules::CanProbe::new(o.as_mut())),
    }
}

impl Session {
    fn clear(&mut self, ecu: CanId, typed: &str) {
        let function = Function::ObdClear;
        let refused = |r: Refusal| Report::refused(ecu, &function, r);
        let report = match &mut self.elm {
            None => refused(Refusal::Unsupported("not connected".into())),
            Some(backend) => match self.gate.allow(ecu, &function, typed) {
                Err(r) => refused(r),
                Ok(allow) => match backend {
                    Backend::Elm(elm) => match ObdTarget::new(elm, ecu) {
                        Err(e) => refused(Refusal::Unsupported(e)),
                        Ok(mut target) => self.gate.run(&mut target, Some(&allow), &function),
                    },
                    #[cfg(not(target_os = "android"))]
                    Backend::J2534(obd) => match ObdCanTarget::new(obd, ecu) {
                        Err(e) => refused(Refusal::Unsupported(e)),
                        Ok(mut target) => self.gate.run(&mut target, Some(&allow), &function),
                    },
                    Backend::Xtool(obd, _) => match writes::ObdCanTarget::new(obd, ecu) {
                        Err(e) => refused(Refusal::Unsupported(e)),
                        Ok(mut target) => self.gate.run(&mut target, Some(&allow), &function),
                    },
                    Backend::Can(obd) => match writes::ObdCanTarget::new(obd.as_mut(), ecu) {
                        Err(e) => refused(Refusal::Unsupported(e)),
                        Ok(mut target) => self.gate.run(&mut target, Some(&allow), &function),
                    },
                    Backend::Doip(_) => refused(Refusal::Unsupported(DOIP_READ_ONLY.into())),
                },
            },
        };
        self.emit(Event::Cleared(Box::new(report)));
    }

    fn set_record(&mut self, on: bool, scrub: bool, dir: PathBuf) {
        if on {
            self.record = Some((scrub, dir));
        } else {
            self.save_recording();
            self.record = None;
        }
        if self.lines.is_some() {
            self.switch.store(on, Ordering::Relaxed);
        }
    }

    fn save_recording(&mut self) {
        let (Some((scrub, dir)), Some(lines)) = (self.record.clone(), self.lines.clone()) else {
            return;
        };
        let taken: Vec<String> = {
            let mut guard = lines.lock().unwrap_or_else(|e| e.into_inner());
            let all = guard.clone();
            guard.truncate(self.prefix);
            all
        };
        if taken.len() <= self.prefix {
            return;
        }
        let path = dir.join(format!("recording-{}.log", file_stamp(SystemTime::now())));
        let written = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, log_text(&taken, scrub)))
            .map(|_| (path.clone(), taken.len()))
            .map_err(|e| format!("could not write {}: {e}", path.display()));
        self.emit(Event::Saved(written));
    }

    fn close(&mut self) {
        self.save_recording();
        self.lines = None;
        self.live = None;
        self.logging = None;
        if let Some(mut backend) = self.elm.take() {
            backend.close();
        }
        self.sim = None;
        if let Some(n) = self.network.take() {
            n.stop();
        }
        self.vci_sim = None;
        if let Some(s) = self.doip_sim.take() {
            s.stop();
        }
    }

    fn connect(&mut self, target: &Target, timing: Timing) {
        self.close();
        self.interval = Duration::from_millis(timing.live_ms.max(20));
        self.emit(Event::Stage(0));
        let opened = match open(
            target,
            Duration::from_secs(timing.ble_scan_s),
            self.devices.as_ref(),
        ) {
            Ok(o) => o,
            Err(e) => {
                self.emit(Event::ConnectFailed(open_problem(&e)));
                return;
            }
        };
        #[cfg(not(target_os = "android"))]
        let link = match opened.carrier {
            Carrier::Elm(link) => link,
            Carrier::Can(can) => {
                self.connect_can(can, timing);
                return;
            }
            Carrier::J2534(device) => {
                self.connect_j2534(device, timing);
                return;
            }
            Carrier::Xtool(vci) => {
                self.connect_xtool(vci, opened.network, opened.vci_sim, timing);
                return;
            }
            Carrier::Doip(d) => {
                self.connect_doip(*d, opened.network, timing);
                return;
            }
        };
        #[cfg(target_os = "android")]
        let link = match opened.carrier {
            Carrier::Elm(link) => link,
            Carrier::Can(can) => {
                self.connect_can(can, timing);
                return;
            }
            Carrier::Xtool(vci) => {
                self.connect_xtool(vci, opened.network, opened.vci_sim, timing);
                return;
            }
            Carrier::Doip(d) => {
                self.connect_doip(*d, opened.network, timing);
                return;
            }
        };
        self.switch.store(true, Ordering::Relaxed);
        let (recorder, lines) = RecordingLink::with_switch(link, self.switch.clone());
        let mut elm = Elm::with_timeouts(Box::new(recorder) as Box<dyn Link>, timing.timeouts());
        self.emit(Event::Stage(1));
        if let Err(e) = elm.initialize() {
            let _ = elm.close();
            self.emit(Event::ConnectFailed(explain(&e)));
            return;
        }
        self.emit(Event::Stage(2));
        let mut no_car = None;
        let protocol = match elm.detect_protocol() {
            Ok(p) => p.clone(),
            Err(e @ ElmError::NoVehicle { .. }) => match elm.select_protocol(6) {
                Ok(p) => {
                    no_car = Some(explain(&e));
                    p.clone()
                }
                Err(e) => {
                    let _ = elm.close();
                    self.emit(Event::ConnectFailed(explain(&e)));
                    return;
                }
            },
            Err(e) => {
                let _ = elm.close();
                self.emit(Event::ConnectFailed(explain(&e)));
                return;
            }
        };
        self.emit(Event::Stage(3));
        if no_car.is_none() {
            elm.check_multi_frame();
        }
        self.emit(Event::Stage(4));
        let supported = match no_car {
            Some(p) => Err(p),
            None => elm.supported_pids().map_err(|e| explain(&e)),
        };
        let connected = Connected {
            link: elm.link().describe(),
            adapter: elm.adapter().cloned().expect("initialized"),
            protocol,
            supported: supported.as_ref().cloned().unwrap_or_default(),
            notes: elm.notes().to_vec(),
        };
        self.prefix = lines.lock().unwrap_or_else(|e| e.into_inner()).len();
        self.switch.store(self.record.is_some(), Ordering::Relaxed);
        self.lines = Some(lines);
        self.elm = Some(Backend::Elm(Box::new(elm)));
        self.sim = opened.sim;
        self.network = opened.network;
        self.emit(Event::Connected(Box::new(connected)));
        if let Err(p) = supported {
            self.emit(Event::SupportedFailed(p));
        }
    }

    fn connect_can(&mut self, can: crate::target::CanCarrier, timing: Timing) {
        self.emit(Event::Stage(1));
        let adapter = elm::AdapterReport {
            chip: elm::Chip::Vci {
                device: format!("{} CAN interface", can.through),
                firmware: String::new(),
            },
            id_string: can.through.to_string(),
            description: Some(can.bus.describe()),
            maker: None,
            voltage: None,
            checks: Vec::new(),
        };
        self.emit(Event::Stage(2));
        let first = Duration::from_millis(timing.answer_ms.min(1500));
        let mut obd = match canif::open_obd(can.bus, can.bitrate, can.through, first) {
            Ok(o) => o,
            Err(e) => {
                self.emit(Event::ConnectFailed(explain(&e)));
                return;
            }
        };
        self.emit(Event::Stage(4));
        let supported = obd.supported_pids();
        let connected = Connected {
            link: obd.obd_describe(),
            adapter,
            protocol: obd.protocol().clone(),
            supported: supported.as_ref().cloned().unwrap_or_default(),
            notes: Vec::new(),
        };
        self.elm = Some(Backend::Can(Box::new(obd)));
        self.emit(Event::Connected(Box::new(connected)));
        if let Err(e) = supported {
            self.emit(Event::SupportedFailed(explain(&e)));
        }
    }

    fn connect_doip(
        &mut self,
        d: crate::target::DoipCarrier,
        network: Option<Runner>,
        timing: Timing,
    ) {
        self.emit(Event::Stage(1));
        let c = &d.channel;
        let mut checks = Vec::new();
        if let Some(v) = &d.vehicle {
            checks.push(elm::Check {
                name: "discovery",
                result: elm::CheckResult::Pass,
                detail: v.line(),
            });
        }
        checks.push(elm::Check {
            name: "routing activation",
            result: elm::CheckResult::Pass,
            detail: format!(
                "routing active for tester {:04X} on gateway {:04X}",
                c.tester(),
                c.entity()
            ),
        });
        let adapter = elm::AdapterReport {
            chip: elm::Chip::Vci {
                device: "DoIP gateway".into(),
                firmware: String::new(),
            },
            id_string: format!("DoIP {}", c.addr()),
            description: Some(if d.sim.is_some() {
                "the DoIP gateway simulator in this app".into()
            } else {
                format!("ISO 13400 gateway at {}", c.addr())
            }),
            maker: None,
            voltage: None,
            checks,
        };
        self.emit(Event::Stage(2));
        let obd = doip::open_obd(d.channel, Duration::from_millis(timing.answer_ms));
        self.emit(Event::Stage(4));
        let mut obd = obd;
        let supported = obd.supported_pids();
        let connected = Connected {
            link: obd.obd_describe(),
            adapter,
            protocol: obd.protocol().clone(),
            supported: supported.as_ref().cloned().unwrap_or_default(),
            notes: vec![DOIP_READ_ONLY.into()],
        };
        self.elm = Some(Backend::Doip(Box::new(obd)));
        self.doip_sim = d.sim;
        self.network = network;
        self.emit(Event::Connected(Box::new(connected)));
        if let Err(e) = supported {
            self.emit(Event::SupportedFailed(explain(&e)));
        }
    }

    fn connect_xtool(
        &mut self,
        vci: xtool::SharedVci,
        network: Option<Runner>,
        vci_sim: Option<xtool_sim::SimHandle>,
        timing: Timing,
    ) {
        self.emit(Event::Stage(1));
        let adapter = xtool::adapter_report(&vci);
        self.emit(Event::Stage(2));
        let obd_timing = elm::CanObdTiming {
            first: Duration::from_millis(timing.answer_ms.min(1500)),
            ..elm::CanObdTiming::default()
        };
        let mut obd = match xtool::open_obd(&vci, obd_timing) {
            Ok(o) => o,
            Err(e) => {
                let _ = vci.lock().unwrap_or_else(|e| e.into_inner()).close();
                self.emit(Event::ConnectFailed(explain(&e)));
                return;
            }
        };
        self.emit(Event::Stage(4));
        let supported = obd.supported_pids();
        let connected = Connected {
            link: obd.obd_describe(),
            adapter,
            protocol: obd.protocol().clone(),
            supported: supported.as_ref().cloned().unwrap_or_default(),
            notes: Vec::new(),
        };
        self.elm = Some(Backend::Xtool(Box::new(obd), vci));
        self.network = network;
        self.vci_sim = vci_sim;
        self.emit(Event::Connected(Box::new(connected)));
        if let Err(e) = supported {
            self.emit(Event::SupportedFailed(explain(&e)));
        }
    }

    #[cfg(not(target_os = "android"))]
    fn connect_j2534(&mut self, device: j2534::Device, timing: Timing) {
        self.emit(Event::Stage(1));
        let adapter = j2534::adapter_report(&device);
        self.emit(Event::Stage(2));
        let obd_timing = CanObdTiming {
            first: Duration::from_millis(timing.answer_ms.min(1500)),
            ..CanObdTiming::default()
        };
        let mut obd = match j2534::open_obd(&device, j2534::DEFAULT_CAN_BAUD, obd_timing) {
            Ok(o) => o,
            Err(e) => {
                self.emit(Event::ConnectFailed(explain(&e)));
                return;
            }
        };
        self.emit(Event::Stage(4));
        let supported = obd.supported_pids();
        let connected = Connected {
            link: obd.obd_describe(),
            adapter,
            protocol: obd.protocol().clone(),
            supported: supported.as_ref().cloned().unwrap_or_default(),
            notes: Vec::new(),
        };
        self.elm = Some(Backend::J2534(obd));
        self.emit(Event::Connected(Box::new(connected)));
        if let Err(e) = supported {
            self.emit(Event::SupportedFailed(explain(&e)));
        }
    }

    fn read_codes(&mut self) {
        let Some(backend) = &mut self.elm else {
            return;
        };
        let elm = backend.reads();
        let codes = match elm.read_dtcs() {
            Ok(r) => Codes {
                stored: Ok(r.stored),
                pending: Ok(r.pending),
                permanent: problem_or(elm.read_permanent_dtcs()),
                freeze: problem_or(read_frames(elm)),
            },
            Err(e) => {
                let p = explain(&e);
                Codes {
                    stored: Err(p.clone()),
                    pending: Err(p.clone()),
                    permanent: Err(p.clone()),
                    freeze: Err(p),
                }
            }
        };
        self.emit(Event::Codes(Box::new(codes)));
    }

    fn read_vehicle(&mut self) {
        let expected = self
            .network
            .as_ref()
            .map(|n| n.with(|n| n.info()))
            .unwrap_or_default();
        let Some(backend) = &mut self.elm else {
            return;
        };
        let elm = backend.reads();
        let vehicle = Vehicle {
            vin: problem_or(elm.read_vin()),
            calibration_ids: problem_or(elm.read_calibration_ids()),
            cvns: problem_or(elm.read_cvns()),
            modules: problem_or(elm.find_modules()),
            expected,
        };
        self.emit(Event::Vehicle(Box::new(vehicle)));
    }

    fn log_round(&mut self) {
        let (Some(backend), Some(run)) = (&mut self.elm, &self.logging) else {
            self.logging = None;
            return;
        };
        let profile = &run.profile;
        let t_ms = run.started.elapsed().as_millis() as u64;
        let (tx, rx) = (
            profile.request.unwrap_or(CanId::standard(0x7E0)),
            profile.response.unwrap_or(CanId::standard(0x7E8)),
        );
        let mut reader = LogReader {
            dids: BackendDids { backend, tx, rx },
        };
        let uses_dids = profile
            .channels
            .iter()
            .any(|c| matches!(c.source, datalog::Source::Did { .. }));
        if uses_dids {
            reader.dids.select();
        }
        let values = datalog::sample(profile, &mut reader);
        if uses_dids {
            reader.dids.restore();
        }
        self.emit(Event::LogRow(t_ms, values));
    }

    fn read_battery(&mut self, car: &str) {
        let Some(profile) = battery::by_id(car) else {
            return;
        };
        let Some(backend) = &mut self.elm else {
            return;
        };
        let ecu = &profile.ecus[0];
        let mut reader = BackendDids {
            backend,
            tx: ecu.request_id(),
            rx: ecu.response_id(),
        };
        reader.select();
        let started = std::time::Instant::now();
        let snapshot = battery::poll(&mut reader, &profile);
        let took = started.elapsed();
        reader.restore();
        self.emit(Event::Battery(Box::new(BatteryRead {
            car: car.to_string(),
            took,
            snapshot,
        })));
    }

    fn live_round(&mut self) {
        let (Some(backend), Some(live)) = (&mut self.elm, &self.live) else {
            self.live = None;
            return;
        };
        let at = SystemTime::now();
        let elm = backend.reads();
        let mut out = Vec::new();
        let mut values = Vec::new();
        for &pid in &live.pids {
            let r = problem_or(elm.read_pid(pid));
            values.push((pid, r.as_ref().ok().map(|r| r.value)));
            out.push(Event::Reading(pid, r));
        }
        out.push(Event::Sample(Sample { at, values }));
        for e in out {
            self.emit(e);
        }
    }
}
