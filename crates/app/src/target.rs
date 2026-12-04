use std::time::Duration;

use can_net_sim::shipped::resolve;
use can_net_sim::{Network, Runner};
use elm_sim::{Car, PROFILE_NAMES, Profile, SimHandle, bus_by_name, spawn, spawn_network};
use link::{DEFAULT_BAUD, DEFAULT_WIFI_HOST, DEFAULT_WIFI_PORT, Link, LinkError};
use serde::{Deserialize, Serialize};

use crate::adapter::{self, Resolved};
use crate::devices::Devices;

pub const SIM_BUSES: &[&str] = &["can11", "can29", "iso9141", "none"];
pub const BAUDS: &[u32] = &[9600, 38400, 57600, 115200, 230400, 500000];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Sim,
    Serial,
    Wifi,
    Ble,
    Replay,
    Bluetooth,
    Usb,
    J2534,
    Xtool,
    Slcan,
    GsUsb,
    Can,
    Doip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    #[default]
    Auto,
    Elm,
    Xtool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BtCarrier {
    #[default]
    Auto,
    Classic,
    Ble,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CanVia {
    #[default]
    Interface,
    Slcan,
    GsUsb,
}

impl Kind {
    pub fn is_legacy(self) -> bool {
        matches!(
            self,
            Kind::Ble | Kind::Xtool | Kind::Slcan | Kind::GsUsb | Kind::Usb
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    pub kind: Kind,
    pub sim_profile: String,
    pub sim_bus: String,
    pub sim_moving: bool,
    pub sim_accepts_clear: bool,
    pub sim_network: String,
    pub serial_path: String,
    pub baud: u32,
    pub wifi_host: String,
    pub wifi_port: String,
    pub ble: String,
    pub replay_path: String,
    pub bluetooth: String,
    pub bluetooth_name: String,
    pub usb: String,
    pub usb_name: String,
    pub j2534: String,
    pub xtool: String,
    pub xtool_name: String,
    pub can_port: String,
    pub can_bitrate: u32,
    pub gsusb: String,
    pub doip: String,
    pub doip_tester: String,
    pub protocol: Protocol,
    pub bt_carrier: BtCarrier,
    pub bluetooth_le: String,
    pub serial_name: String,
    pub can_via: CanVia,
    pub can_iface: String,
}

impl Default for Target {
    fn default() -> Self {
        Target {
            kind: Kind::Sim,
            sim_profile: "genuine".into(),
            sim_bus: "can11".into(),
            sim_moving: true,
            sim_accepts_clear: false,
            sim_network: String::new(),
            serial_path: String::new(),
            baud: DEFAULT_BAUD,
            wifi_host: DEFAULT_WIFI_HOST.into(),
            wifi_port: DEFAULT_WIFI_PORT.to_string(),
            ble: String::new(),
            replay_path: String::new(),
            bluetooth: String::new(),
            bluetooth_name: String::new(),
            usb: String::new(),
            usb_name: String::new(),
            j2534: String::new(),
            xtool: String::new(),
            xtool_name: String::new(),
            can_port: String::new(),
            can_bitrate: 500_000,
            gsusb: String::new(),
            doip: String::new(),
            doip_tester: format!("{:04X}", doip::DEFAULT_TESTER),
            protocol: Protocol::Auto,
            bt_carrier: BtCarrier::Auto,
            bluetooth_le: String::new(),
            serial_name: String::new(),
            can_via: CanVia::Interface,
            can_iface: String::new(),
        }
    }
}

impl Target {
    pub fn sim(profile: &str) -> Self {
        Target {
            sim_profile: profile.into(),
            ..Target::default()
        }
    }

    pub fn sim_network(network: &str) -> Self {
        Target {
            sim_network: network.into(),
            ..Target::default()
        }
    }

    pub fn on_network(&self) -> bool {
        self.kind == Kind::Sim && !self.sim_network.trim().is_empty()
    }

    pub fn migrated(&self) -> Target {
        let mut t = self.clone();
        match self.kind {
            Kind::Usb => {
                t.kind = Kind::Serial;
                t.serial_path = self.usb.trim().to_string();
                t.serial_name = self.usb_name.clone();
            }
            Kind::Ble => {
                t.kind = Kind::Bluetooth;
                t.bluetooth = self.ble.trim().to_string();
                t.bluetooth_name.clear();
                t.bt_carrier = BtCarrier::Ble;
            }
            Kind::Xtool => {
                let port = self.xtool.trim();
                t.protocol = Protocol::Xtool;
                if let Some(name) = port.strip_prefix("ble:") {
                    t.kind = Kind::Bluetooth;
                    t.bluetooth = name.to_string();
                    t.bluetooth_name.clear();
                    t.bt_carrier = BtCarrier::Ble;
                } else if port.is_empty() || link::is_bt_address(port) {
                    t.kind = Kind::Bluetooth;
                    t.bluetooth = port.to_string();
                    t.bluetooth_name = self.xtool_name.clone();
                    t.bt_carrier = BtCarrier::Auto;
                } else {
                    t.kind = Kind::Serial;
                    t.serial_path = port.to_string();
                    t.serial_name = self.xtool_name.clone();
                    t.baud = XTOOL_BAUD;
                }
            }
            Kind::Slcan => {
                t.kind = Kind::Can;
                t.can_via = CanVia::Slcan;
            }
            Kind::GsUsb => {
                t.kind = Kind::Can;
                t.can_via = CanVia::GsUsb;
            }
            _ => return t,
        }
        t.ble.clear();
        t.xtool.clear();
        t.xtool_name.clear();
        t.usb.clear();
        t.usb_name.clear();
        t
    }

    pub fn describe(&self) -> String {
        match self.kind {
            Kind::Ble | Kind::Xtool | Kind::Slcan | Kind::GsUsb | Kind::Usb => {
                self.migrated().describe()
            }
            Kind::Can => match self.can_via {
                CanVia::Interface => format!("SocketCAN {}", self.can_iface.trim()),
                CanVia::Slcan => format!(
                    "slcan {} at {} bit/s",
                    self.can_port.trim(),
                    self.can_bitrate
                ),
                CanVia::GsUsb if self.gsusb.trim().is_empty() => {
                    format!("gs_usb first board at {} bit/s", self.can_bitrate)
                }
                CanVia::GsUsb => {
                    format!("gs_usb {} at {} bit/s", self.gsusb.trim(), self.can_bitrate)
                }
            },
            Kind::Sim if self.on_network() => format!(
                "simulator, {} adapter on the {} network",
                self.sim_profile,
                self.sim_network.trim()
            ),
            Kind::Sim => format!(
                "simulator, {} adapter on {}",
                self.sim_profile, self.sim_bus
            ),
            Kind::Serial if xtool_sim_network(&self.serial_path).is_some() => {
                format!("XTOOL A30M {}", self.serial_path.trim())
            }
            Kind::Serial => format!("{} at {} baud", self.serial_path.trim(), self.baud),
            Kind::Wifi => format!("Wi-Fi {}:{}", self.wifi_host.trim(), self.wifi_port.trim()),
            Kind::Replay => format!("recording {}", self.replay_path.trim()),
            Kind::Bluetooth if self.bluetooth_name.is_empty() => {
                format!("Bluetooth {}", self.bluetooth.trim())
            }
            Kind::Bluetooth => format!("Bluetooth {}", self.bluetooth_name),
            Kind::J2534 => format!("J2534 {}", self.j2534.trim()),
            Kind::Doip => match doip_sim_network(&self.doip) {
                Some(n) => format!("simulated DoIP gateway on the {n} car"),
                None if self.doip.trim().is_empty() => "DoIP, the first vehicle found".into(),
                None => format!("DoIP gateway {}", self.doip.trim()),
            },
        }
    }

    pub fn problem(&self) -> Option<String> {
        match self.kind {
            Kind::Ble | Kind::Xtool | Kind::Slcan | Kind::GsUsb | Kind::Usb => {
                self.migrated().problem()
            }
            Kind::Sim if Profile::by_name(&self.sim_profile).is_none() => Some(format!(
                "pick a simulator profile: {}",
                PROFILE_NAMES.join(", ")
            )),
            Kind::Sim if bus_by_name(&self.sim_bus).is_none() && !self.on_network() => {
                Some("pick a simulator bus".into())
            }
            Kind::Serial if self.serial_path.trim().is_empty() => Some(SERIAL_PICK.into()),
            Kind::Wifi if self.wifi_host.trim().is_empty() => {
                Some("type the adapter address, usually 192.168.0.10".into())
            }
            Kind::Wifi if self.wifi_port.trim().parse::<u16>().is_err() => {
                Some("the port is a number from 1 to 65535, usually 35000".into())
            }
            Kind::Replay if self.replay_path.trim().is_empty() => {
                Some("open a recording, a .log file made with Record or --record".into())
            }
            Kind::Bluetooth if self.bluetooth.trim().is_empty() => Some(BLUETOOTH_PICK.into()),
            Kind::J2534 if !J2534_SUPPORTED => Some(
                "J2534 pass-thru devices work in the desktop build only".into(),
            ),
            Kind::J2534 if self.j2534.trim().is_empty() => Some(
                "pick a J2534 device, or type the path to its library (.dll or .so)".into(),
            ),
            Kind::Can if self.can_via == CanVia::Interface && self.can_iface.trim().is_empty() => {
                Some("pick a CAN interface or type its name, such as can0".into())
            }
            Kind::Can if self.can_via == CanVia::Slcan && self.can_port.trim().is_empty() => {
                Some(SLCAN_PICK_PORT.into())
            }
            Kind::Can
                if self.can_via != CanVia::Interface
                    && canif::bitrate_code(self.can_bitrate).is_err() =>
            {
                Some(format!(
                    "{} bit/s is not a CAN rate the adapters take: 125000, 250000, 500000 or 1000000",
                    self.can_bitrate
                ))
            }
            Kind::Doip if self.tester().is_none() => Some(
                "the tester address is four hex digits from 0E00 to 0FFF, usually 0E80".into(),
            ),
            Kind::Doip
                if doip_sim_network(&self.doip).is_none()
                    && !self.doip.trim().is_empty()
                    && !literal_address(self.doip.trim()) =>
            {
                Some("type the gateway's IP address, such as 169.254.10.1, or leave it empty to find the car".into())
            }
            _ => None,
        }
    }

    pub fn tester(&self) -> Option<u16> {
        let t = self.doip_tester.trim().trim_start_matches("0x");
        u16::from_str_radix(t, 16)
            .ok()
            .filter(|a| (0x0E00..=0x0FFF).contains(a))
    }
}

pub const DOIP_SIM_PREFIX: &str = "sim:";

fn literal_address(text: &str) -> bool {
    use std::net::{IpAddr, SocketAddr};
    text.parse::<IpAddr>().is_ok() || text.parse::<SocketAddr>().is_ok()
}

pub fn doip_sim_network(text: &str) -> Option<&str> {
    text.trim().strip_prefix(DOIP_SIM_PREFIX)
}

pub const J2534_SUPPORTED: bool = cfg!(not(target_os = "android"));
pub const CAN_BITRATES: &[u32] = &[125_000, 250_000, 500_000, 1_000_000];
pub const SLCAN_BAUD: u32 = 115_200;
pub const SLCAN_PICK_PORT: &str = if cfg!(target_os = "android") {
    "plug the CANable in through a USB OTG cable and pick it"
} else if cfg!(windows) {
    "pick the CANable's COM port, such as COM5"
} else {
    "pick the CANable's port, such as /dev/ttyACM0"
};
pub const XTOOL_SIM_PREFIX: &str = "sim:";
pub const XTOOL_BAUD: u32 = 115_200;
pub const SERIAL_PICK: &str = if cfg!(target_os = "android") {
    "plug the adapter in through a USB OTG cable and pick it"
} else {
    "pick a port or type its path, such as COM3 or /dev/ttyUSB0"
};
pub const BLUETOOTH_PICK: &str = "pick an adapter from the list. Pair it in Bluetooth settings first if it is not there (the PIN is usually 1234 or 0000)";

pub fn xtool_sim_network(port: &str) -> Option<&str> {
    port.trim().strip_prefix(XTOOL_SIM_PREFIX)
}

pub enum Carrier {
    Elm(Box<dyn Link>),
    Can(CanCarrier),
    #[cfg(not(target_os = "android"))]
    J2534(j2534::Device),
    Xtool(xtool::SharedVci),
    Doip(Box<DoipCarrier>),
}

pub struct DoipCarrier {
    pub channel: doip::DoipChannel,
    pub vehicle: Option<doip::Vehicle>,
    pub sim: Option<doip_sim::SimHandle>,
}

pub struct CanCarrier {
    pub bus: Box<dyn isotp::CanBus>,
    pub bitrate: u32,
    pub through: &'static str,
}

pub struct Opened {
    pub carrier: Carrier,
    pub sim: Option<SimHandle>,
    pub network: Option<Runner>,
    pub vci_sim: Option<xtool_sim::SimHandle>,
}

fn elm(link: Box<dyn Link>) -> Opened {
    Opened {
        carrier: Carrier::Elm(link),
        sim: None,
        network: None,
        vci_sim: None,
    }
}

fn vci_opened(vci: xtool::SharedVci, vci_sim: Option<xtool_sim::SimHandle>) -> Opened {
    let network = vci_sim.as_ref().and_then(|h| h.runner.clone());
    Opened {
        carrier: Carrier::Xtool(vci),
        sim: None,
        network,
        vci_sim,
    }
}

fn open_vci(
    target: &Target,
    link: Box<dyn Link>,
    vci_sim: Option<xtool_sim::SimHandle>,
) -> Result<Opened, LinkError> {
    let vci = xtool::connect(link, xtool::VciOptions::default()).map_err(|e| LinkError::Open {
        target: target.describe(),
        reason: format!(
            "{e}. Check the A30M sits in the OBD socket with its light on, and that it is paired"
        ),
    })?;
    Ok(vci_opened(vci, vci_sim))
}

pub(crate) fn open_by_protocol(
    target: &Target,
    link: Box<dyn Link>,
    name: &str,
) -> Result<Opened, LinkError> {
    match adapter::resolve(target.protocol, name) {
        Resolved::Elm => Ok(elm(link)),
        Resolved::Xtool => open_vci(target, link, None),
        Resolved::Probe => {
            let mut link = link;
            if adapter::answers_elm(link.as_mut()) {
                return Ok(elm(link));
            }
            let mut vci = xtool::Vci::new(link, xtool::VciOptions::default());
            if vci.link_test().is_ok() {
                Ok(vci_opened(xtool::shared(vci), None))
            } else {
                Ok(elm(vci.into_link()))
            }
        }
    }
}

fn open_serial(target: &Target, devices: &dyn Devices) -> Result<Opened, LinkError> {
    let path = target.serial_path.trim();
    if let Some(network) = xtool_sim_network(path) {
        let (link, handle) = xtool_sim::spawn(xtool_sim::SimConfig {
            network: Some(network.to_string()),
            ..xtool_sim::SimConfig::default()
        })
        .map_err(|reason| LinkError::Open {
            target: target.describe(),
            reason,
        })?;
        return open_vci(target, Box::new(link), Some(handle));
    }
    let baud = match adapter::resolve(target.protocol, &target.serial_name) {
        Resolved::Xtool => XTOOL_BAUD,
        _ => target.baud,
    };
    let link = devices.open_serial(path, baud)?;
    open_by_protocol(target, link, &target.serial_name)
}

fn open_bluetooth(
    target: &Target,
    ble_scan: Duration,
    devices: &dyn Devices,
) -> Result<Opened, LinkError> {
    let address = target.bluetooth.trim();
    let le = match target.bluetooth_le.trim() {
        "" => address,
        other => other,
    };
    let paired = devices
        .paired()
        .map(|p| p.iter().any(|d| d.address.eq_ignore_ascii_case(address)))
        .unwrap_or(false);
    let link = match adapter::choose_carrier(target.bt_carrier, paired, devices.opens_classic()) {
        BtCarrier::Classic => devices.open_bluetooth(address)?,
        _ => devices.open_ble(le, ble_scan)?,
    };
    open_by_protocol(target, link, &target.bluetooth_name)
}

#[cfg(not(target_os = "android"))]
fn open_j2534(target: &Target) -> Result<Opened, LinkError> {
    let err = |e: j2534::J2534Error| LinkError::Open {
        target: target.describe(),
        reason: e.to_string(),
    };
    let entry = j2534::resolve(target.j2534.trim()).map_err(err)?;
    let lib = j2534::Library::load(&entry.library, entry.label()).map_err(err)?;
    let options =
        (entry.name == j2534::SIM_NAME && target.sim_accepts_clear).then_some("allow_clear=1");
    let device = lib.open(options).map_err(err)?;
    Ok(Opened {
        carrier: Carrier::J2534(device),
        sim: None,
        network: None,
        vci_sim: None,
    })
}

#[cfg(target_os = "android")]
fn open_j2534(target: &Target) -> Result<Opened, LinkError> {
    Err(LinkError::Open {
        target: target.describe(),
        reason: "J2534 pass-thru devices work in the desktop build only".into(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct J2534Entry {
    pub name: String,
    pub label: String,
    pub library: String,
    pub source: String,
    pub protocols: Vec<String>,
    pub problem: Option<String>,
}

#[cfg(not(target_os = "android"))]
pub fn list_j2534() -> Vec<J2534Entry> {
    j2534::discover()
        .into_iter()
        .map(|d| J2534Entry {
            label: d.label(),
            library: d.library.display().to_string(),
            name: d.name,
            source: d.source,
            protocols: d.protocols,
            problem: d.problem,
        })
        .collect()
}

#[cfg(target_os = "android")]
pub fn list_j2534() -> Vec<J2534Entry> {
    Vec::new()
}

pub const J2534_SIM_NAME: &str = "sim";

fn open_network(target: &Target) -> Result<Opened, LinkError> {
    let spec = target.sim_network.trim();
    let mut file = resolve(spec).map_err(|errors| LinkError::Open {
        target: target.describe(),
        reason: format!(
            "the network file has problems: {}",
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        ),
    })?;
    if target.sim_accepts_clear {
        for m in &mut file.modules {
            m.refuse_clear = false;
        }
    }
    let profile = Profile::by_name(&target.sim_profile).expect("checked by problem");
    let runner = Runner::start(Network::new(file));
    let (link, sim) = spawn_network(profile, runner.port("vehiclebench app"));
    Ok(Opened {
        carrier: Carrier::Elm(Box::new(link)),
        sim: Some(sim),
        network: Some(runner),
        vci_sim: None,
    })
}

pub fn open(
    target: &Target,
    ble_scan: Duration,
    devices: &dyn Devices,
) -> Result<Opened, LinkError> {
    if let Some(reason) = target.problem() {
        return Err(LinkError::Open {
            target: target.describe(),
            reason,
        });
    }
    let target = &target.migrated();
    match target.kind {
        Kind::Sim if target.on_network() => open_network(target),
        Kind::Sim => {
            let profile = Profile::by_name(&target.sim_profile).expect("checked by problem");
            let car = Car {
                bus: bus_by_name(&target.sim_bus).expect("checked by problem"),
                moving: target.sim_moving,
                allow_clear: target.sim_accepts_clear,
                ..Car::default()
            };
            let (link, sim) = spawn(profile, car);
            Ok(Opened {
                carrier: Carrier::Elm(Box::new(link)),
                sim: Some(sim),
                network: None,
                vci_sim: None,
            })
        }
        Kind::Serial => open_serial(target, devices),
        Kind::Wifi => {
            let port = target.wifi_port.trim().parse().expect("checked by problem");
            Ok(elm(Box::new(link::open_tcp(
                target.wifi_host.trim(),
                port,
            )?)))
        }
        Kind::Replay => open_replay(target),
        Kind::Bluetooth => open_bluetooth(target, ble_scan, devices),
        Kind::J2534 => open_j2534(target),
        Kind::Can => match target.can_via {
            CanVia::Interface => open_socketcan_target(target, devices),
            CanVia::Slcan => open_slcan(target, devices),
            CanVia::GsUsb => open_gsusb(target, devices),
        },
        Kind::Doip => open_doip(target),
        Kind::Ble | Kind::Xtool | Kind::Slcan | Kind::GsUsb | Kind::Usb => {
            unreachable!("migrated above")
        }
    }
}

fn open_socketcan_target(target: &Target, devices: &dyn Devices) -> Result<Opened, LinkError> {
    let name = target.can_iface.trim();
    let configured = devices.can_bitrate(name);
    let mut bitrate = configured.unwrap_or(target.can_bitrate);
    if configured.is_some() && devices.can_bitrate_settable() && target.can_bitrate != 0 {
        devices
            .set_can_bitrate(name, target.can_bitrate)
            .map_err(|reason| LinkError::Open {
                target: target.describe(),
                reason: format!("could not set the bit rate: {reason}"),
            })?;
        bitrate = target.can_bitrate;
    }
    let bus = devices.open_socketcan(name)?;
    Ok(can_opened(CanCarrier {
        bus,
        bitrate,
        through: "SocketCAN",
    }))
}

fn open_doip(target: &Target) -> Result<Opened, LinkError> {
    let fail = |reason: String| LinkError::Open {
        target: target.describe(),
        reason,
    };
    let opts = doip::Options {
        tester: target.tester().expect("checked by problem"),
        ..doip::Options::default()
    };
    let (addr, vehicle, sim) = match doip_sim_network(&target.doip) {
        Some(network) => {
            let sim =
                doip_sim::start_network(network, doip_sim::Config::default()).map_err(fail)?;
            (sim.tcp_addr(), None, Some(sim))
        }
        None if target.doip.trim().is_empty() => {
            let found = doip::discover(doip::BROADCAST, doip::A_DOIP_CTRL)
                .map_err(|e| fail(e.to_string()))?;
            (found[0].addr, Some(found[0].clone()), None)
        }
        None => (
            doip::resolve(target.doip.trim(), doip::DEFAULT_PORT)
                .map_err(|e| fail(e.to_string()))?,
            None,
            None,
        ),
    };
    let channel = doip::DoipChannel::connect(addr, opts).map_err(|e| fail(e.to_string()))?;
    let network = sim.as_ref().map(|s| s.runner().clone());
    Ok(Opened {
        carrier: Carrier::Doip(Box::new(DoipCarrier {
            channel,
            vehicle,
            sim,
        })),
        sim: None,
        network,
        vci_sim: None,
    })
}

pub fn discover_doip(wait: Duration) -> Result<Vec<doip::Vehicle>, String> {
    doip::discover(doip::BROADCAST, wait).map_err(|e| e.to_string())
}

fn can_opened(carrier: CanCarrier) -> Opened {
    Opened {
        carrier: Carrier::Can(carrier),
        sim: None,
        network: None,
        vci_sim: None,
    }
}

fn open_slcan(target: &Target, devices: &dyn Devices) -> Result<Opened, LinkError> {
    let port = devices.open_slcan(target.can_port.trim(), SLCAN_BAUD)?;
    let bus = canif::SlcanBus::open(
        port,
        canif::SlcanConfig {
            bitrate: target.can_bitrate,
            listen_only: false,
        },
    )
    .map_err(|e| LinkError::Open {
        target: target.describe(),
        reason: e.to_string(),
    })?;
    Ok(can_opened(CanCarrier {
        bus: Box::new(bus),
        bitrate: target.can_bitrate,
        through: "slcan",
    }))
}

fn open_gsusb(target: &Target, devices: &dyn Devices) -> Result<Opened, LinkError> {
    let bus = devices.open_gsusb(
        target.gsusb.trim(),
        canif::GsUsbConfig {
            bitrate: target.can_bitrate,
            ..canif::GsUsbConfig::default()
        },
    )?;
    Ok(can_opened(CanCarrier {
        bus,
        bitrate: target.can_bitrate,
        through: "gs_usb",
    }))
}

fn open_replay(target: &Target) -> Result<Opened, LinkError> {
    let path = target.replay_path.trim();
    let replay =
        elm_sim::Replay::load(std::path::Path::new(path)).map_err(|reason| LinkError::Open {
            target: target.describe(),
            reason,
        })?;
    let (link, _handle) = elm_sim::spawn_replay(replay);
    Ok(elm(Box::new(link)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub path: String,
    pub label: String,
}

pub fn list_ports() -> Vec<Port> {
    let friendly = link::friendly_port_names();
    let mut ports: Vec<Port> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.port_name.starts_with("/dev/ttyS"))
        .map(|p| {
            let named = friendly
                .iter()
                .find(|(port, _)| port.eq_ignore_ascii_case(&p.port_name))
                .map(|(_, name)| name.clone());
            let kind = match (&p.port_type, named) {
                (_, Some(name)) => name,
                (serialport::SerialPortType::UsbPort(u), _) => {
                    let name = u.product.clone().unwrap_or_else(|| "USB serial".into());
                    format!("{name} ({:04x}:{:04x})", u.vid, u.pid)
                }
                (serialport::SerialPortType::BluetoothPort, _) => "Bluetooth classic".into(),
                (serialport::SerialPortType::PciPort, _) => "PCI serial".into(),
                (serialport::SerialPortType::Unknown, _) => "serial".into(),
            };
            Port {
                label: format!("{} {kind}", p.port_name),
                path: p.port_name,
            }
        })
        .collect();
    ports.sort_by_key(|a| com_order(&a.path));
    ports.dedup_by(|a, b| a.path == b.path);
    ports
}

fn com_order(path: &str) -> (String, u32) {
    let digits: String = path
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let number = digits
        .chars()
        .rev()
        .collect::<String>()
        .parse()
        .unwrap_or(0);
    (
        path.trim_end_matches(|c: char| c.is_ascii_digit())
            .to_string(),
        number,
    )
}
