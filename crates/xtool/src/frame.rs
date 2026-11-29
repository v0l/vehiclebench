use thiserror::Error;

pub const HOST_START: [u8; 2] = [0x55, 0xAA];
pub const NO_ACK_START: [u8; 2] = [0xCF, 0x33];
pub const ANSWER_START: [u8; 2] = [0xAA, 0x55];
pub const HEADER_LEN: usize = 8;
pub const MAX_ANSWER: usize = 0x1800;
pub const MAX_ANSWER_16K: usize = 0x4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Header {
    Host,
    HostNoAck,
    Answer,
}

impl Header {
    pub fn start(self) -> [u8; 2] {
        match self {
            Header::Host => HOST_START,
            Header::HostNoAck => NO_ACK_START,
            Header::Answer => ANSWER_START,
        }
    }

    pub fn from_start(start: [u8; 2]) -> Option<Self> {
        [Header::Host, Header::HostNoAck, Header::Answer]
            .into_iter()
            .find(|h| h.start() == start)
    }

    pub fn is_host(self) -> bool {
        self != Header::Answer
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub header: Header,
    pub seq: u16,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FrameError {
    #[error("the frame is {got} bytes, a frame needs at least {need}")]
    Short { got: usize, need: usize },
    #[error("start bytes {got:02X?} are not 55 AA, CF 33 or AA 55")]
    Start { got: [u8; 2] },
    #[error(
        "length {length:04X} and its complement {complement:04X} do not XOR to FFFF, so the length is damaged"
    )]
    LengthComplement { length: u16, complement: u16 },
    #[error("check byte {got:02X} where {expected:02X} was due")]
    CheckByte { expected: u8, got: u8 },
    #[error("a {length} byte payload is over the {max} byte limit")]
    TooLong { length: usize, max: usize },
    #[error("{0}")]
    Refused(String),
}

pub fn check_byte(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |a, b| a ^ b)
}

pub fn encode_raw(header: Header, seq: u16, payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    if payload.len() > usize::from(u16::MAX) {
        return Err(FrameError::TooLong {
            length: payload.len(),
            max: usize::from(u16::MAX),
        });
    }
    let length = payload.len() as u16;
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len() + 1);
    out.extend_from_slice(&header.start());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(&(length ^ 0xFFFF).to_be_bytes());
    out.extend_from_slice(payload);
    out.push(check_byte(&out));
    Ok(out)
}

pub fn encode(header: Header, seq: u16, payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    if header.is_host() {
        crate::command::refuse_payload(payload).map_err(FrameError::Refused)?;
    }
    encode_raw(header, seq, payload)
}

pub fn frame_len(bytes: &[u8]) -> Result<Option<usize>, FrameError> {
    if bytes.len() < HEADER_LEN {
        return Ok(None);
    }
    let length = u16::from_be_bytes([bytes[4], bytes[5]]);
    let complement = u16::from_be_bytes([bytes[6], bytes[7]]);
    if length ^ complement != 0xFFFF {
        return Err(FrameError::LengthComplement { length, complement });
    }
    Ok(Some(HEADER_LEN + usize::from(length) + 1))
}

pub fn decode(bytes: &[u8]) -> Result<Frame, FrameError> {
    let need = HEADER_LEN + 1;
    if bytes.len() < need {
        return Err(FrameError::Short {
            got: bytes.len(),
            need,
        });
    }
    let start = [bytes[0], bytes[1]];
    let header = Header::from_start(start).ok_or(FrameError::Start { got: start })?;
    let total = frame_len(bytes)?.expect("long enough");
    if bytes.len() < total {
        return Err(FrameError::Short {
            got: bytes.len(),
            need: total,
        });
    }
    let expected = check_byte(&bytes[..total - 1]);
    let got = bytes[total - 1];
    if expected != got {
        return Err(FrameError::CheckByte { expected, got });
    }
    Ok(Frame {
        header,
        seq: u16::from_be_bytes([bytes[2], bytes[3]]),
        payload: bytes[HEADER_LEN..total - 1].to_vec(),
    })
}

pub struct Deframer {
    starts: Vec<[u8; 2]>,
    max: usize,
    buf: Vec<u8>,
    dropped: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadFrame {
    pub error: FrameError,
    pub bytes: Vec<u8>,
}

impl Deframer {
    pub fn new(starts: &[[u8; 2]], max: usize) -> Self {
        Deframer {
            starts: starts.to_vec(),
            max,
            buf: Vec::new(),
            dropped: Vec::new(),
        }
    }

    pub fn answers() -> Self {
        Self::new(&[ANSWER_START], MAX_ANSWER)
    }

    pub fn requests() -> Self {
        Self::new(&[HOST_START, NO_ACK_START], usize::from(u16::MAX))
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn clear(&mut self) {
        self.buf.clear();
        self.dropped.clear();
    }

    pub fn take_dropped(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.dropped)
    }

    pub fn buffered(&self) -> &[u8] {
        &self.buf
    }

    fn resync(&mut self) {
        let at = self
            .buf
            .windows(2)
            .position(|w| self.starts.iter().any(|s| s == w));
        let cut = match at {
            Some(i) => i,
            None if self
                .buf
                .last()
                .is_some_and(|b| self.starts.iter().any(|s| s[0] == *b)) =>
            {
                self.buf.len() - 1
            }
            None => self.buf.len(),
        };
        self.dropped.extend(self.buf.drain(..cut));
    }

    pub fn next(&mut self) -> Option<Result<Frame, BadFrame>> {
        self.resync();
        let total = match frame_len(&self.buf) {
            Ok(None) => return None,
            Ok(Some(t)) => t,
            Err(error) => return Some(Err(self.reject(HEADER_LEN, error))),
        };
        let length = total - HEADER_LEN - 1;
        if length > self.max {
            return Some(Err(self.reject(
                HEADER_LEN,
                FrameError::TooLong {
                    length,
                    max: self.max,
                },
            )));
        }
        if self.buf.len() < total {
            return None;
        }
        let bytes: Vec<u8> = self.buf.drain(..total).collect();
        Some(decode(&bytes).map_err(|error| BadFrame { error, bytes }))
    }

    fn reject(&mut self, take: usize, error: FrameError) -> BadFrame {
        let bytes: Vec<u8> = self.buf.drain(..take.min(self.buf.len())).collect();
        BadFrame { error, bytes }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}
