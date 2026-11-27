mod dtc;
mod meaning;
mod pids;
mod vehicle;

pub use dtc::{Dtc, decode_dtcs, decode_vin, encode_dtcs};
pub use meaning::{Meaning, Range, dtc_meaning};
pub use pids::{
    DecodeError, PIDS, PidInfo, Reading, bitmap_from_supported, check_negative, decode_pid,
    nrc_name, pid_data, pid_info, supported_from_bitmap,
};
pub use vehicle::{
    PID_CALIBRATION_ID, PID_CVN, PID_VIN, decode_calibration_ids, decode_cvns,
    encode_calibration_ids, encode_cvns,
};

pub const SERVICE_CURRENT_DATA: u8 = 0x01;
pub const SERVICE_STORED_DTCS: u8 = 0x03;
pub const SERVICE_CLEAR_DTCS: u8 = 0x04;
pub const SERVICE_PENDING_DTCS: u8 = 0x07;
pub const SERVICE_VEHICLE_INFO: u8 = 0x09;
pub const SERVICE_PERMANENT_DTCS: u8 = 0x0A;
pub const SUPPORT_PIDS: [u8; 3] = [0x00, 0x20, 0x40];
