use std::time::Duration;

use link::LinkError;
use xtool::{SharedVci, VciOptions};
use xtool_sim::{SimConfig, SimHandle};

pub const XTOOL_SERIAL_BAUD: u32 = 115_200;
pub const DEFAULT_CAN_BITRATE: u32 = 500_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XtoolTarget {
    Serial { path: String, baud: u32 },
    Ble { target: String },
    Sim { network: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XtoolSpec {
    pub target: XtoolTarget,
    pub can_bitrate: Option<u32>,
}

impl XtoolSpec {
    pub fn parse(rest: &str) -> Result<Self, String> {
        let (rest, query) = match rest.split_once('?') {
            Some((r, q)) => (r, Some(q)),
            None => (rest, None),
        };
        let mut can_bitrate = None;
        for part in query
            .unwrap_or_default()
            .split(';')
            .filter(|p| !p.is_empty())
        {
            match part.split_once('=') {
                Some(("can", v)) => {
                    let b = v
                        .parse::<u32>()
                        .map_err(|_| format!("bad CAN bit rate {v:?} in xtool:{rest}"))?;
                    can_bitrate = Some(b);
                }
                _ => {
                    return Err(format!(
                        "unknown xtool option {part:?}, the one option is can=250000"
                    ));
                }
            }
        }
        let target = if rest.is_empty() {
            return Err("xtool needs a port, for example xtool:/dev/rfcomm0, xtool:ble:A30M- or xtool:sim:ev".into());
        } else if let Some(t) = rest.strip_prefix("ble:") {
            XtoolTarget::Ble {
                target: t.to_string(),
            }
        } else if rest == "sim" {
            XtoolTarget::Sim {
                network: xtool_sim::DEFAULT_NETWORK.into(),
            }
        } else if let Some(n) = rest.strip_prefix("sim:") {
            XtoolTarget::Sim {
                network: n.to_string(),
            }
        } else {
            let (path, baud) = match rest.rsplit_once('@') {
                Some((p, b)) => (
                    p.to_string(),
                    b.parse::<u32>()
                        .map_err(|_| format!("bad baud rate {b:?} in xtool:{rest}"))?,
                ),
                None => (rest.to_string(), XTOOL_SERIAL_BAUD),
            };
            XtoolTarget::Serial { path, baud }
        };
        Ok(XtoolSpec {
            target,
            can_bitrate,
        })
    }
}

pub struct Opened {
    pub vci: SharedVci,
    pub can_bitrate: Option<u32>,
    pub sim: Option<SimHandle>,
}

fn open_err(target: &str, reason: String) -> LinkError {
    LinkError::Open {
        target: format!("xtool {target}"),
        reason,
    }
}

#[cfg(feature = "ble")]
fn open_ble(target: &str, scan: Duration) -> Result<Box<dyn link::Link>, LinkError> {
    Ok(Box::new(link::open_ble(target, scan)?))
}

#[cfg(not(feature = "ble"))]
fn open_ble(target: &str, _scan: Duration) -> Result<Box<dyn link::Link>, LinkError> {
    Err(open_err(
        target,
        "this build has no Bluetooth LE support; rebuild with `cargo build --features ble`, or pair the A30M and bind it to /dev/rfcomm0".into(),
    ))
}

pub fn open(
    spec: &XtoolSpec,
    ble_scan: Duration,
    volts: Option<f32>,
    record: bool,
) -> Result<(Opened, Option<link::Recording>), LinkError> {
    let (link, sim): (Box<dyn link::Link>, Option<SimHandle>) = match &spec.target {
        XtoolTarget::Serial { path, baud } => (Box::new(link::open_serial(path, *baud)?), None),
        XtoolTarget::Ble { target } => (open_ble(target, ble_scan)?, None),
        XtoolTarget::Sim { network } => {
            let mut config = SimConfig {
                network: Some(network.clone()),
                ..SimConfig::default()
            };
            if let Some(v) = volts {
                config.volts = v;
            }
            let (link, handle) =
                xtool_sim::spawn(config).map_err(|e| open_err(&format!("sim:{network}"), e))?;
            (Box::new(link), Some(handle))
        }
    };
    let name = match &spec.target {
        XtoolTarget::Serial { path, .. } => format!("xtool {path}"),
        XtoolTarget::Ble { target } => format!("xtool ble:{target}"),
        XtoolTarget::Sim { network } => format!("xtool sim:{network}"),
    };
    elm::logged::opened(&name, &link.describe());
    let (link, recording) = if record {
        let (rec, lines) = link::RecordingLink::new(link);
        (Box::new(rec) as Box<dyn link::Link>, Some(lines))
    } else {
        (link, None)
    };
    let vci = xtool::connect(link, VciOptions::default()).map_err(|e| {
        let reason = format!("{e}. Check the A30M is powered from the OBD socket, paired, and that this is its port");
        elm::logged::refused(&name, &reason);
        open_err(&name, reason)
    })?;
    let describe = vci.lock().unwrap_or_else(|e| e.into_inner()).describe();
    elm::logged::opened(&name, &describe);
    Ok((
        Opened {
            vci,
            can_bitrate: spec.can_bitrate,
            sim,
        },
        recording,
    ))
}

pub fn expected(opened: &Opened) -> Vec<can_net_sim::ModuleInfo> {
    opened
        .sim
        .as_ref()
        .and_then(|s| s.runner.as_ref())
        .map(|r| r.with(|n| n.info()))
        .unwrap_or_default()
}

pub fn network_name(opened: &Opened) -> Option<String> {
    opened
        .sim
        .as_ref()
        .and_then(|s| s.runner.as_ref())
        .map(|r| r.with(|n| n.file.network.name.clone()))
}

pub fn open_obd(
    opened: &Opened,
    timeout: Duration,
) -> Result<elm::CanObd<xtool::XtoolChannel>, elm::ElmError> {
    use elm::{CanObd, CanObdTiming, ElmError};
    use xtool::CanSetup;
    let timing = CanObdTiming {
        first: timeout.min(Duration::from_millis(1500)),
        ..CanObdTiming::default()
    };
    match opened.can_bitrate {
        None => xtool::open_obd(&opened.vci, timing),
        Some(bitrate) => {
            let mut last = None;
            for extended in [false, true] {
                let setup = CanSetup { extended, bitrate };
                let ch = xtool::channel(&opened.vci, setup, xtool::obd_config(extended)).map_err(
                    |e| ElmError::Carrier {
                        command: "CAN setup".into(),
                        reason: e.to_string(),
                    },
                )?;
                let mut o = CanObd::new(ch, setup.protocol()).with_timing(timing);
                match elm::ObdReads::obd_request(&mut o, &[0x01, 0x00]) {
                    Ok(_) => return Ok(o),
                    Err(e) => last = Some(e),
                }
            }
            match last {
                Some(ElmError::Adapter { fault, .. }) => Err(ElmError::NoVehicle { fault }),
                Some(e) => Err(e),
                None => Err(ElmError::Usage("no CAN id size to try".into())),
            }
        }
    }
}
