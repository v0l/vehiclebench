use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use elm::{BatteryReader, CanObd, CanObdTiming, ElmError, ObdReads, Protocol};
use isotp::{CanBus, CanChannel, CanFrame, IsoTpConfig, TransportError};
use link::Link;

use crate::command::{Command, PROTOCOL_CAN, SEND_CONTROL, pack_can, parse_batch, unpack_can};
use crate::frame::hex;
use crate::vci::{Vci, XtoolError};

pub const FLOW_CONTROL_BY_VCI: bool = false;
pub const CAN_SPEEDS: &[u32] = &[500_000, 250_000];

pub type SharedVci = Arc<Mutex<Vci<Box<dyn Link>>>>;

pub fn shared(vci: Vci<Box<dyn Link>>) -> SharedVci {
    Arc::new(Mutex::new(vci))
}

fn lock(v: &SharedVci) -> MutexGuard<'_, Vci<Box<dyn Link>>> {
    v.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanSetup {
    pub extended: bool,
    pub bitrate: u32,
}

impl CanSetup {
    pub fn commands(&self) -> Vec<Command> {
        vec![
            Command::SelectProtocol {
                protocol: PROTOCOL_CAN,
                flag: 0,
            },
            Command::CanSpeed {
                nominal: self.bitrate,
                data: self.bitrate,
            },
            Command::FlowControl(FLOW_CONTROL_BY_VCI),
        ]
    }

    pub fn protocol(&self) -> Protocol {
        let number = match (self.extended, self.bitrate) {
            (false, 250_000) => 8,
            (true, 250_000) => 9,
            (false, _) => 6,
            (true, _) => 7,
        };
        let bits = if self.extended { 29 } else { 11 };
        Protocol {
            number,
            name: format!(
                "ISO 15765-4 (CAN {bits}/{}) through the XTOOL VCI",
                self.bitrate / 1000
            ),
            auto: true,
        }
    }
}

fn bus_err(e: XtoolError) -> TransportError {
    if e.is_timeout() {
        return TransportError::Adapter(format!("timeout: {e}"));
    }
    TransportError::Adapter(e.to_string())
}

pub struct XtoolCan {
    vci: SharedVci,
    setup: CanSetup,
    queue: VecDeque<CanFrame>,
    ignored: Vec<String>,
}

impl XtoolCan {
    pub fn open(vci: SharedVci, setup: CanSetup) -> Result<Self, XtoolError> {
        let commands = setup.commands();
        let items = lock(&vci).run_each(&commands)?;
        for (c, item) in commands.iter().zip(&items) {
            if item
                .first()
                .is_some_and(|s| *s != crate::command::SETUP_DONE)
            {
                return Err(XtoolError::Failed {
                    command: c.to_string(),
                    answer: hex(item),
                    reason: format!(
                        "not {:02X}, so the setting was refused",
                        crate::command::SETUP_DONE
                    ),
                });
            }
        }
        Ok(XtoolCan {
            vci,
            setup,
            queue: VecDeque::new(),
            ignored: Vec::new(),
        })
    }

    pub fn vci(&self) -> &SharedVci {
        &self.vci
    }

    pub fn setup(&self) -> CanSetup {
        self.setup
    }

    pub fn ignored(&self) -> &[String] {
        &self.ignored
    }

    pub fn voltage(&mut self) -> Result<f32, String> {
        lock(&self.vci).voltage().map_err(|e| e.to_string())
    }

    fn take_items(&mut self, items: Vec<Vec<u8>>) {
        for item in items {
            match unpack_can(&item) {
                Ok((id, data)) => self.queue.push_back(CanFrame::new(id, &data)),
                Err(e) => self.ignored.push(e),
            }
        }
    }

    fn drain_unsolicited(&mut self) {
        let frames: Vec<_> = {
            let mut v = lock(&self.vci);
            std::iter::from_fn(|| v.take_unsolicited()).collect()
        };
        for f in frames {
            match parse_batch(&f.payload) {
                Ok(items) => self.take_items(items),
                Err(e) => self.ignored.push(e),
            }
        }
    }
}

impl CanBus for XtoolCan {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        let command = Command::SendFrame {
            frame: pack_can(frame.id, &frame.data),
            control: SEND_CONTROL,
        };
        let items = lock(&self.vci).run(&[command]).map_err(bus_err)?;
        self.drain_unsolicited();
        self.take_items(items);
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        let deadline = Instant::now() + timeout;
        loop {
            self.drain_unsolicited();
            if let Some(f) = self.queue.pop_front() {
                return Ok(Some(f));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let got = lock(&self.vci).receive(left).map_err(bus_err)?;
            if let Some(f) = got {
                match parse_batch(&f.payload) {
                    Ok(items) => self.take_items(items),
                    Err(e) => self.ignored.push(e),
                }
            }
        }
    }

    fn describe(&self) -> String {
        format!(
            "CAN {} bit at {} kbit/s on {}",
            if self.setup.extended { 29 } else { 11 },
            self.setup.bitrate / 1000,
            lock(&self.vci).describe()
        )
    }
}

pub type XtoolChannel = CanChannel<XtoolCan>;

pub fn channel(
    vci: &SharedVci,
    setup: CanSetup,
    config: IsoTpConfig,
) -> Result<XtoolChannel, XtoolError> {
    Ok(CanChannel::new(XtoolCan::open(vci.clone(), setup)?, config))
}

pub fn obd_config(extended: bool) -> IsoTpConfig {
    if extended {
        IsoTpConfig::obd_29bit(0x10)
    } else {
        IsoTpConfig::obd_11bit(0)
    }
}

fn battery(vci: &SharedVci) -> BatteryReader {
    let vci = vci.clone();
    Box::new(move || lock(&vci).voltage().map_err(|e| e.to_string()))
}

pub fn open_obd(vci: &SharedVci, timing: CanObdTiming) -> Result<CanObd<XtoolChannel>, ElmError> {
    let mut last = None;
    for &bitrate in CAN_SPEEDS {
        for extended in [false, true] {
            let setup = CanSetup { extended, bitrate };
            let ch = channel(vci, setup, obd_config(extended)).map_err(|e| ElmError::Carrier {
                command: "CAN setup".into(),
                reason: e.to_string(),
            })?;
            let mut obd = CanObd::new(ch, setup.protocol())
                .with_timing(timing)
                .with_battery(battery(vci));
            match obd.obd_request(&[0x01, 0x00]) {
                Ok(_) => return Ok(obd),
                Err(e) => last = Some(e),
            }
        }
    }
    Err(match last {
        Some(ElmError::Adapter { fault, .. }) => ElmError::NoVehicle { fault },
        Some(e) => e,
        None => ElmError::Usage("no CAN speed to try".into()),
    })
}
