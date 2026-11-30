mod channel;
pub mod codec;
mod discover;
mod error;

pub use channel::{
    DEFAULT_FUNCTIONAL, DEFAULT_TESTER, DoipChannel, Options, PROTOCOL_NUMBER, id, open_obd,
    protocol,
};
pub use codec::{
    ACTIVATION_CODES, ACTIVATION_OK, Announcement, CodecError, DEFAULT_PORT, Header, Message,
    activation_advice, activation_name, nack_name,
};
pub use discover::{A_DOIP_CTRL, BROADCAST, Vehicle, discover, discover_at, resolve};
pub use error::DoipError;

use isotp::CanId;

pub const GATEWAY_ADDRESS: u16 = 0x1000;

pub fn logical_id(can: CanId) -> Option<CanId> {
    isotp::logical_request(can)
}
