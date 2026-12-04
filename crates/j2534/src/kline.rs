use std::thread;
use std::time::{Duration, Instant};

use kwp::{
    Addressing, KWP_NRC_BUSY, KWP_NRC_PENDING, KeyBytes, KwpError, KwpService, NEGATIVE,
    SID_START_COMMUNICATION, TESTER_ADDRESS, checksum, decode, encode,
};

use crate::api::{Channel, Device, Message};
use crate::error::J2534Error;
use crate::ffi;

pub const KLINE_BAUD: u32 = 10_400;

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
    pub protocol: u32,
    pub init: KlineInit,
    pub ecu: u8,
    pub init_address: u8,
    pub baud: u32,
    pub p2: Duration,
    pub p2_star: Duration,
    pub max_pending: Duration,
}

impl Default for KlineOptions {
    fn default() -> Self {
        KlineOptions {
            protocol: ffi::ISO14230,
            init: KlineInit::Fast,
            ecu: 0x10,
            init_address: 0x33,
            baud: KLINE_BAUD,
            p2: Duration::from_millis(50),
            p2_star: Duration::from_millis(5000),
            max_pending: Duration::from_secs(30),
        }
    }
}

fn adapter(e: J2534Error) -> KwpError {
    KwpError::Adapter(e.to_string())
}

fn wire(frame: Vec<u8>) -> Vec<u8> {
    let mut f = frame;
    f.pop();
    f
}

fn parse(data: &[u8]) -> Result<kwp::Frame, KwpError> {
    let mut with_sum = data.to_vec();
    with_sum.push(checksum(data));
    decode(&with_sum)
}

pub struct J2534Kwp {
    channel: Channel,
    options: KlineOptions,
    keys: KeyBytes,
    pending_seen: usize,
    log: Vec<(Vec<u8>, Vec<Vec<u8>>)>,
}

impl J2534Kwp {
    pub fn connect(device: &Device, options: KlineOptions) -> Result<Self, KwpError> {
        if options.protocol == ffi::ISO9141 && options.init == KlineInit::Fast {
            return Err(KwpError::Adapter(
                "an ISO 9141 channel wakes the ECU with the 5 baud init only; use --init 5baud or the ISO 14230 channel".into(),
            ));
        }
        let mut channel = device
            .connect(options.protocol, 0, options.baud)
            .map_err(adapter)?;
        let all = Message::new(options.protocol, 0, &[0]);
        channel
            .start_filter(ffi::PASS_FILTER, &all, &all, None)
            .map_err(adapter)?;
        let keys = match options.init {
            KlineInit::Fast => Self::fast(&mut channel, &options)?,
            KlineInit::FiveBaud => {
                let keys = channel
                    .five_baud_init(options.init_address)
                    .map_err(adapter)?;
                match keys.as_slice() {
                    [kb1, kb2] => KeyBytes {
                        kb1: kb1 & 0x7F,
                        kb2: *kb2,
                    },
                    other => {
                        return Err(KwpError::Adapter(format!(
                            "the 5 baud init gave {} key bytes, not 2",
                            other.len()
                        )));
                    }
                }
            }
        };
        Ok(J2534Kwp {
            channel,
            options,
            keys,
            pending_seen: 0,
            log: Vec::new(),
        })
    }

    fn fast(channel: &mut Channel, o: &KlineOptions) -> Result<KeyBytes, KwpError> {
        let start = KeyBytes {
            kb1: 0x8F,
            kb2: 0x8F,
        };
        let frame = encode(
            &[SID_START_COMMUNICATION],
            Some((Addressing::Physical, o.ecu, TESTER_ADDRESS)),
            start,
        )?;
        let answer = channel
            .fast_init(&Message::new(o.protocol, 0, &wire(frame)))
            .map_err(adapter)?;
        let f = parse(&answer.data)?;
        let d = &f.data;
        if d.first() == Some(&NEGATIVE) {
            return Err(KwpError::Negative {
                ecu: f.source.unwrap_or(o.ecu),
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

    pub fn keys(&self) -> KeyBytes {
        self.keys
    }

    pub fn init(&self) -> KlineInit {
        self.options.init
    }

    pub fn log(&self) -> &[(Vec<u8>, Vec<Vec<u8>>)] {
        &self.log
    }

    fn next_frame(&mut self, service: u8, wait: Duration) -> Result<kwp::Frame, KwpError> {
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(KwpError::NoResponse {
                    service,
                    waited: wait,
                });
            }
            let msgs = self.channel.read(1, left).map_err(adapter)?;
            for m in msgs {
                if m.is_indication() || m.data.is_empty() {
                    continue;
                }
                let f = parse(&m.data)?;
                if f.target.is_some_and(|t| t != TESTER_ADDRESS) {
                    continue;
                }
                return Ok(f);
            }
        }
    }
}

impl KwpService for J2534Kwp {
    fn request_write(&mut self, data: &[u8]) -> Result<Vec<u8>, KwpError> {
        let Some(&service) = data.first() else {
            return Err(KwpError::TooLong { length: 0 });
        };
        self.log.push((data.to_vec(), Vec::new()));
        let addressing = Some((Addressing::Physical, self.options.ecu, TESTER_ADDRESS));
        let frame = wire(encode(data, addressing, self.keys)?);
        let margin = Duration::from_millis(200);
        let mut busy = 0;
        'send: loop {
            self.channel
                .write(
                    &[Message::new(self.options.protocol, 0, &frame)],
                    Duration::from_millis(1000),
                )
                .map_err(adapter)?;
            let started = Instant::now();
            let mut wait = self.options.p2 + margin;
            loop {
                let f = self.next_frame(service, wait)?;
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
            "KWP2000 to ECU {:02X} after {} on the {} channel of J2534 {} at {} baud",
            self.options.ecu,
            self.options.init,
            ffi::protocol_name(self.options.protocol),
            self.channel.device().name(),
            self.options.baud
        )
    }
}
