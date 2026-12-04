use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use obd::Dtc;

pub const NEGATIVE: u8 = 0x7F;
pub const NRC_SERVICE_NOT_SUPPORTED: u8 = 0x11;
pub const NRC_SUB_FUNCTION_NOT_SUPPORTED: u8 = 0x12;
pub const NRC_BAD_LENGTH: u8 = 0x13;
pub const NRC_CONDITIONS_NOT_CORRECT: u8 = 0x22;
pub const NRC_SEQUENCE_ERROR: u8 = 0x24;
pub const NRC_OUT_OF_RANGE: u8 = 0x31;
pub const NRC_INVALID_KEY: u8 = 0x35;
pub const NRC_PENDING: u8 = 0x78;
pub const NRC_NOT_IN_SESSION: u8 = 0x7F;

pub const SESSION_DEFAULT: u8 = 0x01;
pub const SESSION_PROGRAMMING: u8 = 0x02;
pub const SESSION_EXTENDED: u8 = 0x03;

pub const AVAILABILITY_MASK: u8 = 0xFF;
pub const DTC_FORMAT_ISO14229: u8 = 0x01;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimDtc {
    pub code: u32,
    pub status: u8,
    pub snapshot: Vec<u8>,
    pub extended: Vec<(u8, Vec<u8>)>,
}

impl SimDtc {
    pub fn new(dtc: Dtc, failure_type: u8, status: u8) -> Self {
        SimDtc {
            code: (u32::from(dtc.0) << 8) | u32::from(failure_type),
            status,
            snapshot: Vec::new(),
            extended: Vec::new(),
        }
    }

    fn bytes(&self) -> [u8; 3] {
        let b = self.code.to_be_bytes();
        [b[1], b[2], b[3]]
    }
}

#[derive(Clone, Debug)]
pub struct UdsEcu {
    pub session: u8,
    pub s3: Duration,
    pub p2_ms: u16,
    pub p2_star_10ms: u16,
    pub dids: BTreeMap<u16, Vec<u8>>,
    pub slow_dids: BTreeMap<u16, u8>,
    pub dtcs: Vec<SimDtc>,
    pub extended_data_pending: u8,
    pub allow_clear: bool,
    pub clear_requests: usize,
    pub unlocked: bool,
    pub seed: [u8; 4],
    pub requests: Vec<Vec<u8>>,
    pub block_size: u8,
    pub st_min: u8,
    pub drop_flow_control: bool,
    pub pending_interval: Duration,
    pub answer_after_adapter_gives_up: bool,
    last_request: Option<Instant>,
    seed_sent: bool,
}

pub const SIM_ECU_SERIAL: &str = "SIM0000000042";
pub const SIM_SPARE_PART: &str = "SIM-PART-0001";
pub const SIM_SUPPLIER_SW_VERSION: &str = "0.1.0";

impl UdsEcu {
    pub fn new(vin: &str) -> Self {
        let dids = BTreeMap::from([
            (0xF190, vin.as_bytes().to_vec()),
            (0xF187, SIM_SPARE_PART.as_bytes().to_vec()),
            (0xF18C, SIM_ECU_SERIAL.as_bytes().to_vec()),
            (0xF195, SIM_SUPPLIER_SW_VERSION.as_bytes().to_vec()),
            (0xF18B, vec![0x26, 0x11, 0x26]),
            (0xF442, vec![0x31, 0x38]),
        ]);
        let mut misfire = SimDtc::new(Dtc(0x0300), 0x00, 0x2F);
        misfire.snapshot = vec![0x01, 0x01, 0xF4, 0x0C, 0x1A, 0xF8];
        misfire.extended = vec![(0x01, vec![0x05]), (0x02, vec![0x10, 0x00])];
        UdsEcu {
            session: SESSION_DEFAULT,
            s3: Duration::from_millis(5000),
            p2_ms: 50,
            p2_star_10ms: 500,
            dids,
            slow_dids: BTreeMap::from([(0xF18C, 1)]),
            dtcs: vec![
                SimDtc::new(Dtc(0x0133), 0x00, 0x09),
                SimDtc::new(Dtc(0x0420), 0x00, 0x08),
                misfire,
                SimDtc::new(Dtc::parse("U0100").expect("valid code"), 0x87, 0x50),
                SimDtc::new(Dtc::parse("B1000").expect("valid code"), 0x2F, 0x08),
                SimDtc::new(Dtc::parse("U3000").expect("valid code"), 0x08, 0x08),
            ],
            extended_data_pending: 2,
            allow_clear: false,
            clear_requests: 0,
            unlocked: false,
            seed: [0x12, 0x34, 0x56, 0x78],
            requests: Vec::new(),
            block_size: 0,
            st_min: 0,
            drop_flow_control: false,
            pending_interval: Duration::from_millis(30),
            answer_after_adapter_gives_up: false,
            last_request: None,
            seed_sent: false,
        }
    }

    pub fn handles(service: u8) -> bool {
        matches!(service, 0x10 | 0x14 | 0x19 | 0x22 | 0x27 | 0x3E)
    }

    pub fn simulator_key(seed: &[u8]) -> Vec<u8> {
        seed.iter().map(|b| !b).collect()
    }

    fn negative(service: u8, code: u8) -> Vec<Vec<u8>> {
        vec![vec![NEGATIVE, service, code]]
    }

    fn expire_session(&mut self, now: Instant) {
        if let Some(last) = self.last_request
            && self.session != SESSION_DEFAULT
            && now.duration_since(last) > self.s3
        {
            self.session = SESSION_DEFAULT;
            self.unlocked = false;
            self.seed_sent = false;
        }
    }

    pub fn handle(&mut self, request: &[u8], now: Instant) -> Option<Vec<Vec<u8>>> {
        let (&service, rest) = request.split_first()?;
        self.expire_session(now);
        self.last_request = Some(now);
        self.requests.push(request.to_vec());
        let out = match service {
            0x10 => self.session_control(rest),
            0x3E => match rest {
                [0x00] => vec![vec![0x7E, 0x00]],
                [0x80] => Vec::new(),
                [_] => Self::negative(service, NRC_SUB_FUNCTION_NOT_SUPPORTED),
                _ => Self::negative(service, NRC_BAD_LENGTH),
            },
            0x22 => self.read_did(rest),
            0x19 => self.read_dtc_info(rest),
            0x14 => self.clear(rest),
            0x27 => self.security(rest),
            _ => Self::negative(service, NRC_SERVICE_NOT_SUPPORTED),
        };
        Some(out)
    }

    fn session_control(&mut self, rest: &[u8]) -> Vec<Vec<u8>> {
        let [sub] = rest else {
            return Self::negative(0x10, NRC_BAD_LENGTH);
        };
        let kind = sub & 0x7F;
        match kind {
            SESSION_DEFAULT | SESSION_EXTENDED => {
                if kind != self.session {
                    self.unlocked = false;
                    self.seed_sent = false;
                }
                self.session = kind;
                if sub & 0x80 != 0 {
                    return Vec::new();
                }
                let p2 = self.p2_ms.to_be_bytes();
                let p2s = self.p2_star_10ms.to_be_bytes();
                vec![vec![0x50, kind, p2[0], p2[1], p2s[0], p2s[1]]]
            }
            SESSION_PROGRAMMING => Self::negative(0x10, NRC_CONDITIONS_NOT_CORRECT),
            _ => Self::negative(0x10, NRC_SUB_FUNCTION_NOT_SUPPORTED),
        }
    }

    fn read_did(&mut self, rest: &[u8]) -> Vec<Vec<u8>> {
        if rest.is_empty() || !rest.len().is_multiple_of(2) {
            return Self::negative(0x22, NRC_BAD_LENGTH);
        }
        let mut answer = vec![0x62];
        let mut pending = 0u8;
        for pair in rest.chunks(2) {
            let did = u16::from_be_bytes([pair[0], pair[1]]);
            let value = if did == 0xF186 {
                Some(vec![self.session])
            } else {
                self.dids.get(&did).cloned()
            };
            if let Some(value) = value {
                answer.extend_from_slice(pair);
                answer.extend(value);
                pending = pending.max(self.slow_dids.get(&did).copied().unwrap_or(0));
            }
        }
        if answer.len() == 1 {
            return Self::negative(0x22, NRC_OUT_OF_RANGE);
        }
        let mut out: Vec<Vec<u8>> = (0..pending)
            .map(|_| vec![NEGATIVE, 0x22, NRC_PENDING])
            .collect();
        out.push(answer);
        out
    }

    fn find_dtc(&self, bytes: &[u8]) -> Option<&SimDtc> {
        let code = (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]);
        self.dtcs.iter().find(|d| d.code == code)
    }

    fn read_dtc_info(&mut self, rest: &[u8]) -> Vec<Vec<u8>> {
        let Some((&sub, args)) = rest.split_first() else {
            return Self::negative(0x19, NRC_BAD_LENGTH);
        };
        match sub {
            0x01 | 0x02 => {
                let [mask] = args else {
                    return Self::negative(0x19, NRC_BAD_LENGTH);
                };
                let matching: Vec<&SimDtc> = self
                    .dtcs
                    .iter()
                    .filter(|d| d.status & mask & AVAILABILITY_MASK != 0)
                    .collect();
                if sub == 0x01 {
                    let n = (matching.len() as u16).to_be_bytes();
                    return vec![vec![
                        0x59,
                        0x01,
                        AVAILABILITY_MASK,
                        DTC_FORMAT_ISO14229,
                        n[0],
                        n[1],
                    ]];
                }
                let mut out = vec![0x59, 0x02, AVAILABILITY_MASK];
                for d in matching {
                    out.extend_from_slice(&d.bytes());
                    out.push(d.status);
                }
                vec![out]
            }
            0x0A => {
                if !args.is_empty() {
                    return Self::negative(0x19, NRC_BAD_LENGTH);
                }
                let mut out = vec![0x59, 0x0A, AVAILABILITY_MASK];
                for d in &self.dtcs {
                    out.extend_from_slice(&d.bytes());
                    out.push(d.status);
                }
                vec![out]
            }
            0x04 | 0x06 => {
                if args.len() != 4 {
                    return Self::negative(0x19, NRC_BAD_LENGTH);
                }
                let Some(dtc) = self.find_dtc(&args[..3]).cloned() else {
                    return Self::negative(0x19, NRC_OUT_OF_RANGE);
                };
                let record = args[3];
                let mut out = vec![0x59, sub];
                out.extend_from_slice(&dtc.bytes());
                out.push(dtc.status);
                if sub == 0x04 {
                    if !dtc.snapshot.is_empty() && (record == 0x01 || record == 0xFF) {
                        out.push(0x01);
                        out.extend_from_slice(&dtc.snapshot);
                    } else if record != 0xFF && record != 0x01 {
                        return Self::negative(0x19, NRC_OUT_OF_RANGE);
                    }
                    return vec![out];
                }
                let mut found = false;
                for (n, data) in &dtc.extended {
                    if record == 0xFF || record == *n {
                        out.push(*n);
                        out.extend_from_slice(data);
                        found = true;
                    }
                }
                if !found && record != 0xFF {
                    return Self::negative(0x19, NRC_OUT_OF_RANGE);
                }
                let mut all: Vec<Vec<u8>> = (0..self.extended_data_pending)
                    .map(|_| vec![NEGATIVE, 0x19, NRC_PENDING])
                    .collect();
                all.push(out);
                all
            }
            _ => Self::negative(0x19, NRC_SUB_FUNCTION_NOT_SUPPORTED),
        }
    }

    fn clear(&mut self, rest: &[u8]) -> Vec<Vec<u8>> {
        if rest.len() != 3 {
            return Self::negative(0x14, NRC_BAD_LENGTH);
        }
        self.clear_requests += 1;
        if !self.allow_clear {
            return Self::negative(0x14, NRC_CONDITIONS_NOT_CORRECT);
        }
        let group = (u32::from(rest[0]) << 16) | (u32::from(rest[1]) << 8) | u32::from(rest[2]);
        if group != 0xFF_FFFF {
            return Self::negative(0x14, NRC_OUT_OF_RANGE);
        }
        self.dtcs.clear();
        vec![vec![0x54]]
    }

    fn security(&mut self, rest: &[u8]) -> Vec<Vec<u8>> {
        let Some((&level, key)) = rest.split_first() else {
            return Self::negative(0x27, NRC_BAD_LENGTH);
        };
        if self.session != SESSION_EXTENDED {
            return Self::negative(0x27, NRC_NOT_IN_SESSION);
        }
        match level {
            0x01 => {
                if self.unlocked {
                    return vec![vec![0x67, 0x01, 0, 0, 0, 0]];
                }
                self.seed_sent = true;
                let mut out = vec![0x67, 0x01];
                out.extend_from_slice(&self.seed);
                vec![out]
            }
            0x02 => {
                if !self.seed_sent {
                    return Self::negative(0x27, NRC_SEQUENCE_ERROR);
                }
                self.seed_sent = false;
                if key == Self::simulator_key(&self.seed).as_slice() {
                    self.unlocked = true;
                    vec![vec![0x67, 0x02]]
                } else {
                    Self::negative(0x27, NRC_INVALID_KEY)
                }
            }
            _ => Self::negative(0x27, NRC_SUB_FUNCTION_NOT_SUPPORTED),
        }
    }
}
