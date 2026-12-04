use std::time::Duration;

use clap::{Args, Subcommand, ValueEnum};
use elm::{Elm, ElmKwp, KwpInit};
use kwp::{
    InitTiming, KLine, KwpClient, KwpError, KwpService, OBD_FUNCTIONAL_ADDRESS, PulsePattern,
    ecu_id_name,
};
use link::Link;

use crate::Out;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum InitArg {
    Fast,
    #[value(name = "5baud")]
    FiveBaud,
}

impl InitArg {
    fn elm(self) -> KwpInit {
        match self {
            InitArg::Fast => KwpInit::Fast,
            InitArg::FiveBaud => KwpInit::FiveBaud,
        }
    }
}

#[derive(Args, Clone, Debug)]
pub struct KwpArgs {
    #[arg(long, default_value = "10", value_parser = parse_byte, help = "physical address of the ECU in hex, 10 is the engine")]
    pub ecu: u8,
    #[arg(long, value_enum, default_value_t = InitArg::Fast, help = "how to wake the K-line: fast (25 ms pulse, protocol 5) or 5baud (address at 5 baud, protocol 4)")]
    pub init: InitArg,
    #[arg(long, default_value = "33", value_parser = parse_byte, help = "address the 5 baud init is sent to, 33 is the OBD address")]
    pub init_address: u8,
    #[arg(
        long,
        default_value_t = 50,
        help = "milliseconds to wait for an answer on a K-line cable (P2 max)"
    )]
    pub p2_ms: u64,
    #[command(subcommand)]
    pub command: KwpCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum KwpCommand {
    #[command(
        name = "ecu-id",
        about = "read ECU identification options in hex (service 1A), such as 90 (VIN) 91 94"
    )]
    EcuId {
        #[arg(default_values = ["90"], value_parser = parse_byte)]
        options: Vec<u8>,
    },
    #[command(
        name = "local-id",
        about = "read data by local identifier in hex (service 21), such as 01 02"
    )]
    LocalId {
        #[arg(required = true, value_parser = parse_byte)]
        ids: Vec<u8>,
    },
    #[command(about = "read trouble codes by status (service 18)")]
    Dtc {
        #[arg(long, default_value = "00", value_parser = parse_byte, help = "status in hex, 00 is every code")]
        status: u8,
        #[arg(long, default_value = "FF00", value_parser = parse_group, help = "group of codes in hex, FF00 is all")]
        group: u16,
    },
    #[command(
        name = "pulse-test",
        about = "drive the fast init pulse and the 5 baud address on a K-line cable and report how long the break line was held, as seen from this computer. No ECU is needed"
    )]
    PulseTest {
        #[arg(
            long,
            default_value_t = 5,
            help = "how many times to repeat each pattern"
        )]
        rounds: u32,
    },
}

fn parse_byte(s: &str) -> Result<u8, String> {
    let t = s.trim_start_matches("0x").trim_start_matches("0X");
    if t.len() > 2 {
        return Err(format!("{s:?} is not a hex byte"));
    }
    u8::from_str_radix(t, 16).map_err(|_| format!("{s:?} is not a hex byte"))
}

fn parse_group(s: &str) -> Result<u16, String> {
    let t = s.trim_start_matches("0x").trim_start_matches("0X");
    if t.len() > 4 {
        return Err(format!("{s:?} is not a 2 byte hex group such as FF00"));
    }
    u16::from_str_radix(t, 16).map_err(|_| format!("{s:?} is not a 2 byte hex group such as FF00"))
}

pub enum KwpCarrier {
    Elm(Box<dyn Link>),
    Kline(Box<dyn KLine>),
    J2534(Box<crate::j2534_cmd::Opened>),
    Xtool(Box<crate::xtool_cmd::Opened>),
}

pub struct KwpReport {
    pub result: Result<bool, String>,
    pub log: Vec<String>,
    pub notes: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn value_text(value: &[u8]) -> String {
    let printable = !value.is_empty()
        && value
            .iter()
            .all(|b| b.is_ascii_graphic() || *b == b' ' || *b == 0);
    if printable {
        let text: String = value
            .iter()
            .filter(|b| **b != 0)
            .map(|&b| b as char)
            .collect();
        return format!("{:?} ({})", text.trim_end(), hex(value));
    }
    if value.is_empty() {
        return "(no data)".into();
    }
    hex(value)
}

fn pulse_notes(pulses: &[PulsePattern], verbose: bool) -> Vec<String> {
    let mut notes = Vec::new();
    for p in pulses {
        notes.push(format!("break timing, {}", p.summary()));
        if verbose {
            notes.extend(p.rows().into_iter().map(|r| format!("  {r}")));
        }
    }
    notes
}

pub fn run_kwp(
    carrier: KwpCarrier,
    args: &KwpArgs,
    elm_timeouts: elm::Timeouts,
    verbose: bool,
    out: &mut Out,
) -> KwpReport {
    if let KwpCommand::PulseTest { rounds } = &args.command {
        return match carrier {
            KwpCarrier::Kline(line) => pulse_test(line, *rounds, out),
            KwpCarrier::Elm(_) => KwpReport {
                result: Err("pulse-test drives the break line of a dumb K-line cable; an ELM327 makes the init pulses itself. Use --link kline:/dev/ttyUSB0".into()),
                log: Vec::new(),
                notes: Vec::new(),
            },
            KwpCarrier::J2534(_) => KwpReport {
                result: Err("pulse-test drives the break line of a dumb K-line cable; a J2534 device makes the init pulses itself. Use --link kline:/dev/ttyUSB0".into()),
                log: Vec::new(),
                notes: Vec::new(),
            },
            KwpCarrier::Xtool(_) => KwpReport {
                result: Err("pulse-test drives the break line of a dumb K-line cable; the XTOOL VCI makes the init pulses itself. Use --link kline:/dev/ttyUSB0".into()),
                log: Vec::new(),
                notes: Vec::new(),
            },
        };
    }
    match carrier {
        KwpCarrier::Xtool(opened) => {
            crate::xtool_cmd::describe(&opened, out);
            let mut k = match crate::xtool_cmd::kwp(&opened, args) {
                Ok(k) => k,
                Err(e) => {
                    return KwpReport {
                        result: Err(init_hint(e, args)),
                        log: crate::xtool_cmd::log(&opened),
                        notes: Vec::new(),
                    };
                }
            };
            say!(
                out,
                "init: {} by the VCI to {:02X}, key bytes {}",
                k.init(),
                match args.init {
                    InitArg::Fast => args.ecu,
                    InitArg::FiveBaud => args.init_address,
                },
                k.keys().describe()
            );
            let mut notes = Vec::new();
            if !k.keys().is_kwp2000() {
                notes.push(format!(
                    "key byte 2 is {:02X}, not 8F: this ECU may not speak KWP2000",
                    k.keys().kb2
                ));
            }
            let result = commands(&mut k, &args.command, out);
            let mut log = exchange_log(k.log());
            if verbose {
                log.extend(crate::xtool_cmd::log(&opened));
            }
            KwpReport { result, log, notes }
        }
        KwpCarrier::J2534(opened) => {
            crate::j2534_cmd::describe(&opened, out);
            let mut k = match crate::j2534_cmd::kwp(&opened, args) {
                Ok(k) => k,
                Err(e) => {
                    return KwpReport {
                        result: Err(init_hint(e, args)),
                        log: Vec::new(),
                        notes: Vec::new(),
                    };
                }
            };
            say!(
                out,
                "init: {} by the device to {:02X}, key bytes {}",
                k.init(),
                match args.init {
                    InitArg::Fast => args.ecu,
                    InitArg::FiveBaud => args.init_address,
                },
                k.keys().describe()
            );
            let mut notes = Vec::new();
            if !k.keys().is_kwp2000() {
                notes.push(format!(
                    "key byte 2 is {:02X}, not 8F: this ECU may not speak KWP2000",
                    k.keys().kb2
                ));
            }
            let result = commands(&mut k, &args.command, out);
            let log = exchange_log(k.log());
            KwpReport { result, log, notes }
        }
        KwpCarrier::Kline(line) => {
            say!(out, "link: {}", line.describe());
            let mut client = KwpClient::new(line, args.ecu);
            client.timing.p2_max = Duration::from_millis(args.p2_ms);
            if args.init == InitArg::FiveBaud {
                client.set_five_baud_address(Some(args.init_address));
            }
            let init = match args.init {
                InitArg::Fast => client.fast_init().cloned(),
                InitArg::FiveBaud => client.five_baud_init().cloned(),
            };
            let mut notes = pulse_notes(&client.line().timed_pulses(), verbose);
            let result = match init {
                Ok(conn) => {
                    say!(
                        out,
                        "init: {} to {:02X}, ECU {:02X} answered with key bytes {}",
                        args.init.elm(),
                        match args.init {
                            InitArg::Fast => args.ecu,
                            InitArg::FiveBaud => args.init_address,
                        },
                        conn.ecu,
                        conn.keys.describe()
                    );
                    if !conn.keys.is_kwp2000() {
                        notes.push(format!(
                            "key byte 2 is {:02X}, not 8F: this ECU may not speak KWP2000",
                            conn.keys.kb2
                        ));
                    }
                    client.set_target(conn.ecu);
                    let r = commands(&mut client, &args.command, out);
                    if client.connection().is_some() {
                        let _ = client.stop_communication();
                    }
                    r
                }
                Err(e) => Err(init_hint(e, args)),
            };
            let log = exchange_log(client.log());
            KwpReport { result, log, notes }
        }
        KwpCarrier::Elm(link) => {
            say!(out, "link: {}", link.describe());
            let mut elm = Elm::with_timeouts(link, elm_timeouts);
            let transcript = |elm: &Elm<Box<dyn Link>>| -> Vec<String> {
                elm.transcript()
                    .iter()
                    .map(|e| format!("> {}\n< {}", e.command, e.answer))
                    .collect()
            };
            if let Err(e) = elm.initialize() {
                return KwpReport {
                    result: Err(e.to_string()),
                    log: transcript(&elm),
                    notes: Vec::new(),
                };
            }
            let report = elm.adapter().cloned().expect("initialised");
            say!(out, "adapter: {}", report.title());
            let mut k = match ElmKwp::new(elm, args.ecu, args.init.elm(), args.init_address) {
                Ok(k) => k,
                Err(setup) => {
                    return KwpReport {
                        result: Err(setup.error.to_string()),
                        log: transcript(&setup.elm),
                        notes: setup.elm.notes().to_vec(),
                    };
                }
            };
            let protocol = k
                .elm()
                .protocol()
                .map(|p| p.to_string())
                .unwrap_or_default();
            say!(out, "protocol: {protocol}");
            match k.keywords() {
                Some(keys) => say!(
                    out,
                    "init: {} through the adapter, key bytes {}",
                    k.init(),
                    keys.describe()
                ),
                None => say!(
                    out,
                    "init: {} through the adapter, which did not show the key bytes (ATKW)",
                    k.init()
                ),
            }
            let result = commands(&mut k, &args.command, out);
            let _ = k.close();
            let mut elm = k.into_elm();
            let log = transcript(&elm);
            let notes = elm.notes().to_vec();
            let _ = elm.close();
            KwpReport { result, log, notes }
        }
    }
}

fn exchange_log(log: &[(Vec<u8>, Vec<Vec<u8>>)]) -> Vec<String> {
    log.iter()
        .map(|(req, answers)| {
            let mut s = format!("> {}", hex(req));
            for a in answers {
                s.push_str(&format!("\n< {}", hex(a)));
            }
            if answers.is_empty() {
                s.push_str("\n< nothing");
            }
            s
        })
        .collect()
}

fn init_hint(e: KwpError, args: &KwpArgs) -> String {
    let other = match args.init {
        InitArg::Fast => "5baud",
        InitArg::FiveBaud => "fast",
    };
    match e {
        KwpError::InitTimeout { .. } | KwpError::NoResponse { .. } => format!(
            "{e}. No ECU answered the {}: check the ignition is on, the cable reaches pin 7, and try --init {other}",
            args.init.elm()
        ),
        other_err => other_err.to_string(),
    }
}

fn commands<S: KwpService>(
    client: &mut S,
    command: &KwpCommand,
    out: &mut Out,
) -> Result<bool, String> {
    say!(out, "ECU: {:02X} ({})", client.ecu(), client.describe());
    let ok = match command {
        KwpCommand::EcuId { options } => {
            let mut ok = true;
            for &option in options {
                let name = ecu_id_name(option).unwrap_or("vehicle manufacturer specific");
                match client.read_ecu_identification(option) {
                    Ok(v) => say!(out, "1A {option:02X} {name}: {}", value_text(&v)),
                    Err(e) => {
                        ok = false;
                        say!(out, "1A {option:02X} {name}: error: {e}");
                    }
                }
            }
            ok
        }
        KwpCommand::LocalId { ids } => {
            let mut ok = true;
            for &id in ids {
                match client.read_local_identifier(id) {
                    Ok(v) => say!(out, "21 {id:02X}: {}", hex(&v)),
                    Err(e) => {
                        ok = false;
                        say!(out, "21 {id:02X}: error: {e}");
                    }
                }
            }
            say!(
                out,
                "local identifiers are maker specific; the bytes are shown as the ECU sent them"
            );
            ok
        }
        KwpCommand::Dtc { status, group } => {
            let dtcs = client
                .read_dtcs_by_status(*status, *group)
                .map_err(|e| e.to_string())?;
            say!(
                out,
                "DTCs for status {status:02X} in group {group:04X} ({}):",
                dtcs.len()
            );
            if dtcs.is_empty() {
                say!(out, "  none");
            }
            for d in &dtcs {
                say!(out, "  {} status {}", d.code, d.status_text());
                say!(out, "    {}", obd::dtc_meaning(d.code).text());
            }
            say!(
                out,
                "descriptions: our own wording for the generic codes; make text from the loaded pack when set; maker codes show their range only, and the status byte layout is maker specific on KWP2000"
            );
            true
        }
        KwpCommand::PulseTest { .. } => unreachable!("handled before the init"),
    };
    if client.pending_seen() > 0 {
        say!(
            out,
            "note: the ECU answered NRC 78 (response pending) {} time{} before the data",
            client.pending_seen(),
            if client.pending_seen() == 1 { "" } else { "s" }
        );
    }
    Ok(ok)
}

fn pulse_test(mut line: Box<dyn KLine>, rounds: u32, out: &mut Out) -> KwpReport {
    say!(out, "link: {}", line.describe());
    let it = InitTiming::default();
    let mut log = Vec::new();
    let mut patterns: Vec<PulsePattern> = Vec::new();
    for round in 0..rounds.max(1) {
        let r = line
            .wake_up(it.tini_l, it.t_wup)
            .and_then(|_| line.send_5baud(OBD_FUNCTIONAL_ADDRESS));
        if let Err(e) = r {
            return KwpReport {
                result: Err(format!("round {}: {e}", round + 1)),
                log,
                notes: Vec::new(),
            };
        }
        std::thread::sleep(it.w5_min);
    }
    patterns.extend(line.timed_pulses());
    if patterns.is_empty() {
        return KwpReport {
            result: Err(format!(
                "{} does not time its break line; pulse-test needs a K-line cable (--link kline:/dev/ttyUSB0)",
                line.describe()
            )),
            log,
            notes: Vec::new(),
        };
    }
    for name in ["fast init wake up", "5 baud address"] {
        let of: Vec<&PulsePattern> = patterns.iter().filter(|p| p.name == name).collect();
        let Some(worst) = of.iter().max_by_key(|p| p.worst_error()) else {
            continue;
        };
        let slowest = of
            .iter()
            .map(|p| p.slowest_call())
            .max()
            .unwrap_or_default();
        say!(
            out,
            "{name}: {} rounds, worst level off by {:.1} ms, slowest break call {:.1} ms",
            of.len(),
            worst.worst_error().as_secs_f64() * 1000.0,
            slowest.as_secs_f64() * 1000.0
        );
        for row in worst.rows() {
            say!(out, "  {row}");
        }
        for p in &of {
            log.push(p.summary());
        }
    }
    let ok = patterns.iter().all(|p| {
        let limit = if p.name == "5 baud address" {
            Duration::from_millis(10)
        } else {
            Duration::from_millis(2)
        };
        p.worst_error() <= limit
    });
    say!(
        out,
        "verdict: {}",
        if ok {
            "the host held every level within 2 ms (fast init) and 10 ms (5 baud) of the target"
        } else {
            "the host missed the target times; the init may fail on this computer or cable"
        }
    );
    say!(
        out,
        "note: these times are measured on this computer around the break calls. What the USB serial chip puts on the wire needs a scope or logic analyser on the K-line"
    );
    KwpReport {
        result: Ok(ok),
        log,
        notes: Vec::new(),
    }
}
