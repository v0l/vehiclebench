use std::process::ExitCode;

use clap::Parser;
use xtool_sim::{Faults, SimConfig, When, spawn_pty};

#[derive(Parser)]
#[command(
    name = "xtool-sim",
    about = "XTOOL A30M VCI simulator: answers 55 AA frames on a pseudo terminal, with a CAN network from can-net-sim and a K-line ECU from kline-sim behind it"
)]
struct Args {
    #[arg(
        long,
        default_value = xtool_sim::DEFAULT_NETWORK,
        help = "the CAN network: a shipped name (petrol, ev, car29) or a file such as data/sim/ev.toml"
    )]
    network: String,
    #[arg(long, default_value_t = xtool_sim::DEFAULT_VOLTS, help = "battery voltage answered to 60 20")]
    volts: f32,
    #[arg(long, value_parser = When::parse, help = "send no acknowledge for this frame number (1 is the first) or all")]
    lose_ack: Option<When>,
    #[arg(long, value_parser = When::parse, help = "spoil the check byte of the data answer to this frame number or all")]
    bad_check: Option<When>,
    #[arg(long, value_parser = When::parse, help = "answer this frame number (or all) with a sequence that does not echo the request")]
    wrong_seq: Option<When>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let config = SimConfig {
        network: Some(args.network.clone()),
        volts: args.volts,
        faults: Faults {
            lose_ack: args.lose_ack.unwrap_or_default(),
            bad_check: args.bad_check.unwrap_or_default(),
            wrong_seq: args.wrong_seq.unwrap_or_default(),
        },
        ..SimConfig::default()
    };
    let (path, _handle) = match spawn_pty(config) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("xtool-sim: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("{path}");
    eprintln!(
        "xtool-sim: network {} on {path}; use vehiclebench --link xtool:{path}",
        args.network
    );
    loop {
        std::thread::park();
    }
}
