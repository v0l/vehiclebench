use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use elm::{AdapterReport, ElmError, ObdReads, Verdict};
use elm_sim::{BUS_NAMES, PROFILE_NAMES};
use isotp::IsoTpConfig;
use obd::{Dtc, Range, dtc_meaning, pid_info};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::session::{Conn, Port, establish, is_simulated, pace, parse_link};

pub const PACE: Duration = Duration::from_millis(60);
pub const MAX_SAMPLES: u32 = 10;
pub const MAX_PIDS: usize = 8;
pub const MIN_INTERVAL_MS: u64 = 100;
pub const MAX_INTERVAL_MS: u64 = 2000;

pub const DTC_SOURCE: &str = "vehiclebench generic code table (data/dtc/generic.vldb): code numbers follow SAE J2012, the wording is our own";
pub const DTC_LICENCE: &str = "GPL-3.0-or-later, shipped with vehiclebench; maker text appears only when the user imported a make pack";

pub struct Out {
    pub summary: String,
    pub data: Value,
}

#[derive(Debug)]
pub enum Fail {
    BadArgs(String),
    Refused(String),
    Busy,
    Failed(String),
}

impl Fail {
    pub fn message(&self) -> String {
        match self {
            Fail::BadArgs(m) | Fail::Refused(m) | Fail::Failed(m) => m.clone(),
            Fail::Busy => {
                "busy: another request is running on the adapter, try again when it has finished"
                    .into()
            }
        }
    }
}

type Done = Result<Out, Fail>;

fn out(summary: impl Into<String>, data: Value) -> Done {
    Ok(Out {
        summary: summary.into(),
        data,
    })
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectArgs {
    #[schemars(
        description = "Where the adapter is: sim[:PROFILE[:BUS]], sim-net:NETWORK[:PROFILE], replay:FILE, tcp:HOST[:PORT] (Wi-Fi), serial:PATH[@BAUD] (USB or Bluetooth bound to a serial port). Take the forms from list_adapters."
    )]
    pub link: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveArgs {
    #[schemars(
        description = "Service 01 PIDs to read, each a two digit hex PID such as 0C or a name such as Engine speed. At most 8."
    )]
    pub pids: Vec<String>,
    #[schemars(description = "Rounds to read, 1 to 10. Default 1.")]
    pub samples: Option<u32>,
    #[schemars(description = "Pause between rounds in milliseconds, 100 to 2000. Default 500.")]
    pub interval_ms: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModulesArgs {
    #[schemars(description = "Skip the 29 bit sweep of 18DA00F1 to 18DAFFF1. Default false.")]
    pub skip_sweep_29: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatteryArgs {
    #[schemars(description = "A shipped vehicle profile id: kia-egmp or vw-meb.")]
    pub car: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecodeDtcArgs {
    #[schemars(description = "A trouble code such as P0301.")]
    pub code: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchDtcArgs {
    #[schemars(description = "Words to look for in the code or its description, such as misfire.")]
    pub query: String,
    #[schemars(description = "Most results, 1 to 50. Default 10.")]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplayArgs {
    #[schemars(
        description = "Path of a recorded session log (made by record_stop or vehiclebench --record). It is played back with no car and no connection."
    )]
    pub path: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordStopArgs {
    #[schemars(
        description = "Optional path of a new .log file to save the recorded lines to, with VIN and serial numbers scrubbed. An existing file is never replaced."
    )]
    pub path: Option<String>,
}

pub struct Tool {
    pub name: &'static str,
    pub about: &'static str,
    pub schema: fn() -> std::sync::Arc<serde_json::Map<String, Value>>,
}

fn schema<T: JsonSchema + std::any::Any>() -> std::sync::Arc<serde_json::Map<String, Value>> {
    rmcp::handler::server::common::schema_for_type::<T>()
}

pub const TOOLS: &[Tool] = &[
    Tool {
        name: "list_adapters",
        about: "List the serial ports, Bluetooth serial ports, SocketCAN interfaces, J2534 devices, gs_usb boards and simulators found on this machine, with the link text to pass to connect. Does not connect or send anything.",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "connect",
        about: "Open the adapter and find the vehicle protocol. One connection per server: it is refused while connected. Call disconnect first to change link.",
        schema: schema::<ConnectArgs>,
    },
    Tool {
        name: "disconnect",
        about: "Close the connection and release the adapter.",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "adapter_info",
        about: "The adapter chip, firmware, voltage, the clone verdict and each check behind it.",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "scan",
        about: "The protocol, the control units that answer on it and the service 01 PIDs they support.",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "read_vin",
        about: "Read the VIN (mode 09 PID 02).",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "read_dtc",
        about: "Read stored (mode 03), pending (mode 07) and permanent (mode 0A) trouble codes per control unit, with the meaning, source and licence of each. Never clears anything.",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "freeze_frame",
        about: "Each stored code with the freeze frame it stored (mode 02).",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "readiness",
        about: "The warning lamp, the stored code count and each readiness monitor complete or not, since codes were cleared and this drive cycle.",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "live_data",
        about: "Read named service 01 PIDs for a few rounds, paced. At most 8 PIDs and 10 rounds, never a stream.",
        schema: schema::<LiveArgs>,
    },
    Tool {
        name: "modules",
        about: "The standard sweep of every control unit on the vehicle with identity and fault count. Read only requests.",
        schema: schema::<ModulesArgs>,
    },
    Tool {
        name: "battery",
        about: "The EV battery summary (charge, health, cells, temperatures) from a shipped vehicle profile over UDS. Read only.",
        schema: schema::<BatteryArgs>,
    },
    Tool {
        name: "decode_dtc",
        about: "Explain a trouble code from the data register, with the source and licence of the text. Works without a connection.",
        schema: schema::<DecodeDtcArgs>,
    },
    Tool {
        name: "search_dtc",
        about: "Find generic trouble codes by words in their description, with source and licence. Works without a connection.",
        schema: schema::<SearchDtcArgs>,
    },
    Tool {
        name: "replay_session",
        about: "Play a recorded session file through scan, read_vin and read_dtc with no car and no connection, so an agent can test.",
        schema: schema::<ReplayArgs>,
    },
    Tool {
        name: "record_start",
        about: "Start keeping the lines sent to and read from the adapter on the current connection.",
        schema: schema::<NoArgs>,
    },
    Tool {
        name: "record_stop",
        about: "Stop recording and return the recorded lines, optionally saving them to a new .log file with VIN and serial numbers scrubbed.",
        schema: schema::<RecordStopArgs>,
    },
];

pub const INSTRUCTIONS: &str = "vehiclebench reads a vehicle through a diagnostic adapter. Every tool is read only: writes are off, so there is no tool to clear codes, run a routine, write by identifier, code, adapt or flash. Start with list_adapters, then connect, then scan, read_dtc and live_data. One connection at a time, requests are paced one by one, and the first sign of trouble on the link closes the connection. Use connect with link sim to try everything with no car.";

pub struct Core {
    sim_only: bool,
    state: Mutex<Option<Conn>>,
}

fn parse<T: for<'de> Deserialize<'de>>(args: &Value) -> Result<T, Fail> {
    let args = if args.is_null() {
        json!({})
    } else {
        args.clone()
    };
    serde_json::from_value(args).map_err(|e| Fail::BadArgs(format!("bad arguments: {e}")))
}

fn trouble(e: &ElmError) -> bool {
    match e {
        ElmError::Link { .. }
        | ElmError::Timeout { .. }
        | ElmError::Unrecognised { .. }
        | ElmError::NoVehicle { .. }
        | ElmError::Carrier { .. } => true,
        ElmError::Adapter { fault, .. } => {
            fault.is_bus_fault() && !matches!(fault, elm::Fault::NoData)
        }
        _ => false,
    }
}

fn dtc_json(code: Dtc) -> Value {
    let m = dtc_meaning(code);
    let range = match m.range {
        Range::Standard => "standard",
        Range::Maker => "maker",
        Range::Reserved => "reserved",
    };
    let from_maker = m.maker_text.is_some();
    json!({
        "code": code.to_string(),
        "system": m.system,
        "range": range,
        "meaning": m.text(),
        "source": if from_maker { "maker pack imported by the user" } else { DTC_SOURCE },
        "licence": DTC_LICENCE,
    })
}

fn groups(list: &[elm::EcuDtcs]) -> Value {
    Value::Array(
        list.iter()
            .filter(|g| !g.codes.is_empty())
            .map(|g| {
                json!({
                    "ecu": g.ecu.to_string(),
                    "codes": g.codes.iter().map(|c| dtc_json(*c)).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

fn count(list: &[elm::EcuDtcs]) -> usize {
    list.iter().map(|g| g.codes.len()).sum()
}

fn report_json(r: &AdapterReport) -> Value {
    let verdict = match r.verdict() {
        Verdict::Stn => "stn",
        Verdict::LooksGenuine => "looks_genuine",
        Verdict::LikelyClone { .. } => "likely_clone",
        Verdict::PassThru => "pass_thru",
        Verdict::Vci => "vci",
    };
    json!({
        "title": r.title(),
        "id_string": r.id_string,
        "description": r.description,
        "maker": r.maker,
        "voltage": r.voltage,
        "verdict": verdict,
        "verdict_text": r.verdict_message(),
        "checks": r.checks.iter().map(|c| json!({
            "name": c.name,
            "result": c.result.to_string(),
            "detail": c.detail,
        })).collect::<Vec<_>>(),
    })
}

fn resolve_pid(text: &str) -> Result<u8, Fail> {
    let t = text.trim();
    let hex = t.trim_start_matches("0x").trim_start_matches("0X");
    if hex.len() <= 2
        && let Ok(v) = u8::from_str_radix(hex, 16)
    {
        return Ok(v);
    }
    let want = t.to_ascii_lowercase();
    let hits: Vec<u8> = obd::PIDS
        .iter()
        .filter(|p| p.name.to_ascii_lowercase() == want)
        .map(|p| p.pid)
        .collect();
    let hits = if hits.is_empty() {
        obd::PIDS
            .iter()
            .filter(|p| p.name.to_ascii_lowercase().contains(&want))
            .map(|p| p.pid)
            .collect()
    } else {
        hits
    };
    match hits.as_slice() {
        [one] => Ok(*one),
        [] => Err(Fail::BadArgs(format!(
            "{text:?} is neither a hex PID nor a known PID name"
        ))),
        many => Err(Fail::BadArgs(format!(
            "{text:?} matches {} PIDs, use a hex PID: {}",
            many.len(),
            many.iter()
                .map(|p| format!("{p:02X}"))
                .collect::<Vec<_>>()
                .join(" ")
        ))),
    }
}

fn number(v: f64) -> Value {
    json!((v * 1000.0).round() / 1000.0)
}

fn reading_json(r: &obd::Reading) -> Value {
    json!({"pid": format!("{:02X}", r.pid), "name": r.name, "value": number(r.value), "unit": r.unit})
}

fn monitors_json(list: &[obd::Monitor]) -> Value {
    Value::Array(
        list.iter()
            .map(|m| json!({"monitor": m.id.name(), "supported": m.supported, "complete": m.complete}))
            .collect(),
    )
}

impl Core {
    pub fn new(sim_only: bool) -> Self {
        Core {
            sim_only,
            state: Mutex::new(None),
        }
    }

    pub fn sim_only(&self) -> bool {
        self.sim_only
    }

    pub fn call(&self, name: &str, args: &Value) -> Done {
        if !TOOLS.iter().any(|t| t.name == name) {
            return Err(Fail::BadArgs(format!("no tool named {name}")));
        }
        match name {
            "decode_dtc" => return self.decode_dtc(parse(args)?),
            "search_dtc" => return self.search_dtc(parse(args)?),
            "list_adapters" => {
                let _: NoArgs = parse(args)?;
                return self.list_adapters();
            }
            "replay_session" => return self.replay(parse(args)?),
            _ => {}
        }
        let mut guard = match self.state.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return Err(Fail::Busy),
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
        };
        match name {
            "connect" => self.connect(&mut guard, parse(args)?),
            "disconnect" => {
                let _: NoArgs = parse(args)?;
                Self::disconnect(&mut guard)
            }
            "record_start" => {
                let _: NoArgs = parse(args)?;
                Self::record_start(&mut guard)
            }
            "record_stop" => Self::record_stop(&mut guard, parse(args)?),
            _ => {
                let result = Self::on_adapter(&mut guard, name, args);
                if let Err(Fail::Failed(m)) = &result
                    && m.starts_with("link trouble")
                    && let Some(conn) = guard.take()
                {
                    conn.close();
                }
                result
            }
        }
    }

    fn connect(&self, slot: &mut Option<Conn>, args: ConnectArgs) -> Done {
        if let Some(c) = slot {
            return Err(Fail::Refused(format!(
                "already connected to {}; call disconnect first",
                c.link
            )));
        }
        let spec = parse_link(&args.link).map_err(Fail::BadArgs)?;
        if self.sim_only && !is_simulated(&spec) {
            return Err(Fail::Refused(format!(
                "this server runs with --sim and only opens simulated links (sim, sim-net, replay, xtool:sim, doip:sim, j2534:sim), not {}",
                args.link.trim()
            )));
        }
        match establish(&args.link) {
            Ok((conn, protocol)) => {
                let link = conn.link.clone();
                let adapter = conn
                    .report()
                    .map(|r| r.title())
                    .unwrap_or_else(|| "adapter".into());
                *slot = Some(conn);
                out(
                    format!("connected to {adapter} on {link}, protocol {protocol}"),
                    json!({"link": link, "adapter": adapter, "protocol": protocol}),
                )
            }
            Err((e, _)) => Err(Fail::Failed(format!("could not connect: {e}"))),
        }
    }

    fn disconnect(slot: &mut Option<Conn>) -> Done {
        match slot.take() {
            Some(conn) => {
                let link = conn.link.clone();
                let notes = conn.close();
                out(
                    format!("disconnected from {link}"),
                    json!({"link": link, "notes": notes}),
                )
            }
            None => Err(Fail::Refused("not connected".into())),
        }
    }

    fn record_start(slot: &mut Option<Conn>) -> Done {
        let conn = slot
            .as_mut()
            .ok_or_else(|| Fail::Refused("not connected: call connect first".into()))?;
        if !conn.can_record() {
            return Err(Fail::Refused(
                "this link keeps no line log, so it cannot be recorded".into(),
            ));
        }
        let at = conn.recorded().len();
        conn.mark = Some(at);
        out(
            "recording started",
            json!({"recording": true, "from_line": at}),
        )
    }

    fn record_stop(slot: &mut Option<Conn>, args: RecordStopArgs) -> Done {
        let conn = slot
            .as_mut()
            .ok_or_else(|| Fail::Refused("not connected: call connect first".into()))?;
        let from = conn
            .mark
            .take()
            .ok_or_else(|| Fail::Refused("not recording: call record_start first".into()))?;
        let all = conn.recorded();
        let mut lines: Vec<String> = all.iter().take(conn.handshake).cloned().collect();
        lines.extend(all.into_iter().skip(from.max(conn.handshake)));
        let mut saved = Value::Null;
        if let Some(path) = args.path {
            let p = std::path::Path::new(&path);
            if p.extension().and_then(|e| e.to_str()) != Some("log") {
                return Err(Fail::BadArgs("the path must end in .log".into()));
            }
            if p.exists() {
                return Err(Fail::Refused(format!(
                    "{path} already exists, pick a new name"
                )));
            }
            std::fs::write(p, link::log_text(&lines, true))
                .map_err(|e| Fail::Failed(format!("could not write {path}: {e}")))?;
            saved = json!(path);
        }
        out(
            format!("recorded {} lines", lines.len()),
            json!({"recording": false, "line_count": lines.len(), "lines": link::scrub_lines(&lines), "saved": saved}),
        )
    }

    fn on_adapter(slot: &mut Option<Conn>, name: &str, args: &Value) -> Done {
        let conn = slot
            .as_mut()
            .ok_or_else(|| Fail::Refused("not connected: call connect first".into()))?;
        match name {
            "live_data" => {
                let a: LiveArgs = parse(args)?;
                Self::live(conn, a)
            }
            "battery" => {
                let a: BatteryArgs = parse(args)?;
                Self::battery(conn, a)
            }
            "modules" => {
                let a: ModulesArgs = parse(args)?;
                Self::modules(conn, a)
            }
            other => {
                let _: NoArgs = parse(args)?;
                pace(&mut conn.last, PACE);
                Self::simple(conn, other).map_err(|e| fail_of(&e))
            }
        }
    }

    fn simple(conn: &mut Conn, name: &str) -> Result<Out, ElmError> {
        let report = conn.report();
        let elm = conn
            .port
            .as_mut()
            .ok_or_else(|| ElmError::Usage("link trouble: no adapter".into()))?;
        match name {
            "adapter_info" => {
                let volts = elm.battery_volts().ok();
                let report = report
                    .ok_or_else(|| ElmError::Usage("the adapter has not been identified".into()))?;
                let mut data = report_json(&report);
                data["measured_volts"] = json!(volts);
                data["protocol"] = json!(elm.protocol());
                Ok(Out {
                    summary: format!("{}: {}", report.title(), report.verdict_message()),
                    data,
                })
            }
            "scan" => {
                let protocol = elm.protocol();
                let pids = elm.supported_pids()?;
                let found = elm.find_modules()?;
                let multi = match elm {
                    Port::Elm(e) => {
                        let c = e.check_multi_frame();
                        Some(json!({"result": c.result.to_string(), "detail": c.detail}))
                    }
                    _ => None,
                };
                let data = json!({
                    "protocol": protocol,
                    "modules": found.iter().map(|f| json!({
                        "ecu": f.ecu.to_string(),
                        "obd": f.obd,
                        "uds": f.uds,
                        "speaks": f.speaks(),
                    })).collect::<Vec<_>>(),
                    "supported_pids": pids.iter().map(|&pid| {
                        let info = pid_info(pid);
                        json!({
                            "pid": format!("{pid:02X}"),
                            "name": info.map(|i| i.name),
                            "unit": info.map(|i| i.unit),
                            "range_marker": pid % 0x20 == 0,
                        })
                    }).collect::<Vec<_>>(),
                    "multi_frame_check": multi,
                });
                Ok(Out {
                    summary: format!(
                        "{} control unit(s) on {}, {} supported PIDs",
                        found.len(),
                        protocol,
                        pids.len()
                    ),
                    data,
                })
            }
            "read_vin" => {
                let vin = elm.read_vin()?;
                Ok(Out {
                    summary: format!("VIN {vin}"),
                    data: json!({"vin": vin}),
                })
            }
            "read_dtc" => {
                let report = elm.read_dtcs()?;
                let permanent = elm.read_permanent_dtcs().unwrap_or_default();
                let (s, p, m) = (
                    count(&report.stored),
                    count(&report.pending),
                    count(&permanent),
                );
                Ok(Out {
                    summary: format!("{s} stored, {p} pending, {m} permanent codes"),
                    data: json!({
                        "stored": groups(&report.stored),
                        "pending": groups(&report.pending),
                        "permanent": groups(&permanent),
                    }),
                })
            }
            "freeze_frame" => {
                let stored = elm.read_dtcs()?.stored;
                let mut frames = Vec::new();
                for frame in 0..8u8 {
                    let got = elm.read_freeze_frames(frame)?;
                    if got.is_empty() {
                        break;
                    }
                    frames.extend(got);
                }
                let list: Vec<Value> = frames
                    .iter()
                    .map(|f| {
                        json!({
                            "ecu": f.ecu.to_string(),
                            "frame": f.frame,
                            "code": f.dtc.map(|d| d.to_string()),
                            "readings": f.readings.iter().map(reading_json).collect::<Vec<_>>(),
                            "unread_pids": f.unread.iter().map(|p| format!("{p:02X}")).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                Ok(Out {
                    summary: format!(
                        "{} stored codes, {} freeze frames",
                        count(&stored),
                        list.len()
                    ),
                    data: json!({"stored": groups(&stored), "frames": list}),
                })
            }
            "readiness" => {
                let list = elm.read_readiness()?;
                let ecus: Vec<Value> = list
                    .iter()
                    .map(|r| {
                        let supported = r.status.monitors.iter().filter(|m| m.supported).count();
                        json!({
                            "ecu": r.ecu.to_string(),
                            "ignition": r.status.ignition.name(),
                            "mil": r.status.mil,
                            "stored_codes": r.status.dtc_count,
                            "supported_monitors": supported,
                            "not_complete": r.status.not_complete(),
                            "since_cleared": monitors_json(&r.status.monitors),
                            "this_cycle": r.this_cycle.as_ref().map(|c| monitors_json(c)),
                        })
                    })
                    .collect();
                let mil = list.iter().any(|r| r.status.mil);
                Ok(Out {
                    summary: format!(
                        "{} control unit(s) report readiness, lamp {}",
                        list.len(),
                        if mil { "on" } else { "off" }
                    ),
                    data: json!({"ecus": ecus}),
                })
            }
            _ => Err(ElmError::Usage(format!("no tool named {name}"))),
        }
    }

    fn live(conn: &mut Conn, a: LiveArgs) -> Done {
        if a.pids.is_empty() {
            return Err(Fail::BadArgs("pids is empty".into()));
        }
        if a.pids.len() > MAX_PIDS {
            return Err(Fail::BadArgs(format!("at most {MAX_PIDS} PIDs per call")));
        }
        let samples = a.samples.unwrap_or(1);
        if !(1..=MAX_SAMPLES).contains(&samples) {
            return Err(Fail::BadArgs(format!("samples must be 1 to {MAX_SAMPLES}")));
        }
        let interval = a.interval_ms.unwrap_or(500);
        if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&interval) {
            return Err(Fail::BadArgs(format!(
                "interval_ms must be {MIN_INTERVAL_MS} to {MAX_INTERVAL_MS}"
            )));
        }
        let pids: Vec<u8> = a
            .pids
            .iter()
            .map(|p| resolve_pid(p))
            .collect::<Result<_, _>>()?;
        let mut rounds = Vec::new();
        let mut errors = Vec::new();
        for round in 0..samples {
            if round > 0 {
                std::thread::sleep(Duration::from_millis(interval));
            }
            let mut readings = Vec::new();
            for &pid in &pids {
                pace(&mut conn.last, PACE);
                let elm = conn
                    .port
                    .as_mut()
                    .ok_or_else(|| Fail::Failed("link trouble: no adapter".into()))?;
                match elm.read_pid(pid) {
                    Ok(r) => readings.push(reading_json(&r)),
                    Err(e) if trouble(&e) => return Err(fail_of(&e)),
                    Err(e) => {
                        errors.push(json!({"pid": format!("{pid:02X}"), "error": e.to_string()}))
                    }
                }
            }
            rounds.push(json!({"round": round + 1, "readings": readings}));
        }
        let last = rounds
            .last()
            .and_then(|r| r["readings"].as_array())
            .map(|r| {
                r.iter()
                    .map(|v| {
                        format!(
                            "{} {} {}",
                            v["name"].as_str().unwrap_or(""),
                            v["value"],
                            v["unit"].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        out(
            format!("{samples} round(s) of {} PID(s): {last}", pids.len()),
            json!({"rounds": rounds, "errors": errors}),
        )
    }

    fn modules(conn: &mut Conn, a: ModulesArgs) -> Done {
        let network = conn.network.clone();
        let port = conn
            .port
            .as_mut()
            .ok_or_else(|| Fail::Failed("link trouble: no adapter".into()))?;
        let vin = port.read_vin().ok();
        let profile = network
            .as_deref()
            .and_then(::modules::by_network)
            .or_else(|| vin.as_deref().and_then(::modules::by_vin));
        let options = ::modules::Options {
            sweep_29: !a.skip_sweep_29.unwrap_or(false),
            ..::modules::Options::default()
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let scan = match port {
            Port::Elm(elm) => {
                let mut probe = ::modules::ElmProbe::new(elm);
                ::modules::discover(&mut probe, profile.as_ref(), options, &cancel, &mut |_| {})
            }
            Port::Xtool(o) => {
                let mut probe = ::modules::CanProbe::new(o);
                ::modules::discover(&mut probe, profile.as_ref(), options, &cancel, &mut |_| {})
            }
            Port::J2534(o) => {
                let mut probe = ::modules::CanProbe::new(o);
                ::modules::discover(&mut probe, profile.as_ref(), options, &cancel, &mut |_| {})
            }
            Port::Doip(o) => {
                let mut probe = ::modules::CanProbe::new(o);
                ::modules::discover(&mut probe, profile.as_ref(), options, &cancel, &mut |_| {})
            }
            Port::Can(o) => {
                let mut probe = ::modules::CanProbe::new(o);
                ::modules::discover(&mut probe, profile.as_ref(), options, &cancel, &mut |_| {})
            }
        };
        let data: Value = serde_json::from_str(&::modules::json(&scan))
            .map_err(|e| Fail::Failed(e.to_string()))?;
        conn.last = Some(Instant::now());
        out(::modules::summary(&scan), data)
    }

    fn battery(conn: &mut Conn, a: BatteryArgs) -> Done {
        let profile = battery::by_id(&a.car).ok_or_else(|| {
            let ids: Vec<String> = battery::shipped()
                .into_iter()
                .map(|p| p.vehicle.id)
                .collect();
            Fail::BadArgs(format!(
                "no vehicle profile {:?}; the shipped ones are {}",
                a.car,
                ids.join(", ")
            ))
        })?;
        pace(&mut conn.last, PACE);
        let ecu = &profile.ecus[0];
        let config = IsoTpConfig::physical(ecu.request_id(), ecu.response_id());
        let snap = match conn.port.take() {
            Some(Port::Elm(elm)) => {
                let transport = match elm::ElmTransport::new(*elm, config) {
                    Ok(t) => t,
                    Err(setup) => {
                        conn.port = Some(Port::Elm(Box::new(setup.elm)));
                        return Err(Fail::Failed(format!("link trouble: {}", setup.error)));
                    }
                };
                let mut client = uds::UdsClient::with_timing(transport, uds::Timing::default());
                let snap = battery::poll(&mut client, &profile);
                match client.into_transport().into_obd_elm() {
                    Ok(elm) => conn.port = Some(Port::Elm(Box::new(elm))),
                    Err(setup) => {
                        conn.port = Some(Port::Elm(Box::new(setup.elm)));
                        return Err(Fail::Failed(format!("link trouble: {}", setup.error)));
                    }
                }
                snap
            }
            Some(Port::Xtool(mut obd)) => {
                let snap = Self::poll_over(&mut obd, ecu, &profile);
                conn.port = Some(Port::Xtool(obd));
                snap?
            }
            Some(Port::J2534(mut obd)) => {
                let snap = Self::poll_over(&mut obd, ecu, &profile);
                conn.port = Some(Port::J2534(obd));
                snap?
            }
            Some(Port::Doip(mut obd)) => {
                let snap = Self::poll_over(&mut obd, ecu, &profile);
                conn.port = Some(Port::Doip(obd));
                snap?
            }
            Some(Port::Can(mut obd)) => {
                let snap = Self::poll_over(&mut obd, ecu, &profile);
                conn.port = Some(Port::Can(obd));
                snap?
            }
            None => return Err(Fail::Failed("link trouble: no adapter".into())),
        };
        conn.last = Some(Instant::now());
        let s = snap.summary();
        let data = json!({
            "vehicle": profile.vehicle.name,
            "profile_source": profile.vehicle.source,
            "confirmed_on_a_car": profile.vehicle.confirmed,
            "summary": {
                "soc_display_percent": s.soc_display,
                "soc_real_percent": s.soc_real,
                "soh_percent": s.soh,
                "pack_voltage": s.pack_voltage,
                "pack_current": s.pack_current,
                "power_kw": s.power_kw,
                "cell_min": s.cell_min,
                "cell_max": s.cell_max,
                "cell_spread": s.cell_spread,
                "cell_count": s.cell_count,
                "temperatures": s.temperatures.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>(),
                "charged_kwh": s.charged_kwh,
                "discharged_kwh": s.discharged_kwh,
                "odometer_km": s.odometer_km,
            },
            "signals": snap.signals,
            "failures": snap.failures,
        });
        let text = match (s.soc_display, s.pack_voltage) {
            (Some(soc), Some(v)) => format!(
                "{}: charge {soc:.1} percent, pack {v:.1} V",
                profile.vehicle.name
            ),
            _ => format!(
                "{}: {} signals, {} failures",
                profile.vehicle.name,
                snap.signals.len(),
                snap.failures.len()
            ),
        };
        out(text, data)
    }

    fn poll_over<T: isotp::Retarget>(
        obd: &mut elm::CanObd<T>,
        ecu: &battery::Ecu,
        profile: &battery::Profile,
    ) -> Result<battery::Snapshot, Fail> {
        let (tx, rx) = (ecu.request_id(), ecu.response_id());
        let result = obd.with_target(tx, rx, |transport| {
            let mut client = uds::UdsClient::with_timing(transport, uds::Timing::default());
            battery::poll(&mut client, profile)
        });
        result.map_err(|e| Fail::Failed(format!("link trouble: {e}")))
    }

    fn decode_dtc(&self, a: DecodeDtcArgs) -> Done {
        let code = Dtc::parse(&a.code).ok_or_else(|| {
            Fail::BadArgs(format!("{:?} is not a trouble code such as P0301", a.code))
        })?;
        let data = dtc_json(code);
        out(
            format!("{code}: {}", data["meaning"].as_str().unwrap_or("")),
            data,
        )
    }

    fn search_dtc(&self, a: SearchDtcArgs) -> Done {
        let query = a.query.trim().to_ascii_lowercase();
        if query.is_empty() {
            return Err(Fail::BadArgs("query is empty".into()));
        }
        let limit = a.limit.unwrap_or(10);
        if !(1..=50).contains(&limit) {
            return Err(Fail::BadArgs("limit must be 1 to 50".into()));
        }
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut hits = Vec::new();
        let mut total = 0usize;
        for code in obd::generic_codes() {
            let m = dtc_meaning(code);
            let text = format!("{} {}", code, m.text()).to_ascii_lowercase();
            if words.iter().all(|w| text.contains(w)) {
                total += 1;
                if hits.len() < limit {
                    hits.push(dtc_json(code));
                }
            }
        }
        out(
            format!("{total} matching code(s), showing {}", hits.len()),
            json!({"total": total, "results": hits, "source": DTC_SOURCE, "licence": DTC_LICENCE}),
        )
    }

    fn replay(&self, a: ReplayArgs) -> Done {
        let (conn, protocol) = establish(&format!("replay:{}", a.path))
            .map_err(|(e, _)| Fail::Failed(format!("could not replay: {e}")))?;
        let mut conn = conn;
        let mut data = json!({"protocol": protocol});
        let mut notes = Vec::new();
        {
            let elm = conn.port.as_mut().expect("established");
            match elm.read_vin() {
                Ok(v) => data["vin"] = json!(v),
                Err(e) => notes.push(format!("read_vin: {e}")),
            }
            match elm.read_dtcs() {
                Ok(r) => {
                    data["stored"] = groups(&r.stored);
                    data["pending"] = groups(&r.pending);
                }
                Err(e) => notes.push(format!("read_dtc: {e}")),
            }
            match elm.supported_pids() {
                Ok(p) => {
                    data["supported_pids"] =
                        json!(p.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>())
                }
                Err(e) => notes.push(format!("scan: {e}")),
            }
        }
        if let Some(report) = conn.report() {
            data["adapter"] = json!(report.title());
        }
        notes.extend(conn.close());
        data["notes"] = json!(notes);
        out(
            format!(
                "replayed {}, protocol {protocol}",
                data["adapter"].as_str().unwrap_or("session")
            ),
            data,
        )
    }

    fn list_adapters(&self) -> Done {
        let mut entries: Vec<Value> = Vec::new();
        let mut add = |kind: &str, link: String, label: String| {
            entries.push(json!({"kind": kind, "link": link, "label": label}));
        };
        add(
            "simulator",
            "sim".into(),
            format!(
                "built in ELM327 simulator, profiles {}, buses {}",
                PROFILE_NAMES.join(" "),
                BUS_NAMES.join(" ")
            ),
        );
        for s in can_net_sim::shipped::SHIPPED {
            add(
                "simulator",
                format!("sim-net:{}", s.name),
                format!("simulated CAN network {}", s.name),
            );
        }
        add(
            "simulator",
            "xtool:sim".into(),
            "simulated XTOOL A30M on the petrol network".into(),
        );
        add(
            "simulator",
            "doip:sim".into(),
            "simulated DoIP gateway on the workshop network".into(),
        );
        if !self.sim_only {
            for p in serialport::available_ports().unwrap_or_default() {
                let kind = if p.port_name.contains("rfcomm") {
                    "bluetooth_serial"
                } else {
                    "serial"
                };
                add(kind, format!("serial:{}", p.port_name), p.port_name.clone());
            }
            add(
                "wifi",
                format!(
                    "tcp:{}:{}",
                    link::DEFAULT_WIFI_HOST,
                    link::DEFAULT_WIFI_PORT
                ),
                "default Wi-Fi ELM327 address, not probed".into(),
            );
            for d in j2534::discover().into_iter().filter(|d| d.name != "sim") {
                add("j2534", format!("j2534:{}", d.name), d.label());
            }
            #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
            for d in canif::list_gs_usb() {
                add("gs_usb", format!("gsusb:{}", d.serial), d.label());
            }
            #[cfg(target_os = "linux")]
            if let Ok(dir) = std::fs::read_dir("/sys/class/net") {
                for e in dir.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.starts_with("can") || n.starts_with("vcan") {
                        add("socketcan", format!("socketcan:{n}"), n);
                    }
                }
            }
        }
        for e in entries.iter_mut() {
            let link = e["link"].as_str().unwrap_or("");
            let usable = parse_link(link).is_ok_and(|s| !self.sim_only || is_simulated(&s));
            e["connect_supported"] = json!(usable);
        }
        out(
            format!("{} adapter option(s) found", entries.len()),
            json!({"adapters": entries, "sim_only": self.sim_only}),
        )
    }
}

fn fail_of(e: &ElmError) -> Fail {
    if trouble(e) {
        Fail::Failed(format!("link trouble, connection closed: {e}"))
    } else {
        Fail::Failed(e.to_string())
    }
}
