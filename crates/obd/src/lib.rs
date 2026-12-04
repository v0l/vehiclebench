mod dtc;
mod freeze;
mod generic;
mod meaning;
mod monitors;
mod pids;
mod tests06;
mod vehicle;
mod vocab;

pub use dtc::{Dtc, decode_dtcs, decode_vin, encode_dtcs};
pub use freeze::{
    PID_FREEZE_DTC, SERVICE_FREEZE_FRAME, decode_freeze_dtc, decode_freeze_pid, encode_pid_value,
    freeze_supported,
};
pub use generic::{
    Description, Location, TableError, generic_codes, generic_description, parse_generic_table,
};
pub use meaning::{Meaning, Range, dtc_meaning};
pub use monitors::{
    ALL_MONITORS, Ignition, Monitor, MonitorId, MonitorSetup, PID_DRIVE_CYCLE, PID_MONITOR_STATUS,
    Readiness, decode_drive_cycle, decode_readiness, encode_monitors,
};
pub use pids::{
    DecodeError, PIDS, PidInfo, Reading, bitmap_from_supported, check_negative, decode_pid,
    nrc_name, pid_data, pid_info, supported_from_bitmap,
};
pub use tests06::{
    LEGACY_TEST_NOTE, LegacyTest, LimitKind, SERVICE_MONITOR_TESTS, TestResult, TestSpec, Uas,
    decode_legacy_tests, decode_tests, encode_legacy_test, encode_tests, mid_name, tid_name, uas,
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
