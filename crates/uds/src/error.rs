use std::time::Duration;

use isotp::{CanId, TransportError};
use thiserror::Error;

use crate::nrc::nrc_name;

#[derive(Debug, Error)]
pub enum UdsError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("{ecu} refused service {service:02X}: NRC {code:02X} {}", nrc_name(*.code))]
    Negative { ecu: CanId, service: u8, code: u8 },
    #[error("no answer to service {service:02X} from {ecu} within {} ms", waited.as_millis())]
    NoResponse {
        ecu: CanId,
        service: u8,
        waited: Duration,
    },
    #[error(
        "{ecu} kept answering response pending to service {service:02X} for {} ms",
        waited.as_millis()
    )]
    PendingTooLong {
        ecu: CanId,
        service: u8,
        waited: Duration,
    },
    #[error("{what} is malformed: {detail} ({bytes:02X?})")]
    Malformed {
        what: String,
        detail: String,
        bytes: Vec<u8>,
    },
    #[error("{ecu} answered service {service:02X} with {got:02X?}, not a reply to it")]
    WrongReply {
        ecu: CanId,
        service: u8,
        got: Vec<u8>,
    },
    #[error(
        "{action} on {ecu} is a write. Writes go only through the write gate, which needs a confirmation for this ECU"
    )]
    WriteNotAllowed { action: String, ecu: CanId },
    #[error("security access: {0}")]
    Security(String),
}

impl UdsError {
    pub fn nrc(&self) -> Option<u8> {
        match self {
            UdsError::Negative { code, .. } => Some(*code),
            _ => None,
        }
    }
}
