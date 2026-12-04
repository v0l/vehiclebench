use std::collections::BTreeMap;
use std::thread;
use std::time::{Duration, Instant};

use crate::bus::CanBus;
use crate::error::TransportError;
use crate::frame::{
    CanFrame, CanId, Fed, FlowControl, FlowStatus, Pci, Reassembler, parse_pci, segment,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    pub from: CanId,
    pub payload: Vec<u8>,
}

pub trait Transport: Send {
    fn send(&mut self, payload: &[u8]) -> Result<(), TransportError>;
    fn send_functional(&mut self, payload: &[u8]) -> Result<(), TransportError>;
    fn recv(&mut self, timeout: Duration) -> Result<Option<Received>, TransportError>;
    fn target(&self) -> CanId;
    fn describe(&self) -> String;
}

impl<T: Transport + ?Sized> Transport for Box<T> {
    fn send(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        (**self).send(payload)
    }
    fn send_functional(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        (**self).send_functional(payload)
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<Received>, TransportError> {
        (**self).recv(timeout)
    }
    fn target(&self) -> CanId {
        (**self).target()
    }
    fn describe(&self) -> String {
        (**self).describe()
    }
}

impl<T: Transport + ?Sized> Transport for &mut T {
    fn send(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        (**self).send(payload)
    }
    fn send_functional(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        (**self).send_functional(payload)
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<Received>, TransportError> {
        (**self).recv(timeout)
    }
    fn target(&self) -> CanId {
        (**self).target()
    }
    fn describe(&self) -> String {
        (**self).describe()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IsoTpConfig {
    pub tx_id: CanId,
    pub rx_id: CanId,
    pub functional_id: Option<CanId>,
    pub padding: Option<u8>,
    pub block_size: u8,
    pub st_min: u8,
    pub n_bs: Duration,
    pub n_cr: Duration,
    pub max_wait_frames: u32,
    pub listen_ids: Vec<CanId>,
}

pub const OBD_FUNCTIONAL_11: CanId = CanId::standard(0x7DF);
pub const OBD_FUNCTIONAL_29: CanId = CanId::extended(0x18DB_33F1);
pub const TESTER_ADDRESS: u8 = 0xF1;

impl IsoTpConfig {
    pub fn physical(tx_id: CanId, rx_id: CanId) -> Self {
        IsoTpConfig {
            tx_id,
            rx_id,
            functional_id: None,
            padding: Some(0x55),
            block_size: 0,
            st_min: 0,
            n_bs: Duration::from_millis(1000),
            n_cr: Duration::from_millis(1000),
            max_wait_frames: 10,
            listen_ids: Vec::new(),
        }
    }

    pub fn obd_11bit(ecu: u8) -> Self {
        let n = u32::from(ecu & 7);
        IsoTpConfig {
            functional_id: Some(OBD_FUNCTIONAL_11),
            ..Self::physical(CanId::standard(0x7E0 + n), CanId::standard(0x7E8 + n))
        }
    }

    pub fn obd_29bit(ecu_address: u8) -> Self {
        let a = u32::from(ecu_address);
        let t = u32::from(TESTER_ADDRESS);
        IsoTpConfig {
            functional_id: Some(OBD_FUNCTIONAL_29),
            ..Self::physical(
                CanId::extended(0x18DA_0000 | (a << 8) | t),
                CanId::extended(0x18DA_0000 | (t << 8) | a),
            )
        }
    }

    pub fn reversed(&self) -> Self {
        IsoTpConfig {
            tx_id: self.rx_id,
            rx_id: self.tx_id,
            functional_id: None,
            listen_ids: self.functional_id.into_iter().collect(),
            ..self.clone()
        }
    }
}

pub fn obd_partner(id: CanId) -> Option<CanId> {
    if id.logical_address().is_some() {
        return Some(id);
    }
    let raw = id.raw();
    if !id.is_extended() {
        return (0x7E8..=0x7EF)
            .contains(&raw)
            .then(|| CanId::standard(raw - 8));
    }
    if raw & 0xFFFF_FF00 == 0x18DA_F100 {
        let ecu = raw & 0xFF;
        return Some(CanId::extended(
            0x18DA_0000 | (ecu << 8) | u32::from(TESTER_ADDRESS),
        ));
    }
    None
}

pub fn logical_request(id: CanId) -> Option<CanId> {
    if id.logical_address().is_some() {
        return Some(id);
    }
    let raw = id.raw();
    let address = if !id.is_extended() {
        raw
    } else if raw & 0xFFFF_00FF == 0x18DA_0000 | u32::from(TESTER_ADDRESS) {
        (raw >> 8) & 0xFF
    } else {
        return None;
    };
    (address != 0).then(|| CanId::logical(address as u16))
}

pub trait Retarget: Transport {
    fn retarget(&mut self, tx: CanId, rx: CanId) -> Result<(), TransportError>;

    fn functional_id(&self) -> Option<CanId> {
        None
    }

    fn set_functional_id(&mut self, id: Option<CanId>) -> Result<(), TransportError> {
        let _ = id;
        Err(TransportError::Unsupported(
            "this link cannot change its functional address".into(),
        ))
    }

    fn logical(&self) -> bool {
        false
    }
}

impl<T: Retarget + ?Sized> Retarget for Box<T> {
    fn retarget(&mut self, tx: CanId, rx: CanId) -> Result<(), TransportError> {
        (**self).retarget(tx, rx)
    }

    fn functional_id(&self) -> Option<CanId> {
        (**self).functional_id()
    }

    fn set_functional_id(&mut self, id: Option<CanId>) -> Result<(), TransportError> {
        (**self).set_functional_id(id)
    }

    fn logical(&self) -> bool {
        (**self).logical()
    }
}

pub struct CanChannel<B: CanBus> {
    bus: B,
    config: IsoTpConfig,
    reassembly: BTreeMap<CanId, (Reassembler, Instant)>,
    functional_until: Option<Instant>,
    ignored: Vec<String>,
}

impl<B: CanBus> CanChannel<B> {
    pub fn new(bus: B, config: IsoTpConfig) -> Self {
        CanChannel {
            bus,
            config,
            reassembly: BTreeMap::new(),
            functional_until: None,
            ignored: Vec::new(),
        }
    }

    pub fn config(&self) -> &IsoTpConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: IsoTpConfig) {
        self.config = config;
        self.reassembly.clear();
    }

    pub fn bus_mut(&mut self) -> &mut B {
        &mut self.bus
    }

    pub fn ignored(&self) -> &[String] {
        &self.ignored
    }

    fn accepts(&self, id: CanId) -> bool {
        if id == self.config.rx_id || self.config.listen_ids.contains(&id) {
            return true;
        }
        self.functional_until
            .is_some_and(|until| Instant::now() < until)
            && obd_partner(id).is_some()
    }

    fn flow_target(&self, from: CanId) -> CanId {
        if from == self.config.rx_id {
            self.config.tx_id
        } else {
            obd_partner(from).unwrap_or(self.config.tx_id)
        }
    }

    fn frame(&self, id: CanId, data: &[u8]) -> CanFrame {
        CanFrame::new(id, data)
    }

    fn wait_flow_control(&mut self) -> Result<FlowControl, TransportError> {
        let mut waits = 0u32;
        let mut deadline = Instant::now() + self.config.n_bs;
        let started = Instant::now();
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(TransportError::FlowControlTimeout {
                    id: self.config.rx_id,
                    waited: started.elapsed(),
                });
            }
            let Some(frame) = self.bus.recv(deadline - now)? else {
                continue;
            };
            if frame.id != self.config.rx_id {
                continue;
            }
            let Ok(Pci::Flow(fc)) = parse_pci(&frame.data) else {
                self.ignored
                    .push(format!("{frame} while waiting for flow control"));
                continue;
            };
            match fc.status {
                FlowStatus::ContinueToSend => return Ok(fc),
                FlowStatus::Overflow => {
                    return Err(TransportError::Overflow {
                        id: self.config.rx_id,
                    });
                }
                FlowStatus::Wait => {
                    waits += 1;
                    if waits > self.config.max_wait_frames {
                        return Err(TransportError::TooManyWaits {
                            id: self.config.rx_id,
                            count: waits,
                        });
                    }
                    deadline = Instant::now() + self.config.n_bs;
                }
            }
        }
    }

    fn send_frames(&mut self, frames: Vec<Vec<u8>>) -> Result<(), TransportError> {
        let tx = self.config.tx_id;
        let mut iter = frames.into_iter();
        let Some(first) = iter.next() else {
            return Ok(());
        };
        let single = first[0] >> 4 == 0;
        self.bus.send(&self.frame(tx, &first))?;
        if single {
            return Ok(());
        }
        let mut rest: Vec<Vec<u8>> = iter.collect();
        while !rest.is_empty() {
            let fc = self.wait_flow_control()?;
            let take = if fc.block_size == 0 {
                rest.len()
            } else {
                usize::from(fc.block_size).min(rest.len())
            };
            let gap = fc.separation();
            for (i, f) in rest.drain(..take).enumerate() {
                if i > 0 && !gap.is_zero() {
                    thread::sleep(gap);
                }
                self.bus.send(&self.frame(tx, &f))?;
            }
            if !rest.is_empty() && !gap.is_zero() {
                thread::sleep(gap);
            }
        }
        Ok(())
    }

    fn send_flow_control(&mut self, from: CanId) -> Result<(), TransportError> {
        let fc = FlowControl::continue_to_send(self.config.block_size, self.config.st_min)
            .encode(self.config.padding);
        let to = self.flow_target(from);
        self.bus.send(&self.frame(to, &fc))
    }
}

impl<B: CanBus> Retarget for CanChannel<B> {
    fn retarget(&mut self, tx: CanId, rx: CanId) -> Result<(), TransportError> {
        let mut config = self.config.clone();
        config.tx_id = tx;
        config.rx_id = rx;
        self.set_config(config);
        Ok(())
    }

    fn functional_id(&self) -> Option<CanId> {
        self.config.functional_id
    }

    fn set_functional_id(&mut self, id: Option<CanId>) -> Result<(), TransportError> {
        self.config.functional_id = id;
        Ok(())
    }
}

impl<B: CanBus> Transport for CanChannel<B> {
    fn send(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        self.functional_until = None;
        let frames = segment(payload, self.config.padding)?;
        self.send_frames(frames)
    }

    fn send_functional(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        let Some(id) = self.config.functional_id else {
            return Err(TransportError::Unsupported(
                "this channel has no functional address".into(),
            ));
        };
        if payload.len() > crate::frame::SINGLE_MAX {
            return Err(TransportError::FunctionalTooLong {
                length: payload.len(),
            });
        }
        let frames = segment(payload, self.config.padding)?;
        self.bus.send(&self.frame(id, &frames[0]))?;
        self.functional_until = Some(Instant::now() + Duration::from_secs(10));
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Received>, TransportError> {
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            let partial_deadline = self
                .reassembly
                .iter()
                .filter(|(_, (r, _))| r.in_progress().is_some())
                .map(|(_, (_, t))| *t + self.config.n_cr)
                .min();
            if let Some(pd) = partial_deadline
                && now >= pd
            {
                let (id, (r, _)) = self
                    .reassembly
                    .iter()
                    .find(|(_, (r, t))| r.in_progress().is_some() && *t + self.config.n_cr <= now)
                    .expect("one is overdue");
                let (got, length, _) = r.in_progress().expect("in progress");
                let id = *id;
                self.reassembly.remove(&id);
                return Err(TransportError::ConsecutiveTimeout {
                    id,
                    got,
                    length,
                    waited: self.config.n_cr,
                });
            }
            let until = partial_deadline.unwrap_or(deadline);
            if partial_deadline.is_none() && now >= deadline {
                return Ok(None);
            }
            let wait = until.saturating_duration_since(now);
            let Some(frame) = self.bus.recv(wait)? else {
                continue;
            };
            if !self.accepts(frame.id) {
                continue;
            }
            let block_size = self.config.block_size;
            let entry = self
                .reassembly
                .entry(frame.id)
                .or_insert_with(|| (Reassembler::new(block_size), Instant::now()));
            entry.1 = Instant::now();
            match entry.0.feed(frame.id, &frame.data)? {
                Fed::Message(payload) => {
                    return Ok(Some(Received {
                        from: frame.id,
                        payload,
                    }));
                }
                Fed::SendFlowControl => self.send_flow_control(frame.id)?,
                Fed::More | Fed::Flow(_) => {}
                Fed::Ignored(reason) => self.ignored.push(format!("{frame}: {reason}")),
            }
        }
    }

    fn target(&self) -> CanId {
        self.config.tx_id
    }

    fn describe(&self) -> String {
        format!(
            "ISO-TP {} to {} on {}",
            self.config.tx_id,
            self.config.rx_id,
            self.bus.describe()
        )
    }
}
