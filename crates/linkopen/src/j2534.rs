use std::time::Duration;

use elm::{CanObd, CanObdTiming, ElmError};
use j2534::{DEFAULT_CAN_BAUD, Device, DeviceEntry, IsoTpChannel, J2534Error};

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
    let describe = entry.label();
    elm::logged::opened(&format!("j2534 {}", spec.device), &describe);
    if let Ok(version) = device.version() {
        elm::logged::adapter(
            &format!("j2534 {}", spec.device),
            &describe,
            &format!("firmware {}, DLL {}, API {}", version.firmware, version.dll, version.api),
        );
    }
    Ok(Opened {
        device,
        entry,
        baud: spec.baud,
    })
}

pub fn open_obd(opened: &Opened, timeout: Duration) -> Result<CanObd<IsoTpChannel>, ElmError> {
    j2534::open_obd(
        &opened.device,
        opened.baud.unwrap_or(DEFAULT_CAN_BAUD),
        CanObdTiming {
            first: timeout.min(Duration::from_millis(1500)),
            ..CanObdTiming::default()
        },
    )
}
