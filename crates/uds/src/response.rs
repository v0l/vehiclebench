use std::fmt;

use obd::Dtc;

use crate::error::UdsError;

pub const STATUS_BITS: [&str; 8] = [
    "testFailed",
    "testFailedThisOperationCycle",
    "pendingDTC",
    "confirmedDTC",
    "testNotCompletedSinceLastClear",
    "testFailedSinceLastClear",
    "testNotCompletedThisOperationCycle",
    "warningIndicatorRequested",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DtcStatus(pub u8);

impl DtcStatus {
    pub fn names(self) -> Vec<&'static str> {
        (0..8)
            .filter(|b| self.0 & (1 << b) != 0)
            .map(|b| STATUS_BITS[b])
            .collect()
    }

    pub fn is_confirmed(self) -> bool {
        self.0 & 0x08 != 0
    }

    pub fn is_pending(self) -> bool {
        self.0 & 0x04 != 0
    }

    pub fn warning_lamp(self) -> bool {
        self.0 & 0x80 != 0
    }
}

impl fmt::Display for DtcStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.names();
        if names.is_empty() {
            write!(f, "{:02X}", self.0)
        } else {
            write!(f, "{:02X} ({})", self.0, names.join(", "))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UdsDtc(pub u32);

impl UdsDtc {
    pub fn from_bytes(b: &[u8]) -> Self {
        UdsDtc((u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]))
    }

    pub fn bytes(self) -> [u8; 3] {
        let b = self.0.to_be_bytes();
        [b[1], b[2], b[3]]
    }

    pub fn code(self) -> Dtc {
        Dtc((self.0 >> 8) as u16)
    }

    pub fn failure_type(self) -> u8 {
        self.0 as u8
    }
}

impl fmt::Display for UdsDtc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{:02X}", self.code(), self.failure_type())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DtcRecord {
    pub dtc: UdsDtc,
    pub status: DtcStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DtcCount {
    pub availability_mask: u8,
    pub format: u8,
    pub count: u16,
}

pub fn dtc_format_name(format: u8) -> &'static str {
    match format {
        0x00 => "SAE J2012-DA format 00",
        0x01 => "ISO 14229-1",
        0x02 => "SAE J1939-73",
        0x03 => "ISO 11992-4",
        0x04 => "SAE J2012-DA format 04",
        _ => "reserved",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DtcList {
    pub availability_mask: u8,
    pub records: Vec<DtcRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DtcRecordData {
    pub dtc: UdsDtc,
    pub status: DtcStatus,
    pub records: Vec<(u8, Vec<u8>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionTiming {
    pub session: u8,
    pub p2_ms: u16,
    pub p2_star_ms: u32,
}

fn short(what: &str, need: usize, got: &[u8]) -> UdsError {
    UdsError::Malformed {
        what: what.to_string(),
        detail: format!("needs at least {need} bytes, got {}", got.len()),
        bytes: got.to_vec(),
    }
}

pub fn parse_session(body: &[u8]) -> Result<SessionTiming, UdsError> {
    if body.is_empty() {
        return Err(short("session control answer", 1, body));
    }
    let session = body[0];
    if body.len() < 5 {
        return Ok(SessionTiming {
            session,
            p2_ms: 50,
            p2_star_ms: 5000,
        });
    }
    Ok(SessionTiming {
        session,
        p2_ms: u16::from_be_bytes([body[1], body[2]]),
        p2_star_ms: u32::from(u16::from_be_bytes([body[3], body[4]])) * 10,
    })
}

pub fn parse_count(body: &[u8]) -> Result<DtcCount, UdsError> {
    if body.len() < 4 {
        return Err(short("DTC count answer (19 01)", 4, body));
    }
    Ok(DtcCount {
        availability_mask: body[0],
        format: body[1],
        count: u16::from_be_bytes([body[2], body[3]]),
    })
}

pub fn parse_dtc_list(body: &[u8]) -> Result<DtcList, UdsError> {
    let Some((&availability_mask, rest)) = body.split_first() else {
        return Err(short("DTC list answer", 1, body));
    };
    if !rest.len().is_multiple_of(4) {
        return Err(UdsError::Malformed {
            what: "DTC list answer".into(),
            detail: format!(
                "{} bytes after the mask is not a whole number of 4 byte records",
                rest.len()
            ),
            bytes: body.to_vec(),
        });
    }
    let records = rest
        .chunks(4)
        .map(|c| DtcRecord {
            dtc: UdsDtc::from_bytes(&c[..3]),
            status: DtcStatus(c[3]),
        })
        .collect();
    Ok(DtcList {
        availability_mask,
        records,
    })
}

pub fn parse_record_data(
    body: &[u8],
    record_len: Option<usize>,
) -> Result<DtcRecordData, UdsError> {
    if body.len() < 4 {
        return Err(short("DTC record answer", 4, body));
    }
    let dtc = UdsDtc::from_bytes(&body[..3]);
    let status = DtcStatus(body[3]);
    let mut records = Vec::new();
    let rest = &body[4..];
    if !rest.is_empty() {
        match record_len {
            Some(n) if n > 0 => {
                for chunk in rest.chunks(1 + n) {
                    if chunk.len() < 1 + n {
                        return Err(UdsError::Malformed {
                            what: "DTC record answer".into(),
                            detail: format!("record {:02X} is cut short", chunk[0]),
                            bytes: body.to_vec(),
                        });
                    }
                    records.push((chunk[0], chunk[1..].to_vec()));
                }
            }
            _ => records.push((rest[0], rest[1..].to_vec())),
        }
    }
    Ok(DtcRecordData {
        dtc,
        status,
        records,
    })
}

pub fn parse_did_values(requested: &[u16], body: &[u8]) -> Result<Vec<(u16, Vec<u8>)>, UdsError> {
    if body.len() < 2 {
        return Err(short("read data by identifier answer", 2, body));
    }
    let did = u16::from_be_bytes([body[0], body[1]]);
    if requested.len() == 1 {
        if did != requested[0] {
            return Err(UdsError::Malformed {
                what: "read data by identifier answer".into(),
                detail: format!("asked for {:04X}, got {did:04X}", requested[0]),
                bytes: body.to_vec(),
            });
        }
        return Ok(vec![(did, body[2..].to_vec())]);
    }
    let mut starts: Vec<(usize, u16)> = Vec::new();
    let mut i = 0;
    let mut want = requested.iter().peekable();
    while i + 1 < body.len() {
        let d = u16::from_be_bytes([body[i], body[i + 1]]);
        if want.peek().is_some_and(|w| **w == d) {
            starts.push((i, d));
            want.next();
            i += 2;
        } else {
            i += 1;
        }
    }
    if starts.first().map(|s| s.0) != Some(0) {
        return Err(UdsError::Malformed {
            what: "read data by identifier answer".into(),
            detail: "does not start with a requested identifier".into(),
            bytes: body.to_vec(),
        });
    }
    let mut out = Vec::new();
    for (n, (at, d)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map(|s| s.0).unwrap_or(body.len());
        out.push((*d, body[at + 2..end].to_vec()));
    }
    Ok(out)
}
