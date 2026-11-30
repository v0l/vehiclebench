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
    SetLiveInterval(u64),
    AllowWrites(bool),
    Clear { ecu: CanId, typed: String },
    CodingRead(Box<Module>),
    CodingWrite(Box<Module>, Box<Ask>),
    Record { on: bool, scrub: bool, dir: PathBuf },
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
    Cleared(Box<Report>),
    CodingRead(Box<Result<ModuleRead, String>>),
    CodingWritten(Box<Result<CodingReport, String>>),
    Sample(Sample),
    Saved(Result<(PathBuf, usize), String>),
}

pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub struct Worker {
    tx: Sender<Command>,
    rx: Receiver<Event>,
}

impl Worker {
    pub fn spawn(wake: Waker, devices: SharedDevices) -> Self {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        thread::Builder::new()
            .name("vehiclebench-session".into())
            .spawn(move || Session::new(commands, events, wake, devices).run())
            .expect("spawn session thread");
        Worker { tx, rx }
    }

    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }

    pub fn poll(&self) -> Vec<Event> {
        self.rx.try_iter().collect()
    }
}

struct Live {
    pids: Vec<u8>,
    interval: Duration,
}

enum Backend {
    Elm(Box<Elm<Box<dyn Link>>>),
    #[cfg(not(target_os = "android"))]
    J2534(CanObd<IsoTpChannel>),
    Xtool(Box<elm::CanObd<xtool::XtoolChannel>>, xtool::SharedVci),
    Can(Box<elm::CanObd<canif::BoxedChannel>>),
}

impl Backend {
    fn reads(&mut self) -> &mut dyn ObdReads {
        match self {
            Backend::Elm(e) => e.as_mut(),
            #[cfg(not(target_os = "android"))]
            Backend::J2534(o) => o,
            Backend::Xtool(o, _) => o.as_mut(),
            Backend::Can(o) => o.as_mut(),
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
    network: Option<Runner>,
    live: Option<Live>,
    interval: Duration,
    gate: Gate,
    switch: Arc<AtomicBool>,
    lines: Option<Recording>,
    prefix: usize,
    record: Option<(bool, PathBuf)>,
    devices: SharedDevices,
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
            };
            *slot = Some(backend);
            out
        }
    }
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
    ) -> Self {
        Session {
            commands,
            events,
            wake,
            devices,
            elm: None,
            sim: None,
            vci_sim: None,
            network: None,
            live: None,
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
            let next = match &self.live {
                Some(l) => match self.commands.recv_timeout(l.interval) {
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
        }
    }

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
        if let Some(mut backend) = self.elm.take() {
            backend.close();
        }
        self.sim = None;
        if let Some(n) = self.network.take() {
            n.stop();
        }
        self.vci_sim = None;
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
        let protocol = match elm.detect_protocol() {
            Ok(p) => p.clone(),
            Err(e) => {
                let _ = elm.close();
                self.emit(Event::ConnectFailed(explain(&e)));
                return;
            }
        };
        self.emit(Event::Stage(3));
        elm.check_multi_frame();
        self.emit(Event::Stage(4));
        let supported = elm.supported_pids();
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
        if let Err(e) = supported {
            self.emit(Event::SupportedFailed(explain(&e)));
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
