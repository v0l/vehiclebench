use std::net::SocketAddr;
use std::time::Duration;

use isotp::TransportError;
use thiserror::Error;

use crate::codec::{CodecError, activation_advice, activation_name, header_nack_name, nack_name};

#[derive(Debug, Error)]
pub enum DoipError {
    #[error("could not reach the DoIP gateway at {addr}: {reason}")]
    Connect { addr: String, reason: String },
    #[error("{addr} is not an address vehiclebench can use: {reason}")]
    Address { addr: String, reason: String },
    #[error("the DoIP connection to {addr} failed: {reason}")]
    Io { addr: SocketAddr, reason: String },
    #[error("the DoIP gateway at {addr} closed the connection")]
    Closed { addr: SocketAddr },
    #[error(
        "routing activation refused by {addr}: code {code:02X} ({}), {}",
        activation_name(*code),
        activation_advice(*code, *tester, *activation)
    )]
    Refused {
        addr: SocketAddr,
        code: u8,
        tester: u16,
        activation: u8,
    },
    #[error("no routing activation answer from {addr} within {} ms", waited.as_millis())]
    ActivationTimeout { addr: SocketAddr, waited: Duration },
    #[error("the DoIP gateway at {addr} rejected our message header: {}", header_nack_name(*code))]
    HeaderNack { addr: SocketAddr, code: u8 },
    #[error("the DoIP gateway at {addr} sent a broken message: {error}")]
    Codec { addr: SocketAddr, error: CodecError },
    #[error("the DoIP gateway at {addr} answered {what} where {wanted} was due")]
    Unexpected {
        addr: SocketAddr,
        what: String,
        wanted: String,
    },
    #[error(
        "no DoIP vehicle answered on {on} within {} ms. Check the Ethernet cable and that the activation line is on, or type the gateway's address",
        waited.as_millis()
    )]
    NoneFound { on: String, waited: Duration },
    #[error("the gateway refused the message to {target:04X}: {} (code {code:02X})", nack_name(*code))]
    Nack { target: u16, code: u8 },
    #[error("no acknowledge from the gateway for the message to {target:04X} within {} ms", waited.as_millis())]
    AckTimeout { target: u16, waited: Duration },
}

impl From<DoipError> for TransportError {
    fn from(e: DoipError) -> Self {
        match e {
            DoipError::Closed { .. } => TransportError::Closed,
            DoipError::AckTimeout { target, waited } => TransportError::Timeout {
                id: crate::id(target),
                waited,
            },
            other => TransportError::Adapter(other.to_string()),
        }
    }
}
