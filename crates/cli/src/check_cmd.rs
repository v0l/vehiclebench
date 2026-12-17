use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use crate::uds_cmd;
use elm::{Elm, ObdReads, Timeouts};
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
    let mut lock = stdout.lock();
    let mut out = crate::Out { w: &mut lock };
    let mut ok = true;
    let held = held_commands(session);
    let link = match opened.carrier {
        Carrier::Elm(link) => link,
        _ => {
            eprintln!("error: a recorded session is an ELM327 transcript, but the log opened as a different carrier");
            return ExitCode::from(2);
        }
    };
    if held.iter().any(|c| c.contains("22F190")) {
        let uds_args = uds_cmd::UdsArgs {
            tx: None,
            rx: None,
            p2_ms: 1000,
            command: uds_cmd::UdsCommand::ReadDid {
                dids: vec![0xF190],
            },
        };
        let report =
            uds_cmd::run_uds(uds_cmd::UdsCarrier::Elm(link), &uds_args, timeouts, &mut out);
        if report.result.is_err() {
            ok = false;
        }
    } else {
        let mut elm = Elm::with_timeouts(link, timeouts);
        match elm.initialize() {
            Ok(r) => {
                let _ = writeln!(out.w, "adapter: {}", r.title());
            }
            Err(e) => {
                ok = false;
                let _ = writeln!(out.w, "adapter: not identified ({e})");
            }
        }
        match elm.detect_protocol() {
            Ok(p) => {
                let _ = writeln!(out.w, "protocol: {p}");
            }
            Err(e) => {
                ok = false;
                let _ = writeln!(out.w, "protocol: not found ({e})");
            }
        }
        if held.iter().any(|c| c == "0100" || c == "0120" || c == "0140") {
            match elm.supported_pids() {
                Ok(pids) => {
                    let _ = writeln!(
                        out.w,
                        "supported PIDs: {}",
                        pids.iter().map(|p| format!("{p:02X}")).collect::<Vec<_>>().join(" ")
                    );
                }
                Err(e) => {
                    let _ = writeln!(out.w, "supported PIDs: not read ({e})");
                }
            }
        }
        if held.iter().any(|c| c.starts_with("0902")) {
            match elm.read_vin() {
                Ok(vin) => {
                    let _ = writeln!(out.w, "VIN: {vin}");
                }
                Err(e) => {
                    ok = false;
                    let _ = writeln!(out.w, "VIN: not read ({e})");
                }
            }
        }
        if held.iter().any(|c| c.contains("1901") || c.contains("1902")) {
            match elm.read_dtcs() {
                Ok(report) => {
                    let _ = writeln!(
                        out.w,
                        "stored codes: {}, pending codes: {}",
                        report.stored.len(),
                        report.pending.len()
                    );
                }
                Err(e) => {
                    ok = false;
                    let _ = writeln!(out.w, "trouble codes: not read ({e})");
                }
            }
        }
        let _ = elm.close();
    }
    if let Some(r) = replay
        && let Ok(r) = r.join()
        && !r.misses.is_empty()
    {
        let _ = writeln!(
            out.w,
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