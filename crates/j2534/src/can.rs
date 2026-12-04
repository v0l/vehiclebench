use std::time::{Duration, Instant};

use isotp::{CanBus, CanFrame, CanId, Received, Retarget, Transport, TransportError, obd_partner};

use crate::api::{Channel, Device, Message};
use crate::error::J2534Error;
use crate::ffi;

pub const DEFAULT_CAN_BAUD: u32 = 500_000;

fn id_bytes(id: CanId) -> [u8; 4] {
    id.raw().to_be_bytes()
}

fn split_id(data: &[u8], extended: bool) -> Option<(CanId, &[u8])> {
    if data.len() < 4 {
        return None;
    }
    let raw = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let id = if extended || raw > 0x7FF {
        CanId::extended(raw)
    } else {
        CanId::standard(raw)
    };
    Some((id, &data[4..]))
}

fn bus_err(e: J2534Error) -> TransportError {
    TransportError::Adapter(e.to_string())
}

fn id_message(protocol: u32, id: CanId) -> Message {
    let flags = if id.is_extended() {
        ffi::CAN_29BIT_ID
    } else {
        0
    };
    Message::new(protocol, flags, &id_bytes(id))
}

fn full_mask(protocol: u32, extended: bool) -> Message {
    let mask = if extended { 0x1FFF_FFFF } else { 0x7FF };
    let flags = if extended { ffi::CAN_29BIT_ID } else { 0 };
    Message::new(protocol, flags, &u32::to_be_bytes(mask))
}

pub struct IsoTpChannel {
    channel: Channel,
    tx: CanId,
    rx: CanId,
    functional: Option<CanId>,
    physical_filter: Option<u32>,
    partner_filters: Vec<(CanId, u32)>,
    functional_until: Option<Instant>,
    padding: bool,
}

impl IsoTpChannel {
    pub fn open(
        device: &Device,
        tx: CanId,
        rx: CanId,
        functional: Option<CanId>,
        baud: u32,
    ) -> Result<Self, J2534Error> {
        let flags = if tx.is_extended() {
            ffi::CAN_29BIT_ID
        } else {
            0
        };
        let channel = device.connect(ffi::ISO15765, flags, baud)?;
        let mut me = IsoTpChannel {
            channel,
            tx,
            rx,
            functional,
            physical_filter: None,
            partner_filters: Vec::new(),
            functional_until: None,
            padding: true,
        };
        me.physical_filter = Some(me.flow_filter(rx, tx)?);
        if functional.is_some() && !tx.is_extended() {
            for raw in 0x7E8..=0x7EFu32 {
                let answer = CanId::standard(raw);
                if answer == rx {
                    continue;
                }
                let to = obd_partner(answer).expect("an OBD answer id");
                let id = me.flow_filter(answer, to)?;
                me.partner_filters.push((answer, id));
            }
        }
        Ok(me)
    }

    pub fn channel_mut(&mut self) -> &mut Channel {
        &mut self.channel
    }

    pub fn device(&self) -> &Device {
        self.channel.device()
    }

    fn flow_filter(&mut self, answers_on: CanId, sends_to: CanId) -> Result<u32, J2534Error> {
        let extended = answers_on.is_extended();
        self.channel.start_filter(
            ffi::FLOW_CONTROL_FILTER,
            &full_mask(ffi::ISO15765, extended),
            &id_message(ffi::ISO15765, answers_on),
            Some(&id_message(ffi::ISO15765, sends_to)),
        )
    }

    fn write_to(&mut self, id: CanId, payload: &[u8]) -> Result<(), TransportError> {
        if payload.is_empty() {
            return Err(TransportError::Empty);
        }
        if payload.len() > isotp::MAX_MESSAGE {
            return Err(TransportError::TooLong {
                length: payload.len(),
            });
        }
        let mut flags = if self.padding {
            ffi::ISO15765_FRAME_PAD
        } else {
            0
        };
        if id.is_extended() {
            flags |= ffi::CAN_29BIT_ID;
        }
        let mut data = id_bytes(id).to_vec();
        data.extend_from_slice(payload);
        let msg = Message::new(ffi::ISO15765, flags, &data);
        self.channel
            .write(&[msg], Duration::from_millis(1000))
            .map_err(bus_err)?;
        Ok(())
    }

    fn accepts(&self, id: CanId) -> bool {
        id == self.rx
            || self
                .functional_until
                .is_some_and(|until| Instant::now() < until)
                && obd_partner(id).is_some()
    }
}

impl Retarget for IsoTpChannel {
    fn retarget(&mut self, tx: CanId, rx: CanId) -> Result<(), TransportError> {
        if let Some(old) = self.physical_filter.take() {
            self.channel.stop_filter(old).map_err(bus_err)?;
        }
        if let Some(pos) = self.partner_filters.iter().position(|(a, _)| *a == rx) {
            let (_, id) = self.partner_filters.remove(pos);
            self.channel.stop_filter(id).map_err(bus_err)?;
        }
        if self.rx != rx
            && !self.rx.is_extended()
            && self.functional.is_some()
            && (0x7E8..=0x7EF).contains(&self.rx.raw())
        {
            let old_rx = self.rx;
            let to = obd_partner(old_rx).expect("an OBD answer id");
            let id = self.flow_filter(old_rx, to).map_err(bus_err)?;
            self.partner_filters.push((old_rx, id));
        }
        self.tx = tx;
        self.rx = rx;
        self.physical_filter = Some(self.flow_filter(rx, tx).map_err(bus_err)?);
        Ok(())
    }
}

impl Transport for IsoTpChannel {
    fn send(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        self.functional_until = None;
        self.write_to(self.tx, payload)
    }

    fn send_functional(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        let Some(id) = self.functional else {
            return Err(TransportError::Unsupported(
                "this channel has no functional address".into(),
            ));
        };
        if payload.len() > isotp::SINGLE_MAX {
            return Err(TransportError::FunctionalTooLong {
                length: payload.len(),
            });
        }
        self.write_to(id, payload)?;
        self.functional_until = Some(Instant::now() + Duration::from_secs(10));
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Received>, TransportError> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let msgs = self.channel.read(1, left).map_err(bus_err)?;
            for m in msgs {
                if m.is_indication() {
                    continue;
                }
                let extended = m.rx_status & ffi::CAN_29BIT_ID != 0;
                let Some((from, payload)) = split_id(&m.data, extended) else {
                    continue;
                };
                if !self.accepts(from) {
                    continue;
                }
                return Ok(Some(Received {
                    from,
                    payload: payload.to_vec(),
                }));
            }
        }
    }

    fn target(&self) -> CanId {
        self.tx
    }

    fn describe(&self) -> String {
        format!(
            "ISO 15765 {} to {} on J2534 {} at {} bit/s",
            self.tx,
            self.rx,
            self.channel.device().name(),
            self.channel.baud()
        )
    }
}

pub struct RawCan {
    channel: Channel,
}

impl RawCan {
    pub fn open(device: &Device, baud: u32) -> Result<Self, J2534Error> {
        let mut channel = device.connect(ffi::CAN, ffi::CAN_ID_BOTH, baud)?;
        let zero = Message::new(ffi::CAN, 0, &[0, 0, 0, 0]);
        channel.start_filter(ffi::PASS_FILTER, &zero, &zero, None)?;
        let zero29 = Message::new(ffi::CAN, ffi::CAN_29BIT_ID, &[0, 0, 0, 0]);
        channel.start_filter(ffi::PASS_FILTER, &zero29, &zero29, None)?;
        Ok(RawCan { channel })
    }
}

impl CanBus for RawCan {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        let flags = if frame.id.is_extended() {
            ffi::CAN_29BIT_ID
        } else {
            0
        };
        let mut data = id_bytes(frame.id).to_vec();
        data.extend_from_slice(&frame.data);
        self.channel
            .write(
                &[Message::new(ffi::CAN, flags, &data)],
                Duration::from_millis(1000),
            )
            .map_err(bus_err)?;
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            for m in self.channel.read(1, left).map_err(bus_err)? {
                if m.rx_status & ffi::TX_MSG_TYPE != 0 {
                    continue;
                }
                let extended = m.rx_status & ffi::CAN_29BIT_ID != 0;
                if let Some((id, data)) = split_id(&m.data, extended) {
                    return Ok(Some(CanFrame::new(id, data)));
                }
            }
        }
    }

    fn describe(&self) -> String {
        format!(
            "CAN on J2534 {} at {} bit/s",
            self.channel.device().name(),
            self.channel.baud()
        )
    }
}
