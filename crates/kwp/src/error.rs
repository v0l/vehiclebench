use std::time::Duration;

use thiserror::Error;

use crate::nrc::kwp_nrc_name;

#[derive(Debug, Error)]
pub enum KwpError {
    #[error("K-line: {0}")]
    Line(String),
    #[error("{stage}: nothing within {} ms", waited.as_millis())]
    InitTimeout {
        stage: &'static str,
        waited: Duration,
    },
    #[error("{stage}: expected {expected:02X}, got {got:02X}")]
    InitMismatch {
        stage: &'static str,
        expected: u8,
        got: u8,
    },
    #[error("the cable echoed {got:02X} where {sent:02X} was sent; check the K-line wiring")]
    Echo { sent: u8, got: u8 },
    #[error(
        "the cable did not echo {sent:02X}: a KKL cable reads back what it sends. Check it is a K-line cable, or that the ECU end has 12 V on pin 16"
    )]
    NoEcho { sent: u8 },
    #[error("no answer to service {service:02X} within {} ms", waited.as_millis())]
    NoResponse { service: u8, waited: Duration },
    #[error("answer to service {service:02X} stopped after {got} of {need} bytes")]
    Truncated {
        service: u8,
        got: usize,
        need: usize,
    },
    #[error("checksum {got:02X} where {expected:02X} was due in {frame:02X?}")]
    Checksum {
        expected: u8,
        got: u8,
        frame: Vec<u8>,
    },
    #[error("ECU {ecu:02X} refused service {service:02X}: NRC {code:02X} {}", kwp_nrc_name(*.code))]
    Negative { ecu: u8, service: u8, code: u8 },
    #[error("ECU kept answering response pending to service {service:02X}")]
    PendingTooLong { service: u8 },
    #[error("answer to service {service:02X} is {got:02X?}, not a reply to it")]
    WrongReply { service: u8, got: Vec<u8> },
    #[error("a {length} byte message does not fit a KWP2000 frame (255 bytes at most)")]
    TooLong { length: usize },
    #[error("not connected: run the 5 baud or fast init first")]
    NotConnected,
    #[error("the ECU key bytes {kb1:02X} {kb2:02X} do not allow {what}")]
    KeyBytes { kb1: u8, kb2: u8, what: String },
    #[error("adapter: {0}")]
    Adapter(String),
    #[error(
        "service {service:02X} is a write to the ECU; writes go only through the write gate, which needs a confirmation for one control unit"
    )]
    WriteNotAllowed { service: u8 },
}

impl KwpError {
    pub fn nrc(&self) -> Option<u8> {
        match self {
            KwpError::Negative { code, .. } => Some(*code),
            _ => None,
        }
    }
}
