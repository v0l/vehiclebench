use std::io::Write;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use clap::{Parser, Subcommand};
use elm::{AdapterReport, CheckResult, DtcReport, EcuDtcs, Elm, ElmError, Timeouts};
use link::Link;
use obd::pid_info;

macro_rules! say {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out.w, $($arg)*);
    }};
}

mod kwp_cmd;
mod spec;
mod uds_cmd;

use kwp_cmd::{KwpArgs, KwpCarrier, run_kwp};
use spec::{Carrier, LINK_HELP, LinkSpec, open};
use uds_cmd::{UdsArgs, UdsCarrier, run_uds};

#[derive(Parser)]
#[command(
    name = "diagbench",
    version,
    about = "Read generic OBD-II, UDS and KWP2000 data through an ELM327 or STN adapter, a K-line cable, or SocketCAN"
)]
struct Cli {
    #[arg(long, short, help = LINK_HELP, required_unless_present = "sim")]
    link: Option<String>,
    #[arg(
        long,
        conflicts_with = "link",
        help = "use the built in simulator, the same as --link sim"
    )]
    sim: bool,
    #[arg(
        long,
        help = "let the simulated UDS ECU accept a clear (it refuses by default); the client still needs --allow-ecu"
    )]
    sim_allow_clear: bool,
    #[arg(
        long,
        help = "write every line sent to and read from the adapter to this file, for replay:"
    )]
    record: Option<std::path::PathBuf>,
    #[arg(
        long,
        default_value_t = 3000,
        help = "milliseconds to wait for each answer"
    )]
    timeout_ms: u64,
    #[arg(
        long,
        default_value_t = 15000,
        help = "milliseconds to wait for the protocol search"
    )]
    search_timeout_ms: u64,
    #[arg(long, default_value_t = 5, help = "seconds to scan for a BLE adapter")]
    ble_scan_s: u64,
    #[arg(long, short, help = "print every command and answer")]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "identify the adapter, find the protocol and list supported PIDs")]
    Scan,
    #[command(about = "read stored (mode 03) and pending (mode 07) trouble codes")]
    ReadDtc,
    #[command(about = "read service 01 PIDs, given in hex (0C 0D 05)")]
    Live {
        #[arg(required = true, value_parser = parse_pid)]
        pids: Vec<u8>,
        #[arg(long, default_value_t = 1, help = "rounds to read, 0 for no end")]
        count: u64,
        #[arg(
            long,
            default_value_t = 500,
            help = "pause between rounds in milliseconds"
        )]
        interval_ms: u64,
    },
    #[command(about = "read the VIN (mode 09 PID 02)")]
    Vin,
    #[command(about = "UDS (ISO 14229) services over ISO-TP: read-did, dtc, session, clear")]
    Uds(UdsArgs),
    #[command(
        about = "KWP2000 (ISO 14230) over K-line, through an ELM327 (protocols 4 and 5) or a KKL cable: ecu-id, local-id, dtc, pulse-test"
    )]
    Kwp(KwpArgs),
}

fn parse_pid(s: &str) -> Result<u8, String> {
    let t = s.trim_start_matches("0x").trim_start_matches("0X");
    u8::from_str_radix(t, 16).map_err(|_| format!("{s:?} is not a hex PID such as 0C"))
}

struct Out<'a> {
    w: &'a mut dyn Write,
}

fn print_adapter(out: &mut Out, report: &AdapterReport) {
    say!(out, "adapter: {}", report.title());
    if !report.id_string.is_empty() {
        say!(out, "  ATI: {}", report.id_string);
    }
    if let Some(d) = &report.description {
        say!(out, "  AT@1: {d}");
    }
    if let Some(m) = &report.maker {
        say!(out, "  maker: {m}");
    }
    if let Some(v) = &report.voltage {
        say!(out, "  voltage: {v}");
    }
    for c in &report.checks {
        say!(out, "  check {:<4} {}: {}", c.result, c.name, c.detail);
    }
    say!(out, "  verdict: {}", report.verdict_message());
}

fn print_dtcs(out: &mut Out, title: &str, groups: &[EcuDtcs]) {
    say!(out, "{title}:");
    let codes: usize = groups.iter().map(|g| g.codes.len()).sum();
    if codes == 0 {
        say!(out, "  none");
        return;
    }
    for g in groups.iter().filter(|g| !g.codes.is_empty()) {
        let list: Vec<String> = g.codes.iter().map(ToString::to_string).collect();
        say!(out, "  ECU {}: {}", g.ecu, list.join(" "));
    }
}

fn connect<L: Link>(elm: &mut Elm<L>, out: &mut Out) -> Result<(), ElmError> {
    let report = elm.initialize()?.clone();
    print_adapter(out, &report);
    let protocol = elm.detect_protocol()?.clone();
    say!(out, "protocol: {protocol}");
    Ok(())
}

fn run<L: Link>(elm: &mut Elm<L>, command: &Command, out: &mut Out) -> Result<bool, ElmError> {
    say!(out, "link: {}", elm.link().describe());
    connect(elm, out)?;
    let mut all_ok = true;
    match command {
        Command::Scan => {
            let mf = elm.check_multi_frame();
            say!(out, "  check {:<4} {}: {}", mf.result, mf.name, mf.detail);
            if mf.result == CheckResult::Fail {
                say!(
                    out,
                    "  note: multi-frame answers (VIN, calibration ids) may be cut short by this adapter"
                );
            }
            let pids = elm.supported_pids()?;
            say!(out, "supported PIDs ({}):", pids.len());
            for pid in pids {
                match (pid % 0x20 == 0, pid_info(pid)) {
                    (true, _) => say!(
                        out,
                        "  {pid:02X} supported PIDs {:02X} to {:02X}",
                        pid + 1,
                        pid + 0x20
                    ),
                    (false, Some(info)) => say!(out, "  {pid:02X} {} ({})", info.name, info.unit),
                    (false, None) if pid == 0x01 => {
                        say!(out, "  01 Monitor status since DTCs cleared")
                    }
                    (false, None) => say!(out, "  {pid:02X} (no formula in this build)"),
                }
            }
        }
        Command::ReadDtc => {
            let DtcReport { stored, pending } = elm.read_dtcs()?;
            print_dtcs(out, "stored codes (mode 03)", &stored);
            print_dtcs(out, "pending codes (mode 07)", &pending);
            say!(
                out,
                "code descriptions are not shipped yet; look the codes up in SAE J2012"
            );
        }
        Command::Live {
            pids,
            count,
            interval_ms,
        } => {
            let mut round = 0u64;
            loop {
                for &pid in pids {
                    match elm.read_pid(pid) {
                        Ok(r) => {
                            say!(out, "{r}");
                        }
                        Err(e) => {
                            all_ok = false;
                            say!(out, "{pid:02X} error: {e}");
                        }
                    }
                }
                round += 1;
                if *count != 0 && round >= *count {
                    break;
                }
                thread::sleep(Duration::from_millis(*interval_ms));
            }
        }
        Command::Vin => {
            let vin = elm.read_vin()?;
            say!(out, "VIN: {vin}");
        }
        Command::Uds(_) => unreachable!("uds runs through run_uds"),
        Command::Kwp(_) => unreachable!("kwp runs through run_kwp"),
    }
    Ok(all_ok)
}

fn save_recording(path: &std::path::Path, lines: &link::Recording) {
    let lines = lines.lock().unwrap_or_else(|e| e.into_inner());
    let mut text = String::from("# recorded by diagbench --record\n");
    for l in lines.iter() {
        text.push_str(l);
        text.push('\n');
    }
    if let Err(e) = std::fs::write(path, text) {
        eprintln!("error: could not write {}: {e}", path.display());
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let link_text = cli.link.clone().unwrap_or_else(|| "sim".into());
    let spec = match LinkSpec::parse(&link_text) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let mut opened = match open(
        &spec,
        Duration::from_secs(cli.ble_scan_s),
        cli.sim_allow_clear,
    ) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    if cli.record.is_some() {
        opened = opened.record();
    }
    let timeouts = Timeouts {
        command: Duration::from_millis(cli.timeout_ms),
        reset: Duration::from_millis(cli.timeout_ms.max(5000)),
        search: Duration::from_millis(cli.search_timeout_ms),
        ..Timeouts::default()
    };
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let mut out = Out { w: &mut lock };
    let recording = opened.recording.take();
    let sim = opened.sim.take();
    let can_ecu = opened.can_ecu.take();
    let replay = opened.replay.take();
    let code = match (opened.carrier, &cli.command) {
        (Carrier::Can(_), Command::Kwp(_)) => {
            eprintln!(
                "error: a SocketCAN link carries only the uds commands; kwp needs an ELM327 or a K-line cable"
            );
            ExitCode::from(2)
        }
        (carrier, Command::Kwp(args)) => {
            let carrier = match carrier {
                Carrier::Elm(l) => KwpCarrier::Elm(l),
                Carrier::Kline(k) => KwpCarrier::Kline(k),
                Carrier::Can(_) => unreachable!("matched above"),
            };
            let report = run_kwp(carrier, args, timeouts, cli.verbose, &mut out);
            if cli.verbose {
                for e in &report.log {
                    eprintln!("{e}");
                }
            }
            for note in &report.notes {
                eprintln!("note: {note}");
            }
            match report.result {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::FAILURE,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        (Carrier::Kline(_), _) => {
            eprintln!(
                "error: a K-line cable carries only the kwp commands; scan, read-dtc, live, vin and uds need an ELM327 or STN adapter"
            );
            ExitCode::from(2)
        }
        (carrier, Command::Uds(args)) => {
            let carrier = match carrier {
                Carrier::Elm(l) => UdsCarrier::Elm(l),
                Carrier::Can(b) => UdsCarrier::Can(b),
                Carrier::Kline(_) => unreachable!("matched above"),
            };
            let report = run_uds(carrier, args, timeouts, &mut out);
            if cli.verbose {
                for e in &report.elm_transcript {
                    eprintln!("{e}");
                }
                for e in &report.log {
                    eprintln!("uds {}", e.replace('\n', "\nuds "));
                }
            }
            match report.result {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::FAILURE,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        (Carrier::Can(_), _) => {
            eprintln!(
                "error: a SocketCAN link carries only the uds commands; scan, read-dtc, live and vin need an ELM327 or STN adapter"
            );
            ExitCode::from(2)
        }
        (Carrier::Elm(link), command) => {
            let mut elm = Elm::with_timeouts(link, timeouts);
            let result = run(&mut elm, command, &mut out);
            if cli.verbose {
                for e in elm.transcript() {
                    eprintln!("> {}\n< {}", e.command, e.answer);
                }
            }
            for note in elm.notes() {
                eprintln!("note: {note}");
            }
            let _ = elm.close();
            match result {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::FAILURE,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
    };
    drop(sim);
    drop(can_ecu);
    if let Some(r) = replay
        && let Ok(r) = r.join()
        && !r.misses.is_empty()
    {
        eprintln!(
            "note: the replay log had no answer for {}",
            r.misses.join(", ")
        );
    }
    if let (Some(path), Some(lines)) = (&cli.record, &recording) {
        save_recording(path, lines);
    }
    code
}
