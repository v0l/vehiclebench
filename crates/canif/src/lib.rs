mod gsusb;
mod gsusb_bus;
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod gsusb_nusb;
mod slcan;
pub mod slcan_codec;

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
pub use gsusb_nusb::{GsUsbInfo, NusbGs, list_gs_usb};

pub use gsusb::*;
pub use gsusb_bus::{GsIo, GsUsbBus, GsUsbConfig};
pub use slcan::{SlcanBus, SlcanConfig};
pub use slcan_codec::{
    Command, Frame, Reply, SlcanError, StatusFlags, bitrate_code, dlc_for_len, encode_command,
    encode_frame, len_for_dlc, parse_reply,
};
