use isotp::CanId;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SlcanError {
    #[error(
        "{0} bit/s is not one of the slcan rates 10k, 20k, 50k, 100k, 125k, 250k, 500k, 800k, 1M"
    )]
    BadBitrate(u32),
    #[error("slcan line {0:?} is not understood")]
    BadLine(String),
    #[error("slcan frame {0:?} has a bad id or length")]
    BadFrame(String),
    #[error("a CAN frame carries at most {max} bytes, this one has {got}")]
    TooLong { got: usize, max: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub id: CanId,
    pub data: Vec<u8>,
    pub fd: bool,
    pub remote: bool,
}

impl Frame {
    pub fn classic(id: CanId, data: &[u8]) -> Self {
        Frame {
            id,
            data: data.to_vec(),
            fd: false,
            remote: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Bitrate(u32),
    Open,
    Close,
    ListenOnly,
    Loopback,
    Status,
    Version,
    FirmwareVersion,
    SerialNumber,
    TimestampOn(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatusFlags(pub u8);

impl StatusFlags {
    pub const RX_FIFO_FULL: u8 = 0x01;
    pub const TX_FIFO_FULL: u8 = 0x02;
    pub const ERROR_WARNING: u8 = 0x04;
    pub const DATA_OVERRUN: u8 = 0x08;
    pub const ERROR_PASSIVE: u8 = 0x20;
    pub const ARBITRATION_LOST: u8 = 0x40;
    pub const BUS_ERROR: u8 = 0x80;

    pub fn has(self, flag: u8) -> bool {
        self.0 & flag != 0
    }

    pub fn describe(self) -> String {
        let names = [
            (Self::RX_FIFO_FULL, "receive FIFO full"),
            (Self::TX_FIFO_FULL, "transmit FIFO full"),
            (Self::ERROR_WARNING, "error warning"),
            (Self::DATA_OVERRUN, "data overrun"),
            (Self::ERROR_PASSIVE, "error passive"),
            (Self::ARBITRATION_LOST, "arbitration lost"),
            (Self::BUS_ERROR, "bus error"),
        ];
        let set: Vec<&str> = names
            .iter()
            .filter(|(f, _)| self.has(*f))
            .map(|(_, n)| *n)
            .collect();
        if set.is_empty() {
            "no errors".into()
        } else {
            set.join(", ")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Ok,
    Error,
    Frame(Frame),
    TxAck { extended: bool },
    Status(StatusFlags),
    Text(String),
}

pub fn bitrate_code(bitrate: u32) -> Result<u8, SlcanError> {
    Ok(match bitrate {
        10_000 => 0,
        20_000 => 1,
        50_000 => 2,
        100_000 => 3,
        125_000 => 4,
        250_000 => 5,
        500_000 => 6,
        800_000 => 7,
        1_000_000 => 8,
        other => return Err(SlcanError::BadBitrate(other)),
    })
}

pub fn encode_command(command: Command) -> Result<String, SlcanError> {
    Ok(match command {
        Command::Bitrate(b) => format!("S{}\r", bitrate_code(b)?),
        Command::Open => "O\r".into(),
        Command::Close => "C\r".into(),
        Command::ListenOnly => "L\r".into(),
        Command::Loopback => "l\r".into(),
        Command::FirmwareVersion => "v\r".into(),
        Command::Status => "F\r".into(),
        Command::Version => "V\r".into(),
        Command::SerialNumber => "N\r".into(),
        Command::TimestampOn(on) => format!("Z{}\r", u8::from(on)),
    })
}

const FD_LENGTHS: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

pub fn len_for_dlc(dlc: u8) -> usize {
    FD_LENGTHS[usize::from(dlc & 0x0F)]
}

pub fn dlc_for_len(len: usize) -> Option<u8> {
    FD_LENGTHS.iter().position(|&l| l >= len).map(|p| p as u8)
}

pub fn encode_frame(frame: &Frame) -> Result<String, SlcanError> {
    let max = if frame.fd { 64 } else { 8 };
    if frame.data.len() > max {
        return Err(SlcanError::TooLong {
            got: frame.data.len(),
            max,
        });
    }
    let letter = match (frame.fd, frame.remote, frame.id.is_extended()) {
        (false, false, false) => 't',
        (false, false, true) => 'T',
        (false, true, false) => 'r',
        (false, true, true) => 'R',
        (true, _, false) => 'd',
        (true, _, true) => 'D',
    };
    let (dlc, padded) = if frame.fd {
        let dlc = dlc_for_len(frame.data.len()).expect("length checked");
        let mut data = frame.data.clone();
        data.resize(len_for_dlc(dlc), 0);
        (dlc, data)
    } else {
        (frame.data.len() as u8, frame.data.clone())
    };
    let mut out = String::new();
    out.push(letter);
    out.push_str(&frame.id.hex());
    out.push_str(&format!("{dlc:X}"));
    if !frame.remote {
        for b in &padded {
            out.push_str(&format!("{b:02X}"));
        }
    }
    out.push('\r');
    Ok(out)
}

fn hex_u32(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(text, 16).ok()
}

fn parse_frame(line: &str) -> Result<Frame, SlcanError> {
    let bad = || SlcanError::BadFrame(line.to_string());
    let letter = line.chars().next().ok_or_else(bad)?;
    let (fd, remote, extended) = match letter {
        't' => (false, false, false),
        'T' => (false, false, true),
        'r' => (false, true, false),
        'R' => (false, true, true),
        'd' => (true, false, false),
        'D' => (true, false, true),
        _ => return Err(bad()),
    };
    let id_len = if extended { 8 } else { 3 };
    let rest = &line[1..];
    if rest.len() < id_len + 1 || !rest.is_ascii() {
        return Err(bad());
    }
    let raw = hex_u32(&rest[..id_len]).ok_or_else(bad)?;
    let id = if extended {
        if raw > 0x1FFF_FFFF {
            return Err(bad());
        }
        CanId::extended(raw)
    } else {
        if raw > 0x7FF {
            return Err(bad());
        }
        CanId::standard(raw)
    };
    let dlc = u8::from_str_radix(&rest[id_len..id_len + 1], 16).map_err(|_| bad())?;
    let len = if fd {
        len_for_dlc(dlc)
    } else if dlc <= 8 {
        usize::from(dlc)
    } else {
        return Err(bad());
    };
    let body = &rest[id_len + 1..];
    if remote {
        return Ok(Frame {
            id,
            data: Vec::new(),
            fd,
            remote,
        });
    }
    if body.len() < len * 2 {
        return Err(bad());
    }
    let mut data = Vec::with_capacity(len);
    for i in 0..len {
        data.push(u8::from_str_radix(&body[i * 2..i * 2 + 2], 16).map_err(|_| bad())?);
    }
    Ok(Frame {
        id,
        data,
        fd,
        remote,
    })
}

pub fn parse_reply(line: &str) -> Result<Reply, SlcanError> {
    let line = line.trim_end_matches(['\r', '\n']);
    match line {
        "" => return Ok(Reply::Ok),
        "z" => return Ok(Reply::TxAck { extended: false }),
        "Z" => return Ok(Reply::TxAck { extended: true }),
        _ => {}
    }
    let first = line.chars().next().expect("not empty");
    match first {
        't' | 'T' | 'r' | 'R' | 'd' | 'D' => parse_frame(line).map(Reply::Frame),
        'F' if line.len() == 3 => u8::from_str_radix(&line[1..], 16)
            .map(|v| Reply::Status(StatusFlags(v)))
            .map_err(|_| SlcanError::BadLine(line.to_string())),
        'V' | 'v' | 'N' => Ok(Reply::Text(line.to_string())),
        _ => Err(SlcanError::BadLine(line.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn std(raw: u32) -> CanId {
        CanId::standard(raw)
    }

    #[test]
    fn commands_encode_as_lawicel_text() {
        let text = |c| encode_command(c).unwrap();
        assert_eq!(text(Command::Bitrate(500_000)), "S6\r");
        assert_eq!(text(Command::Bitrate(250_000)), "S5\r");
        assert_eq!(text(Command::Bitrate(1_000_000)), "S8\r");
        assert_eq!(text(Command::Open), "O\r");
        assert_eq!(text(Command::Close), "C\r");
        assert_eq!(text(Command::ListenOnly), "L\r");
        assert_eq!(text(Command::Status), "F\r");
        assert_eq!(text(Command::TimestampOn(false)), "Z0\r");
    }

    #[test]
    fn an_unlisted_bit_rate_is_refused() {
        assert_eq!(
            encode_command(Command::Bitrate(33_333)),
            Err(SlcanError::BadBitrate(33_333))
        );
    }

    #[test]
    fn standard_and_extended_frames_encode() {
        let f = Frame::classic(std(0x7DF), &[0x02, 0x01, 0x00]);
        assert_eq!(encode_frame(&f).unwrap(), "t7DF30201 00\r".replace(' ', ""));
        let f = Frame::classic(CanId::extended(0x18DB33F1), &[0x02, 0x01, 0x0C]);
        assert_eq!(
            encode_frame(&f).unwrap(),
            "T18DB33F130201 0C\r".replace(' ', "")
        );
    }

    #[test]
    fn frames_round_trip_through_text() {
        let frames = [
            Frame::classic(std(0x123), &[]),
            Frame::classic(std(0x7E8), &[0x10, 0x14, 0x62, 0xF1, 0x90, 1, 2, 3]),
            Frame::classic(CanId::extended(0x1FFF_FFFF), &[0xFF; 8]),
            Frame {
                id: std(0x100),
                data: Vec::new(),
                fd: false,
                remote: true,
            },
            Frame {
                id: std(0x2A0),
                data: (0..12).collect(),
                fd: true,
                remote: false,
            },
            Frame {
                id: CanId::extended(0x00ABCDEF),
                data: (0..64).collect(),
                fd: true,
                remote: false,
            },
        ];
        for f in frames {
            let text = encode_frame(&f).unwrap();
            assert_eq!(
                parse_reply(&text).unwrap(),
                Reply::Frame(f.clone()),
                "{text}"
            );
        }
    }

    #[test]
    fn fd_lengths_pad_to_the_next_dlc() {
        let f = Frame {
            id: std(0x10),
            data: vec![1, 2, 3, 4, 5, 6, 7, 8, 9],
            fd: true,
            remote: false,
        };
        let text = encode_frame(&f).unwrap();
        assert_eq!(text, "d0109010203040506070809000000\r");
        assert_eq!(len_for_dlc(13), 32);
        assert_eq!(dlc_for_len(33), Some(14));
        assert_eq!(dlc_for_len(65), None);
    }

    #[test]
    fn too_long_a_classic_frame_is_refused() {
        let f = Frame::classic(std(1), &[0; 9]);
        assert_eq!(
            encode_frame(&f),
            Err(SlcanError::TooLong { got: 9, max: 8 })
        );
    }

    #[test]
    fn replies_parse() {
        assert_eq!(parse_reply("\r").unwrap(), Reply::Ok);
        assert_eq!(
            parse_reply("z\r").unwrap(),
            Reply::TxAck { extended: false }
        );
        assert_eq!(parse_reply("Z\r").unwrap(), Reply::TxAck { extended: true });
        assert_eq!(
            parse_reply("F28\r").unwrap(),
            Reply::Status(StatusFlags(0x28))
        );
        assert_eq!(parse_reply("V1013\r").unwrap(), Reply::Text("V1013".into()));
        assert!(parse_reply("Q9\r").is_err());
    }

    #[test]
    fn status_flags_are_named() {
        assert_eq!(StatusFlags(0).describe(), "no errors");
        assert_eq!(StatusFlags(0x88).describe(), "data overrun, bus error");
    }

    #[test]
    fn bad_frames_are_refused() {
        for bad in [
            "t8001",
            "t7DF3AA",
            "tXYZ0",
            "T200000000",
            "t7DF9",
            "t7DF2AA",
        ] {
            assert!(parse_reply(bad).is_err(), "{bad}");
        }
    }
}
