use obd::{Dtc, bitmap_from_supported};

use crate::config::{
    ModuleConfig, PidConfig, Protocol, SecurityConfig, encode_unsigned, parse_hex,
};
use crate::flash::Flash;
use crate::signal::Signals;
use crate::wire::{MS, Nanos};

pub const NEGATIVE: u8 = 0x7F;
pub const NRC_SERVICE_NOT_SUPPORTED: u8 = 0x11;
pub const NRC_SUB_FUNCTION_NOT_SUPPORTED: u8 = 0x12;
pub const NRC_BAD_LENGTH: u8 = 0x13;
pub const NRC_CONDITIONS_NOT_CORRECT: u8 = 0x22;
pub const NRC_SEQUENCE_ERROR: u8 = 0x24;
pub const NRC_OUT_OF_RANGE: u8 = 0x31;
pub const NRC_SECURITY_DENIED: u8 = 0x33;
pub const NRC_INVALID_KEY: u8 = 0x35;
pub const NRC_PENDING: u8 = 0x78;
pub const NRC_NOT_IN_SESSION: u8 = 0x7F;

pub const DID_ACTIVE_SESSION: u16 = 0xF186;
pub const DID_VIN: u16 = 0xF190;
pub const DID_SYSTEM_NAME: u16 = 0xF197;

#[derive(Clone, Debug, PartialEq)]
pub struct EcuDtc {
    pub dtc: Dtc,
    pub failure_type: u8,
    pub status: u8,
    pub permanent: bool,
    pub snapshot: Vec<u8>,
    pub freeze: Vec<(u8, f64)>,
    pub extended: Vec<(u8, Vec<u8>)>,
}

impl EcuDtc {
    pub fn new(dtc: Dtc, status: u8) -> Self {
        EcuDtc {
            dtc,
            failure_type: 0,
            status,
            permanent: false,
            snapshot: Vec::new(),
            freeze: Vec::new(),
            extended: Vec::new(),
        }
    }

    fn bytes(&self) -> [u8; 3] {
        let b = self.dtc.to_bytes();
        [b[0], b[1], self.failure_type]
    }

    pub fn confirmed(&self) -> bool {
        self.status & 0x08 != 0
    }

    pub fn pending(&self) -> bool {
        self.status & 0x04 != 0
    }
}

#[derive(Clone, Debug)]
enum DidValue {
    Fixed(Vec<u8>),
    Signal {
        name: String,
        bytes: usize,
        scale: f64,
        offset: f64,
    },
}

#[derive(Clone, Debug)]
struct Did {
    id: u16,
    value: DidValue,
    extended_only: bool,
    pending: u32,
    write_in_default: bool,
    refuse_write: bool,
    ignore_write: bool,
}

#[derive(Clone, Debug)]
struct Routine {
    id: u16,
    session: u8,
    result: Vec<u8>,
    resets: Option<(u16, Vec<u8>)>,
    refuse: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub pending: u32,
    pub reply: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Ecu {
    pub cfg: ModuleConfig,
    pub signals: Signals,
    pub dtcs: Vec<EcuDtc>,
    dids: Vec<Did>,
    routines: Vec<Routine>,
    pub session: u8,
    pub unlocked: bool,
    seed_sent: bool,
    last_request: Option<Nanos>,
    pub clears: u32,
    pub requests: Vec<Vec<u8>>,
    pub written: Vec<(u16, Vec<u8>)>,
    pub monitors: obd::MonitorSetup,
    pub tests: Vec<obd::TestSpec>,
    pub flash: Option<Flash>,
}

fn negative(service: u8, code: u8) -> Option<Answer> {
    Some(Answer {
        pending: 0,
        reply: vec![NEGATIVE, service, code],
    })
}

fn positive(reply: Vec<u8>) -> Option<Answer> {
    Some(Answer { pending: 0, reply })
}

pub fn simulator_key(s: &SecurityConfig, seed: u32) -> u32 {
    match s.algorithm.as_str() {
        "xor" => seed ^ s.constant,
        "add" => seed.wrapping_add(s.constant),
        "rotate" => seed.rotate_left(s.constant % 32),
        _ => !seed,
    }
}

impl Ecu {
    pub fn new(cfg: &ModuleConfig, seed: u64) -> Self {
        let mut dids: Vec<Did> = cfg
            .dids
            .iter()
            .filter_map(|d| {
                let id = u16::from_str_radix(d.id.trim_start_matches("0x"), 16).ok()?;
                let value = if let Some(t) = &d.text {
                    DidValue::Fixed(t.as_bytes().to_vec())
                } else if let Some(h) = &d.hex {
                    DidValue::Fixed(parse_hex(h)?)
                } else {
                    DidValue::Signal {
                        name: d.signal.clone()?,
                        bytes: usize::from(d.bytes),
                        scale: d.scale,
                        offset: d.offset,
                    }
                };
                Some(Did {
                    id,
                    value,
                    extended_only: d.extended_only,
                    pending: d.pending,
                    write_in_default: d.write_in_default,
                    refuse_write: d.refuse_write,
                    ignore_write: d.ignore_write,
                })
            })
            .collect();
        let hex16 = |t: &str| u16::from_str_radix(t.trim_start_matches("0x"), 16).ok();
        let routines = cfg
            .routines
            .iter()
            .filter_map(|r| {
                Some(Routine {
                    id: hex16(&r.id)?,
                    session: r.session,
                    result: r.result.as_deref().and_then(parse_hex).unwrap_or_default(),
                    resets: match (&r.did, &r.hex) {
                        (Some(d), Some(h)) => Some((hex16(d)?, parse_hex(h)?)),
                        _ => None,
                    },
                    refuse: r.refuse,
                })
            })
            .collect();
        if let Some(vin) = &cfg.vin
            && !dids.iter().any(|d| d.id == DID_VIN)
        {
            dids.push(Did {
                id: DID_VIN,
                value: DidValue::Fixed(vin.as_bytes().to_vec()),
                extended_only: false,
                pending: 0,
                write_in_default: false,
                refuse_write: false,
                ignore_write: false,
            });
        }
        if let Some(name) = &cfg.ecu_name
            && !dids.iter().any(|d| d.id == DID_SYSTEM_NAME)
        {
            dids.push(Did {
                id: DID_SYSTEM_NAME,
                value: DidValue::Fixed(name.as_bytes().to_vec()),
                extended_only: false,
                pending: 0,
                write_in_default: false,
                refuse_write: false,
                ignore_write: false,
            });
        }
        let dtcs = cfg
            .dtcs
            .iter()
            .filter_map(|d| {
                Some(EcuDtc {
                    dtc: Dtc::parse(&d.code)?,
                    failure_type: d.failure_type,
                    status: d.status,
                    permanent: d.permanent,
                    snapshot: d
                        .snapshot
                        .as_deref()
                        .and_then(parse_hex)
                        .unwrap_or_default(),
                    freeze: d.freeze.iter().map(|f| (f.pid, f.value)).collect(),
                    extended: d
                        .extended
                        .iter()
                        .filter_map(|e| Some((e.record, parse_hex(&e.hex)?)))
                        .collect(),
                })
            })
            .collect();
        Ecu {
            cfg: cfg.clone(),
            signals: Signals::new(&cfg.signals, seed),
            dtcs,
            dids,
            routines,
            session: 1,
            unlocked: false,
            seed_sent: false,
            last_request: None,
            clears: 0,
            requests: Vec::new(),
            written: Vec::new(),
            monitors: match &cfg.readiness {
                Some(r) => r.setup(),
                None if cfg.kind == crate::config::ModuleKind::Engine => {
                    obd::MonitorSetup::default()
                }
                None => obd::MonitorSetup {
                    supported: vec![obd::MonitorId::Components],
                    ..obd::MonitorSetup::default()
                },
            },
            tests: cfg.tests.iter().map(|t| t.spec()).collect(),
            flash: cfg.flash.as_ref().map(Flash::new),
        }
    }

    pub fn ms(v: f64) -> Nanos {
        (v * MS as f64).round().max(0.0) as Nanos
    }

    pub fn reset_session(&mut self) {
        self.session = 1;
        self.unlocked = false;
        self.seed_sent = false;
        if let Some(f) = self.flash.as_mut() {
            f.reset();
        }
    }

    pub fn application_runs(&self) -> bool {
        self.flash.as_ref().is_none_or(|f| f.valid)
    }

    pub fn expire(&mut self, now: Nanos) {
        if let Some(last) = self.last_request
            && self.session != 1
            && now.saturating_sub(last) > Self::ms(self.cfg.s3_ms)
        {
            self.reset_session();
        }
    }

    pub fn active_session(&mut self, now: Nanos) -> u8 {
        self.expire(now);
        self.session
    }

    pub fn handle(&mut self, request: &[u8], functional: bool, now: Nanos) -> Option<Answer> {
        let (&service, rest) = request.split_first()?;
        self.expire(now);
        self.requests.push(request.to_vec());
        let obd = self.cfg.speaks(Protocol::Obd);
        let uds = self.cfg.speaks(Protocol::Uds);
        if service <= 0x0A {
            if !obd || !self.application_runs() {
                return None;
            }
            return self.obd(service, rest, now);
        }
        if !uds && self.cfg.speaks(Protocol::Kwp) {
            if functional {
                return None;
            }
            return self.kwp(service, rest, now);
        }
        if !uds {
            return if functional {
                None
            } else {
                negative(service, NRC_SERVICE_NOT_SUPPORTED)
            };
        }
        if service != 0x3E || rest.first().is_some_and(|b| b & 0x7F == 0) {
            self.last_request = Some(now);
        }
        let out = self.uds(service, rest, now);
        match out {
            Some(a)
                if functional
                    && a.reply.len() == 3
                    && a.reply[0] == NEGATIVE
                    && matches!(
                        a.reply[2],
                        NRC_SERVICE_NOT_SUPPORTED
                            | NRC_SUB_FUNCTION_NOT_SUPPORTED
                            | NRC_OUT_OF_RANGE
                    ) =>
            {
                None
            }
            other => other,
        }
    }

    fn pid_value(&mut self, p: &PidConfig, now: Nanos) -> Option<Vec<u8>> {
        if let Some(h) = &p.hex {
            return parse_hex(h);
        }
        let v = match (&p.signal, p.value) {
            (Some(s), _) => self.signals.value(s, now)?,
            (None, Some(v)) => v,
            _ => return None,
        };
        Some(encode_unsigned(v, p.scale, p.offset, usize::from(p.bytes)))
    }

    fn supported_pids(&self) -> Vec<u8> {
        let mut pids: Vec<u8> = self.cfg.pids.iter().map(|p| p.pid).collect();
        pids.push(0x01);
        if self.monitors.this_cycle.is_some() {
            pids.push(0x41);
        }
        let highest = pids.iter().copied().max().unwrap_or(0);
        for base in [0x20u8, 0x40, 0x60, 0x80, 0xA0, 0xC0] {
            if highest > base {
                pids.push(base);
            }
        }
        pids.sort_unstable();
        pids.dedup();
        pids
    }

    fn mode01_pid(&mut self, pid: u8, now: Nanos) -> Option<Vec<u8>> {
        if pid.is_multiple_of(0x20) {
            let supported = self.supported_pids();
            if pid != 0 && !supported.contains(&pid) {
                return None;
            }
            return Some(bitmap_from_supported(pid, &supported).to_vec());
        }
        if pid == 0x01 {
            let count = self.dtcs.iter().filter(|d| d.confirmed()).count();
            return Some(self.monitors.pid01(count > 0, count).to_vec());
        }
        if pid == 0x41 {
            return self.monitors.pid41().map(|b| b.to_vec());
        }
        let p = self.cfg.pids.iter().find(|p| p.pid == pid)?.clone();
        self.pid_value(&p, now)
    }

    fn dtc_list(&self, service: u8, pick: impl Fn(&EcuDtc) -> bool) -> Option<Answer> {
        let codes: Vec<&EcuDtc> = self.dtcs.iter().filter(|d| pick(d)).collect();
        let mut out = vec![service + 0x40, codes.len() as u8];
        for c in codes {
            out.extend(c.dtc.to_bytes());
        }
        positive(out)
    }

    fn freeze_dtc(&self, frame: u8) -> Option<&EcuDtc> {
        self.dtcs
            .iter()
            .filter(|d| !d.freeze.is_empty())
            .nth(usize::from(frame))
    }

    fn freeze_value(&self, pid: u8, value: f64) -> Option<Vec<u8>> {
        match self.cfg.pids.iter().find(|x| x.pid == pid) {
            Some(c) => Some(encode_unsigned(
                value,
                c.scale,
                c.offset,
                usize::from(c.bytes),
            )),
            None => obd::encode_pid_value(pid, value),
        }
    }

    fn mode02(&self, rest: &[u8]) -> Option<Answer> {
        let (pid, frame) = match rest {
            [pid] => (*pid, 0),
            [pid, frame] => (*pid, *frame),
            _ => return None,
        };
        let d = self.freeze_dtc(frame)?;
        let data = if pid.is_multiple_of(0x20) {
            let mut pids: Vec<u8> = d.freeze.iter().map(|f| f.0).collect();
            pids.push(0x02);
            let highest = pids.iter().copied().max().unwrap_or(0);
            for base in [0x20u8, 0x40, 0x60, 0x80, 0xA0, 0xC0] {
                if highest > base {
                    pids.push(base);
                }
            }
            if pid != 0 && !pids.contains(&pid) {
                return None;
            }
            bitmap_from_supported(pid, &pids).to_vec()
        } else if pid == 0x02 {
            d.dtc.to_bytes().to_vec()
        } else {
            let (_, value) = d.freeze.iter().find(|f| f.0 == pid)?;
            self.freeze_value(pid, *value)?
        };
        let mut out = vec![0x42, pid, frame];
        out.extend(data);
        positive(out)
    }

    fn mode06(&self, rest: &[u8]) -> Option<Answer> {
        let [mid] = rest else { return None };
        if !mid.is_multiple_of(0x20) {
            return positive(obd::encode_tests(*mid, &self.tests)?);
        }
        let mut mids: Vec<u8> = self.tests.iter().map(|t| t.mid).collect();
        let highest = mids.iter().copied().max()?;
        for base in [0x20u8, 0x40, 0x60, 0x80, 0xA0, 0xC0, 0xE0] {
            if highest > base {
                mids.push(base);
            }
        }
        if *mid != 0 && !mids.contains(mid) {
            return None;
        }
        let mut out = vec![0x46, *mid];
        out.extend(bitmap_from_supported(*mid, &mids));
        positive(out)
    }

    fn info(&mut self, pid: u8) -> Option<Answer> {
        let mut have = Vec::new();
        if self.cfg.vin.is_some() {
            have.push(0x02);
        }
        if !self.cfg.calibration_ids.is_empty() {
            have.push(0x04);
        }
        if !self.cfg.cvns.is_empty() {
            have.push(0x06);
        }
        if self.cfg.ecu_name.is_some() {
            have.push(0x0A);
        }
        match pid {
            0x00 => {
                if have.is_empty() {
                    return None;
                }
                let mut out = vec![0x49, 0x00];
                out.extend(bitmap_from_supported(0, &have));
                positive(out)
            }
            0x02 => {
                let vin = self.cfg.vin.clone()?;
                let mut out = vec![0x49, 0x02, 0x01];
                out.extend_from_slice(vin.as_bytes());
                positive(out)
            }
            0x04 if have.contains(&0x04) => {
                let ids: Vec<&str> = self
                    .cfg
                    .calibration_ids
                    .iter()
                    .map(String::as_str)
                    .collect();
                positive(obd::encode_calibration_ids(&ids, true).remove(0))
            }
            0x06 if have.contains(&0x06) => {
                let cvns: Vec<[u8; 4]> = self
                    .cfg
                    .cvns
                    .iter()
                    .filter_map(|c| parse_hex(c)?.try_into().ok())
                    .collect();
                positive(obd::encode_cvns(&cvns, true).remove(0))
            }
            0x0A => {
                let name = self.cfg.ecu_name.clone()?;
                let mut b = name.into_bytes();
                b.resize(20, 0);
                let mut out = vec![0x49, 0x0A, 0x01];
                out.extend(b);
                positive(out)
            }
            _ => None,
        }
    }

    fn obd(&mut self, service: u8, rest: &[u8], now: Nanos) -> Option<Answer> {
        match service {
            0x01 => {
                if rest.is_empty() || rest.len() > 6 {
                    return None;
                }
                let mut out = vec![0x41];
                for &pid in rest {
                    if let Some(v) = self.mode01_pid(pid, now) {
                        out.push(pid);
                        out.extend(v);
                    }
                }
                (out.len() > 1).then_some(Answer {
                    pending: 0,
                    reply: out,
                })
            }
            0x02 => self.mode02(rest),
            0x06 => self.mode06(rest),
            0x03 => self.dtc_list(0x03, EcuDtc::confirmed),
            0x07 => self.dtc_list(0x07, EcuDtc::pending),
            0x0A => self.dtc_list(0x0A, |d| d.permanent),
            0x04 => {
                if self.cfg.refuse_clear {
                    return negative(0x04, NRC_CONDITIONS_NOT_CORRECT);
                }
                self.clear_all();
                positive(vec![0x44])
            }
            0x09 => match rest {
                [pid] => self.info(*pid),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn clear_all(&mut self) {
        for d in &mut self.dtcs {
            d.status = 0;
            d.freeze.clear();
            d.snapshot.clear();
        }
        self.tests.clear();
        self.monitors.after_clear();
        self.clears += 1;
    }

    fn uds(&mut self, service: u8, rest: &[u8], now: Nanos) -> Option<Answer> {
        match service {
            0x10 => {
                let [sub] = rest else {
                    return negative(0x10, NRC_BAD_LENGTH);
                };
                let s = sub & 0x7F;
                if !self.cfg.sessions.contains(&s) {
                    return negative(0x10, NRC_SUB_FUNCTION_NOT_SUPPORTED);
                }
                if s != self.session {
                    self.unlocked = false;
                    self.seed_sent = false;
                    if let Some(f) = self.flash.as_mut() {
                        f.reset();
                    }
                }
                self.session = s;
                if sub & 0x80 != 0 {
                    return None;
                }
                let p2 = (self.cfg.p2_ms.round() as u16).to_be_bytes();
                let p2s = ((self.cfg.p2_star_ms / 10.0).round() as u16).to_be_bytes();
                positive(vec![0x50, s, p2[0], p2[1], p2s[0], p2s[1]])
            }
            0x11 => {
                let [sub] = rest else {
                    return negative(0x11, NRC_BAD_LENGTH);
                };
                if !matches!(sub & 0x7F, 1..=3) {
                    return negative(0x11, NRC_SUB_FUNCTION_NOT_SUPPORTED);
                }
                self.reset_session();
                (sub & 0x80 == 0).then(|| Answer {
                    pending: 0,
                    reply: vec![0x51, sub & 0x7F],
                })
            }
            0x3E => match rest {
                [0x00] => positive(vec![0x7E, 0x00]),
                [0x80] => None,
                _ => negative(0x3E, NRC_SUB_FUNCTION_NOT_SUPPORTED),
            },
            0x22 => self.read_dids(rest, now),
            0x2E => self.write_did(rest),
            0x19 => self.read_dtc_info(rest),
            0x14 => self.clear(rest),
            0x27 if self.flash.as_ref().is_some_and(|f| {
                rest.first()
                    .is_some_and(|l| f.security_levels().contains(l))
            }) =>
            {
                let session = self.session;
                self.flash.as_mut()?.security(rest, session)
            }
            0x27 => self.security(rest),
            0x23 | 0x34 | 0x35 | 0x36 | 0x37 | 0x31 if self.flash.is_some() => {
                let session = self.session;
                let f = self.flash.as_mut()?;
                match service {
                    0x23 => f.read_memory(rest, session),
                    0x34 | 0x35 => f.request_transfer(service, rest, session),
                    0x36 => f.transfer_data(rest),
                    0x37 => f.exit(rest),
                    _ => f.routine(rest, session),
                }
            }
            0x31 => self.routine(rest),
            _ => negative(service, NRC_SERVICE_NOT_SUPPORTED),
        }
    }

    fn kwp(&mut self, service: u8, rest: &[u8], now: Nanos) -> Option<Answer> {
        match service {
            0x3E => match rest {
                [] | [0x01] => positive(vec![0x7E]),
                [0x02] => None,
                _ => negative(0x3E, NRC_SUB_FUNCTION_NOT_SUPPORTED),
            },
            0x10 => match rest {
                [0x81] => positive(vec![0x50, 0x81]),
                _ => negative(0x10, NRC_SUB_FUNCTION_NOT_SUPPORTED),
            },
            0x1A => {
                let [option] = rest else {
                    return negative(0x1A, NRC_BAD_LENGTH);
                };
                let id = 0xF100 | u16::from(*option);
                let Some(d) = self.dids.iter().find(|d| d.id == id).cloned() else {
                    return negative(0x1A, NRC_OUT_OF_RANGE);
                };
                let mut out = vec![0x5A, *option];
                out.extend(self.did_bytes(&d, now)?);
                positive(out)
            }
            0x18 => {
                if rest.len() != 3 {
                    return negative(0x18, NRC_BAD_LENGTH);
                }
                let listed: Vec<&EcuDtc> = self.dtcs.iter().filter(|d| d.status != 0).collect();
                let mut out = vec![0x58, listed.len() as u8];
                for d in listed {
                    let b = d.bytes();
                    out.extend([b[0], b[1], d.status]);
                }
                positive(out)
            }
            _ => negative(service, NRC_SERVICE_NOT_SUPPORTED),
        }
    }

    fn did_bytes(&mut self, did: &Did, now: Nanos) -> Option<Vec<u8>> {
        match &did.value {
            DidValue::Fixed(v) => Some(v.clone()),
            DidValue::Signal {
                name,
                bytes,
                scale,
                offset,
            } => {
                let v = self.signals.value(name, now)?;
                Some(encode_unsigned(v, *scale, *offset, *bytes))
            }
        }
    }

    fn read_dids(&mut self, rest: &[u8], now: Nanos) -> Option<Answer> {
        if rest.is_empty() || !rest.len().is_multiple_of(2) {
            return negative(0x22, NRC_BAD_LENGTH);
        }
        let mut out = vec![0x62];
        let mut pending = self.cfg.pending_count;
        for pair in rest.chunks(2) {
            let id = u16::from_be_bytes([pair[0], pair[1]]);
            let value = if id == DID_ACTIVE_SESSION {
                Some(vec![self.session])
            } else {
                let Some(d) = self.dids.iter().find(|d| d.id == id).cloned() else {
                    continue;
                };
                if d.extended_only && self.session == 1 {
                    return negative(0x22, NRC_CONDITIONS_NOT_CORRECT);
                }
                pending += d.pending;
                self.did_bytes(&d, now)
            };
            if let Some(v) = value {
                out.extend_from_slice(pair);
                out.extend(v);
            }
        }
        if out.len() == 1 {
            return negative(0x22, NRC_OUT_OF_RANGE);
        }
        Some(Answer {
            pending,
            reply: out,
        })
    }

    fn write_did(&mut self, rest: &[u8]) -> Option<Answer> {
        if rest.len() < 3 {
            return negative(0x2E, NRC_BAD_LENGTH);
        }
        let id = u16::from_be_bytes([rest[0], rest[1]]);
        let session = self.session;
        let locked = self.cfg.security.is_some() && !self.unlocked;
        let Some(d) = self.dids.iter_mut().find(|d| d.id == id) else {
            return negative(0x2E, NRC_OUT_OF_RANGE);
        };
        if session == 1 && !d.write_in_default {
            return negative(0x2E, NRC_NOT_IN_SESSION);
        }
        if locked {
            return negative(0x2E, NRC_SECURITY_DENIED);
        }
        let data = &rest[2..];
        let length = match &d.value {
            DidValue::Fixed(v) => v.len(),
            DidValue::Signal { bytes, .. } => *bytes,
        };
        if data.len() != length {
            return negative(0x2E, NRC_BAD_LENGTH);
        }
        if d.refuse_write {
            return negative(0x2E, NRC_CONDITIONS_NOT_CORRECT);
        }
        if d.ignore_write {
            return positive(vec![0x6E, rest[0], rest[1]]);
        }
        d.value = DidValue::Fixed(data.to_vec());
        self.written.push((id, data.to_vec()));
        positive(vec![0x6E, rest[0], rest[1]])
    }

    fn routine(&mut self, rest: &[u8]) -> Option<Answer> {
        let [sub, hi, lo, ..] = rest else {
            return negative(0x31, NRC_BAD_LENGTH);
        };
        let id = u16::from_be_bytes([*hi, *lo]);
        let Some(r) = self.routines.iter().find(|r| r.id == id).cloned() else {
            return negative(0x31, NRC_OUT_OF_RANGE);
        };
        if *sub != 0x01 {
            return negative(0x31, NRC_SUB_FUNCTION_NOT_SUPPORTED);
        }
        if r.session != 0 && self.session != r.session {
            return negative(0x31, NRC_NOT_IN_SESSION);
        }
        if self.cfg.security.is_some() && !self.unlocked {
            return negative(0x31, NRC_SECURITY_DENIED);
        }
        if r.refuse {
            return negative(0x31, NRC_CONDITIONS_NOT_CORRECT);
        }
        if let Some((did, value)) = &r.resets
            && let Some(d) = self.dids.iter_mut().find(|d| d.id == *did)
        {
            d.value = DidValue::Fixed(value.clone());
            self.written.push((*did, value.clone()));
        }
        let mut out = vec![0x71, 0x01, *hi, *lo];
        out.extend(r.result);
        positive(out)
    }

    fn find_dtc(&self, b: &[u8]) -> Option<&EcuDtc> {
        self.dtcs.iter().find(|d| d.bytes() == [b[0], b[1], b[2]])
    }

    fn read_dtc_info(&mut self, rest: &[u8]) -> Option<Answer> {
        let Some((&sub, args)) = rest.split_first() else {
            return negative(0x19, NRC_BAD_LENGTH);
        };
        const MASK: u8 = 0xFF;
        match sub {
            0x01 | 0x02 => {
                let [mask] = args else {
                    return negative(0x19, NRC_BAD_LENGTH);
                };
                let matching: Vec<&EcuDtc> =
                    self.dtcs.iter().filter(|d| d.status & mask != 0).collect();
                if sub == 0x01 {
                    let n = (matching.len() as u16).to_be_bytes();
                    return positive(vec![0x59, 0x01, MASK, 0x01, n[0], n[1]]);
                }
                let mut out = vec![0x59, 0x02, MASK];
                for d in matching {
                    out.extend(d.bytes());
                    out.push(d.status);
                }
                positive(out)
            }
            0x0A => {
                let mut out = vec![0x59, 0x0A, MASK];
                for d in &self.dtcs {
                    out.extend(d.bytes());
                    out.push(d.status);
                }
                positive(out)
            }
            0x04 | 0x06 => {
                if args.len() != 4 {
                    return negative(0x19, NRC_BAD_LENGTH);
                }
                let Some(d) = self.find_dtc(&args[..3]).cloned() else {
                    return negative(0x19, NRC_OUT_OF_RANGE);
                };
                let record = args[3];
                let mut out = vec![0x59, sub];
                out.extend(d.bytes());
                out.push(d.status);
                if sub == 0x04 {
                    if !d.snapshot.is_empty() && (record == 1 || record == 0xFF) {
                        out.push(0x01);
                        out.extend(&d.snapshot);
                    } else if record != 1 && record != 0xFF {
                        return negative(0x19, NRC_OUT_OF_RANGE);
                    }
                    return positive(out);
                }
                let mut found = false;
                for (n, data) in &d.extended {
                    if record == 0xFF || record == *n {
                        out.push(*n);
                        out.extend(data);
                        found = true;
                    }
                }
                if !found && record != 0xFF {
                    return negative(0x19, NRC_OUT_OF_RANGE);
                }
                positive(out)
            }
            _ => negative(0x19, NRC_SUB_FUNCTION_NOT_SUPPORTED),
        }
    }

    fn clear(&mut self, rest: &[u8]) -> Option<Answer> {
        if rest.len() != 3 {
            return negative(0x14, NRC_BAD_LENGTH);
        }
        if self.cfg.clear_needs_extended && self.session != 3 {
            return negative(0x14, NRC_NOT_IN_SESSION);
        }
        if self.cfg.refuse_clear {
            return negative(0x14, NRC_CONDITIONS_NOT_CORRECT);
        }
        if rest != [0xFF, 0xFF, 0xFF] {
            return negative(0x14, NRC_OUT_OF_RANGE);
        }
        self.clear_all();
        Some(Answer {
            pending: self.cfg.pending_count,
            reply: vec![0x54],
        })
    }

    fn security(&mut self, rest: &[u8]) -> Option<Answer> {
        let Some((&level, key)) = rest.split_first() else {
            return negative(0x27, NRC_BAD_LENGTH);
        };
        let Some(s) = self.cfg.security.clone() else {
            return negative(0x27, NRC_SERVICE_NOT_SUPPORTED);
        };
        if self.session != s.session {
            return negative(0x27, NRC_NOT_IN_SESSION);
        }
        if level == s.level {
            if self.unlocked {
                return positive(vec![0x67, level, 0, 0, 0, 0]);
            }
            self.seed_sent = true;
            let mut out = vec![0x67, level];
            out.extend(s.seed.to_be_bytes());
            return positive(out);
        }
        if level == s.level + 1 {
            if !std::mem::take(&mut self.seed_sent) {
                return negative(0x27, NRC_SEQUENCE_ERROR);
            }
            if key == simulator_key(&s, s.seed).to_be_bytes() {
                self.unlocked = true;
                return positive(vec![0x67, level]);
            }
            return negative(0x27, NRC_INVALID_KEY);
        }
        negative(0x27, NRC_SUB_FUNCTION_NOT_SUPPORTED)
    }
}
