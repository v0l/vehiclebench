use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use isotp::{CanId, Transport};

use crate::error::UdsError;
use crate::nrc::{NRC_RESPONSE_PENDING, nrc_name};
use crate::response::{
    DtcCount, DtcList, DtcRecordData, SessionTiming, UdsDtc, parse_count, parse_did_values,
    parse_dtc_list, parse_record_data, parse_session,
};

pub const SID_SESSION_CONTROL: u8 = 0x10;
pub const SID_CLEAR_DTC: u8 = 0x14;
pub const SID_READ_DTC_INFO: u8 = 0x19;
pub const SID_READ_DID: u8 = 0x22;
pub const SID_SECURITY_ACCESS: u8 = 0x27;
pub const SID_TESTER_PRESENT: u8 = 0x3E;
pub const NEGATIVE_RESPONSE: u8 = 0x7F;

pub const SUB_DTC_COUNT_BY_MASK: u8 = 0x01;
pub const SUB_DTC_BY_MASK: u8 = 0x02;
pub const SUB_SNAPSHOT_BY_DTC: u8 = 0x04;
pub const SUB_EXTENDED_BY_DTC: u8 = 0x06;
pub const SUB_SUPPORTED_DTCS: u8 = 0x0A;

pub const GROUP_ALL: u32 = 0xFF_FFFF;
pub const GROUP_EMISSIONS: u32 = 0xFF_FF33;
pub const GROUP_SAFETY: u32 = 0xFF_FFD0;

pub const SUPPRESS_POSITIVE: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub p2: Duration,
    pub p2_star: Duration,
    pub max_pending: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            p2: Duration::from_millis(1000),
            p2_star: Duration::from_millis(5000),
            max_pending: Duration::from_secs(30),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteGuard {
    allowed: BTreeSet<CanId>,
}

impl WriteGuard {
    pub fn off() -> Self {
        Self::default()
    }

    pub fn allow(mut self, ecu: CanId) -> Self {
        self.allowed.insert(ecu);
        self
    }

    pub fn allows(&self, ecu: CanId) -> bool {
        self.allowed.contains(&ecu)
    }
}

pub trait KeyAlgorithm {
    fn name(&self) -> &str;
    fn key(&self, level: u8, seed: &[u8]) -> Result<Vec<u8>, String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UdsExchange {
    pub request: Vec<u8>,
    pub responses: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecurityOutcome {
    AlreadyUnlocked,
    Unlocked,
}

pub struct UdsClient<T: Transport> {
    transport: T,
    timing: Timing,
    log: Vec<UdsExchange>,
    pending_seen: usize,
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

impl UdsExchange {
    pub fn text(&self) -> String {
        let answers: Vec<String> = self.responses.iter().map(|r| hex(r)).collect();
        if answers.is_empty() {
            format!("> {}\n< (nothing)", hex(&self.request))
        } else {
            format!("> {}\n< {}", hex(&self.request), answers.join("\n< "))
        }
    }
}

impl<T: Transport> UdsClient<T> {
    pub fn new(transport: T) -> Self {
        Self::with_timing(transport, Timing::default())
    }

    pub fn with_timing(transport: T, timing: Timing) -> Self {
        UdsClient {
            transport,
            timing,
            log: Vec::new(),
            pending_seen: 0,
        }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    pub fn into_transport(self) -> T {
        self.transport
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    pub fn log(&self) -> &[UdsExchange] {
        &self.log
    }

    pub fn pending_seen(&self) -> usize {
        self.pending_seen
    }

    pub fn target(&self) -> CanId {
        self.transport.target()
    }

    pub fn request(&mut self, request: &[u8]) -> Result<Vec<u8>, UdsError> {
        self.log.push(UdsExchange {
            request: request.to_vec(),
            responses: Vec::new(),
        });
        self.exchange(request)
    }

    fn note(&mut self, payload: &[u8]) {
        if let Some(last) = self.log.last_mut() {
            last.responses.push(payload.to_vec());
        }
    }

    fn exchange(&mut self, request: &[u8]) -> Result<Vec<u8>, UdsError> {
        let service = *request.first().ok_or_else(|| UdsError::Malformed {
            what: "request".into(),
            detail: "empty".into(),
            bytes: Vec::new(),
        })?;
        let ecu = self.transport.target();
        self.transport.send(request)?;
        let started = Instant::now();
        let mut deadline = started + self.timing.p2;
        let mut pending = false;
        loop {
            let now = Instant::now();
            let wait = deadline.saturating_duration_since(now);
            let got = if wait.is_zero() {
                None
            } else {
                self.transport.recv(wait)?
            };
            let Some(msg) = got else {
                if pending {
                    return Err(UdsError::PendingTooLong {
                        ecu,
                        service,
                        waited: started.elapsed(),
                    });
                }
                return Err(UdsError::NoResponse {
                    ecu,
                    service,
                    waited: started.elapsed(),
                });
            };
            self.note(&msg.payload);
            let p = &msg.payload;
            if p.len() >= 3 && p[0] == NEGATIVE_RESPONSE && p[1] == service {
                if p[2] == NRC_RESPONSE_PENDING {
                    pending = true;
                    self.pending_seen += 1;
                    if started.elapsed() >= self.timing.max_pending {
                        return Err(UdsError::PendingTooLong {
                            ecu,
                            service,
                            waited: started.elapsed(),
                        });
                    }
                    deadline = (Instant::now() + self.timing.p2_star)
                        .min(started + self.timing.max_pending);
                    continue;
                }
                return Err(UdsError::Negative {
                    ecu: msg.from,
                    service,
                    code: p[2],
                });
            }
            if p.first() == Some(&(service | 0x40)) {
                return Ok(p[1..].to_vec());
            }
            return Err(UdsError::WrongReply {
                ecu: msg.from,
                service,
                got: p.clone(),
            });
        }
    }

    fn expect_echo(&self, what: &str, body: &[u8], echo: &[u8]) -> Result<(), UdsError> {
        if body.starts_with(echo) {
            Ok(())
        } else {
            Err(UdsError::Malformed {
                what: what.into(),
                detail: format!("does not echo {}", hex(echo)),
                bytes: body.to_vec(),
            })
        }
    }

    pub fn session_control(&mut self, session: u8) -> Result<SessionTiming, UdsError> {
        let body = self.request(&[SID_SESSION_CONTROL, session])?;
        let timing = parse_session(&body)?;
        if timing.session != session & 0x7F {
            return Err(UdsError::Malformed {
                what: "session control answer".into(),
                detail: format!(
                    "asked for session {session:02X}, got {:02X}",
                    timing.session
                ),
                bytes: body,
            });
        }
        let ecu_p2_star = Duration::from_millis(u64::from(timing.p2_star_ms));
        if ecu_p2_star > self.timing.p2_star {
            self.timing.p2_star = ecu_p2_star;
        }
        Ok(timing)
    }

    pub fn tester_present(&mut self) -> Result<(), UdsError> {
        let body = self.request(&[SID_TESTER_PRESENT, 0x00])?;
        self.expect_echo("tester present answer", &body, &[0x00])
    }

    pub fn tester_present_suppressed(&mut self) -> Result<(), UdsError> {
        self.log.push(UdsExchange {
            request: vec![SID_TESTER_PRESENT, SUPPRESS_POSITIVE],
            responses: Vec::new(),
        });
        self.transport
            .send(&[SID_TESTER_PRESENT, SUPPRESS_POSITIVE])?;
        Ok(())
    }

    pub fn tester_present_functional(&mut self) -> Result<(), UdsError> {
        self.log.push(UdsExchange {
            request: vec![SID_TESTER_PRESENT, SUPPRESS_POSITIVE],
            responses: Vec::new(),
        });
        self.transport
            .send_functional(&[SID_TESTER_PRESENT, SUPPRESS_POSITIVE])?;
        Ok(())
    }

    pub fn read_did(&mut self, did: u16) -> Result<Vec<u8>, UdsError> {
        let mut values = self.read_dids(&[did])?;
        Ok(values.remove(0).1)
    }

    pub fn read_dids(&mut self, dids: &[u16]) -> Result<Vec<(u16, Vec<u8>)>, UdsError> {
        let mut req = vec![SID_READ_DID];
        for d in dids {
            req.extend_from_slice(&d.to_be_bytes());
        }
        let body = self.request(&req)?;
        parse_did_values(dids, &body)
    }

    fn dtc_info(&mut self, sub: u8, args: &[u8]) -> Result<Vec<u8>, UdsError> {
        let mut req = vec![SID_READ_DTC_INFO, sub];
        req.extend_from_slice(args);
        let body = self.request(&req)?;
        self.expect_echo("read DTC information answer", &body, &[sub])?;
        Ok(body[1..].to_vec())
    }

    pub fn dtc_count(&mut self, status_mask: u8) -> Result<DtcCount, UdsError> {
        let body = self.dtc_info(SUB_DTC_COUNT_BY_MASK, &[status_mask])?;
        parse_count(&body)
    }

    pub fn dtcs_by_status(&mut self, status_mask: u8) -> Result<DtcList, UdsError> {
        let body = self.dtc_info(SUB_DTC_BY_MASK, &[status_mask])?;
        parse_dtc_list(&body)
    }

    pub fn supported_dtcs(&mut self) -> Result<DtcList, UdsError> {
        let body = self.dtc_info(SUB_SUPPORTED_DTCS, &[])?;
        parse_dtc_list(&body)
    }

    pub fn snapshot(&mut self, dtc: UdsDtc, record: u8) -> Result<DtcRecordData, UdsError> {
        let mut args = dtc.bytes().to_vec();
        args.push(record);
        let body = self.dtc_info(SUB_SNAPSHOT_BY_DTC, &args)?;
        self.check_dtc_echo(dtc, &body)?;
        parse_record_data(&body, None)
    }

    pub fn extended_data(&mut self, dtc: UdsDtc, record: u8) -> Result<DtcRecordData, UdsError> {
        let mut args = dtc.bytes().to_vec();
        args.push(record);
        let body = self.dtc_info(SUB_EXTENDED_BY_DTC, &args)?;
        self.check_dtc_echo(dtc, &body)?;
        parse_record_data(&body, None)
    }

    fn check_dtc_echo(&self, dtc: UdsDtc, body: &[u8]) -> Result<(), UdsError> {
        if body.len() >= 3 && body[..3] == dtc.bytes() {
            return Ok(());
        }
        Err(UdsError::Malformed {
            what: "DTC record answer".into(),
            detail: format!("asked for {dtc}"),
            bytes: body.to_vec(),
        })
    }

    pub fn clear_dtcs(&mut self, group: u32, guard: &WriteGuard) -> Result<(), UdsError> {
        let ecu = self.transport.target();
        if !guard.allows(ecu) {
            return Err(UdsError::WriteNotAllowed {
                action: format!("clear diagnostic information (group {group:06X})"),
                ecu,
            });
        }
        let g = group.to_be_bytes();
        let body = self.request(&[SID_CLEAR_DTC, g[1], g[2], g[3]])?;
        if !body.is_empty() {
            return Err(UdsError::Malformed {
                what: "clear DTC answer".into(),
                detail: "a positive answer carries no data".into(),
                bytes: body,
            });
        }
        Ok(())
    }

    pub fn request_seed(&mut self, level: u8) -> Result<Vec<u8>, UdsError> {
        if level.is_multiple_of(2) || level == 0x7F {
            return Err(UdsError::Security(format!(
                "seed levels are odd numbers from 01 to 7D, {level:02X} is not one"
            )));
        }
        let body = self.request(&[SID_SECURITY_ACCESS, level])?;
        self.expect_echo("security access seed", &body, &[level])?;
        Ok(body[1..].to_vec())
    }

    pub fn send_key(&mut self, level: u8, key: &[u8]) -> Result<(), UdsError> {
        let mut req = vec![SID_SECURITY_ACCESS, level + 1];
        req.extend_from_slice(key);
        let body = self.request(&req)?;
        self.expect_echo("security access key answer", &body, &[level + 1])
    }

    pub fn security_access(
        &mut self,
        level: u8,
        algorithm: &dyn KeyAlgorithm,
    ) -> Result<SecurityOutcome, UdsError> {
        let seed = self.request_seed(level)?;
        if seed.iter().all(|b| *b == 0) {
            return Ok(SecurityOutcome::AlreadyUnlocked);
        }
        let key = algorithm.key(level, &seed).map_err(|e| {
            UdsError::Security(format!("{} could not make a key: {e}", algorithm.name()))
        })?;
        self.send_key(level, &key)?;
        Ok(SecurityOutcome::Unlocked)
    }
}

pub fn describe_nrc(code: u8) -> String {
    format!("{code:02X} {}", nrc_name(code))
}
