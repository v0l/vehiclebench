use std::fmt;

use crate::pids::{DecodeError, check_negative};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dtc(pub u16);

impl Dtc {
    pub fn from_bytes(hi: u8, lo: u8) -> Self {
        Dtc(u16::from_be_bytes([hi, lo]))
    }

    pub fn to_bytes(self) -> [u8; 2] {
        self.0.to_be_bytes()
    }

    pub fn parse(code: &str) -> Option<Self> {
        let code = code.trim().to_ascii_uppercase();
        if code.len() != 5 || !code.is_ascii() {
            return None;
        }
        let system = match &code[..1] {
            "P" => 0,
            "C" => 1,
            "B" => 2,
            "U" => 3,
            _ => return None,
        };
        let second = code[1..2].parse::<u16>().ok().filter(|d| *d < 4)?;
        let rest = u16::from_str_radix(&code[2..], 16).ok()?;
        Some(Dtc((system << 14) | (second << 12) | rest))
    }
}

impl fmt::Display for Dtc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let system = ['P', 'C', 'B', 'U'][usize::from(self.0 >> 14)];
        write!(f, "{system}{}{:03X}", (self.0 >> 12) & 0x3, self.0 & 0x0FFF)
    }
}

pub fn decode_dtcs(
    service: u8,
    payloads: &[Vec<u8>],
    with_count: bool,
) -> Result<Vec<Dtc>, DecodeError> {
    let mut out = Vec::new();
    for payload in payloads {
        check_negative(service, payload)?;
        if payload.first() != Some(&(service + 0x40)) {
            return Err(DecodeError::WrongReply {
                service,
                pid: 0,
                got: payload.clone(),
            });
        }
        let body = if with_count {
            let count = usize::from(*payload.get(1).unwrap_or(&0));
            let body = &payload[2.min(payload.len())..];
            &body[..body.len().min(count * 2)]
        } else {
            &payload[1..]
        };
        for pair in body.as_chunks::<2>().0 {
            let dtc = Dtc::from_bytes(pair[0], pair[1]);
            if dtc.0 != 0 && !out.contains(&dtc) {
                out.push(dtc);
            }
        }
    }
    Ok(out)
}

pub fn decode_vin(payloads: &[Vec<u8>]) -> Result<String, DecodeError> {
    let mut parts: Vec<(u8, &[u8])> = Vec::new();
    for payload in payloads {
        check_negative(0x09, payload)?;
        if payload.len() < 3 || payload[0] != 0x49 || payload[1] != 0x02 {
            return Err(DecodeError::WrongReply {
                service: 0x09,
                pid: 0x02,
                got: payload.clone(),
            });
        }
        parts.push((payload[2], &payload[3..]));
    }
    if parts.len() > 1 {
        parts.sort_by_key(|(n, _)| *n);
    }
    let bytes: Vec<u8> = parts.iter().flat_map(|(_, d)| d.iter().copied()).collect();
    let text: String = bytes
        .iter()
        .skip_while(|b| **b == 0)
        .filter(|b| b.is_ascii_alphanumeric())
        .map(|&b| b as char)
        .collect();
    if text.len() != 17 {
        return Err(DecodeError::Short {
            pid: 0x02,
            need: 17,
            got: text.len(),
        });
    }
    Ok(text)
}

pub fn encode_dtcs(service: u8, dtcs: &[Dtc], with_count: bool) -> Vec<u8> {
    let mut out = vec![service + 0x40];
    if with_count {
        out.push(dtcs.len() as u8);
    }
    for d in dtcs {
        out.extend_from_slice(&d.to_bytes());
    }
    out
}
