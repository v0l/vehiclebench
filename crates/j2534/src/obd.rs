use elm::{CanObd, CanObdTiming, ElmError, ObdReads, Protocol};
use isotp::CanId;

use crate::api::Device;
use crate::can::IsoTpChannel;

pub fn obd_protocol(extended: bool, baud: u32) -> Protocol {
    let number = match (extended, baud) {
        (false, 250_000) => 8,
        (true, 250_000) => 9,
        (false, _) => 6,
        (true, _) => 7,
    };
    let bits = if extended { 29 } else { 11 };
    Protocol {
        number,
        name: format!("ISO 15765-4 (CAN {bits}/{}) through J2534", baud / 1000),
        auto: true,
    }
}

fn channel(device: &Device, extended: bool, baud: u32) -> Result<IsoTpChannel, ElmError> {
    let (tx, rx, functional) = if extended {
        (
            CanId::extended(0x18DA_10F1),
            CanId::extended(0x18DA_F110),
            CanId::extended(0x18DB_33F1),
        )
    } else {
        (
            CanId::standard(0x7E0),
            CanId::standard(0x7E8),
            CanId::standard(0x7DF),
        )
    };
    IsoTpChannel::open(device, tx, rx, Some(functional), baud).map_err(|e| ElmError::Carrier {
        command: "PassThruConnect ISO15765".into(),
        reason: e.to_string(),
    })
}

pub fn open_obd(
    device: &Device,
    baud: u32,
    timing: CanObdTiming,
) -> Result<CanObd<IsoTpChannel>, ElmError> {
    let mut last = None;
    for extended in [false, true] {
        let ch = channel(device, extended, baud)?;
        let battery_device = device.clone();
        let mut obd = CanObd::new(ch, obd_protocol(extended, baud))
            .with_timing(timing)
            .with_battery(Box::new(move || {
                battery_device
                    .battery_millivolts()
                    .map(|mv| mv as f32 / 1000.0)
                    .map_err(|e| e.to_string())
            }));
        match obd.obd_request(&[0x01, 0x00]) {
            Ok(_) => return Ok(obd),
            Err(e) => last = Some(e),
        }
    }
    Err(match last {
        Some(ElmError::Adapter { fault, .. }) => ElmError::NoVehicle { fault },
        Some(e) => e,
        None => ElmError::Usage("no CAN id size to try".into()),
    })
}
