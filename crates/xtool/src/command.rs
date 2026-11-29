use std::fmt;

pub const GROUP_BOX: u8 = 0x60;
pub const GROUP_BUS: u8 = 0x61;

pub const FORBIDDEN: &[([u8; 2], &str)] = &[
    ([0x60, 0xC8], "60 C8 enters the boot loader"),
    ([0x60, 0xCA], "60 CA writes a firmware block"),
    ([0x60, 0xFE], "60 FE changes the work mode"),
];

pub const PROTOCOL_KWP2000: u8 = 0x01;
pub const PROTOCOL_ISO9141: u8 = 0x02;
pub const PROTOCOL_CAN: u8 = 0x07;

pub const SEND_CONTROL: u8 = 0x00;
pub const VOLTAGE_VOLTS_PER_BIT: f32 = 1.0 / 256.0;
pub const TIMING_UNIT_MS: u16 = 1;
pub const SETUP_DONE: u8 = 0x00;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommTimes {
    pub t1: u16,
    pub t2: u16,
    pub t3: u16,
    pub t4: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    LinkTest,
    Voltage,
    FirmwareVersion,
    SelectProtocol { protocol: u8, flag: u8 },
    SerialSpeed { baud: u32, parity: u8, format: u8 },
    CanSpeed { nominal: u32, data: u32 },
    Timing(CommTimes),
    FlowControl(bool),
    Termination(bool),
    KlinePin(u8),
    FiveBaudInit { address: u8, timeout_ms: u32 },
    SendFrame { frame: Vec<u8>, control: u8 },
}

impl Command {
    pub fn encode(&self) -> Vec<u8> {
        let flag = |on: bool| u8::from(on);
        match self {
            Command::LinkTest => vec![GROUP_BOX, 0xC9],
            Command::Voltage => vec![GROUP_BOX, 0x20],
            Command::FirmwareVersion => vec![GROUP_BOX, 0xC0],
            Command::SelectProtocol { protocol, flag } => {
                let p = if *protocol == 0x23 { 0x1A } else { *protocol };
                vec![GROUP_BOX, 0x05, p, *flag]
            }
            Command::SerialSpeed {
                baud,
                parity,
                format,
            } => {
                let mut v = vec![GROUP_BOX, 0x02];
                v.extend_from_slice(&baud.to_be_bytes());
                v.extend_from_slice(&[*parity, *format]);
                v
            }
            Command::CanSpeed { nominal, data } => {
                let mut v = vec![GROUP_BOX, 0x12];
                v.extend_from_slice(&nominal.to_be_bytes());
                v.extend_from_slice(&data.to_be_bytes());
                v
            }
            Command::Timing(t) => {
                let mut v = vec![GROUP_BOX, 0x03];
                for x in [t.t4, t.t3, t.t2, t.t1] {
                    v.extend_from_slice(&(x / TIMING_UNIT_MS).to_be_bytes());
                }
                v
            }
            Command::FlowControl(on) => vec![GROUP_BOX, 0x0E, flag(*on)],
            Command::Termination(on) => vec![GROUP_BUS, 0x17, flag(*on)],
            Command::KlinePin(level) => vec![GROUP_BUS, 0x18, *level],
            Command::FiveBaudInit {
                address,
                timeout_ms,
            } => {
                let mut v = vec![GROUP_BUS, 0x05, *address, 0, 0, 0, 0, 0];
                v.extend_from_slice(&timeout_ms.to_be_bytes());
                v
            }
            Command::SendFrame { frame, control } => {
                let mut v = vec![GROUP_BUS, 0x04];
                v.extend_from_slice(&(frame.len() as u16).to_be_bytes());
                v.extend_from_slice(frame);
                v.push(*control);
                v
            }
        }
    }

    pub fn parse(item: &[u8]) -> Result<Command, String> {
        let bad = || format!("{} is not a sub-command this code knows", crate::hex(item));
        let be16 = |b: &[u8]| u16::from_be_bytes([b[0], b[1]]);
        let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        refuse_item(item)?;
        match item {
            [0x60, 0xC9] => Ok(Command::LinkTest),
            [0x60, 0x20] => Ok(Command::Voltage),
            [0x60, 0xC0] => Ok(Command::FirmwareVersion),
            [0x60, 0x05, p, f] => Ok(Command::SelectProtocol {
                protocol: *p,
                flag: *f,
            }),
            [0x60, 0x02, rest @ ..] if rest.len() == 6 => Ok(Command::SerialSpeed {
                baud: be32(rest),
                parity: rest[4],
                format: rest[5],
            }),
            [0x60, 0x12, rest @ ..] if rest.len() == 8 => Ok(Command::CanSpeed {
                nominal: be32(rest),
                data: be32(&rest[4..]),
            }),
            [0x60, 0x03, rest @ ..] if rest.len() == 8 => Ok(Command::Timing(CommTimes {
                t4: be16(rest) * TIMING_UNIT_MS,
                t3: be16(&rest[2..]) * TIMING_UNIT_MS,
                t2: be16(&rest[4..]) * TIMING_UNIT_MS,
                t1: be16(&rest[6..]) * TIMING_UNIT_MS,
            })),
            [0x60, 0x0E, x] => Ok(Command::FlowControl(*x != 0)),
            [0x61, 0x17, x] => Ok(Command::Termination(*x != 0)),
            [0x61, 0x18, x] => Ok(Command::KlinePin(*x)),
            [0x61, 0x05, a, _, _, 0, 0, 0, rest @ ..] if rest.len() == 4 => {
                Ok(Command::FiveBaudInit {
                    address: *a,
                    timeout_ms: be32(rest),
                })
            }
            [0x61, 0x04, l1, l0, rest @ ..] => {
                let n = usize::from(u16::from_be_bytes([*l1, *l0]));
                if rest.len() != n + 1 {
                    return Err(format!(
                        "61 04 says {n} frame bytes but carries {}",
                        rest.len().saturating_sub(1)
                    ));
                }
                Ok(Command::SendFrame {
                    frame: rest[..n].to_vec(),
                    control: rest[n],
                })
            }
            _ => Err(bad()),
        }
    }

    pub fn code(&self) -> [u8; 2] {
        let e = self.encode();
        [e[0], e[1]]
    }

    pub fn name(&self) -> &'static str {
        match self {
            Command::LinkTest => "link test",
            Command::Voltage => "battery voltage",
            Command::FirmwareVersion => "firmware version",
            Command::SelectProtocol { .. } => "protocol select",
            Command::SerialSpeed { .. } => "K-line speed",
            Command::CanSpeed { .. } => "CAN speed",
            Command::Timing(_) => "timing",
            Command::FlowControl(_) => "flow control",
            Command::Termination(_) => "CAN termination",
            Command::KlinePin(_) => "K-line pin",
            Command::FiveBaudInit { .. } => "5 baud init",
            Command::SendFrame { .. } => "send frame",
        }
    }

    pub fn is_setup(&self) -> bool {
        !matches!(
            self,
            Command::LinkTest
                | Command::Voltage
                | Command::FirmwareVersion
                | Command::FiveBaudInit { .. }
                | Command::SendFrame { .. }
        )
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [g, c] = self.code();
        write!(f, "{g:02X} {c:02X} ({})", self.name())
    }
}

pub fn describe(commands: &[Command]) -> String {
    commands
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn refuse_item(item: &[u8]) -> Result<(), String> {
    for (code, what) in FORBIDDEN {
        if item.starts_with(code) {
            return Err(format!(
                "{what}: firmware and mode writes are never sent to the VCI"
            ));
        }
    }
    Ok(())
}

pub fn refuse_payload(payload: &[u8]) -> Result<(), String> {
    let items = parse_batch(payload)
        .map_err(|e| format!("a host frame carries a batch of sub-commands: {e}"))?;
    items.iter().try_for_each(|i| refuse_item(i))
}

pub fn batch_raw(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![items.len() as u8];
    for i in items {
        out.extend_from_slice(&(i.len() as u16).to_be_bytes());
        out.extend_from_slice(i);
    }
    out
}

pub fn batch(commands: &[Command]) -> Vec<u8> {
    batch_raw(&commands.iter().map(Command::encode).collect::<Vec<_>>())
}

pub fn parse_batch(payload: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let Some((&count, mut rest)) = payload.split_first() else {
        return Err("empty payload, no item count".into());
    };
    let mut items = Vec::with_capacity(usize::from(count));
    for n in 0..count {
        let [l1, l0, tail @ ..] = rest else {
            return Err(format!(
                "item {} of {count} has no length ({} bytes left)",
                n + 1,
                rest.len()
            ));
        };
        let length = u16::from_be_bytes([*l1, *l0]);
        if length == 0xFFFF {
            return Ok(items);
        }
        let length = usize::from(length);
        if tail.len() < length {
            return Err(format!(
                "item {} of {count} says {length} bytes but {} are left",
                n + 1,
                tail.len()
            ));
        }
        items.push(tail[..length].to_vec());
        rest = &tail[length..];
    }
    if !rest.is_empty() {
        return Err(format!(
            "{} bytes after the {count} items: {}",
            rest.len(),
            crate::hex(rest)
        ));
    }
    Ok(items)
}

pub fn pack_can(id: isotp::CanId, data: &[u8]) -> Vec<u8> {
    let len = data.len().min(0x0F) as u8;
    let mut out = if id.is_extended() {
        let mut v = vec![0x80 | len];
        v.extend_from_slice(&id.raw().to_be_bytes());
        v
    } else {
        let mut v = vec![len];
        v.extend_from_slice(&(id.raw() as u16).to_be_bytes());
        v
    };
    out.extend_from_slice(data);
    out
}

pub fn unpack_can(packed: &[u8]) -> Result<(isotp::CanId, Vec<u8>), String> {
    let Some(&first) = packed.first() else {
        return Err("empty CAN frame".into());
    };
    let len = usize::from(first & 0x0F);
    let (id, data) = if first & 0x80 != 0 {
        if packed.len() < 5 {
            return Err(format!("29 bit CAN frame {} is short", crate::hex(packed)));
        }
        let raw = u32::from_be_bytes([packed[1], packed[2], packed[3], packed[4]]);
        (isotp::CanId::extended(raw & 0x1FFF_FFFF), &packed[5..])
    } else {
        if packed.len() < 3 {
            return Err(format!("11 bit CAN frame {} is short", crate::hex(packed)));
        }
        let raw = u32::from(u16::from_be_bytes([packed[1], packed[2]]));
        (isotp::CanId::standard(raw & 0x7FF), &packed[3..])
    };
    if data.len() != len {
        return Err(format!(
            "CAN frame {} says {len} data bytes but carries {}",
            crate::hex(packed),
            data.len()
        ));
    }
    Ok((id, data.to_vec()))
}

pub fn voltage_volts(item: &[u8]) -> Result<f32, String> {
    match item {
        [hi, lo] => Ok(f32::from(u16::from_be_bytes([*hi, *lo])) * VOLTAGE_VOLTS_PER_BIT),
        other => Err(format!(
            "60 20 answered {} bytes ({}), not 2",
            other.len(),
            crate::hex(other)
        )),
    }
}

pub fn voltage_item(volts: f32) -> Vec<u8> {
    let raw = (volts / VOLTAGE_VOLTS_PER_BIT).round().clamp(0.0, 65535.0) as u16;
    raw.to_be_bytes().to_vec()
}

pub fn firmware_text(item: &[u8]) -> Result<String, String> {
    match item {
        [_, _, major, minor] => Ok(format!("{major:02X}.{minor:02X}")),
        other => Err(format!(
            "60 C0 answered {} bytes ({}), not 4",
            other.len(),
            crate::hex(other)
        )),
    }
}
