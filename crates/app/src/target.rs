use std::time::Duration;

use elm_sim::{Car, PROFILE_NAMES, Profile, SimHandle, bus_by_name, spawn};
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    pub kind: Kind,
    pub sim_profile: String,
    pub sim_bus: String,
    pub sim_moving: bool,
    pub sim_accepts_clear: bool,
    pub serial_path: String,
    pub baud: u32,
    pub wifi_host: String,
    pub wifi_port: String,
    pub ble: String,
}

impl Default for Target {
    fn default() -> Self {
        Target {
            kind: Kind::Sim,
            sim_profile: "genuine".into(),
            sim_bus: "can11".into(),
            sim_moving: true,
            sim_accepts_clear: false,
            serial_path: String::new(),
            baud: DEFAULT_BAUD,
            wifi_host: DEFAULT_WIFI_HOST.into(),
            wifi_port: DEFAULT_WIFI_PORT.to_string(),
            ble: String::new(),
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

    pub fn describe(&self) -> String {
        match self.kind {
            Kind::Sim => format!(
                "simulator, {} adapter on {}",
                self.sim_profile, self.sim_bus
            ),
            Kind::Serial => format!("{} at {} baud", self.serial_path.trim(), self.baud),
            Kind::Wifi => format!("Wi-Fi {}:{}", self.wifi_host.trim(), self.wifi_port.trim()),
            Kind::Ble => format!("Bluetooth LE {}", self.ble.trim()),
        }
    }

    pub fn problem(&self) -> Option<String> {
        match self.kind {
            Kind::Sim if Profile::by_name(&self.sim_profile).is_none() => Some(format!(
                "pick a simulator profile: {}",
                PROFILE_NAMES.join(", ")
            )),
            Kind::Sim if bus_by_name(&self.sim_bus).is_none() => {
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
            _ => None,
        }
    }
}

pub struct Opened {
    pub link: Box<dyn Link>,
    pub sim: Option<SimHandle>,
}

pub fn open(target: &Target, ble_scan: Duration) -> Result<Opened, LinkError> {
    if let Some(reason) = target.problem() {
        return Err(LinkError::Open {
            target: target.describe(),
            reason,
        });
    }
    match target.kind {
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
            })
        }
        Kind::Serial => Ok(Opened {
            link: Box::new(link::open_serial(target.serial_path.trim(), target.baud)?),
            sim: None,
        }),
        Kind::Wifi => {
            let port = target.wifi_port.trim().parse().expect("checked by problem");
            Ok(Opened {
                link: Box::new(link::open_tcp(target.wifi_host.trim(), port)?),
                sim: None,
            })
        }
        Kind::Ble => open_ble(target.ble.trim(), ble_scan),
    }
}

#[cfg(feature = "ble")]
fn open_ble(name: &str, scan: Duration) -> Result<Opened, LinkError> {
    Ok(Opened {
        link: Box::new(link::open_ble(name, scan)?),
        sim: None,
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
