use std::time::Duration;

use can_net_sim::shipped::resolve;
use can_net_sim::{Network, Runner};
use elm_sim::{Car, PROFILE_NAMES, Profile, SimHandle, bus_by_name, spawn, spawn_network};
use link::{DEFAULT_BAUD, DEFAULT_WIFI_HOST, DEFAULT_WIFI_PORT, Link, LinkError};
use serde::{Deserialize, Serialize};

pub const SIM_BUSES: &[&str] = &["can11", "can29", "iso9141", "none"];
pub const BAUDS: &[u32] = &[9600, 38400, 57600, 115200, 230400, 500000];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Sim,
    Serial,
    Wifi,
    Ble,
    Replay,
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

    pub fn describe(&self) -> String {
        match self.kind {
            Kind::Sim if self.on_network() => format!(
                "simulator, {} adapter on the {} network",
                self.sim_profile,
                self.sim_network.trim()
            ),
            Kind::Sim => format!(
                "simulator, {} adapter on {}",
                self.sim_profile, self.sim_bus
            ),
            Kind::Serial => format!("{} at {} baud", self.serial_path.trim(), self.baud),
            Kind::Wifi => format!("Wi-Fi {}:{}", self.wifi_host.trim(), self.wifi_port.trim()),
            Kind::Ble => format!("Bluetooth LE {}", self.ble.trim()),
            Kind::Replay => format!("recording {}", self.replay_path.trim()),
        }
    }

    pub fn problem(&self) -> Option<String> {
        match self.kind {
            Kind::Sim if Profile::by_name(&self.sim_profile).is_none() => Some(format!(
                "pick a simulator profile: {}",
                PROFILE_NAMES.join(", ")
            )),
            Kind::Sim if bus_by_name(&self.sim_bus).is_none() && !self.on_network() => {
                Some("pick a simulator bus".into())
            }
            Kind::Serial if self.serial_path.trim().is_empty() => {
                Some("pick a port or type its path, such as /dev/ttyUSB0".into())
            }
            Kind::Wifi if self.wifi_host.trim().is_empty() => {
                Some("type the adapter address, usually 192.168.0.10".into())
            }
            Kind::Wifi if self.wifi_port.trim().parse::<u16>().is_err() => {
                Some("the port is a number from 1 to 65535, usually 35000".into())
            }
            Kind::Ble if !link::BLE_SUPPORTED => Some(
                "this build has no Bluetooth LE. Pair the adapter as Bluetooth classic and bind it to /dev/rfcomm0, or rebuild with the ble feature".into(),
            ),
            Kind::Ble if self.ble.trim().is_empty() => {
                Some("type the adapter address or part of its name".into())
            }
            Kind::Replay if self.replay_path.trim().is_empty() => {
                Some("open a recording, a .log file made with Record or --record".into())
            }
            _ => None,
        }
    }
}

pub struct Opened {
    pub link: Box<dyn Link>,
    pub sim: Option<SimHandle>,
    pub network: Option<Runner>,
}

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
    let (link, sim) = spawn_network(profile, runner.port("diagbench app"));
    Ok(Opened {
        link: Box::new(link),
        sim: Some(sim),
        network: Some(runner),
    })
}

pub fn open(target: &Target, ble_scan: Duration) -> Result<Opened, LinkError> {
    if let Some(reason) = target.problem() {
        return Err(LinkError::Open {
            target: target.describe(),
            reason,
        });
    }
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
                link: Box::new(link),
                sim: Some(sim),
                network: None,
            })
        }
        Kind::Serial => Ok(Opened {
            link: Box::new(link::open_serial(target.serial_path.trim(), target.baud)?),
            sim: None,
            network: None,
        }),
        Kind::Wifi => {
            let port = target.wifi_port.trim().parse().expect("checked by problem");
            Ok(Opened {
                link: Box::new(link::open_tcp(target.wifi_host.trim(), port)?),
                sim: None,
                network: None,
            })
        }
        Kind::Ble => open_ble(target.ble.trim(), ble_scan),
        Kind::Replay => open_replay(target),
    }
}

fn open_replay(target: &Target) -> Result<Opened, LinkError> {
    let path = target.replay_path.trim();
    let replay =
        elm_sim::Replay::load(std::path::Path::new(path)).map_err(|reason| LinkError::Open {
            target: target.describe(),
            reason,
        })?;
    let (link, _handle) = elm_sim::spawn_replay(replay);
    Ok(Opened {
        link: Box::new(link),
        sim: None,
        network: None,
    })
}

#[cfg(feature = "ble")]
fn open_ble(name: &str, scan: Duration) -> Result<Opened, LinkError> {
    Ok(Opened {
        link: Box::new(link::open_ble(name, scan)?),
        sim: None,
        network: None,
    })
}

#[cfg(not(feature = "ble"))]
fn open_ble(name: &str, _scan: Duration) -> Result<Opened, LinkError> {
    Err(LinkError::Open {
        target: format!("Bluetooth LE {name}"),
        reason: "this build has no Bluetooth LE".into(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub path: String,
    pub label: String,
}

pub fn list_ports() -> Vec<Port> {
    let mut ports: Vec<Port> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.port_name.starts_with("/dev/ttyS"))
        .map(|p| {
            let kind = match &p.port_type {
                serialport::SerialPortType::UsbPort(u) => {
                    let name = u.product.clone().unwrap_or_else(|| "USB serial".into());
                    format!("{name} ({:04x}:{:04x})", u.vid, u.pid)
                }
                serialport::SerialPortType::BluetoothPort => "Bluetooth classic".into(),
                serialport::SerialPortType::PciPort => "PCI serial".into(),
                serialport::SerialPortType::Unknown => "serial".into(),
            };
            Port {
                label: format!("{} {kind}", p.port_name),
                path: p.port_name,
            }
        })
        .collect();
    ports.sort_by(|a, b| a.path.cmp(&b.path));
    ports.dedup_by(|a, b| a.path == b.path);
    ports
}
