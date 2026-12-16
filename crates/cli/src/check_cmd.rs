use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use elm::{Elm, ObdReads, Timeouts};
use link::Link;
use linkopen::{Carrier, LinkSpec, SimOptions, open};

#[derive(Parser)]
#[command(
    name = "vehiclebench check",
    about = "walk a recorded session log through the reads it holds with no car and no connection, and print what the log held"
)]
struct CheckArgs {
    session: std::path::PathBuf,
    #[arg(long, default_value_t = 3000, help = "milliseconds to wait for each answer")]
    timeout_ms: u64,
}

pub fn run(session: &std::path::Path) -> ExitCode {
    let args = CheckArgs::parse_from(["vehiclebench check", &session.display().to_string()]);
    let spec = match LinkSpec::parse(&format!("replay:{}", args.session.display())) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let opened = match open(
        &spec,
        Duration::from_secs(5),
        &SimOptions {
            allow_clear: false,
            volts: None,
            record: false,
            flash_faults: vec![],
        },
    ) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: could not open the session: {e}");
            return ExitCode::FAILURE;
        }
    };
    let timeouts = Timeouts {
        command: Duration::from_millis(args.timeout_ms),
        reset: Duration::from_millis(args.timeout_ms.max(5000)),
        search: Duration::from_millis(args.timeout_ms.max(5000)),
        ..Timeouts::default()
    };
    let replay = opened.replay;
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut ok = true;
    let mut elm = match opened.carrier {
        Carrier::Elm(link) => Elm::with_timeouts(link, timeouts),
        _ => {
            eprintln!("error: a recorded session is an ELM327 transcript, but the log opened as a different carrier");
            return ExitCode::from(2);
        }
    };
    let held = held_commands(session);
    match elm.initialize() {
        Ok(r) => {
            let _ = writeln!(out, "adapter: {}", r.title());
        }
        Err(e) => {
            ok = false;
            let _ = writeln!(out, "adapter: not identified ({e})");
        }
    }
    match elm.detect_protocol() {
        Ok(p) => {
            let _ = writeln!(out, "protocol: {p}");
        }
        Err(e) => {
            ok = false;
            let _ = writeln!(out, "protocol: not found ({e})");
        }
    }
    if held.iter().any(|c| c == "0100" || c == "0120" || c == "0140") {
        match elm.supported_pids() {
            Ok(pids) => {
                let _ = writeln!(
                    out,
                    "supported PIDs: {}",
                    pids.iter().map(|p| format!("{p:02X}")).collect::<Vec<_>>().join(" ")
                );
            }
            Err(e) => {
                let _ = writeln!(out, "supported PIDs: not read ({e})");
            }
        }
    }
    if held.iter().any(|c| c.starts_with("0902") || c.starts_with("22F190")) {
        match elm.read_vin() {
            Ok(vin) => {
                let _ = writeln!(out, "VIN: {vin}");
            }
            Err(e) => {
                ok = false;
                let _ = writeln!(out, "VIN: not read ({e})");
            }
        }
    }
    if held.iter().any(|c| c.starts_with("19")) {
        match elm.read_dtcs() {
            Ok(report) => {
                let _ = writeln!(
                    out,
                    "stored codes: {}, pending codes: {}",
                    report.stored.len(),
                    report.pending.len()
                );
            }
            Err(e) => {
                ok = false;
                let _ = writeln!(out, "trouble codes: not read ({e})");
            }
        }
    }
    let _ = elm.close();
    if let Some(r) = replay
        && let Ok(r) = r.join()
        && !r.misses.is_empty()
    {
        let _ = writeln!(
            out,
            "note: the session log had no answer for {}",
            r.misses.join(", ")
        );
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn held_commands(session: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(session)
        .map(|text| {
            text.lines()
                .filter_map(|l| l.strip_prefix('>'))
                .map(|c| c.trim().to_ascii_uppercase())
                .filter(|c| !c.starts_with("AT"))
                .collect()
        })
        .unwrap_or_default()
}