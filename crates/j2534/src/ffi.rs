use std::ffi::{c_char, c_ulong, c_void};

pub const DATA_LEN: usize = 4128;

pub const J1850VPW: u32 = 0x01;
pub const J1850PWM: u32 = 0x02;
pub const ISO9141: u32 = 0x03;
pub const ISO14230: u32 = 0x04;
pub const CAN: u32 = 0x05;
pub const ISO15765: u32 = 0x06;

pub const STATUS_NOERROR: i32 = 0x00;
pub const ERR_NOT_SUPPORTED: i32 = 0x01;
pub const ERR_INVALID_CHANNEL_ID: i32 = 0x02;
pub const ERR_INVALID_PROTOCOL_ID: i32 = 0x03;
pub const ERR_NULL_PARAMETER: i32 = 0x04;
pub const ERR_INVALID_IOCTL_VALUE: i32 = 0x05;
pub const ERR_INVALID_FLAGS: i32 = 0x06;
pub const ERR_FAILED: i32 = 0x07;
pub const ERR_DEVICE_NOT_CONNECTED: i32 = 0x08;
pub const ERR_TIMEOUT: i32 = 0x09;
pub const ERR_INVALID_MSG: i32 = 0x0A;
pub const ERR_INVALID_TIME_INTERVAL: i32 = 0x0B;
pub const ERR_EXCEEDED_LIMIT: i32 = 0x0C;
pub const ERR_INVALID_MSG_ID: i32 = 0x0D;
pub const ERR_DEVICE_IN_USE: i32 = 0x0E;
pub const ERR_INVALID_IOCTL_ID: i32 = 0x0F;
pub const ERR_BUFFER_EMPTY: i32 = 0x10;
pub const ERR_BUFFER_FULL: i32 = 0x11;
pub const ERR_BUFFER_OVERFLOW: i32 = 0x12;
pub const ERR_PIN_INVALID: i32 = 0x13;
pub const ERR_CHANNEL_IN_USE: i32 = 0x14;
pub const ERR_MSG_PROTOCOL_ID: i32 = 0x15;
pub const ERR_INVALID_FILTER_ID: i32 = 0x16;
pub const ERR_NO_FLOW_CONTROL: i32 = 0x17;
pub const ERR_NOT_UNIQUE: i32 = 0x18;
pub const ERR_INVALID_BAUDRATE: i32 = 0x19;
pub const ERR_INVALID_DEVICE_ID: i32 = 0x1A;

pub const STATUS_NAMES: &[(i32, &str)] = &[
    (STATUS_NOERROR, "STATUS_NOERROR"),
    (ERR_NOT_SUPPORTED, "ERR_NOT_SUPPORTED"),
    (ERR_INVALID_CHANNEL_ID, "ERR_INVALID_CHANNEL_ID"),
    (ERR_INVALID_PROTOCOL_ID, "ERR_INVALID_PROTOCOL_ID"),
    (ERR_NULL_PARAMETER, "ERR_NULL_PARAMETER"),
    (ERR_INVALID_IOCTL_VALUE, "ERR_INVALID_IOCTL_VALUE"),
    (ERR_INVALID_FLAGS, "ERR_INVALID_FLAGS"),
    (ERR_FAILED, "ERR_FAILED"),
    (ERR_DEVICE_NOT_CONNECTED, "ERR_DEVICE_NOT_CONNECTED"),
    (ERR_TIMEOUT, "ERR_TIMEOUT"),
    (ERR_INVALID_MSG, "ERR_INVALID_MSG"),
    (ERR_INVALID_TIME_INTERVAL, "ERR_INVALID_TIME_INTERVAL"),
    (ERR_EXCEEDED_LIMIT, "ERR_EXCEEDED_LIMIT"),
    (ERR_INVALID_MSG_ID, "ERR_INVALID_MSG_ID"),
    (ERR_DEVICE_IN_USE, "ERR_DEVICE_IN_USE"),
    (ERR_INVALID_IOCTL_ID, "ERR_INVALID_IOCTL_ID"),
    (ERR_BUFFER_EMPTY, "ERR_BUFFER_EMPTY"),
    (ERR_BUFFER_FULL, "ERR_BUFFER_FULL"),
    (ERR_BUFFER_OVERFLOW, "ERR_BUFFER_OVERFLOW"),
    (ERR_PIN_INVALID, "ERR_PIN_INVALID"),
    (ERR_CHANNEL_IN_USE, "ERR_CHANNEL_IN_USE"),
    (ERR_MSG_PROTOCOL_ID, "ERR_MSG_PROTOCOL_ID"),
    (ERR_INVALID_FILTER_ID, "ERR_INVALID_FILTER_ID"),
    (ERR_NO_FLOW_CONTROL, "ERR_NO_FLOW_CONTROL"),
    (ERR_NOT_UNIQUE, "ERR_NOT_UNIQUE"),
    (ERR_INVALID_BAUDRATE, "ERR_INVALID_BAUDRATE"),
    (ERR_INVALID_DEVICE_ID, "ERR_INVALID_DEVICE_ID"),
];

pub fn status_name(code: i32) -> &'static str {
    STATUS_NAMES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, n)| *n)
        .unwrap_or("an unknown status code")
}

pub const GET_CONFIG: u32 = 0x01;
pub const SET_CONFIG: u32 = 0x02;
pub const READ_VBATT: u32 = 0x03;
pub const FIVE_BAUD_INIT: u32 = 0x04;
pub const FAST_INIT: u32 = 0x05;
pub const CLEAR_TX_BUFFER: u32 = 0x07;
pub const CLEAR_RX_BUFFER: u32 = 0x08;
pub const CLEAR_MSG_FILTERS: u32 = 0x0A;

pub const PASS_FILTER: u32 = 0x01;
pub const BLOCK_FILTER: u32 = 0x02;
pub const FLOW_CONTROL_FILTER: u32 = 0x03;

pub const DATA_RATE: u32 = 0x01;
pub const LOOPBACK: u32 = 0x03;
pub const P3_MIN: u32 = 0x0A;
pub const ISO15765_BS: u32 = 0x1E;
pub const ISO15765_STMIN: u32 = 0x1F;

pub const CAN_29BIT_ID: u32 = 0x100;
pub const ISO9141_NO_CHECKSUM: u32 = 0x200;
pub const CAN_ID_BOTH: u32 = 0x800;

pub const ISO15765_FRAME_PAD: u32 = 0x40;

pub const TX_MSG_TYPE: u32 = 0x01;
pub const START_OF_MESSAGE: u32 = 0x02;
pub const TX_DONE: u32 = 0x08;

pub fn protocol_name(id: u32) -> &'static str {
    match id {
        J1850VPW => "J1850 VPW",
        J1850PWM => "J1850 PWM",
        ISO9141 => "ISO 9141",
        ISO14230 => "ISO 14230",
        CAN => "CAN",
        ISO15765 => "ISO 15765",
        _ => "an unknown protocol",
    }
}

#[repr(C)]
#[derive(Clone)]
pub struct PassThruMsg {
    pub protocol_id: c_ulong,
    pub rx_status: c_ulong,
    pub tx_flags: c_ulong,
    pub timestamp: c_ulong,
    pub data_size: c_ulong,
    pub extra_data_index: c_ulong,
    pub data: [u8; DATA_LEN],
}

impl Default for PassThruMsg {
    fn default() -> Self {
        PassThruMsg {
            protocol_id: 0,
            rx_status: 0,
            tx_flags: 0,
            timestamp: 0,
            data_size: 0,
            extra_data_index: 0,
            data: [0; DATA_LEN],
        }
    }
}

impl PassThruMsg {
    pub fn bytes(&self) -> &[u8] {
        let n = (self.data_size as usize).min(DATA_LEN);
        &self.data[..n]
    }
}

#[repr(C)]
pub struct SByteArray {
    pub num_of_bytes: c_ulong,
    pub byte_ptr: *mut u8,
}

#[repr(C)]
pub struct SConfig {
    pub parameter: c_ulong,
    pub value: c_ulong,
}

#[repr(C)]
pub struct SConfigList {
    pub num_of_params: c_ulong,
    pub config_ptr: *mut SConfig,
}

pub type OpenFn = unsafe extern "system" fn(*const c_void, *mut c_ulong) -> i32;
pub type CloseFn = unsafe extern "system" fn(c_ulong) -> i32;
pub type ConnectFn =
    unsafe extern "system" fn(c_ulong, c_ulong, c_ulong, c_ulong, *mut c_ulong) -> i32;
pub type DisconnectFn = unsafe extern "system" fn(c_ulong) -> i32;
pub type ReadMsgsFn =
    unsafe extern "system" fn(c_ulong, *mut PassThruMsg, *mut c_ulong, c_ulong) -> i32;
pub type WriteMsgsFn =
    unsafe extern "system" fn(c_ulong, *const PassThruMsg, *mut c_ulong, c_ulong) -> i32;
pub type StartMsgFilterFn = unsafe extern "system" fn(
    c_ulong,
    c_ulong,
    *const PassThruMsg,
    *const PassThruMsg,
    *const PassThruMsg,
    *mut c_ulong,
) -> i32;
pub type StopMsgFilterFn = unsafe extern "system" fn(c_ulong, c_ulong) -> i32;
pub type IoctlFn = unsafe extern "system" fn(c_ulong, c_ulong, *const c_void, *mut c_void) -> i32;
pub type ReadVersionFn =
    unsafe extern "system" fn(c_ulong, *mut c_char, *mut c_char, *mut c_char) -> i32;
pub type GetLastErrorFn = unsafe extern "system" fn(*mut c_char) -> i32;
