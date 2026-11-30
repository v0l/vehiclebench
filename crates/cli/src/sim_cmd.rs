use std::io::Write;
use std::net::TcpListener;
use std::process::ExitCode;
use std::time::Duration;

use can_net_sim::net::candump_line;
use can_net_sim::shipped::{SHIPPED, resolve};
use can_net_sim::wire::MS;
use can_net_sim::{Network, NetworkFile, Runner};
use clap::{Args, Subcommand};

#[derive(Args, Clone, Debug)]
pub struct SimArgs {
    #[command(subcommand)]
    pub command: SimCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum SimCommand {
    #[command(about = "list the shipped networks and their modules")]
    List,
    #[command(about = "check a network file and report each problem with its line")]
    Check { file: String },
    #[command(
        about = "run a network and print its traffic in candump format, on a virtual clock unless --realtime"
    )]
    Run {
        file: String,
        #[arg(
            long,
            default_value_t = 1000,
            help = "how long to run, in milliseconds of bus time"
        )]
        ms: u64,
        #[arg(long, help = "pace the network to the wall clock")]
        realtime: bool,
        #[arg(long, help = "print only the per bus summary, not every frame")]
        quiet: bool,
        #[arg(
            long,
            requires = "realtime",
            help = "take control commands on this TCP address while it runs, such as 127.0.0.1:35001"
        )]
        control: Option<String>,
    },
}

fn summary(file: &NetworkFile) -> Vec<String> {
    let names = file.bus_names();
    let mut out = Vec::new();
    for m in &file.modules {
        let bus = &names[file.bus_index(m.bus.as_deref())];
        if let Some(g) = &m.gateway {
            out.push(format!(
                "  {} gateway between {}",
                m.name,
                g.buses.join(" and ")
            ));
            continue;
        }
        let speaks: Vec<&str> = m
            .protocols
            .iter()
            .map(|p| match p {
                can_net_sim::Protocol::Obd => "obd",
                can_net_sim::Protocol::Uds => "uds",
                can_net_sim::Protocol::Kwp => "kwp",
            })
            .collect();
        out.push(format!(
            "  {} {} on {bus}: {} answers {}, {}, {} broadcast frames",
            m.name,
            m.kind.name(),
            m.request(),
            m.response(),
            speaks.join("+"),
            m.broadcasts.len()
        ));
    }
    out
}

fn report(file: &NetworkFile, net: &Network) -> Vec<String> {
    net.sim
        .buses
        .iter()
        .enumerate()
        .map(|(i, b)| {
            format!(
                "bus {} {} bit/s: {} frames, load {:.1}%, {} error frames, {} dropped",
                b.name,
                b.bitrate,
                b.frames,
                net.sim.bus_load(i) * 100.0,
                b.error_frames,
                b.dropped
            )
        })
        .chain(std::iter::once(format!(
            "{} modules, ran {:.0} ms",
            file.modules.len(),
            net.now() as f64 / MS as f64
        )))
        .collect()
}

pub fn run(args: &SimArgs) -> ExitCode {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    match &args.command {
        SimCommand::List => {
            for s in SHIPPED {
                let file = resolve(s.name).expect("shipped networks are checked by the tests");
                let _ = writeln!(out, "{} ({}): {}", s.name, s.file, file.network.description);
                for line in summary(&file) {
                    let _ = writeln!(out, "{line}");
                }
            }
            ExitCode::SUCCESS
        }
        SimCommand::Check { file } => match resolve(file) {
            Ok(net) => {
                let _ = writeln!(
                    out,
                    "{file}: ok, network {:?} with {} modules on {}",
                    net.network.name,
                    net.modules.len(),
                    net.bus_names().join(", ")
                );
                for line in summary(&net) {
                    let _ = writeln!(out, "{line}");
                }
                ExitCode::SUCCESS
            }
            Err(errors) => {
                for e in &errors {
                    eprintln!("{file}: {e}");
                }
                eprintln!("{file}: {} problem(s)", errors.len());
                ExitCode::from(2)
            }
        },
        SimCommand::Run {
            file,
            ms,
            realtime,
            quiet,
            control,
        } => {
            let net = match resolve(file) {
                Ok(n) => n,
                Err(errors) => {
                    for e in &errors {
                        eprintln!("{file}: {e}");
                    }
                    return ExitCode::from(2);
                }
            };
            if *realtime {
                return run_realtime(net, *ms, *quiet, control.as_deref(), &mut out);
            }
            let mut sim = Network::new(net.clone());
            sim.sim.keep_log = !quiet;
            sim.run_for(ms * MS);
            if !quiet {
                let _ = out.write_all(sim.sim.candump().as_bytes());
            }
            for line in report(&net, &sim) {
                let _ = writeln!(out, "# {line}");
            }
            ExitCode::SUCCESS
        }
    }
}

fn run_realtime(
    file: NetworkFile,
    ms: u64,
    quiet: bool,
    control: Option<&str>,
    out: &mut dyn Write,
) -> ExitCode {
    let runner = Runner::start(Network::new(file.clone()));
    if let Some(addr) = control {
        match TcpListener::bind(addr) {
            Ok(l) => {
                can_net_sim::control::serve(l, runner.clone());
                eprintln!("control commands at {addr}");
            }
            Err(e) => {
                eprintln!("error: control {addr}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let end = std::time::Instant::now() + Duration::from_millis(ms);
    while std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        let (log, names) = runner.take_log();
        if !quiet {
            for e in &log {
                let _ = writeln!(out, "{}", candump_line(e, &names[e.bus]));
            }
        }
    }
    let lines = runner.with(|n| report(&file, n));
    for line in lines {
        let _ = writeln!(out, "# {line}");
    }
    runner.stop();
    ExitCode::SUCCESS
}
