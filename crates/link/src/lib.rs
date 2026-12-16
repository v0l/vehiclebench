mod ble_layout;
mod devices;
mod packet;
mod pipe;
mod record;
mod scrub;
mod serial;
mod stream;
mod tcp;
mod usb_serial;
#[cfg(feature = "ble")]
mod ble;

#[cfg(target_os = "android")]
pub mod android;

pub use ble_layout::{
    CharProps, ChosenLayout, GattChar, GattService, KNOWN_LAYOUTS, KnownLayout, choose_layout,
    uuid16,
};
pub use devices::{
    BluetoothState, BtDevice, UsbDeviceInfo, is_bt_address, parse_bt_devices, parse_usb_devices,
    pick_ble,
};
pub use packet::{
    GATT_WRITE_CHUNK, GattIo, Packet, PacketIo, PacketLink, PacketStream, SPP_UUID, android_props,
    gatt_link, parse_services, rfcomm_link,
};
pub use pipe::{PipeEnd, PipeLink, pipe, pipe_links};
pub use record::{Recording, RecordingLink};
pub use scrub::{log_text, scrub_lines, scrub_log, scrub_text};
pub use serial::{
    DEFAULT_BAUD, SerialByteStream, SerialLink, friendly_port_names, is_com_name, open_serial,
    parse_pnp_port_names, serial_device_path, serial_from_port, short_com_name,
};
pub use stream::{ByteStream, DEFAULT_TIMEOUT, Link, LinkError, Received, StreamLink};
pub use tcp::{
    CONNECT_TIMEOUT, DEFAULT_WIFI_HOST, DEFAULT_WIFI_PORT, TcpByteStream, TcpLink, open_tcp,
};
pub use usb_serial::{
    BulkIn, UsbChip, UsbIo, UsbSerial, UsbSerialLink, ch340_divisor, chip_for, ftdi_divisor,
    unknown_chip_reason, usb_serial_link,
};

#[cfg(feature = "ble")]
pub use ble::{BleByteStream, BleLink, open_ble, scan_ble};

pub const BLE_SUPPORTED: bool = cfg!(any(feature = "ble", target_os = "android"));
