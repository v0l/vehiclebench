mod client;
mod error;
mod frame;
mod line;
mod nrc;
mod pulse;
mod service;
mod timing;

#[cfg(feature = "kline")]
mod serial_kline;

pub use client::{
    Connection, InitKind, KwpClient, KwpDtc, NEGATIVE, OBD_FUNCTIONAL_ADDRESS,
    SID_READ_DTC_BY_STATUS, SID_READ_ECU_ID, SID_READ_LOCAL_ID, SID_START_COMMUNICATION,
    SID_STOP_COMMUNICATION, SID_TESTER_PRESENT, TESTER_ADDRESS, parse_dtcs_by_status,
};
pub use error::KwpError;
pub use frame::{
    Addressing, FMT_FUNCTIONAL, FMT_NO_ADDRESS, FMT_PHYSICAL, Frame, KeyBytes, MAX_DATA, checksum,
    decode, encode, expected_len, header_len,
};
pub use line::KLine;
pub use nrc::{KWP_NRC_BUSY, KWP_NRC_NAMES, KWP_NRC_PENDING, kwp_nrc_name};
pub use pulse::{Pulse, PulsePattern, five_baud_segments, sleep_until};
pub use service::{ECU_ID_OPTIONS, KWP_WRITE_SERVICES, KwpService, ecu_id_name, refuse_writes};
pub use timing::{InitTiming, KLINE_BAUD, KwpTiming};

#[cfg(feature = "kline")]
pub use serial_kline::SerialKLine;

pub const KLINE_SUPPORTED: bool = cfg!(feature = "kline");
