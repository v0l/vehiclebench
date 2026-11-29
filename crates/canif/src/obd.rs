use std::time::Duration;

use elm::{CanObd, CanObdTiming, ElmError, ObdReads, Protocol};
use isotp::{CanBus, CanChannel, IsoTpConfig};

pub type BoxedChannel = CanChannel<Box<dyn CanBus>>;

pub fn obd_protocol(extended: bool, bitrate: u32, through: &str) -> Protocol {
    let number = match (extended, bitrate) {
        (false, 250_000) => 8,
        (true, 250_000) => 9,
        (false, _) => 6,
        (true, _) => 7,
    };
    let bits = if extended { 29 } else { 11 };
    Protocol {
        number,
        name: format!(
            "ISO 15765-4 (CAN {bits}/{}) through {through}",
            bitrate / 1000
        ),
        auto: true,
    }
}

pub fn open_obd(
    bus: Box<dyn CanBus>,
    bitrate: u32,
    through: &str,
    first: Duration,
) -> Result<CanObd<BoxedChannel>, ElmError> {
    let timing = CanObdTiming {
        first: first.min(Duration::from_millis(1500)),
        ..CanObdTiming::default()
    };
    let mut channel = CanChannel::new(bus, IsoTpConfig::obd_11bit(0));
    let mut last = None;
    for extended in [false, true] {
        channel.set_config(if extended {
            IsoTpConfig::obd_29bit(0x10)
        } else {
            IsoTpConfig::obd_11bit(0)
        });
        let mut obd =
            CanObd::new(channel, obd_protocol(extended, bitrate, through)).with_timing(timing);
        match obd.obd_request(&[0x01, 0x00]) {
            Ok(_) => return Ok(obd),
            Err(e) => last = Some(e),
        }
        channel = obd.into_transport();
    }
    Err(match last {
        Some(ElmError::Adapter { fault, .. }) => ElmError::NoVehicle { fault },
        Some(e) => e,
        None => ElmError::Usage("no CAN id size to try".into()),
    })
}
