use std::fmt;

#[derive(Clone, Copy, Debug)]
pub struct PidInfo {
    pub pid: u8,
    pub bytes: usize,
    pub name: &'static str,
    pub unit: &'static str,
    decode: fn(&[u8]) -> f64,
}

fn a(d: &[u8]) -> f64 {
    f64::from(d[0])
}
fn ab(d: &[u8]) -> f64 {
    f64::from(d[0]) * 256.0 + f64::from(d[1])
}

pub const PIDS: &[PidInfo] = &[
    PidInfo {
        pid: 0x04,
        bytes: 1,
        name: "Calculated engine load",
        unit: "%",
        decode: |d| a(d) * 100.0 / 255.0,
    },
    PidInfo {
        pid: 0x05,
        bytes: 1,
        name: "Engine coolant temperature",
        unit: "C",
        decode: |d| a(d) - 40.0,
    },
    PidInfo {
        pid: 0x06,
        bytes: 1,
        name: "Short term fuel trim bank 1",
        unit: "%",
        decode: |d| a(d) * 100.0 / 128.0 - 100.0,
    },
    PidInfo {
        pid: 0x07,
        bytes: 1,
        name: "Long term fuel trim bank 1",
        unit: "%",
        decode: |d| a(d) * 100.0 / 128.0 - 100.0,
    },
    PidInfo {
        pid: 0x0A,
        bytes: 1,
        name: "Fuel pressure gauge",
        unit: "kPa",
        decode: |d| a(d) * 3.0,
    },
    PidInfo {
        pid: 0x0B,
        bytes: 1,
        name: "Intake manifold absolute pressure",
        unit: "kPa",
        decode: a,
    },
    PidInfo {
        pid: 0x0C,
        bytes: 2,
        name: "Engine speed",
        unit: "rpm",
        decode: |d| ab(d) / 4.0,
    },
    PidInfo {
        pid: 0x0D,
        bytes: 1,
        name: "Vehicle speed",
        unit: "km/h",
        decode: a,
    },
    PidInfo {
        pid: 0x0E,
        bytes: 1,
        name: "Timing advance",
        unit: "degrees",
        decode: |d| a(d) / 2.0 - 64.0,
    },
    PidInfo {
        pid: 0x0F,
        bytes: 1,
        name: "Intake air temperature",
        unit: "C",
        decode: |d| a(d) - 40.0,
    },
    PidInfo {
        pid: 0x10,
        bytes: 2,
        name: "Mass air flow rate",
        unit: "g/s",
        decode: |d| ab(d) / 100.0,
    },
    PidInfo {
        pid: 0x11,
        bytes: 1,
        name: "Throttle position",
        unit: "%",
        decode: |d| a(d) * 100.0 / 255.0,
    },
    PidInfo {
        pid: 0x1C,
        bytes: 1,
        name: "OBD standard the vehicle conforms to",
        unit: "code",
        decode: a,
    },
    PidInfo {
        pid: 0x1F,
        bytes: 2,
        name: "Run time since engine start",
        unit: "s",
        decode: ab,
    },
    PidInfo {
        pid: 0x21,
        bytes: 2,
        name: "Distance with MIL on",
        unit: "km",
        decode: ab,
    },
    PidInfo {
        pid: 0x23,
        bytes: 2,
        name: "Fuel rail pressure gauge",
        unit: "kPa",
        decode: |d| ab(d) * 10.0,
    },
    PidInfo {
        pid: 0x24,
        bytes: 2,
        name: "Oxygen sensor 1 equivalence ratio",
        unit: "lambda",
        decode: |d| ab(d) * 2.0 / 65536.0,
    },
    PidInfo {
        pid: 0x44,
        bytes: 2,
        name: "Commanded equivalence ratio",
        unit: "lambda",
        decode: |d| ab(d) * 2.0 / 65536.0,
    },
    PidInfo {
        pid: 0x2F,
        bytes: 1,
        name: "Fuel tank level",
        unit: "%",
        decode: |d| a(d) * 100.0 / 255.0,
    },
    PidInfo {
        pid: 0x42,
        bytes: 2,
        name: "Control module voltage",
        unit: "V",
        decode: |d| ab(d) / 1000.0,
    },
    PidInfo {
        pid: 0x5C,
        bytes: 1,
        name: "Engine oil temperature",
        unit: "C",
        decode: |d| a(d) - 40.0,
    },
];

pub fn pid_info(pid: u8) -> Option<&'static PidInfo> {
    PIDS.iter().find(|p| p.pid == pid)
}

impl PidInfo {
    pub fn value(&self, data: &[u8]) -> f64 {
        (self.decode)(data)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub pid: u8,
    pub name: &'static str,
    pub value: f64,
    pub unit: &'static str,
}

impl fmt::Display for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = format!("{:.2}", self.value);
        let shown = shown.trim_end_matches('0').trim_end_matches('.');
        write!(f, "{:02X} {}: {} {}", self.pid, self.name, shown, self.unit)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("reply {got:02X?} is not an answer to service {service:02X} PID {pid:02X}")]
    WrongReply { service: u8, pid: u8, got: Vec<u8> },
    #[error("PID {pid:02X} needs {need} data bytes, got {got}")]
    Short { pid: u8, need: usize, got: usize },
    #[error("PID {0:02X} has no formula in this build")]
    UnknownPid(u8),
    #[error("negative response to service {service:02X}: code {code:02X} ({})", nrc_name(*.code))]
    Negative { service: u8, code: u8 },
}

pub fn nrc_name(code: u8) -> &'static str {
    match code {
        0x10 => "general reject",
        0x11 => "service not supported",
        0x12 => "sub-function not supported",
        0x13 => "incorrect message length or format",
        0x22 => "conditions not correct",
        0x31 => "request out of range",
        0x33 => "security access denied",
        0x78 => "response pending",
        _ => "other",
    }
}

pub fn check_negative(service: u8, payload: &[u8]) -> Result<(), DecodeError> {
    if payload.len() >= 3 && payload[0] == 0x7F && payload[1] == service {
        return Err(DecodeError::Negative {
            service,
            code: payload[2],
        });
    }
    Ok(())
}

pub fn pid_data(service: u8, pid: u8, payload: &[u8]) -> Result<&[u8], DecodeError> {
    check_negative(service, payload)?;
    if payload.len() < 2 || payload[0] != service + 0x40 || payload[1] != pid {
        return Err(DecodeError::WrongReply {
            service,
            pid,
            got: payload.to_vec(),
        });
    }
    Ok(&payload[2..])
}

pub fn decode_pid(pid: u8, payload: &[u8]) -> Result<Reading, DecodeError> {
    let info = pid_info(pid).ok_or(DecodeError::UnknownPid(pid))?;
    let data = pid_data(0x01, pid, payload)?;
    if data.len() < info.bytes {
        return Err(DecodeError::Short {
            pid,
            need: info.bytes,
            got: data.len(),
        });
    }
    Ok(Reading {
        pid,
        name: info.name,
        value: info.value(&data[..info.bytes]),
        unit: info.unit,
    })
}

pub fn supported_from_bitmap(base: u8, bitmap: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (byte_index, byte) in bitmap.iter().take(4).enumerate() {
        for bit in 0..8 {
            if byte & (0x80 >> bit) != 0 {
                out.push(base + (byte_index * 8 + bit) as u8 + 1);
            }
        }
    }
    out
}

pub fn bitmap_from_supported(base: u8, pids: &[u8]) -> [u8; 4] {
    let mut out = [0u8; 4];
    for &pid in pids {
        if pid > base && pid <= base.saturating_add(32) {
            let n = usize::from(pid - base - 1);
            out[n / 8] |= 0x80 >> (n % 8);
        }
    }
    out
}
