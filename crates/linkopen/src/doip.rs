use std::net::SocketAddr;
use std::time::Duration;

use doip::{DoipChannel, Options, Vehicle};

fn parse_code(s: &str) -> Result<u8, String> {
    u8::from_str_radix(s.trim_start_matches("0x"), 16)
        .map_err(|_| format!("{s:?} is not a hex activation code such as 00 or 07"))
}

fn parse_address(s: &str, what: &str) -> Result<u16, String> {
    u16::from_str_radix(s.trim_start_matches("0x"), 16)
        .map_err(|_| format!("{s:?} is not a hex {what} such as 0E80"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    Address(String),
    Auto { on: String },
    Sim { network: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoipSpec {
    pub at: Where,
    pub tester: u16,
    pub activation: u8,
    pub refuse: Option<u8>,
}

impl DoipSpec {
    pub fn parse(rest: &str) -> Result<Self, String> {
        let (target, options) = rest.split_once('?').unwrap_or((rest, ""));
        let mut spec = DoipSpec {
            at: Where::Auto {
                on: doip::BROADCAST.into(),
            },
            tester: doip::DEFAULT_TESTER,
            activation: 0,
            refuse: None,
        };
        let mut on = None;
        for option in options.split('&').filter(|o| !o.is_empty()) {
            match option.split_once('=') {
                Some(("tester", v)) => spec.tester = parse_address(v, "tester address")?,
                Some(("activation", v)) => spec.activation = parse_code(v)?,
                Some(("on", v)) => on = Some(v.to_string()),
                Some(("refuse", v)) => spec.refuse = Some(parse_code(v)?),
                _ => {
                    return Err(format!(
                        "unknown doip option {option:?}, use tester=0E80, activation=00, on=ADDRESS (with auto) or refuse=CODE (with sim)"
                    ));
                }
            }
        }
        spec.at = match target {
            "" | "auto" => Where::Auto {
                on: on.unwrap_or_else(|| doip::BROADCAST.into()),
            },
            "sim" => Where::Sim {
                network: "workshop".into(),
            },
            t if t.starts_with("sim:") => Where::Sim {
                network: t["sim:".len()..].to_string(),
            },
            t => Where::Address(t.to_string()),
        };
        if spec.refuse.is_some() && !matches!(spec.at, Where::Sim { .. }) {
            return Err("refuse= is a simulator fault, use it with doip:sim".into());
        }
        Ok(spec)
    }
}

pub struct Opened {
    pub channel: DoipChannel,
    pub vehicle: Option<Vehicle>,
    pub found: usize,
    pub sim: Option<doip_sim::SimHandle>,
}

fn open_error(target: &str, e: impl ToString) -> link::LinkError {
    link::LinkError::Open {
        target: format!("doip {target}"),
        reason: e.to_string(),
    }
}

fn open_at(
    channel: Result<DoipChannel, link::LinkError>,
    vehicle: Option<Vehicle>,
    found: usize,
    sim: Option<doip_sim::SimHandle>,
) -> Result<Opened, link::LinkError> {
    Ok(Opened {
        channel: channel?,
        vehicle,
        found,
        sim,
    })
}

pub fn open(spec: &DoipSpec) -> Result<Opened, link::LinkError> {
    let opts = Options {
        tester: spec.tester,
        activation: spec.activation,
        ..Options::default()
    };
    let connect = |addr: SocketAddr| -> Result<DoipChannel, link::LinkError> {
        DoipChannel::connect(addr, opts).map_err(|e| open_error("connect", e))
    };
    let opened = match &spec.at {
        Where::Address(a) => {
            let addr = doip::resolve(a, doip::DEFAULT_PORT).map_err(|e| open_error(a, e))?;
            open_at(connect(addr), None, 0, None)
        }
        Where::Auto { on } => {
            let found = doip::discover(on, doip::A_DOIP_CTRL).map_err(|e| open_error("auto", e))?;
            let first = found[0].clone();
            open_at(connect(first.addr), Some(first), found.len(), None)
        }
        Where::Sim { network } => {
            let sim = doip_sim::start_network(
                network,
                doip_sim::Config {
                    faults: doip_sim::Faults {
                        refuse_activation: spec.refuse,
                        ..doip_sim::Faults::default()
                    },
                    ..doip_sim::Config::default()
                },
            )
            .map_err(|e| open_error("sim", e))?;
            open_at(connect(sim.tcp_addr()), None, 0, Some(sim))
        }
    }?;
    let target = match &spec.at {
        Where::Address(a) => format!("doip {a}"),
        Where::Auto { .. } => "doip auto".to_string(),
        Where::Sim { network } => format!("doip sim:{network}"),
    };
    elm::logged::opened(&target, "connected");
    Ok(opened)
}

pub fn open_obd(
    opened: Opened,
    timeout: Duration,
) -> (elm::CanObd<DoipChannel>, Option<doip_sim::SimHandle>) {
    (doip::open_obd(opened.channel, timeout), opened.sim)
}
