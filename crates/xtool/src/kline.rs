use std::thread;
use std::time::{Duration, Instant};

use kwp::{
    Addressing, KLINE_BAUD, KWP_NRC_BUSY, KWP_NRC_PENDING, KeyBytes, KwpError, KwpService,
    NEGATIVE, SID_START_COMMUNICATION, TESTER_ADDRESS, decode, encode,
};

use crate::can::SharedVci;
use crate::command::{
    CommTimes, Command, PROTOCOL_ISO9141, PROTOCOL_KWP2000, SEND_CONTROL, SETUP_DONE, parse_batch,
};
use crate::frame::hex;
use crate::vci::XtoolError;

pub const FAST_INIT_FLAG: u8 = 0x01;
pub const FIVE_BAUD_TIMEOUT: Duration = Duration::from_millis(6000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KlineInit {
    Fast,
    FiveBaud,
}

impl std::fmt::Display for KlineInit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            KlineInit::Fast => "fast init",
            KlineInit::FiveBaud => "5 baud init",
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct KlineOptions {
    pub init: KlineInit,
    pub ecu: u8,
    pub init_address: u8,
    pub baud: u32,
    pub times: CommTimes,
    pub p2: Duration,
    pub p2_star: Duration,
    pub max_pending: Duration,
}

impl Default for KlineOptions {
    fn default() -> Self {
        KlineOptions {
            init: KlineInit::Fast,
            ecu: 0x10,
            init_address: 0x33,
            baud: KLINE_BAUD,
            times: CommTimes {
                t1: 20,
                t2: 50,
                t3: 55,
                t4: 5,
            },
            p2: Duration::from_millis(50),
            p2_star: Duration::from_millis(5000),
            max_pending: Duration::from_secs(30),
        }
    }
}

fn adapter(e: XtoolError) -> KwpError {
    KwpError::Adapter(e.to_string())
}

pub struct XtoolKwp {
    vci: SharedVci,
    options: KlineOptions,
    keys: KeyBytes,
    pending_seen: usize,
    log: Vec<(Vec<u8>, Vec<Vec<u8>>)>,
    early: Vec<kwp::Frame>,
}

impl XtoolKwp {
    fn lock(&self) -> std::sync::MutexGuard<'_, crate::Vci<Box<dyn link::Link>>> {
        self.vci.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn connect(vci: SharedVci, options: KlineOptions) -> Result<Self, KwpError> {
        let (protocol, flag) = match options.init {
            KlineInit::Fast => (PROTOCOL_KWP2000, FAST_INIT_FLAG),
            KlineInit::FiveBaud => (PROTOCOL_ISO9141, 0),
        };
        let setup = [
            Command::SelectProtocol { protocol, flag },
            Command::SerialSpeed {
                baud: options.baud,
                parity: 0,
                format: 0,
            },
            Command::Timing(options.times),
            Command::KlinePin(1),
        ];
        let items = vci
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .run_each(&setup)
            .map_err(adapter)?;
        for (c, item) in setup.iter().zip(&items) {
            if item.first().is_some_and(|s| *s != SETUP_DONE) {
                return Err(KwpError::Adapter(format!(
                    "{c}: the VCI answered {}, not {SETUP_DONE:02X}",
                    hex(item)
                )));
            }
        }
        let mut me = XtoolKwp {
            vci,
            options,
            keys: KeyBytes {
                kb1: 0x8F,
                kb2: 0x8F,
            },
            pending_seen: 0,
            log: Vec::new(),
            early: Vec::new(),
        };
        me.keys = match options.init {
            KlineInit::Fast => me.fast()?,
            KlineInit::FiveBaud => me.five_baud()?,
        };
        Ok(me)
    }

    fn five_baud(&mut self) -> Result<KeyBytes, KwpError> {
        let command = Command::FiveBaudInit {
            address: self.options.init_address,
            timeout_ms: FIVE_BAUD_TIMEOUT.as_millis() as u32,
        };
        let items = self
            .lock()
            .run_within(std::slice::from_ref(&command), FIVE_BAUD_TIMEOUT)
            .map_err(adapter)?;
        let item = items.first().cloned().unwrap_or_default();
        let keys = match item.as_slice() {
            [0x55, kb1, kb2, ..] | [kb1, kb2] => KeyBytes {
                kb1: kb1 & 0x7F,
                kb2: *kb2,
            },
            [] => {
                return Err(KwpError::InitTimeout {
                    stage: "5 baud init through the XTOOL VCI",
                    waited: FIVE_BAUD_TIMEOUT,
                });
            }
            other => {
                return Err(KwpError::Adapter(format!(
                    "{command}: the VCI answered {}, not the sync byte 55 and two key bytes",
                    hex(other)
                )));
            }
        };
        Ok(keys)
    }

    fn fast(&mut self) -> Result<KeyBytes, KwpError> {
        let start = KeyBytes {
            kb1: 0x8F,
            kb2: 0x8F,
        };
        let frame = encode(
            &[SID_START_COMMUNICATION],
            Some((Addressing::Physical, self.options.ecu, TESTER_ADDRESS)),
            start,
        )?;
        let wait = self.options.p2 + Duration::from_millis(200);
        let answers = self.send(&frame, wait)?;
        let Some(f) = answers.into_iter().next() else {
            return Err(KwpError::InitTimeout {
                stage: "fast init through the XTOOL VCI",
                waited: wait,
            });
        };
        let d = &f.data;
        if d.first() == Some(&NEGATIVE) {
            return Err(KwpError::Negative {
                ecu: f.source.unwrap_or(self.options.ecu),
                service: SID_START_COMMUNICATION,
                code: d.get(2).copied().unwrap_or(0),
            });
        }
        if d.len() < 3 || d[0] != SID_START_COMMUNICATION | 0x40 {
            return Err(KwpError::WrongReply {
                service: SID_START_COMMUNICATION,
                got: d.clone(),
            });
        }
        Ok(KeyBytes {
            kb1: d[1] & 0x7F,
            kb2: d[2],
        })
    }

    fn parse_items(items: Vec<Vec<u8>>) -> Result<Vec<kwp::Frame>, KwpError> {
        items
            .iter()
            .map(|i| decode(i))
            .filter(|f| {
                f.as_ref()
                    .map(|f| f.target.is_none_or(|t| t == TESTER_ADDRESS))
                    .unwrap_or(true)
            })
            .collect()
    }

    fn send(&mut self, frame: &[u8], wait: Duration) -> Result<Vec<kwp::Frame>, KwpError> {
        let command = Command::SendFrame {
            frame: frame.to_vec(),
            control: SEND_CONTROL,
        };
        let items = self
            .lock()
            .run_within(&[command], wait.max(Duration::from_millis(500)))
            .map_err(adapter)?;
        Self::parse_items(items)
    }

    fn more(&mut self, wait: Duration) -> Result<Vec<kwp::Frame>, KwpError> {
        let got = self.lock().receive(wait).map_err(adapter)?;
        match got {
            Some(f) => {
                let items = parse_batch(&f.payload).map_err(KwpError::Adapter)?;
                Self::parse_items(items)
            }
            None => Ok(Vec::new()),
        }
    }

    pub fn keys(&self) -> KeyBytes {
        self.keys
    }

    pub fn init(&self) -> KlineInit {
        self.options.init
    }

    pub fn log(&self) -> &[(Vec<u8>, Vec<Vec<u8>>)] {
        &self.log
    }

    pub fn vci(&self) -> &SharedVci {
        &self.vci
    }
}

impl KwpService for XtoolKwp {
    fn request_write(&mut self, data: &[u8]) -> Result<Vec<u8>, KwpError> {
        let Some(&service) = data.first() else {
            return Err(KwpError::TooLong { length: 0 });
        };
        self.log.push((data.to_vec(), Vec::new()));
        let addressing = Some((Addressing::Physical, self.options.ecu, TESTER_ADDRESS));
        let frame = encode(data, addressing, self.keys)?;
        let margin = Duration::from_millis(200);
        let mut busy = 0;
        'send: loop {
            let mut queue = std::mem::take(&mut self.early);
            queue.extend(self.send(&frame, self.options.p2 + margin)?);
            let started = Instant::now();
            let mut wait = self.options.p2 + margin;
            loop {
                if queue.is_empty() {
                    let deadline = Instant::now() + wait;
                    while queue.is_empty() {
                        let left = deadline.saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            return Err(KwpError::NoResponse {
                                service,
                                waited: wait,
                            });
                        }
                        queue = self.more(left)?;
                    }
                }
                let f = queue.remove(0);
                if let Some(entry) = self.log.last_mut() {
                    entry.1.push(f.data.clone());
                }
                let d = &f.data;
                if d.len() >= 3 && d[0] == NEGATIVE && d[1] == service {
                    match d[2] {
                        KWP_NRC_PENDING => {
                            self.pending_seen += 1;
                            if started.elapsed() >= self.options.max_pending {
                                return Err(KwpError::PendingTooLong { service });
                            }
                            wait = self.options.p2_star;
                            continue;
                        }
                        KWP_NRC_BUSY if busy < 3 => {
                            busy += 1;
                            thread::sleep(Duration::from_millis(60));
                            continue 'send;
                        }
                        code => {
                            return Err(KwpError::Negative {
                                ecu: f.source.unwrap_or(self.options.ecu),
                                service,
                                code,
                            });
                        }
                    }
                }
                if d.first() == Some(&(service | 0x40)) {
                    self.early = queue;
                    return Ok(d[1..].to_vec());
                }
                return Err(KwpError::WrongReply {
                    service,
                    got: d.clone(),
                });
            }
        }
    }

    fn ecu(&self) -> u8 {
        self.options.ecu
    }

    fn pending_seen(&self) -> usize {
        self.pending_seen
    }

    fn describe(&self) -> String {
        format!(
            "KWP2000 to ECU {:02X} after {} on {} at {} baud",
            self.options.ecu,
            self.options.init,
            self.lock().describe(),
            self.options.baud
        )
    }
}
