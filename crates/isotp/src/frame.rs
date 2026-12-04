use std::fmt;
use std::time::Duration;

use crate::error::TransportError;

pub const MAX_STD_ID: u32 = 0x7FF;
pub const MAX_EXT_ID: u32 = 0x1FFF_FFFF;
pub const MAX_MESSAGE: usize = 4095;
pub const SINGLE_MAX: usize = 7;
pub const FIRST_DATA: usize = 6;
pub const CONSECUTIVE_DATA: usize = 7;
pub const LOGICAL_BASE: u32 = 0x1D0D_0000;
pub const LOGICAL_PREFIX: &str = "DoIP ";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CanId {
    raw: u32,
    extended: bool,
}

impl CanId {
    pub const fn standard(raw: u32) -> Self {
        CanId {
            raw: raw & MAX_STD_ID,
            extended: false,
        }
    }

    pub const fn extended(raw: u32) -> Self {
        CanId {
            raw: raw & MAX_EXT_ID,
            extended: true,
        }
    }

    pub const fn logical(address: u16) -> Self {
        CanId {
            raw: LOGICAL_BASE | address as u32,
            extended: true,
        }
    }

    pub fn logical_address(self) -> Option<u16> {
        logical_of(self.raw).filter(|_| self.extended)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let lower = t.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("doip") {
            let rest = rest.trim_start_matches(':').trim_start_matches("0x");
            if rest.is_empty() || rest.len() > 4 {
                return None;
            }
            return u16::from_str_radix(rest, 16).ok().map(Self::logical);
        }
        let t = t.trim_start_matches("0x").trim_start_matches("0X");
        let raw = u32::from_str_radix(t, 16).ok()?;
        match t.len() {
            1..=3 if raw <= MAX_STD_ID => Some(Self::standard(raw)),
            4..=8 if raw <= MAX_EXT_ID => Some(Self::extended(raw)),
            _ => None,
        }
    }

    pub fn raw(self) -> u32 {
        self.raw
    }

    pub fn is_extended(self) -> bool {
        self.extended
    }

    pub fn hex(self) -> String {
        if let Some(a) = self.logical_address() {
            format!("{LOGICAL_PREFIX}{a:04X}")
        } else if self.extended {
            format!("{:08X}", self.raw)
        } else {
            format!("{:03X}", self.raw)
        }
    }
}

pub fn logical_of(raw: u32) -> Option<u16> {
    (raw & 0xFFFF_0000 == LOGICAL_BASE).then_some(raw as u16)
}

impl fmt::Display for CanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanFrame {
    pub id: CanId,
    pub data: Vec<u8>,
}

impl CanFrame {
    pub fn new(id: CanId, data: &[u8]) -> Self {
        CanFrame {
            id,
            data: data[..data.len().min(8)].to_vec(),
        }
    }
}

impl fmt::Display for CanFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.id)?;
        for b in &self.data {
            write!(f, " {b:02X}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowStatus {
    ContinueToSend,
    Wait,
    Overflow,
}

impl FlowStatus {
    fn nibble(self) -> u8 {
        match self {
            FlowStatus::ContinueToSend => 0,
            FlowStatus::Wait => 1,
            FlowStatus::Overflow => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlowControl {
    pub status: FlowStatus,
    pub block_size: u8,
    pub st_min: u8,
}

impl FlowControl {
    pub fn continue_to_send(block_size: u8, st_min: u8) -> Self {
        FlowControl {
            status: FlowStatus::ContinueToSend,
            block_size,
            st_min,
        }
    }

    pub fn encode(&self, padding: Option<u8>) -> Vec<u8> {
        pad(
            vec![0x30 | self.status.nibble(), self.block_size, self.st_min],
            padding,
        )
    }

    pub fn separation(&self) -> Duration {
        st_min_duration(self.st_min)
    }
}

pub fn st_min_duration(raw: u8) -> Duration {
    match raw {
        0x00..=0x7F => Duration::from_millis(u64::from(raw)),
        0xF1..=0xF9 => Duration::from_micros(u64::from(raw - 0xF0) * 100),
        _ => Duration::from_millis(0x7F),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pci<'a> {
    Single(&'a [u8]),
    First { length: usize, data: &'a [u8] },
    Consecutive { sequence: u8, data: &'a [u8] },
    Flow(FlowControl),
}

pub fn parse_pci(data: &[u8]) -> Result<Pci<'_>, String> {
    let Some(&pci) = data.first() else {
        return Err("empty frame".into());
    };
    match pci >> 4 {
        0 => {
            let len = usize::from(pci & 0x0F);
            if len == 0 || len > SINGLE_MAX || data.len() < 1 + len {
                return Err(format!("single frame length {len} does not fit the frame"));
            }
            Ok(Pci::Single(&data[1..1 + len]))
        }
        1 => {
            if data.len() < 2 {
                return Err("first frame without its length byte".into());
            }
            let length = (usize::from(pci & 0x0F) << 8) | usize::from(data[1]);
            if length <= SINGLE_MAX {
                return Err(format!("first frame announces only {length} bytes"));
            }
            Ok(Pci::First {
                length,
                data: &data[2..],
            })
        }
        2 => Ok(Pci::Consecutive {
            sequence: pci & 0x0F,
            data: &data[1..],
        }),
        3 => {
            if data.len() < 3 {
                return Err("flow control frame shorter than 3 bytes".into());
            }
            let status = match pci & 0x0F {
                0 => FlowStatus::ContinueToSend,
                1 => FlowStatus::Wait,
                2 => FlowStatus::Overflow,
                other => return Err(format!("flow control status {other:X} is reserved")),
            };
            Ok(Pci::Flow(FlowControl {
                status,
                block_size: data[1],
                st_min: data[2],
            }))
        }
        other => Err(format!("frame type {other:X} is not ISO-TP")),
    }
}

fn pad(mut frame: Vec<u8>, padding: Option<u8>) -> Vec<u8> {
    if let Some(p) = padding {
        frame.resize(8, p);
    }
    frame
}

pub fn segment(payload: &[u8], padding: Option<u8>) -> Result<Vec<Vec<u8>>, TransportError> {
    if payload.is_empty() {
        return Err(TransportError::Empty);
    }
    if payload.len() > MAX_MESSAGE {
        return Err(TransportError::TooLong {
            length: payload.len(),
        });
    }
    if payload.len() <= SINGLE_MAX {
        let mut f = vec![payload.len() as u8];
        f.extend_from_slice(payload);
        return Ok(vec![pad(f, padding)]);
    }
    let len = payload.len();
    let mut first = vec![0x10 | ((len >> 8) as u8 & 0x0F), len as u8];
    first.extend_from_slice(&payload[..FIRST_DATA]);
    let mut frames = vec![first];
    for (i, chunk) in payload[FIRST_DATA..].chunks(CONSECUTIVE_DATA).enumerate() {
        let mut f = vec![0x20 | ((i + 1) as u8 & 0x0F)];
        f.extend_from_slice(chunk);
        frames.push(pad(f, padding));
    }
    Ok(frames)
}

#[derive(Debug)]
struct Partial {
    length: usize,
    data: Vec<u8>,
    next: u8,
    in_block: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fed {
    Message(Vec<u8>),
    SendFlowControl,
    More,
    Flow(FlowControl),
    Ignored(String),
}

#[derive(Debug, Default)]
pub struct Reassembler {
    partial: Option<Partial>,
    block_size: u8,
}

impl Reassembler {
    pub fn new(block_size: u8) -> Self {
        Reassembler {
            partial: None,
            block_size,
        }
    }

    pub fn in_progress(&self) -> Option<(usize, usize, u8)> {
        self.partial
            .as_ref()
            .map(|p| (p.data.len(), p.length, p.next))
    }

    pub fn reset(&mut self) {
        self.partial = None;
    }

    pub fn feed(&mut self, id: CanId, data: &[u8]) -> Result<Fed, TransportError> {
        let pci = match parse_pci(data) {
            Ok(p) => p,
            Err(reason) => return Ok(Fed::Ignored(reason)),
        };
        match pci {
            Pci::Single(payload) => {
                self.partial = None;
                Ok(Fed::Message(payload.to_vec()))
            }
            Pci::First { length, data } => {
                let take = data.len().min(length);
                self.partial = Some(Partial {
                    length,
                    data: data[..take].to_vec(),
                    next: 1,
                    in_block: 0,
                });
                Ok(Fed::SendFlowControl)
            }
            Pci::Consecutive { sequence, data } => {
                let Some(p) = self.partial.as_mut() else {
                    return Ok(Fed::Ignored(
                        "consecutive frame without a first frame".into(),
                    ));
                };
                if sequence != p.next {
                    let expected = p.next;
                    self.partial = None;
                    return Err(TransportError::WrongSequence {
                        id,
                        expected,
                        got: sequence,
                    });
                }
                let want = p.length - p.data.len();
                p.data.extend_from_slice(&data[..data.len().min(want)]);
                p.next = (p.next + 1) & 0x0F;
                if p.data.len() >= p.length {
                    let done = self.partial.take().expect("checked above");
                    return Ok(Fed::Message(done.data));
                }
                p.in_block = p.in_block.wrapping_add(1);
                if self.block_size != 0 && p.in_block == self.block_size {
                    p.in_block = 0;
                    return Ok(Fed::SendFlowControl);
                }
                Ok(Fed::More)
            }
            Pci::Flow(fc) => Ok(Fed::Flow(fc)),
        }
    }
}
