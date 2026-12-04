use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Subcommand};
use doip::{DoipChannel, DoipError};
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

pub use linkopen::doip::Opened;

fn parse_code(s: &str) -> Result<u8, String> {
    u8::from_str_radix(s.trim_start_matches("0x"), 16)
        .map_err(|_| format!("{s:?} is not a hex activation code such as 00 or 07"))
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
