use std::time::Duration;

use clap::{Args, Subcommand};
use elm::{Elm, ElmTransport};
use isotp::{CanBus, CanChannel, CanId, IsoTpConfig, Transport};
use link::Link;
use uds::{
    DtcList, UdsClient, UdsDtc, UdsError, did_name, did_range, dtc_format_name, format_value,
    parse_did, session_name,
};

use crate::Out;

#[derive(Args, Clone, Debug)]
pub struct UdsArgs {
    #[arg(
        long,
        value_parser = parse_can_id,
        help = "CAN id the requests go to, default 7E0 (or 18DA10F1 on 29 bit CAN)"
    )]
    pub tx: Option<CanId>,
    #[arg(
        long,
        value_parser = parse_can_id,
        help = "CAN id the answers come from, default the OBD partner of --tx"
    )]
    pub rx: Option<CanId>,
    #[arg(
        long,
        default_value_t = 1000,
        help = "milliseconds to wait for an answer (P2)"
    )]
    pub p2_ms: u64,
    #[command(subcommand)]
    pub command: UdsCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum UdsCommand {
    #[command(about = "read data identifiers in hex, such as F190 (VIN) F187 F18C F195")]
    ReadDid {
        #[arg(required = true, value_parser = parse_did_arg)]
        dids: Vec<u16>,
    },
    #[command(about = "read trouble codes with their status bytes (service 19)")]
    Dtc {
        #[arg(long, default_value = "FF", value_parser = parse_byte, help = "status mask in hex")]
        mask: u8,
        #[arg(long, help = "list every DTC the ECU supports (19 0A)")]
        supported: bool,
        #[arg(long, value_parser = parse_uds_dtc, help = "snapshot records of one DTC, such as P0300-00")]
        snapshot: Option<UdsDtc>,
        #[arg(long, value_parser = parse_uds_dtc, help = "extended data records of one DTC, such as P0300-00")]
        extended: Option<UdsDtc>,
    },
    #[command(skip)]
    Battery { car: String },
    #[command(skip)]
    Ecu(Box<crate::ecu_cmd::EcuArgs>),
    #[command(about = "switch the diagnostic session: 1 default, 3 extended")]
    Session {
        #[arg(value_parser = parse_byte)]
        session: u8,
    },
    #[command(
        about = "clear trouble codes (service 14). A write: refused unless --confirm names this ECU (--tx)"
    )]
    Clear {
        #[arg(
            long,
            alias = "allow-ecu",
            value_parser = parse_can_id,
            help = "type the CAN id (--tx) of the ECU to clear, to confirm the write"
        )]
        confirm: Option<CanId>,
        #[arg(long, default_value = "FFFFFF", value_parser = parse_group, help = "DTC group, FFFFFF is all")]
        group: u32,
    },
}

#[derive(Args, Clone, Debug)]
pub struct BatteryArgs {
    #[arg(
        long,
        default_value = "kia-egmp",
        help = "vehicle profile: kia-egmp or vw-meb"
    )]
    pub car: String,
    #[arg(
        long,
        default_value_t = 1000,
        help = "milliseconds to wait for an answer (P2)"
    )]
    pub p2_ms: u64,
}

pub fn battery_uds_args(b: &BatteryArgs) -> Result<UdsArgs, String> {
    let profile = battery::by_id(&b.car).ok_or_else(|| {
        format!(
            "no vehicle profile {:?}; the shipped ones are kia-egmp and vw-meb",
            b.car
        )
    })?;
    let ecu = &profile.ecus[0];
    Ok(UdsArgs {
        tx: Some(ecu.request_id()),
        rx: Some(ecu.response_id()),
        p2_ms: b.p2_ms,
        command: UdsCommand::Battery { car: b.car.clone() },
    })
}

fn print_battery(profile: &battery::Profile, snap: &battery::Snapshot, out: &mut Out) {
    let s = snap.summary();
    let num = |v: Option<f64>, digits: usize, unit: &str| match v {
        Some(v) => format!("{v:.digits$} {unit}"),
        None => "not answered".to_string(),
    };
    say!(out, "vehicle: {}", profile.vehicle.name);
    if !profile.vehicle.confirmed {
        say!(out, "note: this profile has not been checked on a real car");
    }
    say!(
        out,
        "state of charge, displayed: {}",
        num(s.soc_display, 1, "%")
    );
    say!(
        out,
        "state of charge, real (BMS): {}",
        num(s.soc_real, 1, "%")
    );
    say!(out, "state of health: {}", num(s.soh, 1, "%"));
    say!(out, "pack voltage: {}", num(s.pack_voltage, 1, "V"));
    say!(out, "pack current: {}", num(s.pack_current, 1, "A"));
    say!(out, "pack power: {}", num(s.power_kw, 1, "kW"));
    say!(out, "cell voltage min: {}", num(s.cell_min, 3, "V"));
    say!(out, "cell voltage max: {}", num(s.cell_max, 3, "V"));
    say!(
        out,
        "cell spread: {}",
        num(s.cell_spread.map(|v| v * 1000.0), 0, "mV")
    );
    say!(out, "cells read: {}", s.cell_count);
    if s.temperatures.is_empty() {
        say!(out, "battery temperatures: not answered");
    } else {
        let list: Vec<String> = s
            .temperatures
            .iter()
            .map(|(_, v)| format!("{v:.1}"))
            .collect();
        say!(out, "battery temperatures (C): {}", list.join(" "));
    }
    say!(out, "energy charged: {}", num(s.charged_kwh, 1, "kWh"));
    say!(
        out,
        "energy discharged: {}",
        num(s.discharged_kwh, 1, "kWh")
    );
    say!(out, "odometer: {}", num(s.odometer_km, 0, "km"));
    for f in &snap.failures {
        say!(out, "problem: {f}");
    }
}

pub fn parse_can_id(s: &str) -> Result<CanId, String> {
    CanId::parse(s)
        .ok_or_else(|| format!("{s:?} is not an 11 bit (7E0) or 29 bit (18DA10F1) CAN id"))
}

fn parse_did_arg(s: &str) -> Result<u16, String> {
    parse_did(s).ok_or_else(|| format!("{s:?} is not a hex data identifier such as F190"))
}

fn parse_byte(s: &str) -> Result<u8, String> {
    let t = s.trim_start_matches("0x").trim_start_matches("0X");
    u8::from_str_radix(t, 16).map_err(|_| format!("{s:?} is not a hex byte"))
}

fn parse_group(s: &str) -> Result<u32, String> {
    let t = s.trim_start_matches("0x").trim_start_matches("0X");
    u32::from_str_radix(t, 16)
        .ok()
        .filter(|g| *g <= 0xFF_FFFF)
        .ok_or_else(|| format!("{s:?} is not a 3 byte hex group such as FFFFFF"))
}

fn parse_uds_dtc(s: &str) -> Result<UdsDtc, String> {
    let (code, ft) = s.split_once('-').unwrap_or((s, "00"));
    let dtc =
        obd::Dtc::parse(code).ok_or_else(|| format!("{code:?} is not a code such as P0300"))?;
    let ft = u8::from_str_radix(ft, 16).map_err(|_| format!("{ft:?} is not a hex failure type"))?;
    Ok(UdsDtc((u32::from(dtc.0) << 8) | u32::from(ft)))
}

pub fn config_for(args: &UdsArgs, twenty_nine: bool) -> IsoTpConfig {
    let mut config = if twenty_nine {
        IsoTpConfig::obd_29bit(0x10)
    } else {
        IsoTpConfig::obd_11bit(0)
    };
    if let Some(tx) = args.tx {
        let rx = args
            .rx
            .or_else(|| writes::response_id(tx))
            .unwrap_or(config.rx_id);
        let functional = config.functional_id;
        config = IsoTpConfig::physical(tx, rx);
        config.functional_id = functional;
    } else if let Some(rx) = args.rx {
        config.rx_id = rx;
    }
    config
}

pub enum UdsCarrier {
    Elm(Box<dyn Link>),
    Can(Box<dyn CanBus>),
    J2534(Box<crate::j2534_cmd::Opened>),
    Xtool(Box<crate::xtool_cmd::Opened>),
}

pub struct UdsReport {
    pub result: Result<bool, String>,
    pub log: Vec<String>,
    pub elm_transcript: Vec<String>,
}

fn uds_err(e: UdsError) -> String {
    e.to_string()
}

pub fn run_uds(
    carrier: UdsCarrier,
    args: &UdsArgs,
    elm_timeouts: elm::Timeouts,
    out: &mut Out,
) -> UdsReport {
    let timing = uds::Timing {
        p2: Duration::from_millis(args.p2_ms),
        ..uds::Timing::default()
    };
    match carrier {
        UdsCarrier::Elm(link) => {
            say!(out, "link: {}", link.describe());
            let mut elm = Elm::with_timeouts(link, elm_timeouts);
            let fail = |elm: &Elm<Box<dyn Link>>, e: String| UdsReport {
                result: Err(e),
                log: Vec::new(),
                elm_transcript: transcript(elm),
            };
            if let Err(e) = elm.initialize() {
                return fail(&elm, e.to_string());
            }
            let report = elm.adapter().cloned().expect("initialised");
            say!(out, "adapter: {}", report.title());
            let protocol = match elm.detect_protocol() {
                Ok(p) => p.clone(),
                Err(e) => return fail(&elm, e.to_string()),
            };
            say!(out, "protocol: {protocol}");
            let twenty_nine = elm.header_format() == elm::HeaderFormat::Can29;
            let config = config_for(args, twenty_nine);
            let transport = match ElmTransport::new(elm, config) {
                Ok(t) => t,
                Err(setup) => {
                    let msg = setup.error.to_string();
                    return fail(&setup.elm, msg);
                }
            };
            let mut client = UdsClient::with_timing(transport, timing);
            let result = commands(
                &mut client,
                &args.command,
                writes::adapter_battery::<Box<dyn Link>>,
                out,
            );
            let log = client.log().iter().map(|x| x.text()).collect();
            let mut elm = client.into_transport().into_elm();
            let elm_transcript = transcript(&elm);
            let _ = elm.close();
            UdsReport {
                result,
                log,
                elm_transcript,
            }
        }
        UdsCarrier::Can(bus) => {
            say!(out, "link: {}", bus.describe());
            let twenty_nine = args.tx.is_some_and(|t| t.is_extended());
            let config = config_for(args, twenty_nine);
            let mut client = UdsClient::with_timing(CanChannel::new(bus, config), timing);
            let result = commands(&mut client, &args.command, writes::ecu_battery, out);
            UdsReport {
                result,
                log: client.log().iter().map(|x| x.text()).collect(),
                elm_transcript: Vec::new(),
            }
        }
        UdsCarrier::Xtool(opened) => {
            crate::xtool_cmd::describe(&opened, out);
            let twenty_nine = args.tx.is_some_and(|t| t.is_extended());
            let config = config_for(args, twenty_nine);
            let channel = match crate::xtool_cmd::uds_channel(&opened, &config) {
                Ok(c) => c,
                Err(e) => {
                    return UdsReport {
                        result: Err(e.to_string()),
                        log: Vec::new(),
                        elm_transcript: crate::xtool_cmd::log(&opened),
                    };
                }
            };
            let mut client = UdsClient::with_timing(channel, timing);
            let result = commands(&mut client, &args.command, crate::xtool_cmd::battery, out);
            UdsReport {
                result,
                log: client.log().iter().map(|x| x.text()).collect(),
                elm_transcript: crate::xtool_cmd::log(&opened),
            }
        }
        UdsCarrier::J2534(opened) => {
            crate::j2534_cmd::describe(&opened, out);
            let twenty_nine = args.tx.is_some_and(|t| t.is_extended());
            let config = config_for(args, twenty_nine);
            let channel = match crate::j2534_cmd::uds_channel(&opened, &config) {
                Ok(c) => c,
                Err(e) => {
                    return UdsReport {
                        result: Err(e.to_string()),
                        log: Vec::new(),
                        elm_transcript: Vec::new(),
                    };
                }
            };
            let mut client = UdsClient::with_timing(channel, timing);
            let result = commands(&mut client, &args.command, crate::j2534_cmd::battery, out);
            UdsReport {
                result,
                log: client.log().iter().map(|x| x.text()).collect(),
                elm_transcript: Vec::new(),
            }
        }
    }
}

pub fn run_doip(opened: crate::doip_cmd::Opened, args: &UdsArgs, out: &mut Out) -> UdsReport {
    crate::doip_cmd::describe(&opened, out);
    let refused = |e: String| UdsReport {
        result: Err(e),
        log: Vec::new(),
        elm_transcript: Vec::new(),
    };
    if matches!(args.command, UdsCommand::Clear { .. } | UdsCommand::Ecu(_)) {
        return refused(crate::doip_cmd::READ_ONLY.into());
    }
    let target = match crate::doip_cmd::target(args) {
        Ok(t) => t,
        Err(e) => return refused(e),
    };
    let _sim = opened.sim;
    let mut channel = opened.channel;
    channel.set_target(target);
    let timing = uds::Timing {
        p2: Duration::from_millis(args.p2_ms),
        ..uds::Timing::default()
    };
    let mut client = UdsClient::with_timing(channel, timing);
    let result = commands(&mut client, &args.command, writes::ecu_battery, out);
    UdsReport {
        result,
        log: client.log().iter().map(|x| x.text()).collect(),
        elm_transcript: client.transport().log().to_vec(),
    }
}

fn transcript<L: Link>(elm: &Elm<L>) -> Vec<String> {
    elm.transcript()
        .iter()
        .map(|e| format!("> {}\n< {}", e.command, e.answer))
        .collect()
}

fn print_list(out: &mut Out, title: &str, list: &DtcList) {
    say!(out, "{title} ({}):", list.records.len());
    if list.records.is_empty() {
        say!(out, "  none");
    }
    for r in &list.records {
        say!(out, "  {} status {}", r.dtc, r.status);
        say!(out, "    {}", obd::dtc_meaning(r.dtc.code()).text());
    }
}

fn commands<T: Transport>(
    client: &mut UdsClient<T>,
    command: &UdsCommand,
    battery: writes::Battery<T>,
    out: &mut Out,
) -> Result<bool, String> {
    let ecu = client.target();
    say!(out, "ECU: {} ({})", ecu, client.transport().describe());
    match command {
        UdsCommand::ReadDid { dids } => {
            let mut ok = true;
            for &did in dids {
                let name = did_name(did).unwrap_or_else(|| did_range(did));
                match client.read_did(did) {
                    Ok(v) => say!(out, "{did:04X} {name}: {}", format_value(did, &v)),
                    Err(e) => {
                        ok = false;
                        say!(out, "{did:04X} {name}: error: {e}");
                    }
                }
            }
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
        UdsCommand::Dtc {
            mask,
            supported,
            snapshot,
            extended,
        } => {
            let count = client.dtc_count(*mask).map_err(uds_err)?;
            say!(
                out,
                "DTC count for status mask {mask:02X}: {} (availability mask {:02X}, format {})",
                count.count,
                count.availability_mask,
                dtc_format_name(count.format)
            );
            let list = client.dtcs_by_status(*mask).map_err(uds_err)?;
            print_list(out, &format!("DTCs matching status mask {mask:02X}"), &list);
            if *supported {
                let all = client.supported_dtcs().map_err(uds_err)?;
                print_list(out, "supported DTCs", &all);
            }
            if let Some(dtc) = snapshot {
                let r = client.snapshot(*dtc, 0xFF).map_err(uds_err)?;
                say!(out, "snapshot records of {} (status {}):", r.dtc, r.status);
                if r.records.is_empty() {
                    say!(out, "  none");
                }
                for (n, data) in &r.records {
                    say!(out, "  record {n:02X}: {}", hex(data));
                }
            }
            if let Some(dtc) = extended {
                let r = client.extended_data(*dtc, 0xFF).map_err(uds_err)?;
                say!(out, "extended data of {} (status {}):", r.dtc, r.status);
                if r.records.is_empty() {
                    say!(out, "  none");
                }
                for (n, data) in &r.records {
                    say!(out, "  record {n:02X}: {}", hex(data));
                }
            }
            say!(
                out,
                "descriptions: our own wording for the generic codes; make text from the loaded pack when set; the three bytes are the SAE J2012 code and a failure type"
            );
            Ok(true)
        }
        UdsCommand::Battery { car } => {
            let profile = battery::by_id(car).ok_or_else(|| format!("no profile {car:?}"))?;
            let snap = battery::poll(client, &profile);
            print_battery(&profile, &snap, out);
            Ok(snap.failures.is_empty())
        }
        UdsCommand::Session { session } => {
            let t = client.session_control(*session).map_err(uds_err)?;
            say!(
                out,
                "session {:02X} ({}) active, P2 {} ms, P2* {} ms",
                t.session,
                session_name(t.session),
                t.p2_ms,
                t.p2_star_ms
            );
            match client.read_did(uds::DID_ACTIVE_SESSION) {
                Ok(v) => say!(
                    out,
                    "F186 activeDiagnosticSession: {}",
                    format_value(uds::DID_ACTIVE_SESSION, &v)
                ),
                Err(e) => say!(out, "F186 activeDiagnosticSession: error: {e}"),
            }
            say!(
                out,
                "note: the ECU drops back to the default session after its S3 timeout when this command ends"
            );
            Ok(true)
        }
        UdsCommand::Clear { confirm, group } => {
            let function = writes::Function::UdsClear { group: *group };
            let mut target = writes::UdsTarget::new(client, battery);
            let report = crate::gated_write(&mut target, *confirm, &function, out)?;
            Ok(report.done())
        }
        UdsCommand::Ecu(args) => crate::ecu_cmd::run(client, args, battery, out),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}
