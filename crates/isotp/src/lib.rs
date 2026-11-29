mod bus;
mod channel;
mod error;
mod frame;

#[cfg(all(feature = "socketcan", target_os = "linux"))]
mod socketcan_bus;

pub use bus::{CanBus, VirtualBus, VirtualPort};
pub use channel::{
    CanChannel, IsoTpConfig, OBD_FUNCTIONAL_11, OBD_FUNCTIONAL_29, Received, Retarget,
    TESTER_ADDRESS, Transport, obd_partner,
};
pub use error::TransportError;
pub use frame::{
    CONSECUTIVE_DATA, CanFrame, CanId, FIRST_DATA, Fed, FlowControl, FlowStatus, MAX_MESSAGE, Pci,
    Reassembler, SINGLE_MAX, parse_pci, segment, st_min_duration,
};

#[cfg(all(feature = "socketcan", target_os = "linux"))]
pub use socketcan_bus::SocketCanBus;

pub const SOCKETCAN_SUPPORTED: bool = cfg!(all(feature = "socketcan", target_os = "linux"));
