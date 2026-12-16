use std::time::{Duration, Instant};

use isotp::{CanId, Received, Retarget, TransportError};

use crate::frames::{EcuId, HeaderFormat, Message};
use crate::reply::Fault;
use crate::services::{ObdReads, hex_command};
use crate::session::{ElmError, Protocol};

pub type BatteryReader = Box<dyn FnMut() -> Result<f32, String> + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanObdTiming {
    pub first: Duration,
    pub gap: Duration,
    pub pending: Duration,
}

impl Default for CanObdTiming {
    fn default() -> Self {
        CanObdTiming {
            first: Duration::from_millis(1000),
            gap: Duration::from_millis(100),
            pending: Duration::from_secs(5),
        }
    }
}

pub struct CanObd<T: Retarget> {
    transport: T,
    timing: CanObdTiming,
    battery: Option<BatteryReader>,
    protocol: Protocol,
    tx: CanId,
    rx: CanId,
}

fn carrier(command: &str, e: TransportError) -> ElmError {
    ElmError::Carrier {
        command: command.to_string(),
        reason: e.to_string(),
    }
}

fn pending(payload: &[u8]) -> bool {
    payload.len() >= 3 && payload[0] == 0x7F && payload[2] == 0x78
}

impl<T: Retarget> CanObd<T> {
    pub fn new(transport: T, protocol: Protocol) -> Self {
        let tx = transport.target();
        let rx = default_rx(tx);
        CanObd {
            transport,
            timing: CanObdTiming::default(),
            battery: None,
            protocol,
            tx,
            rx,
        }
    }

    pub fn with_timing(mut self, timing: CanObdTiming) -> Self {
        self.timing = timing;
        self
    }

    pub fn timing(&self) -> CanObdTiming {
        self.timing
    }

    pub fn set_timing(&mut self, timing: CanObdTiming) {
        self.timing = timing;
    }

    pub fn with_battery(mut self, battery: BatteryReader) -> Self {
        self.battery = Some(battery);
        self
    }

    pub fn protocol(&self) -> &Protocol {
        &self.protocol
    }

    pub fn header_format(&self) -> HeaderFormat {
        self.protocol.header_format()
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    pub fn into_transport(self) -> T {
        self.transport
    }

    pub fn with_target<R>(
        &mut self,
        tx: CanId,
        rx: CanId,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, ElmError> {
        let command = format!("retarget {tx}");
        self.transport
            .retarget(tx, rx)
            .map_err(|e| carrier(&command, e))?;
        let out = f(&mut self.transport);
        self.transport
            .retarget(self.tx, self.rx)
            .map_err(|e| carrier(&command, e))?;
        Ok(out)
    }

    fn collect(&mut self, command: &str, physical: bool) -> Result<Vec<Received>, ElmError> {
        let mut out: Vec<Received> = Vec::new();
        let mut deadline = Instant::now() + self.timing.first;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let Some(m) = self.transport.recv(left).map_err(|e| carrier(command, e))? else {
                break;
            };
            if pending(&m.payload) {
                deadline = Instant::now() + self.timing.pending;
                continue;
            }
            crate::logged::response(&self.transport.describe(), &m.payload);
            out.push(m);
            if physical {
                break;
            }
            deadline = Instant::now() + self.timing.gap;
        }
        Ok(out)
    }

    pub fn physical_request(
        &mut self,
        tx: CanId,
        rx: CanId,
        bytes: &[u8],
    ) -> Result<Option<Received>, ElmError> {
        let command = hex_command(bytes);
        let describe = self.transport.describe();
        crate::logged::request(&describe, bytes);
        self.transport
            .retarget(tx, rx)
            .map_err(|e| carrier(&command, e))?;
        let sent = self.transport.send(bytes).map_err(|e| carrier(&command, e));
        let answer = sent.and_then(|_| self.collect(&command, true));
        let restore = self
            .transport
            .retarget(self.tx, self.rx)
            .map_err(|e| carrier(&command, e));
        let answer = answer?;
        restore?;
        Ok(answer.into_iter().next())
    }

    pub fn physical<R>(
        &mut self,
        tx: CanId,
        rx: CanId,
        work: impl FnOnce(&mut T) -> R,
    ) -> Result<R, ElmError> {
        let command = format!("talk to {tx}");
        self.transport
            .retarget(tx, rx)
            .map_err(|e| carrier(&command, e))?;
        let out = work(&mut self.transport);
        self.transport
            .retarget(self.tx, self.rx)
            .map_err(|e| carrier(&command, e))?;
        Ok(out)
    }
}

fn default_rx(tx: CanId) -> CanId {
    if tx.is_extended() {
        let raw = tx.raw();
        CanId::extended(0x18DA_0000 | ((raw & 0xFF) << 8) | ((raw >> 8) & 0xFF))
    } else {
        CanId::standard(tx.raw() + 8)
    }
}

impl<T: Retarget> ObdReads for CanObd<T> {
    fn obd_request_write(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError> {
        let command = hex_command(bytes);
        let describe = self.transport.describe();
        crate::logged::request(&describe, bytes);
        self.transport
            .send_functional(bytes)
            .map_err(|e| carrier(&command, e))?;
        let answers = self.collect(&command, false)?;
        if answers.is_empty() {
            return Err(ElmError::Adapter {
                command,
                fault: Fault::NoData,
            });
        }
        let mut messages: Vec<Message> = answers
            .into_iter()
            .map(|r| Message {
                ecu: EcuId::Can(r.from.raw()),
                payload: r.payload,
            })
            .collect();
        messages.sort_by_key(|m| m.ecu);
        Ok(messages)
    }

    fn obd_is_can(&self) -> bool {
        true
    }

    fn battery_volts(&mut self) -> Result<f32, ElmError> {
        match &mut self.battery {
            Some(read) => read().map_err(|reason| ElmError::Carrier {
                command: "battery voltage".into(),
                reason,
            }),
            None => Err(ElmError::Usage(
                "this link cannot read the battery voltage".into(),
            )),
        }
    }

    fn obd_describe(&self) -> String {
        self.transport.describe()
    }
}
