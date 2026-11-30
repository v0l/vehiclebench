use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Subcommand};
use doip::{DoipChannel, DoipError, Options, Vehicle};
use elm::{CanObd, ElmError};

use crate::Out;

pub const READ_ONLY: &str = "over DoIP vehiclebench only reads in this release; clears, coding and flashing go through a CAN link and the write gate";

#[derive(Args, Clone, Debug)]
pub struct DoipArgs {
    #[command(subcommand)]
    pub command: DoipCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum DoipCommand {
    #[command(
        about = "find DoIP vehicles with a UDP vehicle identification request on port 13400 and list each VIN, logical address and EID"
    )]
    List {
        #[arg(
            long,
            default_value = doip::BROADCAST,
            help = "where to send the request: the broadcast address, or one gateway's address"
        )]
        on: String,
        #[arg(
            long,
            default_value_t = 2000,
            help = "milliseconds to wait for answers"
        )]
        wait_ms: u64,
    },
    #[command(
        about = "run the DoIP gateway simulator in front of a shipped network until stopped, for the app or another tool to connect to"
    )]
    Sim {
        #[arg(
            default_value = "workshop",
            help = "a shipped network or a network file"
        )]
        network: String,
        #[arg(
            long,
            default_value = "127.0.0.1:13400",
            help = "TCP and UDP address to listen on"
        )]
        listen: String,
        #[arg(long, value_parser = parse_code, help = "refuse every routing activation with this code, such as 00 or 07")]
        refuse: Option<u8>,
        #[arg(long, help = "stop after this many seconds")]
        seconds: Option<u64>,
    },
}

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

pub fn open(spec: &DoipSpec) -> Result<Opened, link::LinkError> {
    let opts = Options {
        tester: spec.tester,
        activation: spec.activation,
        ..Options::default()
    };
    let connect = |addr: SocketAddr| DoipChannel::connect(addr, opts);
    match &spec.at {
        Where::Address(a) => {
            let addr = doip::resolve(a, doip::DEFAULT_PORT).map_err(|e| open_error(a, e))?;
            Ok(Opened {
                channel: connect(addr).map_err(|e| open_error(a, e))?,
                vehicle: None,
                found: 0,
                sim: None,
            })
        }
        Where::Auto { on } => {
            let found = doip::discover(on, doip::A_DOIP_CTRL).map_err(|e| open_error("auto", e))?;
            let first = found[0].clone();
            Ok(Opened {
                channel: connect(first.addr).map_err(|e| open_error("auto", e))?,
                vehicle: Some(first),
                found: found.len(),
                sim: None,
            })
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
            let channel = connect(sim.tcp_addr()).map_err(|e| open_error("sim", e))?;
            Ok(Opened {
                channel,
                vehicle: None,
                found: 0,
                sim: Some(sim),
            })
        }
    }
}

pub fn describe(opened: &Opened, out: &mut Out) {
    let c = &opened.channel;
    say!(
        out,
        "link: DoIP gateway {} (logical address {:04X}), tester {:04X}",
        c.addr(),
        c.entity(),
        c.tester()
    );
    if let Some(v) = &opened.vehicle {
        say!(out, "  found: {}", v.line());
        if opened.found > 1 {
            say!(
                out,
                "  note: {} DoIP vehicles answered, this is the first; name one with --link doip:ADDRESS",
                opened.found
            );
        }
    }
    if opened.sim.is_some() {
        say!(
            out,
            "  simulator: the DoIP gateway simulator in this process"
        );
    }
}

pub fn obd(
    opened: Opened,
    timeout: Duration,
    out: &mut Out,
) -> (CanObd<DoipChannel>, Option<doip_sim::SimHandle>) {
    let obd = doip::open_obd(opened.channel, timeout);
    say!(out, "protocol: {}", obd.protocol());
    (obd, opened.sim)
}

pub fn clear(
    _obd: &mut CanObd<DoipChannel>,
    _ecu: isotp::CanId,
    _confirm: Option<isotp::CanId>,
    _out: &mut Out,
) -> Result<writes::Report, ElmError> {
    Err(ElmError::Usage(READ_ONLY.into()))
}

pub fn target(args: &crate::uds_cmd::UdsArgs) -> Result<u16, String> {
    let tx = args.tx.unwrap_or(isotp::CanId::standard(0x7E0));
    isotp::logical_request(tx)
        .and_then(isotp::CanId::logical_address)
        .ok_or_else(|| {
            format!(
                "{tx} has no DoIP logical address; give --tx as doip:07E0 or as an OBD request id such as 7E0"
            )
        })
}

pub fn list(on: &str, wait: Duration) -> ExitCode {
    match doip::discover(on, wait) {
        Ok(found) => {
            println!("DoIP vehicles ({}):", found.len());
            for v in &found {
                println!("  {}", v.line());
            }
            println!("connect with --link doip:{}", found[0].addr.ip());
            ExitCode::SUCCESS
        }
        Err(e @ DoipError::NoneFound { .. }) => {
            println!("{e}");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn serve(network: &str, listen: &str, refuse: Option<u8>, seconds: Option<u64>) -> ExitCode {
    let addr = match doip::resolve(listen, doip::DEFAULT_PORT) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let sim = match doip_sim::start_network(
        network,
        doip_sim::Config {
            tcp: addr,
            udp: Some(addr),
            faults: doip_sim::Faults {
                refuse_activation: refuse,
                ..doip_sim::Faults::default()
            },
            ..doip_sim::Config::default()
        },
    ) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "DoIP gateway simulator for {network} on {} (TCP) and {} (UDP), VIN {}",
        sim.tcp_addr(),
        sim.udp_addr().map(|a| a.to_string()).unwrap_or_default(),
        if sim.vin().is_empty() {
            "none"
        } else {
            sim.vin()
        }
    );
    for n in sim.nodes() {
        println!("  {:04X} {} ({} on CAN)", n.logical, n.name, n.request);
    }
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let end = seconds.map(|s| std::time::Instant::now() + Duration::from_secs(s));
    while end.is_none_or(|e| std::time::Instant::now() < e) {
        std::thread::sleep(Duration::from_millis(100));
    }
    sim.stop();
    ExitCode::SUCCESS
}
