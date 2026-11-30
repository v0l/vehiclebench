use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderFormat {
    None,
    Can11,
    Can29,
    Legacy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EcuId {
    Can(u32),
    Legacy(u8),
    Unknown(usize),
}

impl fmt::Display for EcuId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EcuId::Can(id) if isotp::logical_of(*id).is_some() => {
                write!(f, "{}", isotp::CanId::extended(*id))
            }
            EcuId::Can(id) if *id > 0x7FF => write!(f, "{id:08X}"),
            EcuId::Can(id) => write!(f, "{id:03X}"),
            EcuId::Legacy(addr) => write!(f, "{addr:02X}"),
            EcuId::Unknown(n) => write!(f, "ECU {}", n + 1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub ecu: EcuId,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameError {
    pub line: String,
    pub reason: String,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "could not read {:?}: {}", self.line, self.reason)
    }
}

impl std::error::Error for FrameError {}

fn bad(line: &str, reason: impl Into<String>) -> FrameError {
    FrameError {
        line: line.to_string(),
        reason: reason.into(),
    }
}

fn hex_bytes(line: &str, hex: &str) -> Result<Vec<u8>, FrameError> {
    if !hex.is_ascii() || !hex.len().is_multiple_of(2) {
        return Err(bad(line, "not an even run of hex digits"));
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad(line, "not hex")))
        .collect()
}

fn compact(line: &str) -> String {
    line.chars().filter(|c| !c.is_whitespace()).collect()
}

fn is_length_line(c: &str) -> bool {
    c.len() == 3 && c.chars().all(|ch| ch.is_ascii_hexdigit())
}

#[derive(Default)]
struct Formatted {
    length: usize,
    parts: Vec<(u8, Vec<u8>)>,
}

impl Formatted {
    fn finish(self, line: &str) -> Result<Vec<u8>, FrameError> {
        let mut parts = self.parts;
        let mut out = Vec::new();
        let mut used = vec![false; parts.len()];
        let mut expect = 0u8;
        while out.len() < self.length {
            let Some(i) = (0..parts.len()).find(|&i| !used[i] && parts[i].0 == expect) else {
                return Err(bad(
                    line,
                    format!(
                        "got {} of {} bytes, line {expect:X}: missing",
                        out.len(),
                        self.length
                    ),
                ));
            };
            used[i] = true;
            out.append(&mut parts[i].1);
            expect = (expect + 1) & 0x0F;
        }
        out.truncate(self.length);
        Ok(out)
    }
}

fn parse_unheaded(lines: &[String]) -> Result<Vec<Message>, FrameError> {
    let mut out = Vec::new();
    let mut current: Option<Formatted> = None;
    let mut next_unknown = 0;
    let mut push = |payload: Vec<u8>, out: &mut Vec<Message>| {
        out.push(Message {
            ecu: EcuId::Unknown(next_unknown),
            payload,
        });
        next_unknown += 1;
    };
    let mut group_line = String::new();
    for line in lines {
        let c = compact(line);
        if is_length_line(&c) {
            if let Some(f) = current.take() {
                push(f.finish(&group_line)?, &mut out);
            }
            group_line = line.clone();
            current = Some(Formatted {
                length: usize::from_str_radix(&c, 16).map_err(|_| bad(line, "bad length"))?,
                parts: Vec::new(),
            });
            continue;
        }
        if let Some((idx, rest)) = c.split_once(':') {
            let seq = u8::from_str_radix(idx, 16).map_err(|_| bad(line, "bad sequence digit"))?;
            let bytes = hex_bytes(line, rest)?;
            match current.as_mut() {
                Some(f) => f.parts.push((seq, bytes)),
                None => return Err(bad(line, "numbered line without a length line")),
            }
            continue;
        }
        if let Some(f) = current.take() {
            push(f.finish(&group_line)?, &mut out);
        }
        push(hex_bytes(line, &c)?, &mut out);
    }
    if let Some(f) = current.take() {
        push(f.finish(&group_line)?, &mut out);
    }
    Ok(out)
}

#[derive(Default)]
struct IsoTp {
    single: Vec<Vec<u8>>,
    first: Option<(usize, Vec<u8>)>,
    consecutive: Vec<(u8, Vec<u8>)>,
}

fn assemble(tp: IsoTp, ecu: EcuId, line: &str) -> Result<Vec<Message>, FrameError> {
    let mut out: Vec<Message> = tp
        .single
        .into_iter()
        .map(|payload| Message { ecu, payload })
        .collect();
    if let Some((length, mut payload)) = tp.first {
        let mut parts = tp.consecutive;
        let mut expect = 1u8;
        while payload.len() < length {
            let Some(i) = parts.iter().position(|(s, _)| *s == expect) else {
                return Err(bad(
                    line,
                    format!(
                        "ECU {ecu} sent {} of {length} bytes, consecutive frame {expect:X} missing",
                        payload.len()
                    ),
                ));
            };
            let (_, mut bytes) = parts.remove(i);
            payload.append(&mut bytes);
            expect = (expect + 1) & 0x0F;
        }
        payload.truncate(length);
        out.push(Message { ecu, payload });
    }
    Ok(out)
}

fn parse_can(lines: &[String], header_digits: usize) -> Result<Vec<Message>, FrameError> {
    let mut order: Vec<u32> = Vec::new();
    let mut per_ecu: BTreeMap<u32, IsoTp> = BTreeMap::new();
    let mut last_line = String::new();
    for line in lines {
        let c = compact(line);
        if !c.is_ascii() || c.len() < header_digits + 2 {
            return Err(bad(line, "too short for a CAN header and PCI byte"));
        }
        let id =
            u32::from_str_radix(&c[..header_digits], 16).map_err(|_| bad(line, "bad CAN id"))?;
        let data = hex_bytes(line, &c[header_digits..])?;
        if !order.contains(&id) {
            order.push(id);
        }
        let tp = per_ecu.entry(id).or_default();
        let pci = data[0];
        match pci >> 4 {
            0 => {
                let len = usize::from(pci & 0x0F);
                if data.len() < 1 + len {
                    return Err(bad(line, "single frame shorter than its length"));
                }
                tp.single.push(data[1..1 + len].to_vec());
            }
            1 => {
                if data.len() < 2 {
                    return Err(bad(line, "first frame without length"));
                }
                let len = (usize::from(pci & 0x0F) << 8) | usize::from(data[1]);
                tp.first = Some((len, data[2..].to_vec()));
                tp.consecutive.clear();
            }
            2 => tp.consecutive.push((pci & 0x0F, data[1..].to_vec())),
            3 => {}
            _ => return Err(bad(line, format!("unknown ISO-TP frame type {pci:02X}"))),
        }
        last_line = line.clone();
    }
    let mut out = Vec::new();
    for id in order {
        if let Some(tp) = per_ecu.remove(&id) {
            out.extend(assemble(tp, EcuId::Can(id), &last_line)?);
        }
    }
    Ok(out)
}

fn parse_legacy(lines: &[String]) -> Result<Vec<Message>, FrameError> {
    lines
        .iter()
        .map(|line| {
            let bytes = hex_bytes(line, &compact(line))?;
            if bytes.len() < 5 {
                return Err(bad(line, "too short for a 3 byte header and checksum"));
            }
            Ok(Message {
                ecu: EcuId::Legacy(bytes[2]),
                payload: bytes[3..bytes.len() - 1].to_vec(),
            })
        })
        .collect()
}

pub fn parse_messages(lines: &[String], format: HeaderFormat) -> Result<Vec<Message>, FrameError> {
    match format {
        HeaderFormat::None => parse_unheaded(lines),
        HeaderFormat::Can11 => parse_can(lines, 3),
        HeaderFormat::Can29 => parse_can(lines, 8),
        HeaderFormat::Legacy => parse_legacy(lines),
    }
}
