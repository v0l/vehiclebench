use std::io::Write;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use clap::{Parser, Subcommand};
use elm::{AdapterReport, CheckResult, DtcReport, EcuDtcs, Elm, ElmError, ObdReads, Timeouts};
use isotp::CanId;
use link::Link;
use obd::pid_info;
use writes::{Function, Gate, ObdTarget, Outcome, Report, Verified, VerifiedCar, WriteTarget};

macro_rules! say {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out.w, $($arg)*);
    }};
}

mod can_cmd;
mod check_cmd;
mod config_cmd;
mod doip_cmd;
mod ecu_cmd;
mod j2534_cmd;
mod kwp_cmd;
mod log_cmd;
#[cfg(feature = "mcp")]
mod mcp_cmd;
mod modules_cmd;
mod obd_cmd;
mod sim_cmd;
mod uds_cmd;
mod xtool_cmd;

use kwp_cmd::{KwpArgs, KwpCarrier, run_kwp};
use linkopen::{Carrier, LINK_HELP, LinkSpec, open};
use uds_cmd::{UdsArgs, UdsCarrier, run_uds};

#[derive(Parser)]
#[command(
    name = "vehiclebench",
    version,
    about = "Read generic OBD-II, UDS and KWP2000 data through an ELM327 or STN adapter, an XTOOL A30M, a J2534 device, a K-line cable, or SocketCAN"
)]
struct Cli {
    #[arg(long, short, help = LINK_HELP)]
    link: Option<String>,
    #[arg(
        long,
        value_name = "MAKE",
        help = "which make pack to consult for code text: a make listed by the packs in the data folder, such as HYUNDAI. Empty clears the choice"
    )]
    make: Option<String>,
    #[arg(
        long,
        conflicts_with = "link",
        help = "use the built in simulator, the same as --link sim"
    )]
    sim: bool,
    #[arg(
        long,
        conflicts_with_all = ["link", "sim"],
        value_name = "FILE",
        help = "use a simulated CAN network behind the ELM327 simulator: a file such as data/sim/ev.toml or a shipped name (petrol, ev, car29)"
    )]
    sim_net: Option<String>,
    #[arg(
        long,
        help = "let the simulated car accept a clear (mode 04 and UDS 14 are refused by default); the client still needs --confirm"
    )]
    sim_allow_clear: bool,
    #[arg(
        long,
        help = "the battery voltage the simulator reports (ATRV and F442), such as 11.0"
    )]
    sim_volts: Option<f32>,
    #[arg(
        long,
        value_name = "FAULT",
        help = "a fault in the simulated flash of --sim-net flash, repeatable: drop-block=N, power-loss-block=N, refuse-erase, refuse-check, stuck-byte=OFFSET"
    )]
    sim_flash_fault: Vec<String>,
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
    #[command(
        about = "list each stored code with the freeze frame it stored (mode 03 and mode 02)"
    )]
    Freeze,
    #[command(
        about = "show the MIL, the stored code count and each readiness monitor complete or not (mode 01 PID 01 and 41)"
    )]
    Readiness,
    #[command(
        about = "show the on-board monitor test results with their limits and pass or fail (mode 06)"
    )]
    Tests,
    #[command(
        about = "clear trouble codes and freeze frames of one control unit (OBD mode 04 on CAN). A write: refused unless --confirm repeats the --ecu address"
    )]
    Clear {
        #[arg(long, value_parser = uds_cmd::parse_can_id, help = "the control unit to clear, such as 7E0")]
        ecu: CanId,
        #[arg(long, value_parser = uds_cmd::parse_can_id, help = "type the --ecu address again to confirm the write")]
        confirm: Option<CanId>,
    },
    #[command(
        about = "list every control unit: a functional request on 7DF and 18DB33F1, a sweep of 7E0 to 7E7 and 18DAxxF1, then each module's identity (F187 F18A F18C F191 F195 F197 F190) and fault count. Read only"
    )]
    Modules(modules_cmd::ModulesArgs),
    #[command(about = "UDS (ISO 14229) services over ISO-TP: read-did, dtc, session, clear")]
    Uds(UdsArgs),
    #[command(
        about = "print the EV battery summary (charge, health, cells, temperatures) from a shipped vehicle profile over UDS. Read only"
    )]
    Battery(uds_cmd::BatteryArgs),
    #[command(
        about = "read a control unit's calibration flash to a file and keep it as the stock backup, flash a saved tune, or restore the backup, over UDS (23, 31, 34, 36, 37)"
    )]
    Ecu(ecu_cmd::EcuArgs),
    #[command(
        about = "KWP2000 (ISO 14230) over K-line, through an ELM327 (protocols 4 and 5) or a KKL cable: ecu-id, local-id, dtc, pulse-test"
    )]
    Kwp(KwpArgs),
    #[command(
        about = "simulated CAN networks: list the shipped ones, check a file, or run one with its traffic"
    )]
    Sim(sim_cmd::SimArgs),
    #[command(about = "J2534 pass-thru devices: list the installed ones")]
    J2534(j2534_cmd::J2534Args),
    #[cfg(feature = "mcp")]
    #[command(
        about = "MCP server for agents (read only tools, stdio or streamable HTTP): mcp serve"
    )]
    Mcp(mcp_cmd::McpArgs),
    #[command(about = "CAN interfaces: list the gs_usb boards and the serial ports slcan can use")]
    Can(can_cmd::CanArgs),
    #[command(
        about = "DoIP (ISO 13400) over Ethernet: list the vehicles that answer, or run the gateway simulator"
    )]
    Doip(doip_cmd::DoipArgs),
    #[command(
        about = "print the frames on a CAN link (slcan, socketcan, sim-can) in candump style without sending anything. Add listen to an slcan link to keep the adapter silent too"
    )]
    Monitor {
        #[arg(long, default_value_t = 5.0, help = "seconds to listen")]
        seconds: f64,
        #[arg(long, help = "stop after this many frames")]
        frames: Option<u64>,
    },
    #[command(
        about = "the log: where it is, its last lines, an export, and the level",
        subcommand_required = true
    )]
    Log(log_cmd::LogArgs),
    #[command(
        about = "the settings store: get, set, export and import settings without the window",
        subcommand_required = true
    )]
    Config(config_cmd::ConfigArgs),
    #[command(
        about = "walk a recorded session log through scan, vin and read-dtc with no car and no connection, and print what the log held"
    )]
    Check {
        #[arg(help = "the recorded session log, made with --record")]
        session: std::path::PathBuf,
    },
}

fn parse_pid(s: &str) -> Result<u8, String> {
    let t = s.trim_start_matches("0x").trim_start_matches("0X");
    u8::from_str_radix(t, 16).map_err(|_| format!("{s:?} is not a hex PID such as 0C"))
}

struct Out<'a> {
    w: &'a mut dyn Write,
}

fn print_adapter(out: &mut Out, report: &AdapterReport) {
    let vci = matches!(report.chip, elm::Chip::Vci { .. });
    say!(out, "adapter: {}", report.title());
    if !report.id_string.is_empty() {
        say!(
            out,
            "  {}: {}",
            if vci { "says" } else { "ATI" },
            report.id_string
        );
    }
    if let Some(d) = &report.description {
        say!(out, "  {}: {d}", if vci { "description" } else { "AT@1" });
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
        for code in &g.codes {
            say!(out, "    {code} {}", obd::dtc_meaning(*code).text());
        }
    }
}

fn connect<L: Link>(elm: &mut Elm<L>, out: &mut Out) -> Result<bool, ElmError> {
    let report = elm.initialize()?.clone();
    print_adapter(out, &report);
    match elm.detect_protocol() {
        Ok(protocol) => {
            say!(out, "protocol: {protocol}");
            Ok(true)
        }
        Err(ElmError::NoVehicle { fault }) => {
            say!(out, "vehicle: not found ({fault})");
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

fn print_modules(out: &mut Out, found: &[elm::FoundModule], expected: &[can_net_sim::ModuleInfo]) {
    say!(out, "control units ({}):", found.len());
    for f in found {
        let named = expected
            .iter()
            .find(|m| f.ecu == elm::EcuId::Can(m.response.raw()));
        match named {
            Some(m) => say!(out, "  {} {} ({}), {}", f.ecu, m.name, m.kind, f.speaks()),
            None => say!(out, "  {} {}", f.ecu, f.speaks()),
        }
    }
    for m in expected {
        if !found
            .iter()
            .any(|f| f.ecu == elm::EcuId::Can(m.response.raw()))
        {
            say!(
                out,
                "  missing: {} {} ({}) did not answer",
                m.response,
                m.name,
                m.kind
            );
        }
    }
}

fn print_pids(out: &mut Out, pids: Vec<u8>) {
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

fn addressed_scan<L: Link>(elm: &mut Elm<L>, out: &mut Out) -> Result<bool, ElmError> {
    say!(
        out,
        "no ECU answered the functional OBD request, asking each control unit by its own address (7E0 to 7E7)"
    );
    if elm.select_protocol(6).is_err() {
        say!(out, "could not select CAN 11 bit at 500 kbit/s");
        return Ok(false);
    }
    let opts = modules::Options {
        sweep_29: false,
        ..modules::Options::default()
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut probe = modules::ElmProbe::new(elm);
    let scan = modules::discover(&mut probe, None, opts, &cancel, &mut |_| {});
    let _ = std::io::Write::write_all(
        out.w,
        modules::table(&scan, modules::Sort::Address).as_bytes(),
    );
    say!(out, "{}", modules::summary(&scan));
    for note in &scan.notes {
        say!(out, "note: {note}");
    }
    for m in scan.modules.iter().filter(|m| m.answered()) {
        match modules::read_codes(&mut probe, m, Duration::from_millis(1000)) {
            Ok(codes) if codes.is_empty() => say!(out, "  {} {}: no codes", m.request, m.name),
            Ok(codes) => {
                say!(out, "  {} {}:", m.request, m.name);
                for c in codes {
                    say!(out, "    {} {}", c.code, c.meaning);
                }
            }
            Err(e) => say!(out, "  {} {}: codes not read ({e})", m.request, m.name),
        }
    }
    let answered = scan.answered() > 0;
    if !answered {
        say!(
            out,
            "no control unit answered: check that the ignition is on and the adapter is fully in the OBD socket"
        );
    }
    Ok(answered)
}

fn run<L: Link>(
    elm: &mut Elm<L>,
    command: &Command,
    expected: &[can_net_sim::ModuleInfo],
    network: Option<&str>,
    out: &mut Out,
) -> Result<bool, ElmError> {
    say!(out, "link: {}", elm.link().describe());
    let vehicle = connect(elm, out)?;
    if !vehicle && matches!(command, Command::Scan) {
        return addressed_scan(elm, out);
    }
    if !vehicle {
        return Err(ElmError::NoVehicle {
            fault: elm::Fault::UnableToConnect,
        });
    }
    if let Command::Modules(args) = command {
        let vin = elm.read_vin().ok();
        let profile =
            modules_cmd::pick_profile(args, network, vin.as_deref()).map_err(ElmError::Usage)?;
        let adapter = elm
            .adapter()
            .map(|a| a.title())
            .unwrap_or_else(|| "ELM327".into());
        let mut probe = modules::ElmProbe::new(elm);
        return modules_cmd::run(&mut probe, args, profile.as_ref(), &adapter, out)
            .map_err(ElmError::Usage);
    }
    if let Command::Scan = command {
        let mf = elm.check_multi_frame();
        say!(out, "  check {:<4} {}: {}", mf.result, mf.name, mf.detail);
        if mf.result == CheckResult::Fail {
            say!(
                out,
                "  note: multi-frame answers (VIN, calibration ids) may be cut short by this adapter"
            );
        }
    }
    obd_commands(
        elm,
        command,
        expected,
        |elm, ecu, confirm, out| {
            let mut target = ObdTarget::new(elm, ecu).map_err(ElmError::Usage)?;
            gated_write(&mut target, confirm, &Function::ObdClear, out).map_err(ElmError::Usage)
        },
        out,
    )
}

type ClearFn<O> = fn(&mut O, CanId, Option<CanId>, &mut Out) -> Result<writes::Report, ElmError>;

fn can_commands<T: isotp::Retarget>(
    obd: &mut elm::CanObd<T>,
    command: &Command,
    expected: &[can_net_sim::ModuleInfo],
    network: Option<&str>,
    adapter: &str,
    clear: ClearFn<elm::CanObd<T>>,
    out: &mut Out,
) -> Result<bool, ElmError> {
    if let Command::Modules(args) = command {
        let vin = obd.read_vin().ok();
        let profile =
            modules_cmd::pick_profile(args, network, vin.as_deref()).map_err(ElmError::Usage)?;
        let mut probe = modules::CanProbe::new(obd);
        return modules_cmd::run(&mut probe, args, profile.as_ref(), adapter, out)
            .map_err(ElmError::Usage);
    }
    obd_commands(obd, command, expected, clear, out)
}

fn obd_commands<O: ObdReads>(
    elm: &mut O,
    command: &Command,
    expected: &[can_net_sim::ModuleInfo],
    clear: ClearFn<O>,
    out: &mut Out,
) -> Result<bool, ElmError> {
    let mut all_ok = true;
    match command {
        Command::Scan => {
            match elm.supported_pids() {
                Ok(pids) => print_pids(out, pids),
                Err(e) => {
                    all_ok = false;
                    say!(out, "supported PIDs: not read ({e})");
                }
            }
            match elm.find_modules() {
                Ok(found) => print_modules(out, &found, expected),
                Err(e) => {
                    all_ok = false;
                    say!(out, "control units: not listed ({e})");
                }
            }
            match elm.read_dtcs() {
                Ok(DtcReport { stored, pending }) => {
                    print_dtcs(out, "stored codes (mode 03)", &stored);
                    print_dtcs(out, "pending codes (mode 07)", &pending);
                }
                Err(e) => {
                    say!(out, "trouble codes: not read ({e})");
                }
            }
        }
        Command::ReadDtc => {
            let DtcReport { stored, pending } = elm.read_dtcs()?;
            print_dtcs(out, "stored codes (mode 03)", &stored);
            print_dtcs(out, "pending codes (mode 07)", &pending);
            say!(
                out,
                "descriptions: our own wording for the generic codes confirmed in SAE J2012; make text from the loaded pack in ~/vehiclebench/db when set"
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
        Command::Freeze => obd_cmd::freeze(elm, out)?,
        Command::Readiness => obd_cmd::readiness(elm, out)?,
        Command::Tests => obd_cmd::tests(elm, out)?,
        Command::Clear { ecu, confirm } => {
            let report = clear(elm, *ecu, *confirm, out)?;
            all_ok = report.done();
        }
        Command::Battery(_) => unreachable!("battery runs through run_uds"),
        Command::Modules(_) => unreachable!("modules runs through its probe"),
        Command::Uds(_) => unreachable!("uds runs through run_uds"),
        Command::Ecu(_) => unreachable!("ecu runs through run_uds"),
        Command::Kwp(_) => unreachable!("kwp runs through run_kwp"),
        Command::Sim(_) => unreachable!("sim runs through sim_cmd"),
        Command::J2534(_) => unreachable!("j2534 runs through j2534_cmd"),
        #[cfg(feature = "mcp")]
        Command::Mcp(_) => unreachable!("mcp runs through mcp_cmd"),
        Command::Can(_) => unreachable!("can runs through can_cmd"),
        Command::Doip(_) => unreachable!("doip runs through doip_cmd"),
        Command::Log(_) => unreachable!("log runs through log_cmd"),
        Command::Config(_) => unreachable!("config runs through config_cmd"),
        Command::Check { .. } => unreachable!("check runs through check_cmd"),
        Command::Monitor { .. } => {
            return Err(ElmError::Usage(
                "monitor needs a CAN link such as slcan:COM5 or socketcan:can0".into(),
            ));
        }
    }
    Ok(all_ok)
}

fn gated_write(
    target: &mut dyn WriteTarget,
    confirm: Option<CanId>,
    function: &Function,
    out: &mut Out,
) -> Result<Report, String> {
    let ecu = target.ecu();
    say!(out, "write: {function} on control unit {ecu}");
    for lost in function.loses() {
        say!(out, "  lost: {lost}");
    }
    for kept in function.keeps() {
        say!(out, "  kept: {kept}");
    }
    let car = VerifiedCar {
        ecu: Some(ecu),
        ..VerifiedCar::default()
    };
    say!(
        out,
        "  verified: {}",
        Verified::shipped().status(function.id(), &car)
    );
    let mut gate = Gate::on();
    let allow = match confirm {
        None => None,
        Some(typed) => Some(
            gate.allow(ecu, function, &typed.to_string())
                .map_err(|r| format!("not sent: {r}"))?,
        ),
    };
    let report = gate.run(target, allow.as_ref(), function);
    if let Some(v) = report.battery {
        say!(out, "  battery: {v:.1} V");
    }
    if let Some(s) = report.session {
        say!(out, "  session: {s:02X} ({})", uds::session_name(s));
    }
    match &report.outcome {
        Outcome::Refused(writes::Refusal::NoToken) => Err(format!(
            "{}. Confirm it with --confirm {ecu}",
            report.text()
        )),
        Outcome::Refused(_) => Err(report.text()),
        _ => {
            say!(out, "{}", report.text());
            Ok(report)
        }
    }
}

fn save_recording(path: &std::path::Path, lines: &link::Recording) {
    let lines = lines.lock().unwrap_or_else(|e| e.into_inner());
    let mut text = String::from("# recorded by vehiclebench --record\n");
    for l in lines.iter() {
        text.push_str(l);
        text.push('\n');
    }
    if let Err(e) = std::fs::write(path, text) {
        eprintln!("error: could not write {}: {e}", path.display());
    }
}

fn report_code(result: Result<bool, String>) -> ExitCode {
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn load_make_pack(pick: Option<&str>) {
    vehiclebench_db::load_packs();
    if let Some(make) = pick
        && !vehiclebench_db::set_active_make(make)
    {
        let names = vehiclebench_db::make_pack_names().join(", ");
        eprintln!("error: no pack for make {make}; the data folder holds: {names}");
        std::process::exit(2);
    }
}

fn main() -> ExitCode {
    vehiclebench_log::start();
    let mut cli = Cli::parse();
    load_make_pack(cli.make.as_deref());
    if let Command::Battery(b) = &cli.command {
        match uds_cmd::battery_uds_args(b) {
            Ok(args) => cli.command = Command::Uds(args),
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(2);
            }
        }
    }
    if let Command::Ecu(e) = &cli.command {
        cli.command = Command::Uds(ecu_cmd::uds_args(e));
    }
    if let Command::Sim(args) = &cli.command {
        return sim_cmd::run(args);
    }
    #[cfg(feature = "mcp")]
    if let Command::Mcp(args) = &cli.command {
        return mcp_cmd::run(args);
    }
    if let Command::J2534(args) = &cli.command {
        return match args.command {
            j2534_cmd::J2534Command::List => j2534_cmd::list(),
        };
    }
    if let Command::Can(args) = &cli.command {
        return match args.command {
            can_cmd::CanCommand::List => can_cmd::list(),
        };
    }
    if let Command::Doip(args) = &cli.command {
        return match &args.command {
            doip_cmd::DoipCommand::List { on, wait_ms } => {
                doip_cmd::list(on, Duration::from_millis(*wait_ms))
            }
            doip_cmd::DoipCommand::Sim {
                network,
                listen,
                refuse,
                seconds,
            } => doip_cmd::serve(network, listen, *refuse, *seconds),
        };
    }
    if let Command::Log(args) = &cli.command {
        return log_cmd::run(args);
    }
    if let Command::Config(args) = &cli.command {
        return config_cmd::run(args);
    }
    if let Command::Check { session } = &cli.command {
        return check_cmd::run(session);
    }
    let link_text = match (&cli.link, &cli.sim_net, cli.sim) {
        (Some(l), _, _) => l.clone(),
        (None, Some(n), _) => format!("sim-net:{n}"),
        (None, None, true) => "sim".into(),
        (None, None, false) => {
            eprintln!(
                "error: say where the adapter is with --link, or use --sim or --sim-net FILE"
            );
            return ExitCode::from(2);
        }
    };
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
        &linkopen::SimOptions {
            allow_clear: cli.sim_allow_clear,
            volts: cli.sim_volts,
            record: cli.record.is_some(),
            flash_faults: cli.sim_flash_fault.clone(),
        },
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
    let mut stderr = std::io::stderr();
    let json_only = matches!(&cli.command, Command::Modules(a) if a.json);
    let mut out = if json_only {
        Out { w: &mut stderr }
    } else {
        Out { w: &mut lock }
    };
    let recording = opened.recording.take();
    let sim = opened.sim.take();
    let can_ecu = opened.can_ecu.take();
    let replay = opened.replay.take();
    let network = opened.network.take();
    let can_bitrate = opened.can_bitrate;
    let expected = network
        .as_ref()
        .map(|r| r.with(|n| n.info()))
        .unwrap_or_default();
    let network_name = network
        .as_ref()
        .map(|r| r.with(|n| n.file.network.name.clone()));
    let network_name = network_name.as_deref();
    let code = match (opened.carrier, &cli.command) {
        (Carrier::Xtool(x), Command::Uds(args)) => {
            let report = run_uds(UdsCarrier::Xtool(x), args, timeouts, &mut out);
            if cli.verbose {
                for e in &report.elm_transcript {
                    eprintln!("{e}");
                }
                for e in &report.log {
                    eprintln!("uds {}", e.replace('\n', "\nuds "));
                }
            }
            report_code(report.result)
        }
        (Carrier::Xtool(x), Command::Kwp(args)) => {
            let report = run_kwp(KwpCarrier::Xtool(x), args, timeouts, cli.verbose, &mut out);
            if cli.verbose {
                for e in &report.log {
                    eprintln!("{e}");
                }
            }
            for note in &report.notes {
                eprintln!("note: {note}");
            }
            report_code(report.result)
        }
        (Carrier::Xtool(x), command) => {
            xtool_cmd::describe(&x, &mut out);
            let result = xtool_cmd::obd(&x, timeouts.command, &mut out).and_then(|mut obd| {
                let mut expected = expected.clone();
                expected.extend(xtool_cmd::expected(&x));
                let net = xtool_cmd::network_name(&x);
                can_commands(
                    &mut obd,
                    command,
                    &expected,
                    network_name.or(net.as_deref()),
                    "XTOOL A30M",
                    xtool_cmd::clear,
                    &mut out,
                )
            });
            if cli.verbose {
                for e in xtool_cmd::log(&x) {
                    eprintln!("{e}");
                }
            }
            report_code(result.map_err(|e| e.to_string()))
        }
        (Carrier::J2534(j), Command::Uds(args)) => {
            let report = run_uds(UdsCarrier::J2534(j), args, timeouts, &mut out);
            if cli.verbose {
                for e in &report.log {
                    eprintln!("uds {}", e.replace('\n', "\nuds "));
                }
            }
            report_code(report.result)
        }
        (Carrier::J2534(j), Command::Kwp(args)) => {
            let report = run_kwp(KwpCarrier::J2534(j), args, timeouts, cli.verbose, &mut out);
            if cli.verbose {
                for e in &report.log {
                    eprintln!("{e}");
                }
            }
            for note in &report.notes {
                eprintln!("note: {note}");
            }
            report_code(report.result)
        }
        (Carrier::J2534(j), command) => {
            j2534_cmd::describe(&j, &mut out);
            let result = j2534_cmd::obd(&j, timeouts.command, &mut out).and_then(|mut obd| {
                can_commands(
                    &mut obd,
                    command,
                    &expected,
                    network_name,
                    "J2534 device",
                    j2534_cmd::clear,
                    &mut out,
                )
            });
            report_code(result.map_err(|e| e.to_string()))
        }
        (Carrier::Doip(d), Command::Uds(args)) => {
            let report = uds_cmd::run_doip(*d, args, &mut out);
            if cli.verbose {
                for e in &report.log {
                    eprintln!("uds {}", e.replace('\n', "\nuds "));
                }
            }
            report_code(report.result)
        }
        (Carrier::Doip(_), Command::Kwp(_)) => {
            eprintln!("error: KWP2000 runs on K-line; a DoIP link carries UDS and OBD only");
            ExitCode::from(2)
        }
        (Carrier::Doip(d), command) => {
            doip_cmd::describe(&d, &mut out);
            let (mut obd, sim) = doip_cmd::obd(*d, Duration::from_millis(cli.timeout_ms), &mut out);
            let result = can_commands(
                &mut obd,
                command,
                &expected,
                network_name,
                "DoIP gateway",
                doip_cmd::clear,
                &mut out,
            );
            if cli.verbose {
                for e in obd.transport().log() {
                    eprintln!("doip {e}");
                }
            }
            drop(obd);
            drop(sim);
            report_code(result.map_err(|e| e.to_string()))
        }
        (Carrier::Can(mut bus), Command::Monitor { seconds, frames }) => {
            say!(out, "link: {}", bus.describe());
            report_code(
                can_cmd::monitor(bus.as_mut(), *seconds, *frames, &mut out).map(|n| {
                    say!(out, "{n} frames");
                    true
                }),
            )
        }
        (_, Command::Monitor { .. }) => {
            eprintln!("error: monitor needs a CAN link such as slcan:COM5 or socketcan:can0");
            ExitCode::from(2)
        }
        (Carrier::Can(_), Command::Kwp(_)) => {
            eprintln!(
                "error: a CAN link carries only the uds commands; kwp needs an ELM327 or a K-line cable"
            );
            ExitCode::from(2)
        }
        (carrier, Command::Kwp(args)) => {
            let carrier = match carrier {
                Carrier::Elm(l) => KwpCarrier::Elm(l),
                Carrier::Kline(k) => KwpCarrier::Kline(k),
                Carrier::Can(_) | Carrier::J2534(_) | Carrier::Xtool(_) | Carrier::Doip(_) => {
                    unreachable!("matched above")
                }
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
                "error: a K-line cable carries only the kwp commands; scan, read-dtc, live, vin, clear and uds need an ELM327 or STN adapter"
            );
            ExitCode::from(2)
        }
        (carrier, Command::Uds(args)) => {
            let carrier = match carrier {
                Carrier::Elm(l) => UdsCarrier::Elm(l),
                Carrier::Can(b) => UdsCarrier::Can(b),
                Carrier::Kline(_) | Carrier::J2534(_) | Carrier::Xtool(_) | Carrier::Doip(_) => {
                    unreachable!("matched above")
                }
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
        (Carrier::Can(bus), command) => {
            say!(out, "link: {}", bus.describe());
            let adapter = bus.describe();
            let result =
                can_cmd::open_obd(bus, can_bitrate, timeouts.command).and_then(|mut obd| {
                    say!(out, "protocol: {}", obd.protocol());
                    can_commands(
                        &mut obd,
                        command,
                        &expected,
                        network_name,
                        &adapter,
                        can_cmd::clear,
                        &mut out,
                    )
                });
            report_code(result.map_err(|e| e.to_string()))
        }
        (Carrier::Elm(link), command) => {
            let mut elm = Elm::with_timeouts(link, timeouts);
            let result = run(&mut elm, command, &expected, network_name, &mut out);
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
    if let Some(n) = network {
        n.stop();
    }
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
