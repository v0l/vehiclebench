use std::time::Duration;

use elm::{CanObd, ElmError};
use kwp::KwpError;
use writes::{Function, ObdCanTarget};
use xtool::{CanSetup, KlineInit, KlineOptions, XtoolChannel, XtoolKwp};

use crate::Out;
use crate::kwp_cmd::{InitArg, KwpArgs};

pub use linkopen::xtool::{DEFAULT_CAN_BITRATE, Opened, expected, network_name};

pub fn describe(opened: &Opened, out: &mut Out) {
    say!(
        out,
        "link: {}",
        opened
            .vci
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .describe()
    );
    let report = xtool::adapter_report(&opened.vci);
    crate::print_adapter(out, &report);
}

pub fn obd(
    opened: &Opened,
    timeout: Duration,
    out: &mut Out,
) -> Result<CanObd<XtoolChannel>, ElmError> {
    let obd = linkopen::xtool::open_obd(opened, timeout)?;
    say!(out, "protocol: {}", obd.protocol());
    Ok(obd)
}

pub fn clear(
    obd: &mut CanObd<XtoolChannel>,
    ecu: isotp::CanId,
    confirm: Option<isotp::CanId>,
    out: &mut Out,
) -> Result<writes::Report, ElmError> {
    let mut target = ObdCanTarget::new(obd, ecu).map_err(ElmError::Usage)?;
    crate::gated_write(&mut target, confirm, &Function::ObdClear, out).map_err(ElmError::Usage)
}

pub fn battery(client: &mut uds::UdsClient<XtoolChannel>) -> Result<f32, String> {
    client.transport_mut().bus_mut().voltage()
}

pub fn uds_channel(
    opened: &Opened,
    config: &isotp::IsoTpConfig,
) -> Result<XtoolChannel, xtool::XtoolError> {
    let setup = CanSetup {
        extended: config.tx_id.is_extended(),
        bitrate: opened.can_bitrate.unwrap_or(DEFAULT_CAN_BITRATE),
    };
    xtool::channel(&opened.vci, setup, config.clone())
}

pub fn kwp(opened: &Opened, args: &KwpArgs) -> Result<XtoolKwp, KwpError> {
    let init = match args.init {
        InitArg::Fast => KlineInit::Fast,
        InitArg::FiveBaud => KlineInit::FiveBaud,
    };
    XtoolKwp::connect(
        opened.vci.clone(),
        KlineOptions {
            init,
            ecu: args.ecu,
            init_address: args.init_address,
            p2: Duration::from_millis(args.p2_ms),
            ..KlineOptions::default()
        },
    )
}

pub fn log(opened: &Opened) -> Vec<String> {
    opened
        .vci
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .log()
        .to_vec()
}
