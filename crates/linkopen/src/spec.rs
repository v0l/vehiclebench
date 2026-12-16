use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use can_net_sim::{Network, Runner};
use elm_sim::{
    BUS_NAMES, CanEcuHandle, Car, PROFILE_NAMES, Profile, Replay, SimHandle, bus_by_name,
    serve_can, spawn, spawn_network, spawn_replay,
};
use isotp::{CanBus, IsoTpConfig, VirtualBus};
use kline_sim::{KlineEcu, SimKLine};
use kwp::KLine;
use link::{
    DEFAULT_BAUD, DEFAULT_WIFI_HOST, DEFAULT_WIFI_PORT, Link, LinkError, Recording, RecordingLink,
};

use crate::j2534::J2534Spec;
use crate::xtool::XtoolSpec;

pub const LINK_HELP: &str = "where the adapter is: \
sim[:PROFILE[:BUS]] (built in simulator; profiles genuine, clone, clone-v15, stn, slow, unknown; buses can11, can29, iso9141, kwp-5baud, kwp-fast, none), \
sim-net:FILE[:PROFILE] (a simulated CAN network with several control units behind the ELM327 simulator; FILE is a network file such as data/sim/ev.toml or a shipped name petrol, ev, car29), \
sim-net-can:FILE (the same network on an in-process CAN bus with no ELM327 between, uds commands only), \
replay:LOG (play back a recorded session, see --record), \
sim-can (the simulated UDS ECU on an in-process CAN bus, uds commands only), \
sim-kline (the simulated KWP2000 ECU on an in-process K-line with no ELM327 between, kwp commands only), \
tcp[:HOST[:PORT]] (Wi-Fi, default 192.168.0.10:35000), \
serial:PATH[@BAUD] or a bare /dev path (USB, or Bluetooth classic bound to /dev/rfcommN; default 38400 baud), \
kline:PATH (a dumb KKL cable on a USB serial port, kwp commands only, needs a build with --features kline), \
ble:ADDRESS_OR_NAME (Bluetooth LE, needs a build with --features ble; with several radios set VEHICLEBENCH_BLE_ADAPTER to part of the adapter name such as hci1, the default is the first), \
slcan:PORT[@BAUD][?bitrate=500000&listen] (a CANable or WiCAN with slcan firmware on a serial port such as COM5 or /dev/ttyACM0; listen only never transmits; uds, scan and monitor commands), \
gsusb:[SERIAL][?bitrate=500000&fd=2000000&listen&loopback] (a CANable or candleLight board with gs_usb firmware over USB, first device or the one with that serial, no driver on Linux or Windows with WinUSB; see `vehiclebench can list`), \
socketcan:IFACE (Linux SocketCAN such as can0 or vcan0, uds commands only, needs a build with --features socketcan), \
j2534:NAME_OR_LIBRARY[@BITRATE] (a J2534 pass-thru device by its name in `vehiclebench j2534 list`, or the path to its .so; j2534:sim is the built in simulator library; every command works, kwp uses the device's ISO 14230 or ISO 9141 channel), \
xtool:PATH[@BAUD][?can=250000] (an XTOOL A30M: Bluetooth classic bound to /dev/rfcommN, xtool:ble:NAME_OR_ADDRESS for its LE variant, or xtool:sim[:NETWORK] for the built in xtool-sim; every command works), \
doip:ADDRESS[?tester=0E80&activation=00] (a DoIP gateway over Ethernet, ISO 13400, TCP port 13400), doip:auto[?on=ADDRESS] (find the vehicle by UDP broadcast first), doip:sim[:NETWORK][?refuse=CODE] (the built in DoIP gateway simulator in front of a shipped network, default workshop); uds and the OBD commands read over it, writes are refused";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlcanSpec {
    pub path: String,
    pub baud: u32,
    pub bitrate: u32,
    pub listen_only: bool,
}

pub const SLCAN_BAUD: u32 = 115_200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GsUsbSpec {
    pub serial: Option<String>,
    pub config: canif::GsUsbConfig,
}

impl GsUsbSpec {
    pub fn parse(rest: &str) -> Result<Self, String> {
        let (serial, options) = rest.split_once('?').unwrap_or((rest, ""));
        let mut config = canif::GsUsbConfig::default();
        for option in options.split('&').filter(|o| !o.is_empty()) {
            match option.split_once('=') {
                Some(("bitrate", v)) => {
                    config.bitrate = v
                        .parse::<u32>()
                        .map_err(|_| format!("bad CAN bit rate {v:?}"))?;
                }
                Some(("fd", v)) => {
                    config.data_bitrate = Some(
                        v.parse::<u32>()
                            .map_err(|_| format!("bad CAN FD data bit rate {v:?}"))?,
                    );
                }
                None if option == "listen" => config.listen_only = true,
                None if option == "loopback" => config.loopback = true,
                _ => {
                    return Err(format!(
                        "unknown gsusb option {option:?}, use bitrate=250000, fd=2000000, listen or loopback"
                    ));
                }
            }
        }
        Ok(GsUsbSpec {
            serial: (!serial.is_empty()).then(|| serial.to_string()),
            config,
        })
    }
}

impl SlcanSpec {
    pub fn parse(rest: &str) -> Result<Self, String> {
        let (rest, options) = rest.split_once('?').unwrap_or((rest, ""));
        let (path, baud) = match rest.rsplit_once('@') {
            Some((p, b)) => (
                p,
                b.parse::<u32>()
                    .map_err(|_| format!("bad serial baud rate {b:?}"))?,
            ),
            None => (rest, SLCAN_BAUD),
        };
        if path.is_empty() {
            return Err(
                "slcan needs a serial port, for example slcan:COM5 or slcan:/dev/ttyACM0".into(),
            );
        }
        let mut spec = SlcanSpec {
            path: path.into(),
            baud,
            bitrate: 500_000,
            listen_only: false,
        };
        for option in options.split('&').filter(|o| !o.is_empty()) {
            match option.split_once('=') {
                Some(("bitrate", v)) => {
                    spec.bitrate = v
                        .parse::<u32>()
                        .map_err(|_| format!("bad CAN bit rate {v:?}"))?;
                    canif::bitrate_code(spec.bitrate).map_err(|e| e.to_string())?;
                }
                None if option == "listen" => spec.listen_only = true,
                _ => {
                    return Err(format!(
                        "unknown slcan option {option:?}, use bitrate=250000 or listen"
                    ));
                }
            }
        }
        Ok(spec)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkSpec {
    Sim { profile: String, bus: String },
    Tcp { host: String, port: u16 },
    Serial { path: String, baud: u32 },
    Ble { target: String },
    Replay { path: String },
    SocketCan { interface: String },
    Slcan(SlcanSpec),
    GsUsb(GsUsbSpec),
    SimCan,
    Kline { path: String },
    SimKline,
    SimNet { file: String, profile: String },
    SimNetCan { file: String },
    J2534(J2534Spec),
    Xtool(XtoolSpec),
    Doip(crate::doip::DoipSpec),
}

impl LinkSpec {
    pub fn describe(&self) -> String {
        match self {
            LinkSpec::Sim { profile, bus } => format!("sim:{profile}:{bus}"),
            LinkSpec::Tcp { host, port } => format!("tcp:{host}:{port}"),
            LinkSpec::Serial { path, baud } => format!("serial:{path}@{baud}"),
            LinkSpec::Ble { target } => format!("ble:{target}"),
            LinkSpec::Replay { path } => format!("replay:{path}"),
            LinkSpec::SocketCan { interface } => format!("socketcan:{interface}"),
            LinkSpec::Slcan(s) => format!("slcan:{}", s.path),
            LinkSpec::GsUsb(g) => format!(
                "gsusb:{}",
                g.serial.as_deref().unwrap_or("first device")
            ),
            LinkSpec::SimCan => "sim-can".into(),
            LinkSpec::Kline { path } => format!("kline:{path}"),
            LinkSpec::SimKline => "sim-kline".into(),
            LinkSpec::SimNet { file, profile } => format!("sim-net:{file}:{profile}"),
            LinkSpec::SimNetCan { file } => format!("sim-net-can:{file}"),
            LinkSpec::J2534(j) => format!("j2534:{}", j.device),
            LinkSpec::Xtool(x) => format!("xtool:{}", match &x.target {
                crate::xtool::XtoolTarget::Serial { path, .. } => path.clone(),
                crate::xtool::XtoolTarget::Ble { target } => format!("ble:{target}"),
                crate::xtool::XtoolTarget::Sim { network } => format!("sim:{network}"),
            }),
            LinkSpec::Doip(d) => match &d.at {
                crate::doip::Where::Address(a) => format!("doip:{a}"),
                crate::doip::Where::Auto { .. } => "doip:auto".into(),
                crate::doip::Where::Sim { network } => format!("doip:sim:{network}"),
            },
        }
    }

    pub fn parse(spec: &str) -> Result<Self, String> {
        if spec.starts_with('/') || link::is_com_name(spec) || spec.starts_with(r"\\.\") {
            return Self::serial(spec);
        }
        let (kind, rest) = spec.split_once(':').unwrap_or((spec, ""));
        match kind {
            "sim" => {
                let mut parts = rest.split(':');
                let profile = parts.next().filter(|s| !s.is_empty()).unwrap_or("genuine");
                let bus = parts.next().filter(|s| !s.is_empty()).unwrap_or("can11");
                if Profile::by_name(profile).is_none() {
                    return Err(format!(
                        "unknown simulator profile {profile:?}, pick one of {}",
                        PROFILE_NAMES.join(", ")
                    ));
                }
                if bus_by_name(bus).is_none() {
                    return Err(format!(
                        "unknown simulator bus {bus:?}, pick one of {}",
                        BUS_NAMES.join(", ")
                    ));
                }
                Ok(LinkSpec::Sim {
                    profile: profile.into(),
                    bus: bus.into(),
                })
            }
            "tcp" | "wifi" => {
                let (host, port) = match rest.rsplit_once(':') {
                    Some((h, p)) => (
                        h.to_string(),
                        p.parse::<u16>()
                            .map_err(|_| format!("bad TCP port {p:?} in {spec:?}"))?,
                    ),
                    None if rest.is_empty() => (DEFAULT_WIFI_HOST.to_string(), DEFAULT_WIFI_PORT),
                    None => (rest.to_string(), DEFAULT_WIFI_PORT),
                };
                Ok(LinkSpec::Tcp { host, port })
            }
            "serial" | "usb" | "rfcomm" => Self::serial(rest),
            "sim-can" => Ok(LinkSpec::SimCan),
            "sim-net" | "sim-net-can" => {
                let (file, profile) = match rest.rsplit_once(':') {
                    Some((f, p)) if Profile::by_name(p).is_some() => (f, p),
                    _ => (rest, "genuine"),
                };
                if file.is_empty() {
                    return Err(format!(
                        "{kind} needs a network file or a shipped name, for example {kind}:petrol"
                    ));
                }
                if kind == "sim-net-can" {
                    return Ok(LinkSpec::SimNetCan { file: file.into() });
                }
                Ok(LinkSpec::SimNet {
                    file: file.into(),
                    profile: profile.into(),
                })
            }
            "sim-kline" => Ok(LinkSpec::SimKline),
            "j2534" | "passthru" => Ok(LinkSpec::J2534(J2534Spec::parse(rest)?)),
            "xtool" | "a30m" => Ok(LinkSpec::Xtool(XtoolSpec::parse(rest)?)),
            "doip" => Ok(LinkSpec::Doip(crate::doip::DoipSpec::parse(rest)?)),
            "kline" | "kkl" => {
                if rest.is_empty() {
                    return Err("kline needs a device path, for example kline:/dev/ttyUSB0".into());
                }
                Ok(LinkSpec::Kline { path: rest.into() })
            }
            "replay" => {
                if rest.is_empty() {
                    return Err(
                        "replay needs a log file, for example replay:tests/fixtures/uds_session_can11.log"
                            .into(),
                    );
                }
                Ok(LinkSpec::Replay { path: rest.into() })
            }
            "socketcan" | "can" => {
                if rest.is_empty() {
                    return Err("socketcan needs an interface, for example socketcan:can0".into());
                }
                Ok(LinkSpec::SocketCan {
                    interface: rest.into(),
                })
            }
            "slcan" => Ok(LinkSpec::Slcan(SlcanSpec::parse(rest)?)),
            "gsusb" | "candlelight" => Ok(LinkSpec::GsUsb(GsUsbSpec::parse(rest)?)),
            "ble" => {
                if rest.is_empty() {
                    return Err("ble needs an address or a name, for example ble:vLinker".into());
                }
                Ok(LinkSpec::Ble {
                    target: rest.to_string(),
                })
            }
            _ => Err(format!("unknown link {spec:?}. {LINK_HELP}")),
        }
    }

    fn serial(rest: &str) -> Result<Self, String> {
        if rest.is_empty() {
            return Err("serial needs a device path, for example serial:/dev/ttyUSB0".into());
        }
        let (path, baud) = match rest.rsplit_once('@') {
            Some((p, b)) => (
                p.to_string(),
                b.parse::<u32>()
                    .map_err(|_| format!("bad baud rate {b:?}"))?,
            ),
            None => (rest.to_string(), DEFAULT_BAUD),
        };
        Ok(LinkSpec::Serial { path, baud })
    }
}

pub enum Carrier {
    Elm(Box<dyn Link>),
    Can(Box<dyn CanBus>),
    Kline(Box<dyn KLine>),
    J2534(Box<crate::j2534::Opened>),
    Xtool(Box<crate::xtool::Opened>),
    Doip(Box<crate::doip::Opened>),
}

pub struct Opened {
    pub carrier: Carrier,
    pub sim: Option<SimHandle>,
    pub can_ecu: Option<CanEcuHandle>,
    pub replay: Option<JoinHandle<Replay>>,
    pub recording: Option<Recording>,
    pub network: Option<Runner>,
    pub can_bitrate: u32,
}

fn elm(link: Box<dyn Link>) -> Opened {
    Opened {
        carrier: Carrier::Elm(link),
        sim: None,
        can_ecu: None,
        replay: None,
        recording: None,
        network: None,
        can_bitrate: 500_000,
    }
}

fn can(bus: Box<dyn CanBus>) -> Opened {
    Opened {
        carrier: Carrier::Can(bus),
        ..elm(Box::new(link::pipe_links("unused").0))
    }
}

fn kline(line: Box<dyn KLine>) -> Opened {
    Opened {
        carrier: Carrier::Kline(line),
        ..elm(Box::new(link::pipe_links("unused").0))
    }
}

pub struct SimOptions {
    pub allow_clear: bool,
    pub volts: Option<f32>,
    pub record: bool,
    pub flash_faults: Vec<String>,
}

pub const FLASH_FAULTS: &str =
    "drop-block=N, power-loss-block=N, refuse-erase, refuse-check, stuck-byte=OFFSET";

pub fn flash_fault(faults: &mut can_net_sim::FlashFaults, text: &str) -> Result<(), String> {
    let bad = || format!("{text:?} is not a simulator flash fault; use {FLASH_FAULTS}");
    let num = |v: &str| v.parse::<u32>().map_err(|_| bad());
    match text.split_once('=') {
        Some(("drop-block", v)) => faults.drop_block = Some(num(v)?),
        Some(("power-loss-block", v)) => faults.power_loss_block = Some(num(v)?),
        Some(("stuck-byte", v)) => faults.stuck_byte = Some(num(v)?),
        None if text == "refuse-erase" => {
            faults.refuse_routine = Some(can_net_sim::flash::ROUTINE_ERASE)
        }
        None if text == "refuse-check" => {
            faults.refuse_routine = Some(can_net_sim::flash::ROUTINE_CHECK)
        }
        _ => return Err(bad()),
    }
    Ok(())
}

pub fn open(spec: &LinkSpec, ble_scan: Duration, sim: &SimOptions) -> Result<Opened, LinkError> {
    let allow_clear = sim.allow_clear;
    let name = spec.describe();
    let opened = open_inner(spec, ble_scan, sim, allow_clear)?;
    match &opened.carrier {
        Carrier::Elm(link) => elm::logged::opened(&name, &link.describe()),
        Carrier::Can(bus) => elm::logged::opened(&name, &bus.describe()),
        Carrier::Kline(line) => elm::logged::opened(&name, &line.describe()),
        Carrier::J2534(j) => elm::logged::opened(&name, &j.entry.label()),
        Carrier::Xtool(x) => elm::logged::opened(&name, &x.vci.lock().unwrap_or_else(|e| e.into_inner()).describe()),
        Carrier::Doip(_) => elm::logged::opened(&name, "connected"),
    }
    Ok(opened)
}

fn open_inner(
    spec: &LinkSpec,
    ble_scan: Duration,
    sim: &SimOptions,
    allow_clear: bool,
) -> Result<Opened, LinkError> {
    match spec {
        LinkSpec::Sim { profile, bus } => {
            let mut profile = Profile::by_name(profile).expect("checked in parse");
            if let Some(v) = sim.volts {
                profile.voltage = format!("{v:.1}V");
            }
            let mut car = Car {
                bus: bus_by_name(bus).expect("checked in parse"),
                allow_clear,
                ..Car::default()
            };
            if let Some(uds) = car.uds.as_mut() {
                uds.allow_clear = allow_clear;
            }
            let (link, sim) = spawn(profile, car);
            Ok(Opened {
                sim: Some(sim),
                ..elm(Box::new(link))
            })
        }
        LinkSpec::SimCan => {
            let mut car = Car {
                allow_clear,
                ..Car::default()
            };
            if let Some(uds) = car.uds.as_mut() {
                uds.allow_clear = allow_clear;
                if let Some(v) = sim.volts {
                    let mv = (v * 1000.0).round().clamp(0.0, 65535.0) as u16;
                    uds.dids.insert(0xF442, mv.to_be_bytes().to_vec());
                }
            }
            let bus = VirtualBus::new();
            let config = IsoTpConfig::obd_11bit(0);
            let ecu = serve_can(
                bus.port("simulated ECU"),
                config.reversed(),
                Arc::new(Mutex::new(car)),
            );
            Ok(Opened {
                can_ecu: Some(ecu),
                ..can(Box::new(bus.port("vehiclebench")))
            })
        }
        LinkSpec::Replay { path } => {
            let replay = Replay::load(Path::new(path)).map_err(|reason| LinkError::Open {
                target: format!("replay {path}"),
                reason,
            })?;
            let (link, handle) = spawn_replay(replay);
            Ok(Opened {
                replay: Some(handle),
                ..elm(Box::new(link))
            })
        }
        LinkSpec::Tcp { host, port } => Ok(elm(Box::new(link::open_tcp(host, *port)?))),
        LinkSpec::Serial { path, baud } => Ok(elm(Box::new(link::open_serial(path, *baud)?))),
        LinkSpec::Ble { target } => open_ble(target, ble_scan),
        LinkSpec::SocketCan { interface } => open_socketcan(interface),
        LinkSpec::Slcan(s) => open_slcan(s),
        LinkSpec::GsUsb(s) => open_gsusb(s),
        LinkSpec::SimKline => {
            let (line, _ecu) = SimKLine::new(KlineEcu::default());
            Ok(kline(Box::new(line.with_idle_bus())))
        }
        LinkSpec::Kline { path } => open_kline(path),
        LinkSpec::SimNet { file, profile } => {
            let runner = start_network(file, sim)?;
            let mut profile = Profile::by_name(profile).expect("checked in parse");
            if let Some(v) = sim.volts {
                profile.voltage = format!("{v:.1}V");
            }
            let (link, handle) = spawn_network(profile, runner.port("vehiclebench"));
            Ok(Opened {
                sim: Some(handle),
                network: Some(runner),
                ..elm(Box::new(link))
            })
        }
        LinkSpec::SimNetCan { file } => {
            let runner = start_network(file, sim)?;
            let port = runner.port("vehiclebench");
            Ok(Opened {
                network: Some(runner),
                ..can(Box::new(port))
            })
        }
        LinkSpec::J2534(j) => {
            let mut options = Vec::new();
            if sim.allow_clear {
                options.push("allow_clear=1".to_string());
            }
            if let Some(v) = sim.volts {
                options.push(format!("volts={v}"));
            }
            let options = (!options.is_empty()).then(|| options.join(";"));
            let opened = crate::j2534::open(j, options).map_err(|e| LinkError::Open {
                target: format!("j2534 {}", j.device),
                reason: e.to_string(),
            })?;
            Ok(Opened {
                carrier: Carrier::J2534(Box::new(opened)),
                ..elm(Box::new(link::pipe_links("unused").0))
            })
        }
        LinkSpec::Doip(d) => {
            let opened = crate::doip::open(d)?;
            let network = opened.sim.as_ref().map(|s| s.runner().clone());
            Ok(Opened {
                carrier: Carrier::Doip(Box::new(opened)),
                network,
                ..elm(Box::new(link::pipe_links("unused").0))
            })
        }
        LinkSpec::Xtool(x) => {
            let (opened, recording) = crate::xtool::open(x, ble_scan, sim.volts, sim.record)?;
            Ok(Opened {
                carrier: Carrier::Xtool(Box::new(opened)),
                recording,
                ..elm(Box::new(link::pipe_links("unused").0))
            })
        }
    }
}

fn start_network(file: &str, sim: &SimOptions) -> Result<Runner, LinkError> {
    let net = can_net_sim::shipped::resolve(file).map_err(|errors| LinkError::Open {
        target: format!("sim-net {file}"),
        reason: errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; "),
    })?;
    let mut net = net;
    if sim.allow_clear {
        for m in &mut net.modules {
            m.refuse_clear = false;
        }
    }
    if let Some(v) = sim.volts {
        let mv = (v * 1000.0).round().clamp(0.0, 65535.0) as u16;
        for m in &mut net.modules {
            for d in m.dids.iter_mut().filter(|d| d.id == "F442") {
                d.hex = Some(format!("{mv:04X}"));
            }
        }
    }
    for text in &sim.flash_faults {
        let Some(flash) = net.modules.iter_mut().find_map(|m| m.flash.as_mut()) else {
            return Err(LinkError::Open {
                target: format!("sim-net {file}"),
                reason: "--sim-flash-fault needs a network with a flash module, such as flash"
                    .into(),
            });
        };
        flash_fault(&mut flash.faults, text).map_err(|reason| LinkError::Open {
            target: format!("sim-net {file}"),
            reason,
        })?;
    }
    Ok(Runner::start(Network::new(net)))
}

#[cfg(feature = "kline")]
fn open_kline(path: &str) -> Result<Opened, LinkError> {
    let line = kwp::SerialKLine::open(path).map_err(|e| LinkError::Open {
        target: format!("kline {path}"),
        reason: e.to_string(),
    })?;
    Ok(kline(Box::new(line)))
}

#[cfg(not(feature = "kline"))]
fn open_kline(path: &str) -> Result<Opened, LinkError> {
    Err(LinkError::Open {
        target: format!("kline {path}"),
        reason:
            "this build has no K-line cable support; rebuild with `cargo build --features kline`"
                .into(),
    })
}

impl Opened {
    pub fn record(mut self) -> Self {
        if let Carrier::Elm(link) = self.carrier {
            let (rec, lines) = RecordingLink::new(link);
            self.carrier = Carrier::Elm(Box::new(rec));
            self.recording = Some(lines);
        }
        self
    }
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn open_gsusb(spec: &GsUsbSpec) -> Result<Opened, LinkError> {
    let target = format!("gsusb {}", spec.serial.as_deref().unwrap_or("first device"));
    let io = canif::NusbGs::open(spec.serial.as_deref()).map_err(|reason| LinkError::Open {
        target: target.clone(),
        reason,
    })?;
    let bus = canif::GsUsbBus::open(io, spec.config).map_err(|e| LinkError::Open {
        target,
        reason: e.to_string(),
    })?;
    Ok(Opened {
        can_bitrate: spec.config.bitrate,
        ..can(Box::new(bus))
    })
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn open_gsusb(_spec: &GsUsbSpec) -> Result<Opened, LinkError> {
    Err(LinkError::Open {
        target: "gsusb".into(),
        reason: "gs_usb is opened through the Android USB host in the app only".into(),
    })
}

fn open_slcan(spec: &SlcanSpec) -> Result<Opened, LinkError> {
    let port = link::open_serial(&spec.path, spec.baud)?;
    let bus = canif::SlcanBus::open(
        port,
        canif::SlcanConfig {
            bitrate: spec.bitrate,
            listen_only: spec.listen_only,
        },
    )
    .map_err(|e| LinkError::Open {
        target: format!("slcan {}", spec.path),
        reason: e.to_string(),
    })?;
    Ok(Opened {
        can_bitrate: spec.bitrate,
        ..can(Box::new(bus))
    })
}

#[cfg(all(feature = "socketcan", target_os = "linux"))]
fn open_socketcan(interface: &str) -> Result<Opened, LinkError> {
    let bus = isotp::SocketCanBus::open(interface).map_err(|e| LinkError::Open {
        target: format!("socketcan {interface}"),
        reason: e.to_string(),
    })?;
    Ok(can(Box::new(bus)))
}

#[cfg(not(all(feature = "socketcan", target_os = "linux")))]
fn open_socketcan(interface: &str) -> Result<Opened, LinkError> {
    Err(LinkError::Open {
        target: format!("socketcan {interface}"),
        reason: if cfg!(target_os = "linux") {
            "this build has no SocketCAN support; rebuild with `cargo build --features socketcan`"
        } else {
            "SocketCAN exists only on Linux. On Windows use a J2534 device (--link j2534:NAME) or an XTOOL adapter"
        }
        .into(),
    })
}

#[cfg(feature = "ble")]
fn open_ble(target: &str, scan: Duration) -> Result<Opened, LinkError> {
    Ok(elm(Box::new(link::open_ble(target, scan)?)))
}

#[cfg(not(feature = "ble"))]
fn open_ble(target: &str, _scan: Duration) -> Result<Opened, LinkError> {
    Err(LinkError::Open {
        target: format!("ble {target}"),
        reason: "this build has no Bluetooth LE support; rebuild with `cargo build --features ble` (needs libdbus-1-dev and BlueZ)".into(),
    })
}
