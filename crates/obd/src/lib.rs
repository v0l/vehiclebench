mod dtc;
mod pids;

pub use dtc::{Dtc, decode_dtcs, decode_vin, encode_dtcs};
pub use pids::{
    DecodeError, PIDS, PidInfo, Reading, bitmap_from_supported, check_negative, decode_pid,
    nrc_name, pid_data, pid_info, supported_from_bitmap,
};

pub const SERVICE_CURRENT_DATA: u8 = 0x01;
pub const SERVICE_STORED_DTCS: u8 = 0x03;
pub const SERVICE_CLEAR_DTCS: u8 = 0x04;
pub const SERVICE_PENDING_DTCS: u8 = 0x07;
pub const SERVICE_VEHICLE_INFO: u8 = 0x09;
pub const SUPPORT_PIDS: [u8; 3] = [0x00, 0x20, 0x40];
