use crate::error::KwpError;

pub const FMT_NO_ADDRESS: u8 = 0x00;
pub const FMT_PHYSICAL: u8 = 0x80;
pub const FMT_FUNCTIONAL: u8 = 0xC0;
pub const MAX_DATA: usize = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addressing {
    Physical,
    Functional,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyBytes {
    pub kb1: u8,
    pub kb2: u8,
}

impl KeyBytes {
    pub fn length_in_format(self) -> bool {
        self.kb1 & 0x01 != 0
    }

    pub fn length_byte(self) -> bool {
        self.kb1 & 0x02 != 0
    }

    pub fn one_byte_header(self) -> bool {
        self.kb1 & 0x04 != 0
    }

    pub fn address_header(self) -> bool {
        self.kb1 & 0x08 != 0
    }

    pub fn is_kwp2000(self) -> bool {
        self.kb2 == 0x8F
    }

    pub fn describe(self) -> String {
        let mut parts = Vec::new();
        if self.length_in_format() {
            parts.push("length in format byte");
        }
        if self.length_byte() {
            parts.push("extra length byte");
        }
        if self.one_byte_header() {
            parts.push("one byte header");
        }
        if self.address_header() {
            parts.push("address header");
        }
        if parts.is_empty() {
            parts.push("no format bits set");
        }
        format!(
            "KB1 {:02X} KB2 {:02X} ({})",
            self.kb1,
            self.kb2,
            parts.join(", ")
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub format: u8,
    pub target: Option<u8>,
    pub source: Option<u8>,
    pub data: Vec<u8>,
}

pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}

pub fn encode(
    data: &[u8],
    addressing: Option<(Addressing, u8, u8)>,
    keys: KeyBytes,
) -> Result<Vec<u8>, KwpError> {
    if data.is_empty() || data.len() > MAX_DATA {
        return Err(KwpError::TooLong { length: data.len() });
    }
    let mode = match addressing {
        None => FMT_NO_ADDRESS,
        Some((Addressing::Physical, _, _)) => FMT_PHYSICAL,
        Some((Addressing::Functional, _, _)) => FMT_FUNCTIONAL,
    };
    let fits_format = data.len() <= 0x3F && (keys.length_in_format() || !keys.length_byte());
    if !fits_format && !keys.length_byte() {
        return Err(KwpError::KeyBytes {
            kb1: keys.kb1,
            kb2: keys.kb2,
            what: format!("a {} byte message", data.len()),
        });
    }
    let mut out = vec![if fits_format {
        mode | data.len() as u8
    } else {
        mode
    }];
    if let Some((_, target, source)) = addressing {
        out.push(target);
        out.push(source);
    }
    if !fits_format {
        out.push(data.len() as u8);
    }
    out.extend_from_slice(data);
    out.push(checksum(&out));
    Ok(out)
}

pub fn header_len(format: u8) -> usize {
    let addr = if format & 0xC0 != 0 { 2 } else { 0 };
    let len_byte = if format & 0x3F == 0 { 1 } else { 0 };
    1 + addr + len_byte
}

pub fn decode(bytes: &[u8]) -> Result<Frame, KwpError> {
    let short = || KwpError::Truncated {
        service: 0,
        got: bytes.len(),
        need: bytes.len() + 1,
    };
    let &format = bytes.first().ok_or_else(short)?;
    let mut at = 1;
    let (target, source) = if format & 0xC0 != 0 {
        if bytes.len() < 3 {
            return Err(short());
        }
        at = 3;
        (Some(bytes[1]), Some(bytes[2]))
    } else {
        (None, None)
    };
    let len = if format & 0x3F == 0 {
        let l = *bytes.get(at).ok_or_else(short)?;
        at += 1;
        usize::from(l)
    } else {
        usize::from(format & 0x3F)
    };
    if bytes.len() < at + len + 1 {
        return Err(KwpError::Truncated {
            service: bytes.get(at).copied().unwrap_or(0),
            got: bytes.len(),
            need: at + len + 1,
        });
    }
    let expected = checksum(&bytes[..at + len]);
    let got = bytes[at + len];
    if expected != got {
        return Err(KwpError::Checksum {
            expected,
            got,
            frame: bytes[..at + len + 1].to_vec(),
        });
    }
    Ok(Frame {
        format,
        target,
        source,
        data: bytes[at..at + len].to_vec(),
    })
}

pub fn expected_len(partial: &[u8]) -> Option<usize> {
    let &format = partial.first()?;
    let head = header_len(format);
    if partial.len() < head {
        return None;
    }
    let len = if format & 0x3F == 0 {
        usize::from(partial[head - 1])
    } else {
        usize::from(format & 0x3F)
    };
    Some(head + len + 1)
}
