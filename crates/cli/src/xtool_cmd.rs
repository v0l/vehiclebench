use std::time::Duration;

use elm::{CanObd, CanObdTiming, ElmError};
use kwp::KwpError;
use link::LinkError;
use writes::{Function, ObdCanTarget};
use xtool::{CanSetup, KlineInit, KlineOptions, SharedVci, VciOptions, XtoolChannel, XtoolKwp};
use xtool_sim::{SimConfig, SimHandle};

use crate::Out;
use crate::kwp_cmd::{InitArg, KwpArgs};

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
    let (link, sim, name): (Box<dyn link::Link>, Option<SimHandle>, String) = match &spec.target {
        XtoolTarget::Serial { path, baud } => (
            Box::new(link::open_serial(path, *baud)?),
            None,
            path.clone(),
        ),
        XtoolTarget::Ble { target } => (open_ble(target, ble_scan)?, None, target.clone()),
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
            (Box::new(link), Some(handle), format!("sim:{network}"))
        }
    };
    let (link, recording) = if record {
        let (rec, lines) = link::RecordingLink::new(link);
        (Box::new(rec) as Box<dyn link::Link>, Some(lines))
    } else {
        (link, None)
    };
    let vci = xtool::connect(link, VciOptions::default()).map_err(|e| {
        open_err(
            &name,
            format!("{e}. Check the A30M is powered from the OBD socket, paired, and that this is its port"),
        )
    })?;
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

pub fn describe(opened: &Opened, out: &mut Out) {
    say!(
        out,
        "link: {}",
        opened
            .vci
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .describe()
    );
    let report = xtool::adapter_report(&opened.vci);
    crate::print_adapter(out, &report);
}

pub fn obd(
    opened: &Opened,
    timeout: Duration,
    out: &mut Out,
) -> Result<CanObd<XtoolChannel>, ElmError> {
    let timing = CanObdTiming {
        first: timeout.min(Duration::from_millis(1500)),
        ..CanObdTiming::default()
    };
    let obd = match opened.can_bitrate {
        None => xtool::open_obd(&opened.vci, timing)?,
        Some(bitrate) => {
            let mut last = None;
            let mut found = None;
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
                    Ok(_) => {
                        found = Some(o);
                        break;
                    }
                    Err(e) => last = Some(e),
                }
            }
            match (found, last) {
                (Some(o), _) => o,
                (None, Some(ElmError::Adapter { fault, .. })) => {
                    return Err(ElmError::NoVehicle { fault });
                }
                (None, Some(e)) => return Err(e),
                (None, None) => return Err(ElmError::Usage("no CAN id size to try".into())),
            }
        }
    };
    say!(out, "protocol: {}", obd.protocol());
    Ok(obd)
}

pub fn clear(
    obd: &mut CanObd<XtoolChannel>,
    ecu: isotp::CanId,
    confirm: Option<isotp::CanId>,
    out: &mut Out,
) -> Result<writes::Report, ElmError> {
    let mut target = ObdCanTarget::new(obd, ecu).map_err(ElmError::Usage)?;
    crate::gated_write(&mut target, confirm, &Function::ObdClear, out).map_err(ElmError::Usage)
}

pub fn battery(client: &mut uds::UdsClient<XtoolChannel>) -> Result<f32, String> {
    client.transport_mut().bus_mut().voltage()
}

pub fn uds_channel(
    opened: &Opened,
    config: &isotp::IsoTpConfig,
) -> Result<XtoolChannel, xtool::XtoolError> {
    let setup = CanSetup {
        extended: config.tx_id.is_extended(),
        bitrate: opened.can_bitrate.unwrap_or(DEFAULT_CAN_BITRATE),
    };
    xtool::channel(&opened.vci, setup, config.clone())
}

pub fn kwp(opened: &Opened, args: &KwpArgs) -> Result<XtoolKwp, KwpError> {
    let init = match args.init {
        InitArg::Fast => KlineInit::Fast,
        InitArg::FiveBaud => KlineInit::FiveBaud,
    };
    XtoolKwp::connect(
        opened.vci.clone(),
        KlineOptions {
            init,
            ecu: args.ecu,
            init_address: args.init_address,
            p2: Duration::from_millis(args.p2_ms),
            ..KlineOptions::default()
        },
    )
}

pub fn log(opened: &Opened) -> Vec<String> {
    opened
        .vci
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .log()
        .to_vec()
}
