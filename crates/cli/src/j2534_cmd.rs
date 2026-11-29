use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Subcommand};
use elm::{CanObd, CanObdTiming, ElmError};
use j2534::{
    DEFAULT_CAN_BAUD, Device, DeviceEntry, IsoTpChannel, J2534Error, J2534Kwp, KLINE_BAUD,
    KlineInit, KlineOptions, discover, ffi,
};
use kwp::KwpError;
use writes::{Function, ObdCanTarget};

use crate::Out;
use crate::kwp_cmd::{InitArg, KwpArgs};

#[derive(Args, Clone, Debug)]
pub struct J2534Args {
    #[command(subcommand)]
    pub command: J2534Command,
}

#[derive(Subcommand, Clone, Debug)]
pub enum J2534Command {
    #[command(
        about = "list the installed J2534 devices (~/.passthru/*.json, /usr/share/passthru) and the built in simulator"
    )]
    List,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct J2534Spec {
    pub device: String,
    pub baud: Option<u32>,
    pub options: Option<String>,
}

impl J2534Spec {
    pub fn parse(rest: &str) -> Result<Self, String> {
        if rest.trim().is_empty() {
            return Err(
                "j2534 needs a device name or a library path, for example j2534:sim or j2534:/usr/lib/libop20pt32.so. `vehiclebench j2534 list` shows the installed devices".into(),
            );
        }
        let (rest, options) = match rest.split_once('?') {
            Some((r, o)) => (r, Some(o.to_string())),
            None => (rest, None),
        };
        let (device, baud) = match rest.rsplit_once('@') {
            Some((d, b)) => (
                d.to_string(),
                Some(
                    b.parse::<u32>()
                        .map_err(|_| format!("bad bit rate {b:?} in j2534:{rest}"))?,
                ),
            ),
            None => (rest.to_string(), None),
        };
        Ok(J2534Spec {
            device,
            baud,
            options,
        })
    }
}

pub struct Opened {
    pub device: Device,
    pub entry: DeviceEntry,
    pub baud: Option<u32>,
}

pub fn open(spec: &J2534Spec, sim_options: Option<String>) -> Result<Opened, J2534Error> {
    let entry = j2534::resolve(&spec.device)?;
    let lib = j2534::Library::load(&entry.library, entry.label())?;
    let options = spec.options.clone().or(sim_options);
    let device = if entry.name == j2534::SIM_NAME {
        lib.open(options.as_deref())?
    } else {
        lib.open(spec.options.as_deref())?
    };
    Ok(Opened {
        device,
        entry,
        baud: spec.baud,
    })
}

pub fn list() -> ExitCode {
    let devices = discover();
    if devices.is_empty() {
        println!(
            "no J2534 device installed. vehiclebench looks in {}, and /usr/share/passthru/0404/devices/*.toml",
            j2534::search_dirs()
                .iter()
                .map(|d| format!("{}/*.json", d.display()))
                .collect::<Vec<_>>()
                .join(", ")
        );
        return ExitCode::SUCCESS;
    }
    println!("J2534 devices ({}):", devices.len());
    for d in &devices {
        println!("  {}", d.label());
        println!("    library: {}", d.library.display());
        if !d.protocols.is_empty() {
            println!("    protocols: {}", d.protocols.join(", "));
        }
        println!("    from: {}", d.source);
        if let Some(p) = &d.problem {
            println!("    problem: {p}");
        }
    }
    println!(
        "use one with --link j2534:NAME, for example --link j2534:{}",
        devices[0].name
    );
    ExitCode::SUCCESS
}

pub fn describe(opened: &Opened, out: &mut Out) {
    say!(out, "link: J2534 {}", opened.entry.label());
    say!(out, "  library: {}", opened.entry.library.display());
    match opened.device.version() {
        Ok(v) => say!(
            out,
            "  firmware: {}, library version {}, API {}",
            v.firmware,
            v.dll,
            v.api
        ),
        Err(e) => say!(out, "  version: {e}"),
    }
    match opened.device.battery_millivolts() {
        Ok(mv) => say!(out, "  voltage: {:.1}V", mv as f32 / 1000.0),
        Err(e) => say!(out, "  voltage: {e}"),
    }
}

pub fn obd(
    opened: &Opened,
    timeout: Duration,
    out: &mut Out,
) -> Result<CanObd<IsoTpChannel>, ElmError> {
    let obd = j2534::open_obd(
        &opened.device,
        opened.baud.unwrap_or(DEFAULT_CAN_BAUD),
        CanObdTiming {
            first: timeout.min(Duration::from_millis(1500)),
            ..CanObdTiming::default()
        },
    )?;
    say!(out, "protocol: {}", obd.protocol());
    Ok(obd)
}

pub fn clear(
    obd: &mut CanObd<IsoTpChannel>,
    ecu: isotp::CanId,
    confirm: Option<isotp::CanId>,
    out: &mut Out,
) -> Result<writes::Report, ElmError> {
    let mut target = ObdCanTarget::new(obd, ecu).map_err(ElmError::Usage)?;
    crate::gated_write(&mut target, confirm, &Function::ObdClear, out).map_err(ElmError::Usage)
}

pub fn battery(client: &mut uds::UdsClient<IsoTpChannel>) -> Result<f32, String> {
    client
        .transport()
        .device()
        .battery_millivolts()
        .map(|mv| mv as f32 / 1000.0)
        .map_err(|e| e.to_string())
}

pub fn uds_channel(
    opened: &Opened,
    config: &isotp::IsoTpConfig,
) -> Result<IsoTpChannel, J2534Error> {
    IsoTpChannel::open(
        &opened.device,
        config.tx_id,
        config.rx_id,
        config.functional_id,
        opened.baud.unwrap_or(DEFAULT_CAN_BAUD),
    )
}

pub fn kwp(opened: &Opened, args: &KwpArgs) -> Result<J2534Kwp, KwpError> {
    let init = match args.init {
        InitArg::Fast => KlineInit::Fast,
        InitArg::FiveBaud => KlineInit::FiveBaud,
    };
    let protocol = match init {
        KlineInit::Fast => ffi::ISO14230,
        KlineInit::FiveBaud => ffi::ISO9141,
    };
    let options = KlineOptions {
        protocol,
        init,
        ecu: args.ecu,
        init_address: args.init_address,
        baud: opened.baud.unwrap_or(KLINE_BAUD),
        p2: Duration::from_millis(args.p2_ms),
        ..KlineOptions::default()
    };
    J2534Kwp::connect(&opened.device, options)
}
