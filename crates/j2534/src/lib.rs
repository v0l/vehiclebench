#![cfg_attr(windows, allow(clippy::unnecessary_cast, clippy::useless_conversion))]

mod api;
mod can;
mod discover;
mod error;
pub mod ffi;
mod kline;
mod obd;
pub mod registry;
pub mod remote;

pub use api::{Channel, Device, Library, Message, Version};
pub use can::{DEFAULT_CAN_BAUD, IsoTpChannel, RawCan};
pub use discover::{
    DIRS_ENV, DeviceEntry, SIM_ENV, SIM_FILE, SIM_NAME, discover, discover_in, library_dirs,
    looks_like_path, parse_json, parse_toml, resolve, resolve_in, search_dirs, simulator_entry,
    simulator_library,
};
pub use error::J2534Error;
pub use ffi::{protocol_name, status_name};
pub use kline::{J2534Kwp, KLINE_BAUD, KlineInit, KlineOptions};
pub use obd::{adapter_report, obd_protocol, open_obd};

pub fn open(entry: &DeviceEntry) -> Result<Device, J2534Error> {
    let lib = Library::load(&entry.library, entry.label())?;
    lib.open(None)
}
