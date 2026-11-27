use std::thread;
use std::time::{Duration, Instant};

use crate::error::KwpError;
use crate::frame::{Addressing, KeyBytes, decode, encode, expected_len};
use crate::line::KLine;
use crate::nrc::{KWP_NRC_BUSY, KWP_NRC_PENDING};
use crate::timing::{InitTiming, KLINE_BAUD, KwpTiming};

pub const SID_START_COMMUNICATION: u8 = 0x81;
pub const SID_STOP_COMMUNICATION: u8 = 0x82;
pub const SID_TESTER_PRESENT: u8 = 0x3E;
pub const SID_READ_DTC_BY_STATUS: u8 = 0x18;
pub const SID_READ_ECU_ID: u8 = 0x1A;
pub const SID_READ_LOCAL_ID: u8 = 0x21;
pub const NEGATIVE: u8 = 0x7F;
pub const TESTER_ADDRESS: u8 = 0xF1;
pub const OBD_FUNCTIONAL_ADDRESS: u8 = 0x33;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitKind {
    FiveBaud,
    Fast,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub kind: InitKind,
    pub keys: KeyBytes,
    pub ecu: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KwpDtc {
    pub code: obd::Dtc,
    pub status: u8,
}

impl KwpDtc {
    pub fn status_text(&self) -> String {
        format!("{:02X}", self.status)
    }
}

pub struct KwpClient<K: KLine> {
    line: K,
    pub timing: KwpTiming,
    pub init_timing: InitTiming,
    connection: Option<Connection>,
    target: u8,
    addressing: Addressing,
    last_activity: Option<Instant>,
    pending_seen: usize,
    log: Vec<(Vec<u8>, Vec<Vec<u8>>)>,
}

impl<K: KLine> KwpClient<K> {
    pub fn new(line: K, target: u8) -> Self {
        KwpClient {
            line,
            timing: KwpTiming::default(),
            init_timing: InitTiming::default(),
            connection: None,
            target,
            addressing: Addressing::Physical,
            last_activity: None,
            pending_seen: 0,
            log: Vec::new(),
        }
    }

    pub fn line(&self) -> &K {
        &self.line
    }

    pub fn line_mut(&mut self) -> &mut K {
        &mut self.line
    }

    pub fn connection(&self) -> Option<&Connection> {
        self.connection.as_ref()
    }

    pub fn pending_seen(&self) -> usize {
        self.pending_seen
    }

    pub fn log(&self) -> &[(Vec<u8>, Vec<Vec<u8>>)] {
        &self.log
    }

    pub fn set_functional(&mut self, functional: bool) {
        self.addressing = if functional {
            Addressing::Functional
        } else {
            Addressing::Physical
        };
    }

    fn read_init_byte(&mut self, stage: &'static str, wait: Duration) -> Result<u8, KwpError> {
        self.line.read_byte(wait)?.ok_or(KwpError::InitTimeout {
            stage,
            waited: wait,
        })
    }

    fn write_checked(&mut self, byte: u8) -> Result<(), KwpError> {
        self.line.write_byte(byte)?;
        if self.line.echoes() {
            match self.line.read_byte(self.timing.p1_max)? {
                Some(b) if b == byte => {}
                Some(got) => return Err(KwpError::Echo { sent: byte, got }),
                None => {
                    return Err(KwpError::Echo {
                        sent: byte,
                        got: 0xFF,
                    });
                }
            }
        }
        Ok(())
    }

    fn idle_wait(&self) {
        let need = match self.last_activity {
            None => self.init_timing.w5_min,
            Some(t) => self.timing.p3_min.saturating_sub(t.elapsed()),
        };
        if !need.is_zero() {
            thread::sleep(need);
        }
    }

    pub fn five_baud_init(&mut self) -> Result<&Connection, KwpError> {
        self.connection = None;
        self.idle_wait();
        let it = self.init_timing;
        self.line.flush_input()?;
        self.line.send_5baud(self.target)?;
        self.line.set_baud(KLINE_BAUD)?;
        let sync = self.read_init_byte("sync byte after the 5 baud address", it.w1_max)?;
        if sync != 0x55 {
            return Err(KwpError::InitMismatch {
                stage: "sync byte after the 5 baud address",
                expected: 0x55,
                got: sync,
            });
        }
        let kb1 = self.read_init_byte("key byte 1", it.w2_max)? & 0x7F;
        let kb2 = self.read_init_byte("key byte 2", it.w3_max)?;
        thread::sleep(it.w4);
        self.write_checked(!kb2)?;
        let inv = self.read_init_byte("inverted address", it.w4_max)?;
        if inv != !self.target {
            return Err(KwpError::InitMismatch {
                stage: "inverted address",
                expected: !self.target,
                got: inv,
            });
        }
        let keys = KeyBytes { kb1, kb2 };
        self.last_activity = Some(Instant::now());
        self.connection = Some(Connection {
            kind: InitKind::FiveBaud,
            keys,
            ecu: self.target,
        });
        Ok(self.connection.as_ref().expect("just set"))
    }

    pub fn fast_init(&mut self) -> Result<&Connection, KwpError> {
        self.connection = None;
        self.idle_wait();
        let it = self.init_timing;
        self.line.set_baud(KLINE_BAUD)?;
        self.line.flush_input()?;
        self.line.wake_up(it.tini_l, it.t_wup)?;
        let start = KeyBytes {
            kb1: 0x8F,
            kb2: 0x8F,
        };
        let addressing = Some((self.addressing, self.wire_target(), TESTER_ADDRESS));
        let frame = encode(&[SID_START_COMMUNICATION], addressing, start)?;
        for b in &frame {
            self.write_checked(*b)?;
            if !self.timing.p4_min.is_zero() {
                thread::sleep(self.timing.p4_min);
            }
        }
        let answer = self.read_frame(SID_START_COMMUNICATION, self.timing.p2_max * 4)?;
        let data = &answer.data;
        if data.first() == Some(&NEGATIVE) {
            return Err(KwpError::Negative {
                ecu: answer.source.unwrap_or(self.target),
                service: SID_START_COMMUNICATION,
                code: data.get(2).copied().unwrap_or(0),
            });
        }
        if data.len() < 3 || data[0] != SID_START_COMMUNICATION | 0x40 {
            return Err(KwpError::WrongReply {
                service: SID_START_COMMUNICATION,
                got: data.clone(),
            });
        }
        let keys = KeyBytes {
            kb1: data[1] & 0x7F,
            kb2: data[2],
        };
        self.last_activity = Some(Instant::now());
        self.connection = Some(Connection {
            kind: InitKind::Fast,
            keys,
            ecu: answer.source.unwrap_or(self.target),
        });
        Ok(self.connection.as_ref().expect("just set"))
    }

    fn wire_target(&self) -> u8 {
        match self.addressing {
            Addressing::Physical => self.target,
            Addressing::Functional => OBD_FUNCTIONAL_ADDRESS,
        }
    }

    fn read_frame(
        &mut self,
        service: u8,
        first_wait: Duration,
    ) -> Result<crate::frame::Frame, KwpError> {
        let mut buf = Vec::new();
        let first = self
            .line
            .read_byte(first_wait)?
            .ok_or(KwpError::NoResponse {
                service,
                waited: first_wait,
            })?;
        buf.push(first);
        loop {
            if let Some(n) = expected_len(&buf)
                && buf.len() >= n
            {
                break;
            }
            match self.line.read_byte(self.timing.p1_max)? {
                Some(b) => buf.push(b),
                None => {
                    return Err(KwpError::Truncated {
                        service,
                        got: buf.len(),
                        need: expected_len(&buf).unwrap_or(buf.len() + 1),
                    });
                }
            }
        }
        decode(&buf)
    }

    pub fn request(&mut self, data: &[u8]) -> Result<Vec<u8>, KwpError> {
        let Some(conn) = self.connection.clone() else {
            return Err(KwpError::NotConnected);
        };
        let service = data[0];
        self.log.push((data.to_vec(), Vec::new()));
        let mut busy_retries = 0;
        'retry: loop {
            if let Some(t) = self.last_activity {
                let gap = self.timing.p3_min.saturating_sub(t.elapsed());
                if !gap.is_zero() {
                    thread::sleep(gap);
                }
            }
            let addressing = Some((self.addressing, self.wire_target(), TESTER_ADDRESS));
            let frame = encode(data, addressing, conn.keys)?;
            for b in &frame {
                self.write_checked(*b)?;
                if !self.timing.p4_min.is_zero() {
                    thread::sleep(self.timing.p4_min);
                }
            }
            let started = Instant::now();
            let mut wait = self.timing.p2_max;
            loop {
                let answer = self.read_frame(service, wait);
                self.last_activity = Some(Instant::now());
                let answer = answer?;
                if let Some(entry) = self.log.last_mut() {
                    entry.1.push(answer.data.clone());
                }
                let d = &answer.data;
                if d.len() >= 3 && d[0] == NEGATIVE && d[1] == service {
                    match d[2] {
                        KWP_NRC_PENDING => {
                            self.pending_seen += 1;
                            if started.elapsed() >= self.timing.max_pending {
                                return Err(KwpError::PendingTooLong { service });
                            }
                            wait = self.timing.p2_star_max;
                            continue;
                        }
                        KWP_NRC_BUSY if busy_retries < 3 => {
                            busy_retries += 1;
                            continue 'retry;
                        }
                        code => {
                            return Err(KwpError::Negative {
                                ecu: answer.source.unwrap_or(self.target),
                                service,
                                code,
                            });
                        }
                    }
                }
                if d.first() == Some(&(service | 0x40)) {
                    return Ok(d[1..].to_vec());
                }
                return Err(KwpError::WrongReply {
                    service,
                    got: d.clone(),
                });
            }
        }
    }

    pub fn tester_present(&mut self) -> Result<(), KwpError> {
        self.request(&[SID_TESTER_PRESENT, 0x01]).map(|_| ())
    }

    pub fn needs_keep_alive(&self) -> bool {
        self.last_activity
            .is_some_and(|t| t.elapsed() + self.timing.p3_min >= self.timing.p3_max / 2)
    }

    pub fn read_ecu_identification(&mut self, option: u8) -> Result<Vec<u8>, KwpError> {
        let body = self.request(&[SID_READ_ECU_ID, option])?;
        self.echoed(SID_READ_ECU_ID, option, body)
    }

    pub fn read_local_identifier(&mut self, local_id: u8) -> Result<Vec<u8>, KwpError> {
        let body = self.request(&[SID_READ_LOCAL_ID, local_id])?;
        self.echoed(SID_READ_LOCAL_ID, local_id, body)
    }

    fn echoed(&self, service: u8, id: u8, body: Vec<u8>) -> Result<Vec<u8>, KwpError> {
        match body.split_first() {
            Some((&got, rest)) if got == id => Ok(rest.to_vec()),
            _ => Err(KwpError::WrongReply { service, got: body }),
        }
    }

    pub fn read_dtcs_by_status(&mut self, status: u8, group: u16) -> Result<Vec<KwpDtc>, KwpError> {
        let g = group.to_be_bytes();
        let body = self.request(&[SID_READ_DTC_BY_STATUS, status, g[0], g[1]])?;
        parse_dtcs_by_status(&body)
    }

    pub fn stop_communication(&mut self) -> Result<(), KwpError> {
        let r = self.request(&[SID_STOP_COMMUNICATION]).map(|_| ());
        self.connection = None;
        r
    }
}

pub fn parse_dtcs_by_status(body: &[u8]) -> Result<Vec<KwpDtc>, KwpError> {
    let Some((&count, rest)) = body.split_first() else {
        return Err(KwpError::Truncated {
            service: SID_READ_DTC_BY_STATUS,
            got: 0,
            need: 1,
        });
    };
    let need = usize::from(count) * 3;
    if rest.len() < need {
        return Err(KwpError::Truncated {
            service: SID_READ_DTC_BY_STATUS,
            got: rest.len(),
            need,
        });
    }
    Ok(rest[..need]
        .chunks(3)
        .map(|c| KwpDtc {
            code: obd::Dtc::from_bytes(c[0], c[1]),
            status: c[2],
        })
        .collect())
}
