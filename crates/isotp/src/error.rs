use std::time::Duration;

use thiserror::Error;

use crate::frame::CanId;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("nothing to send, the message is empty")]
    Empty,
    #[error("a {length} byte message is longer than the 4095 bytes ISO-TP can carry")]
    TooLong { length: usize },
    #[error(
        "a functional request must fit one single frame (7 bytes), this one has {length} bytes"
    )]
    FunctionalTooLong { length: usize },
    #[error("no flow control frame from {id} within {} ms after the first frame", waited.as_millis())]
    FlowControlTimeout { id: CanId, waited: Duration },
    #[error("{id} sent {got} of {length} bytes and then no consecutive frame within {} ms", waited.as_millis())]
    ConsecutiveTimeout {
        id: CanId,
        got: usize,
        length: usize,
        waited: Duration,
    },
    #[error("no answer from {id} within {} ms", waited.as_millis())]
    Timeout { id: CanId, waited: Duration },
    #[error("{id} sent consecutive frame {got:X} where {expected:X} was due")]
    WrongSequence { id: CanId, expected: u8, got: u8 },
    #[error("{id} answered the first frame with overflow: the message is too long for it")]
    Overflow { id: CanId },
    #[error("{id} sent {count} flow control wait frames in a row")]
    TooManyWaits { id: CanId, count: u32 },
    #[error("CAN bus: {0}")]
    Bus(String),
    #[error("the CAN bus was closed")]
    Closed,
    #[error("adapter: {0}")]
    Adapter(String),
    #[error("{0}")]
    Unsupported(String),
}

impl TransportError {
    pub fn is_timeout(&self) -> bool {
        matches!(
            self,
            TransportError::Timeout { .. }
                | TransportError::FlowControlTimeout { .. }
                | TransportError::ConsecutiveTimeout { .. }
        )
    }
}
