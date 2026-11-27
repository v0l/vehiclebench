use std::time::Duration;

use elm_sim::{Car, PROFILE_NAMES, Profile, SimHandle, bus_by_name, spawn};
use link::{DEFAULT_BAUD, DEFAULT_WIFI_HOST, DEFAULT_WIFI_PORT, Link, LinkError};

pub const LINK_HELP: &str = "where the adapter is: \
sim[:PROFILE[:BUS]] (built in simulator; profiles genuine, clone, clone-v15, stn, slow, unknown; buses can11, can29, iso9141, none), \
tcp[:HOST[:PORT]] (Wi-Fi, default 192.168.0.10:35000), \
serial:PATH[@BAUD] or a bare /dev path (USB, or Bluetooth classic bound to /dev/rfcommN; default 38400 baud), \
ble:ADDRESS_OR_NAME (Bluetooth LE, needs a build with --features ble)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkSpec {
    Sim { profile: String, bus: String },
    Tcp { host: String, port: u16 },
    Serial { path: String, baud: u32 },
    Ble { target: String },
}

impl LinkSpec {
    pub fn parse(spec: &str) -> Result<Self, String> {
        if spec.starts_with('/') {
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
                        "unknown simulator bus {bus:?}, pick can11, can29, iso9141 or none"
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

pub struct Opened {
    pub link: Box<dyn Link>,
    pub sim: Option<SimHandle>,
}

pub fn open(spec: &LinkSpec, ble_scan: Duration) -> Result<Opened, LinkError> {
    match spec {
        LinkSpec::Sim { profile, bus } => {
            let profile = Profile::by_name(profile).expect("checked in parse");
            let car = Car {
                bus: bus_by_name(bus).expect("checked in parse"),
                ..Car::default()
            };
            let (link, sim) = spawn(profile, car);
            Ok(Opened {
                link: Box::new(link),
                sim: Some(sim),
            })
        }
        LinkSpec::Tcp { host, port } => Ok(Opened {
            link: Box::new(link::open_tcp(host, *port)?),
            sim: None,
        }),
        LinkSpec::Serial { path, baud } => Ok(Opened {
            link: Box::new(link::open_serial(path, *baud)?),
            sim: None,
        }),
        LinkSpec::Ble { target } => open_ble(target, ble_scan),
    }
}

#[cfg(feature = "ble")]
fn open_ble(target: &str, scan: Duration) -> Result<Opened, LinkError> {
    Ok(Opened {
        link: Box::new(link::open_ble(target, scan)?),
        sim: None,
    })
}

#[cfg(not(feature = "ble"))]
fn open_ble(target: &str, _scan: Duration) -> Result<Opened, LinkError> {
    Err(LinkError::Open {
        target: format!("ble {target}"),
        reason: "this build has no Bluetooth LE support; rebuild with `cargo build --features ble` (needs libdbus-1-dev and BlueZ)".into(),
    })
}
