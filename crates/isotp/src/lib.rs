mod bus;
mod channel;
mod error;
mod frame;

#[cfg(all(feature = "socketcan", target_os = "linux"))]
mod socketcan_bus;

#[cfg(target_os = "android")]
#[path = "raw_can_bus.rs"]
mod socketcan_bus;

pub use bus::{CanBus, VirtualBus, VirtualPort};
pub use channel::{
    CanChannel, IsoTpConfig, OBD_FUNCTIONAL_11, OBD_FUNCTIONAL_29, Received, Retarget,
    TESTER_ADDRESS, Transport, logical_request, obd_partner,
};
pub use error::TransportError;
pub use frame::{
    CONSECUTIVE_DATA, CanFrame, CanId, FIRST_DATA, Fed, FlowControl, FlowStatus, LOGICAL_BASE,
    LOGICAL_PREFIX, MAX_MESSAGE, Pci, Reassembler, SINGLE_MAX, logical_of, parse_pci, segment,
    st_min_duration,
};

#[cfg(any(all(feature = "socketcan", target_os = "linux"), target_os = "android"))]
pub use socketcan_bus::SocketCanBus;

pub const SOCKETCAN_SUPPORTED: bool = cfg!(any(
    all(feature = "socketcan", target_os = "linux"),
    target_os = "android"
));
