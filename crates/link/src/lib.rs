mod ble_layout;
mod pipe;
mod record;
mod scrub;
mod serial;
mod stream;
mod tcp;

#[cfg(feature = "ble")]
mod ble;

pub use ble_layout::{
    CharProps, ChosenLayout, GattChar, GattService, KNOWN_LAYOUTS, KnownLayout, choose_layout,
    uuid16,
};
pub use pipe::{PipeEnd, PipeLink, pipe, pipe_links};
pub use record::{Recording, RecordingLink};
pub use scrub::{log_text, scrub_lines};
pub use serial::{DEFAULT_BAUD, SerialByteStream, SerialLink, open_serial, serial_from_port};
pub use stream::{ByteStream, DEFAULT_TIMEOUT, Link, LinkError, Received, StreamLink};
pub use tcp::{
    CONNECT_TIMEOUT, DEFAULT_WIFI_HOST, DEFAULT_WIFI_PORT, TcpByteStream, TcpLink, open_tcp,
};

#[cfg(feature = "ble")]
pub use ble::{BleByteStream, BleLink, open_ble};

pub const BLE_SUPPORTED: bool = cfg!(feature = "ble");
