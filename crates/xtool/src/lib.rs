mod can;
mod command;
mod frame;
mod kline;
mod vci;

pub use can::{
    CAN_SPEEDS, CanSetup, FLOW_CONTROL_BY_VCI, SharedVci, XtoolCan, XtoolChannel, channel,
    obd_config, open_obd, shared,
};
pub use command::{
    CommTimes, Command, FORBIDDEN, GROUP_BOX, GROUP_BUS, PROTOCOL_CAN, PROTOCOL_ISO9141,
    PROTOCOL_KWP2000, SEND_CONTROL, SETUP_DONE, TIMING_UNIT_MS, VOLTAGE_VOLTS_PER_BIT, batch,
    batch_raw, describe, firmware_text, pack_can, parse_batch, refuse_item, refuse_payload,
    unpack_can, voltage_item, voltage_volts,
};
pub use frame::{
    ANSWER_START, BadFrame, Deframer, Frame, FrameError, HEADER_LEN, HOST_START, Header,
    MAX_ANSWER, MAX_ANSWER_16K, NO_ACK_START, check_byte, decode, encode, encode_raw, frame_len,
    hex,
};
pub use kline::{FAST_INIT_FLAG, FIVE_BAUD_TIMEOUT, KlineInit, KlineOptions, XtoolKwp};
pub use vci::{
    ACK_MAX, FIRMWARE_TIMEOUT, LINK_TEST_TIMEOUT, LINK_TEST_TRIES, Vci, VciOptions, XtoolError,
};

pub const BLUETOOTH_NAME_PREFIX: &str = "A30M-";
pub const DEVICE_NAME: &str = "XTOOL A30M";

pub fn is_xtool_name(name: &str) -> bool {
    let model = name.split('-').next().unwrap_or_default();
    ["A30M", "A30D", "A30", "ZJD", "ZB"].contains(&model) && name.contains('-')
}

pub fn adapter_report(vci: &SharedVci) -> elm::AdapterReport {
    use elm::{Check, CheckResult};
    let mut v = vci.lock().unwrap_or_else(|e| e.into_inner());
    let firmware = v.firmware();
    let volts = v.voltage();
    let mut checks = vec![Check {
        name: "link test 60 C9",
        result: CheckResult::Pass,
        detail: "the VCI answered 00 00".into(),
    }];
    checks.push(match &firmware {
        Ok(f) => Check {
            name: "firmware 60 C0",
            result: CheckResult::Pass,
            detail: format!("version {f}"),
        },
        Err(e) => Check {
            name: "firmware 60 C0",
            result: CheckResult::Info,
            detail: e.to_string(),
        },
    });
    checks.push(match &volts {
        Ok(volts) => Check {
            name: "voltage 60 20",
            result: CheckResult::Info,
            detail: format!(
                "{volts:.2} V, {VOLTAGE_VOLTS_PER_BIT} V per bit, checked against a bench supply meter"
            ),
        },
        Err(e) => Check {
            name: "voltage 60 20",
            result: CheckResult::Info,
            detail: e.to_string(),
        },
    });
    checks.push(Check {
        name: "identity 60 C1",
        result: CheckResult::Info,
        detail: "not read: the serial number answer is obfuscated in XTOOL's app".into(),
    });
    let firmware = firmware.unwrap_or_default();
    let says = if firmware.is_empty() {
        format!("{DEVICE_NAME}, firmware version not read")
    } else {
        format!("{DEVICE_NAME} firmware {firmware}")
    };
    elm::AdapterReport {
        chip: elm::Chip::Vci {
            device: DEVICE_NAME.into(),
            firmware: firmware.clone(),
        },
        id_string: says,
        description: None,
        maker: Some("XTOOL".into()),
        voltage: volts.ok().map(|x| format!("{x:.1}V")),
        checks,
    }
}

pub fn connect(link: Box<dyn link::Link>, options: VciOptions) -> Result<SharedVci, XtoolError> {
    let mut vci = Vci::new(link, options);
    vci.link_test()?;
    Ok(shared(vci))
}
