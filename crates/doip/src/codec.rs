use thiserror::Error;

pub const DEFAULT_PORT: u16 = 13400;
pub const TLS_PORT: u16 = 3496;
pub const HEADER_LEN: usize = 8;
pub const VERSION_2010: u8 = 0x01;
pub const VERSION_2012: u8 = 0x02;
pub const VERSION_2019: u8 = 0x03;
pub const VERSION_2019_AMD1: u8 = 0x04;
pub const MAX_PAYLOAD: u32 = 0x0010_0000;

pub const TYPE_HEADER_NACK: u16 = 0x0000;
pub const TYPE_ID_REQUEST: u16 = 0x0001;
pub const TYPE_ID_REQUEST_EID: u16 = 0x0002;
pub const TYPE_ID_REQUEST_VIN: u16 = 0x0003;
pub const TYPE_ANNOUNCEMENT: u16 = 0x0004;
pub const TYPE_ACTIVATION_REQUEST: u16 = 0x0005;
pub const TYPE_ACTIVATION_RESPONSE: u16 = 0x0006;
pub const TYPE_ALIVE_REQUEST: u16 = 0x0007;
pub const TYPE_ALIVE_RESPONSE: u16 = 0x0008;
pub const TYPE_ENTITY_STATUS_REQUEST: u16 = 0x4001;
pub const TYPE_ENTITY_STATUS_RESPONSE: u16 = 0x4002;
pub const TYPE_POWER_MODE_REQUEST: u16 = 0x4003;
pub const TYPE_POWER_MODE_RESPONSE: u16 = 0x4004;
pub const TYPE_DIAGNOSTIC: u16 = 0x8001;
pub const TYPE_DIAGNOSTIC_ACK: u16 = 0x8002;
pub const TYPE_DIAGNOSTIC_NACK: u16 = 0x8003;

pub const ACTIVATION_OK: u8 = 0x10;
pub const ACTIVATION_NEEDS_CONFIRMATION: u8 = 0x11;
pub const ACTIVATION_DEFAULT: u8 = 0x00;
pub const ACTIVATION_WWH_OBD: u8 = 0x01;
pub const ACTIVATION_CENTRAL_SECURITY: u8 = 0xE0;

pub const NACK_INVALID_SOURCE: u8 = 0x02;
pub const NACK_UNKNOWN_TARGET: u8 = 0x03;
pub const NACK_TOO_LARGE: u8 = 0x04;
pub const NACK_OUT_OF_MEMORY: u8 = 0x05;
pub const NACK_UNREACHABLE: u8 = 0x06;
pub const NACK_UNKNOWN_NETWORK: u8 = 0x07;
pub const NACK_TRANSPORT: u8 = 0x08;

pub const HEADER_NACK_PATTERN: u8 = 0x00;
pub const HEADER_NACK_TYPE: u8 = 0x01;
pub const HEADER_NACK_TOO_LARGE: u8 = 0x02;
pub const HEADER_NACK_MEMORY: u8 = 0x03;
pub const HEADER_NACK_LENGTH: u8 = 0x04;

pub const FURTHER_ACTION_NONE: u8 = 0x00;
pub const FURTHER_ACTION_CENTRAL_SECURITY: u8 = 0x10;

pub const ACTIVATION_CODES: &[u8] = &[0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x10, 0x11];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: u8,
    pub payload_type: u16,
    pub length: u32,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CodecError {
    #[error("a DoIP header is 8 bytes, only {got} came")]
    Short { got: usize },
    #[error(
        "the DoIP header version {version:02X} does not match its inverse {inverse:02X}, so this is not a DoIP message"
    )]
    BadInverse { version: u8, inverse: u8 },
    #[error("DoIP protocol version {0:02X} is not one vehiclebench knows (01 to 04)")]
    UnknownVersion(u8),
    #[error("a DoIP payload of {0} bytes is larger than vehiclebench takes")]
    TooLarge(u32),
    #[error("the payload of DoIP message type {payload_type:04X} has {got} bytes, it needs {want}")]
    BadLength {
        payload_type: u16,
        got: usize,
        want: String,
    },
}

impl Header {
    pub fn parse(bytes: &[u8]) -> Result<Header, CodecError> {
        if bytes.len() < HEADER_LEN {
            return Err(CodecError::Short { got: bytes.len() });
        }
        let (version, inverse) = (bytes[0], bytes[1]);
        if inverse != !version {
            return Err(CodecError::BadInverse { version, inverse });
        }
        if !matches!(version, VERSION_2010..=VERSION_2019_AMD1) {
            return Err(CodecError::UnknownVersion(version));
        }
        let length = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if length > MAX_PAYLOAD {
            return Err(CodecError::TooLarge(length));
        }
        Ok(Header {
            version,
            payload_type: u16::from_be_bytes([bytes[2], bytes[3]]),
            length,
        })
    }

    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let t = self.payload_type.to_be_bytes();
        let l = self.length.to_be_bytes();
        [
            self.version,
            !self.version,
            t[0],
            t[1],
            l[0],
            l[1],
            l[2],
            l[3],
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    pub vin: String,
    pub logical: u16,
    pub eid: [u8; 6],
    pub gid: [u8; 6],
    pub further_action: u8,
    pub sync: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityStatus {
    pub node_type: u8,
    pub max_sockets: u8,
    pub open_sockets: u8,
    pub max_data: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    HeaderNack(u8),
    IdRequest,
    IdRequestEid([u8; 6]),
    IdRequestVin(String),
    Announcement(Announcement),
    ActivationRequest {
        source: u16,
        activation: u8,
        reserved: u32,
        oem: Option<u32>,
    },
    ActivationResponse {
        tester: u16,
        entity: u16,
        code: u8,
        reserved: u32,
        oem: Option<u32>,
    },
    AliveRequest,
    AliveResponse {
        source: u16,
    },
    EntityStatusRequest,
    EntityStatusResponse(EntityStatus),
    PowerModeRequest,
    PowerModeResponse(u8),
    Diagnostic {
        source: u16,
        target: u16,
        data: Vec<u8>,
    },
    DiagnosticAck {
        source: u16,
        target: u16,
        code: u8,
        previous: Vec<u8>,
    },
    DiagnosticNack {
        source: u16,
        target: u16,
        code: u8,
        previous: Vec<u8>,
    },
    Other {
        payload_type: u16,
        payload: Vec<u8>,
    },
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn ascii(b: &[u8]) -> String {
    b.iter()
        .map(|&c| {
            if c.is_ascii_graphic() || c == b' ' {
                c as char
            } else {
                '.'
            }
        })
        .collect::<String>()
        .trim_end_matches(['.', ' '])
        .to_string()
}

fn vin_bytes(vin: &str) -> [u8; 17] {
    let mut out = [0u8; 17];
    for (o, b) in out.iter_mut().zip(vin.bytes()) {
        *o = b;
    }
    out
}

impl Message {
    pub fn payload_type(&self) -> u16 {
        match self {
            Message::HeaderNack(_) => TYPE_HEADER_NACK,
            Message::IdRequest => TYPE_ID_REQUEST,
            Message::IdRequestEid(_) => TYPE_ID_REQUEST_EID,
            Message::IdRequestVin(_) => TYPE_ID_REQUEST_VIN,
            Message::Announcement(_) => TYPE_ANNOUNCEMENT,
            Message::ActivationRequest { .. } => TYPE_ACTIVATION_REQUEST,
            Message::ActivationResponse { .. } => TYPE_ACTIVATION_RESPONSE,
            Message::AliveRequest => TYPE_ALIVE_REQUEST,
            Message::AliveResponse { .. } => TYPE_ALIVE_RESPONSE,
            Message::EntityStatusRequest => TYPE_ENTITY_STATUS_REQUEST,
            Message::EntityStatusResponse(_) => TYPE_ENTITY_STATUS_RESPONSE,
            Message::PowerModeRequest => TYPE_POWER_MODE_REQUEST,
            Message::PowerModeResponse(_) => TYPE_POWER_MODE_RESPONSE,
            Message::Diagnostic { .. } => TYPE_DIAGNOSTIC,
            Message::DiagnosticAck { .. } => TYPE_DIAGNOSTIC_ACK,
            Message::DiagnosticNack { .. } => TYPE_DIAGNOSTIC_NACK,
            Message::Other { payload_type, .. } => *payload_type,
        }
    }

    pub fn payload(&self) -> Vec<u8> {
        let mut p = Vec::new();
        match self {
            Message::HeaderNack(code) => p.push(*code),
            Message::IdRequest
            | Message::AliveRequest
            | Message::EntityStatusRequest
            | Message::PowerModeRequest => {}
            Message::IdRequestEid(eid) => p.extend_from_slice(eid),
            Message::IdRequestVin(vin) => p.extend_from_slice(&vin_bytes(vin)),
            Message::Announcement(a) => {
                p.extend_from_slice(&vin_bytes(&a.vin));
                p.extend_from_slice(&a.logical.to_be_bytes());
                p.extend_from_slice(&a.eid);
                p.extend_from_slice(&a.gid);
                p.push(a.further_action);
                if let Some(s) = a.sync {
                    p.push(s);
                }
            }
            Message::ActivationRequest {
                source,
                activation,
                reserved,
                oem,
            } => {
                p.extend_from_slice(&source.to_be_bytes());
                p.push(*activation);
                p.extend_from_slice(&reserved.to_be_bytes());
                if let Some(o) = oem {
                    p.extend_from_slice(&o.to_be_bytes());
                }
            }
            Message::ActivationResponse {
                tester,
                entity,
                code,
                reserved,
                oem,
            } => {
                p.extend_from_slice(&tester.to_be_bytes());
                p.extend_from_slice(&entity.to_be_bytes());
                p.push(*code);
                p.extend_from_slice(&reserved.to_be_bytes());
                if let Some(o) = oem {
                    p.extend_from_slice(&o.to_be_bytes());
                }
            }
            Message::AliveResponse { source } => p.extend_from_slice(&source.to_be_bytes()),
            Message::EntityStatusResponse(s) => {
                p.extend_from_slice(&[s.node_type, s.max_sockets, s.open_sockets]);
                if let Some(m) = s.max_data {
                    p.extend_from_slice(&m.to_be_bytes());
                }
            }
            Message::PowerModeResponse(mode) => p.push(*mode),
            Message::Diagnostic {
                source,
                target,
                data,
            } => {
                p.extend_from_slice(&source.to_be_bytes());
                p.extend_from_slice(&target.to_be_bytes());
                p.extend_from_slice(data);
            }
            Message::DiagnosticAck {
                source,
                target,
                code,
                previous,
            }
            | Message::DiagnosticNack {
                source,
                target,
                code,
                previous,
            } => {
                p.extend_from_slice(&source.to_be_bytes());
                p.extend_from_slice(&target.to_be_bytes());
                p.push(*code);
                p.extend_from_slice(previous);
            }
            Message::Other { payload, .. } => p.extend_from_slice(payload),
        }
        p
    }

    pub fn encode(&self, version: u8) -> Vec<u8> {
        let payload = self.payload();
        let header = Header {
            version,
            payload_type: self.payload_type(),
            length: payload.len() as u32,
        };
        let mut out = header.encode().to_vec();
        out.extend_from_slice(&payload);
        out
    }

    pub fn decode_payload(payload_type: u16, p: &[u8]) -> Result<Message, CodecError> {
        let bad = |want: &str| CodecError::BadLength {
            payload_type,
            got: p.len(),
            want: want.into(),
        };
        let exact = |n: usize| {
            if p.len() == n {
                Ok(())
            } else {
                Err(bad(&n.to_string()))
            }
        };
        Ok(match payload_type {
            TYPE_HEADER_NACK => {
                exact(1)?;
                Message::HeaderNack(p[0])
            }
            TYPE_ID_REQUEST => {
                exact(0)?;
                Message::IdRequest
            }
            TYPE_ID_REQUEST_EID => {
                exact(6)?;
                Message::IdRequestEid(p.try_into().expect("six bytes"))
            }
            TYPE_ID_REQUEST_VIN => {
                exact(17)?;
                Message::IdRequestVin(ascii(p))
            }
            TYPE_ANNOUNCEMENT => {
                if p.len() != 32 && p.len() != 33 {
                    return Err(bad("32 or 33"));
                }
                Message::Announcement(Announcement {
                    vin: ascii(&p[..17]),
                    logical: be16(&p[17..]),
                    eid: p[19..25].try_into().expect("six bytes"),
                    gid: p[25..31].try_into().expect("six bytes"),
                    further_action: p[31],
                    sync: p.get(32).copied(),
                })
            }
            TYPE_ACTIVATION_REQUEST => {
                if p.len() != 7 && p.len() != 11 {
                    return Err(bad("7 or 11"));
                }
                Message::ActivationRequest {
                    source: be16(p),
                    activation: p[2],
                    reserved: be32(&p[3..]),
                    oem: (p.len() == 11).then(|| be32(&p[7..])),
                }
            }
            TYPE_ACTIVATION_RESPONSE => {
                if p.len() != 9 && p.len() != 13 {
                    return Err(bad("9 or 13"));
                }
                Message::ActivationResponse {
                    tester: be16(p),
                    entity: be16(&p[2..]),
                    code: p[4],
                    reserved: be32(&p[5..]),
                    oem: (p.len() == 13).then(|| be32(&p[9..])),
                }
            }
            TYPE_ALIVE_REQUEST => {
                exact(0)?;
                Message::AliveRequest
            }
            TYPE_ALIVE_RESPONSE => {
                exact(2)?;
                Message::AliveResponse { source: be16(p) }
            }
            TYPE_ENTITY_STATUS_REQUEST => {
                exact(0)?;
                Message::EntityStatusRequest
            }
            TYPE_ENTITY_STATUS_RESPONSE => {
                if p.len() != 3 && p.len() != 7 {
                    return Err(bad("3 or 7"));
                }
                Message::EntityStatusResponse(EntityStatus {
                    node_type: p[0],
                    max_sockets: p[1],
                    open_sockets: p[2],
                    max_data: (p.len() == 7).then(|| be32(&p[3..])),
                })
            }
            TYPE_POWER_MODE_REQUEST => {
                exact(0)?;
                Message::PowerModeRequest
            }
            TYPE_POWER_MODE_RESPONSE => {
                exact(1)?;
                Message::PowerModeResponse(p[0])
            }
            TYPE_DIAGNOSTIC => {
                if p.len() < 5 {
                    return Err(bad("at least 5"));
                }
                Message::Diagnostic {
                    source: be16(p),
                    target: be16(&p[2..]),
                    data: p[4..].to_vec(),
                }
            }
            TYPE_DIAGNOSTIC_ACK | TYPE_DIAGNOSTIC_NACK => {
                if p.len() < 5 {
                    return Err(bad("at least 5"));
                }
                let (source, target, code, previous) =
                    (be16(p), be16(&p[2..]), p[4], p[5..].to_vec());
                if payload_type == TYPE_DIAGNOSTIC_ACK {
                    Message::DiagnosticAck {
                        source,
                        target,
                        code,
                        previous,
                    }
                } else {
                    Message::DiagnosticNack {
                        source,
                        target,
                        code,
                        previous,
                    }
                }
            }
            _ => Message::Other {
                payload_type,
                payload: p.to_vec(),
            },
        })
    }

    pub fn decode(bytes: &[u8]) -> Result<(Header, Message), CodecError> {
        let header = Header::parse(bytes)?;
        let end = HEADER_LEN + header.length as usize;
        if bytes.len() < end {
            return Err(CodecError::BadLength {
                payload_type: header.payload_type,
                got: bytes.len() - HEADER_LEN,
                want: header.length.to_string(),
            });
        }
        let message = Message::decode_payload(header.payload_type, &bytes[HEADER_LEN..end])?;
        Ok((header, message))
    }
}

pub fn frame_len(buffer: &[u8]) -> Result<Option<usize>, CodecError> {
    if buffer.len() < HEADER_LEN {
        return Ok(None);
    }
    let header = Header::parse(buffer)?;
    let total = HEADER_LEN + header.length as usize;
    Ok((buffer.len() >= total).then_some(total))
}

pub fn type_name(payload_type: u16) -> &'static str {
    match payload_type {
        TYPE_HEADER_NACK => "generic header negative acknowledge",
        TYPE_ID_REQUEST => "vehicle identification request",
        TYPE_ID_REQUEST_EID => "vehicle identification request by EID",
        TYPE_ID_REQUEST_VIN => "vehicle identification request by VIN",
        TYPE_ANNOUNCEMENT => "vehicle announcement",
        TYPE_ACTIVATION_REQUEST => "routing activation request",
        TYPE_ACTIVATION_RESPONSE => "routing activation response",
        TYPE_ALIVE_REQUEST => "alive check request",
        TYPE_ALIVE_RESPONSE => "alive check response",
        TYPE_ENTITY_STATUS_REQUEST => "entity status request",
        TYPE_ENTITY_STATUS_RESPONSE => "entity status response",
        TYPE_POWER_MODE_REQUEST => "power mode request",
        TYPE_POWER_MODE_RESPONSE => "power mode response",
        TYPE_DIAGNOSTIC => "diagnostic message",
        TYPE_DIAGNOSTIC_ACK => "diagnostic message acknowledge",
        TYPE_DIAGNOSTIC_NACK => "diagnostic message negative acknowledge",
        _ => "unknown message type",
    }
}

pub fn activation_name(code: u8) -> &'static str {
    match code {
        0x00 => "unknown tester address",
        0x01 => "every socket in use",
        0x02 => "tester address does not match this socket",
        0x03 => "tester address active on another socket",
        0x04 => "authentication missing",
        0x05 => "confirmation rejected",
        0x06 => "activation type not supported",
        0x07 => "secured connection required",
        0x10 => "routing active",
        0x11 => "confirmation required",
        0x08..=0x0F => "reserved code",
        _ => "maker specific code",
    }
}

pub fn activation_advice(code: u8, tester: u16, activation: u8) -> String {
    match code {
        0x00 => format!(
            "the gateway does not accept tester address {tester:04X}. Testers use 0E00 to 0FFF and each car maker admits only some of them, so try the address the maker's tool uses"
        ),
        0x01 => "every diagnostic socket on the gateway is taken. Close the other tester or wait for it to time out, then connect again".into(),
        0x02 => format!(
            "this socket was activated with another tester address than {tester:04X}. Reconnect with one address only"
        ),
        0x03 => format!(
            "tester address {tester:04X} is already active on another connection. Close the other tester, or pick another address"
        ),
        0x04 => "the gateway wants authentication before it routes diagnostics. vehiclebench does not authenticate over DoIP yet".into(),
        0x05 => "the gateway asked for a confirmation and it was refused. Confirm on the car, then connect again".into(),
        0x06 => format!(
            "the gateway does not take activation type {activation:02X}. Try the default type 00"
        ),
        0x07 => format!(
            "the gateway routes only over a secured TLS connection (port {TLS_PORT}). vehiclebench speaks unsecured DoIP only"
        ),
        0x10 => "routing is active".into(),
        0x11 => "the gateway waits for a confirmation, often on the car itself, before it routes. Confirm it and connect again".into(),
        _ => format!("the gateway answered code {code:02X}, which vehiclebench does not know"),
    }
}

pub fn nack_name(code: u8) -> &'static str {
    match code {
        NACK_INVALID_SOURCE => "invalid source address",
        NACK_UNKNOWN_TARGET => "unknown target address",
        NACK_TOO_LARGE => "message too large",
        NACK_OUT_OF_MEMORY => "out of memory",
        NACK_UNREACHABLE => "target unreachable",
        NACK_UNKNOWN_NETWORK => "unknown network",
        NACK_TRANSPORT => "transport protocol error",
        _ => "reserved code",
    }
}

pub fn header_nack_name(code: u8) -> &'static str {
    match code {
        HEADER_NACK_PATTERN => "incorrect pattern format",
        HEADER_NACK_TYPE => "unknown payload type",
        HEADER_NACK_TOO_LARGE => "message too large",
        HEADER_NACK_MEMORY => "out of memory",
        HEADER_NACK_LENGTH => "invalid payload length",
        _ => "reserved code",
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}
