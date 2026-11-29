pub mod slcan_codec;

pub use slcan_codec::{
    Command, Frame, Reply, SlcanError, StatusFlags, bitrate_code, dlc_for_len, encode_command,
    encode_frame, len_for_dlc, parse_reply,
};
