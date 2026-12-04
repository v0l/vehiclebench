use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kwp::{
    Addressing, KLINE_BAUD, KLine, KeyBytes, KwpError, OBD_FUNCTIONAL_ADDRESS, TESTER_ADDRESS,
    decode, encode, expected_len,
};
use obd::Dtc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitSupport {
    Both,
    FiveBaudOnly,
    FastOnly,
}

#[derive(Clone, Debug)]
pub struct KlineEcu {
    pub address: u8,
    pub keys: KeyBytes,
    pub init: InitSupport,
    pub p3_min: Duration,
    pub p3_max: Duration,
    pub w5_min: Duration,
    pub ecu_id: BTreeMap<u8, Vec<u8>>,
    pub local_ids: BTreeMap<u8, Vec<u8>>,
    pub slow_local_ids: BTreeMap<u8, u8>,
    pub dtcs: Vec<(Dtc, u8)>,
    pub busy_once: bool,
    pub drop_inverted_address: bool,
    pub corrupt_checksum: bool,
    pub requests: Vec<Vec<u8>>,
    pub ignored: Vec<String>,
}

pub const SIM_KLINE_ADDRESS: u8 = 0x10;
pub const SIM_KLINE_VIN: &str = "SIMKLINE000000001";

impl Default for KlineEcu {
    fn default() -> Self {
        KlineEcu {
            address: SIM_KLINE_ADDRESS,
            keys: KeyBytes {
                kb1: 0x6B,
                kb2: 0x8F,
            },
            init: InitSupport::Both,
            p3_min: Duration::from_millis(55),
            p3_max: Duration::from_millis(5000),
            w5_min: Duration::from_millis(300),
            ecu_id: BTreeMap::from([
                (0x90, SIM_KLINE_VIN.as_bytes().to_vec()),
                (0x91, b"SIM-HW-01".to_vec()),
                (0x94, b"SIM-SW-0.1".to_vec()),
            ]),
            local_ids: BTreeMap::from([(0x01, vec![0x1A, 0xF8, 0x32]), (0x02, vec![0x82])]),
            slow_local_ids: BTreeMap::from([(0x02, 1)]),
            dtcs: vec![
                (Dtc(0x0133), 0xE0),
                (Dtc(0x0420), 0x20),
                (Dtc(0x0300), 0x60),
            ],
            busy_once: false,
            drop_inverted_address: false,
            corrupt_checksum: false,
            requests: Vec::new(),
            ignored: Vec::new(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    Idle,
    AwaitInvertedKb2,
    Connected,
}

pub struct SimKLine {
    ecu: Arc<Mutex<KlineEcu>>,
    state: State,
    baud: u32,
    rx: VecDeque<u8>,
    frame: Vec<u8>,
    woken: bool,
    last_bus: Instant,
    last_response: Option<Instant>,
    echo: bool,
    init_address: u8,
}

impl SimKLine {
    pub fn new(ecu: KlineEcu) -> (Self, Arc<Mutex<KlineEcu>>) {
        let shared = Arc::new(Mutex::new(ecu));
        (Self::attach(shared.clone()), shared)
    }

    pub fn attach(ecu: Arc<Mutex<KlineEcu>>) -> Self {
        SimKLine {
            ecu,
            state: State::Idle,
            baud: KLINE_BAUD,
            rx: VecDeque::new(),
            frame: Vec::new(),
            woken: false,
            last_bus: Instant::now(),
            last_response: None,
            echo: true,
            init_address: SIM_KLINE_ADDRESS,
        }
    }

    pub fn without_echo(mut self) -> Self {
        self.echo = false;
        self
    }

    pub fn with_idle_bus(mut self) -> Self {
        let idle = self.ecu().w5_min;
        if let Some(t) = Instant::now().checked_sub(idle) {
            self.last_bus = t;
        }
        self
    }

    fn ecu(&self) -> std::sync::MutexGuard<'_, KlineEcu> {
        self.ecu.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ignore(&self, why: String) {
        self.ecu().ignored.push(why);
    }

    fn idle_long_enough(&self) -> bool {
        let w5 = self.ecu().w5_min;
        self.last_bus.elapsed() >= w5
    }

    fn timed_out(&mut self) {
        if self.state == State::Connected
            && let Some(t) = self.last_response
            && t.elapsed() > self.ecu().p3_max
        {
            self.state = State::Idle;
            self.ignore("P3 max passed with no request, connection dropped".into());
        }
    }

    fn respond(&mut self, data: &[u8]) {
        let (address, keys, corrupt) = {
            let e = self.ecu();
            (e.address, e.keys, e.corrupt_checksum)
        };
        let mut keys_for_reply = keys;
        if data.first() == Some(&0xC1) {
            keys_for_reply = KeyBytes {
                kb1: 0x8F,
                kb2: 0x8F,
            };
        }
        let Ok(mut frame) = encode(
            data,
            Some((Addressing::Physical, TESTER_ADDRESS, address)),
            keys_for_reply,
        ) else {
            return;
        };
        if corrupt && let Some(last) = frame.last_mut() {
            *last = last.wrapping_add(1);
        }
        self.rx.extend(frame);
        self.last_response = Some(Instant::now());
        self.last_bus = Instant::now();
    }

    fn handle_frame(&mut self) {
        let bytes = std::mem::take(&mut self.frame);
        let frame = match decode(&bytes) {
            Ok(f) => f,
            Err(e) => {
                self.ignore(format!("bad frame {bytes:02X?}: {e}"));
                return;
            }
        };
        let address = self.ecu().address;
        let to_us = match frame.target {
            Some(t) => t == address || t == OBD_FUNCTIONAL_ADDRESS,
            None => true,
        };
        if !to_us {
            return;
        }
        let Some(&service) = frame.data.first() else {
            return;
        };
        if service == 0x81 {
            if !self.woken {
                self.ignore("start communication without a wake up pattern".into());
                return;
            }
            self.woken = false;
            if self.ecu().init == InitSupport::FiveBaudOnly {
                return;
            }
            let keys = self.ecu().keys;
            self.state = State::Connected;
            self.respond(&[0xC1, keys.kb1 | 0x80, keys.kb2]);
            return;
        }
        if self.state != State::Connected {
            self.ignore(format!("request {:02X?} before init", frame.data));
            return;
        }
        if let Some(t) = self.last_response {
            let p3 = self.ecu().p3_min;
            if t.elapsed() < p3 {
                self.ignore(format!(
                    "request {:02X?} {} ms after the last answer, P3 min is {} ms",
                    frame.data,
                    t.elapsed().as_millis(),
                    p3.as_millis()
                ));
                return;
            }
        }
        self.ecu().requests.push(frame.data.clone());
        let answers = self.answer(&frame.data);
        for a in answers {
            self.respond(&a);
        }
    }

    fn answer(&mut self, req: &[u8]) -> Vec<Vec<u8>> {
        let service = req[0];
        let neg = |code: u8| vec![vec![0x7F, service, code]];
        let mut e = self.ecu();
        if e.busy_once {
            e.busy_once = false;
            return neg(0x21);
        }
        match (service, &req[1..]) {
            (0x3E, [] | [0x01]) => vec![vec![0x7E]],
            (0x3E, [0x02]) => Vec::new(),
            (0x82, []) => {
                drop(e);
                self.state = State::Idle;
                vec![vec![0xC2]]
            }
            (0x1A, [option]) => match e.ecu_id.get(option) {
                Some(v) => {
                    let mut out = vec![0x5A, *option];
                    out.extend_from_slice(v);
                    vec![out]
                }
                None => neg(0x31),
            },
            (0x21, [id]) => match e.local_ids.get(id).cloned() {
                Some(v) => {
                    let pending = e.slow_local_ids.get(id).copied().unwrap_or(0);
                    let mut all: Vec<Vec<u8>> =
                        (0..pending).map(|_| vec![0x7F, 0x21, 0x78]).collect();
                    let mut out = vec![0x61, *id];
                    out.extend(v);
                    all.push(out);
                    all
                }
                None => neg(0x31),
            },
            (0x18, [status, hi, lo]) => {
                let group = u16::from_be_bytes([*hi, *lo]);
                if group != 0xFF00 && group != 0x0000 {
                    return neg(0x31);
                }
                let matching: Vec<&(Dtc, u8)> = e
                    .dtcs
                    .iter()
                    .filter(|(_, s)| *status == 0x00 || s & status != 0)
                    .collect();
                let mut out = vec![0x58, matching.len() as u8];
                for (d, s) in matching {
                    out.extend_from_slice(&d.to_bytes());
                    out.push(*s);
                }
                vec![out]
            }
            (0x14, _) => neg(0x22),
            (0x10 | 0x11 | 0x27 | 0x2E | 0x30 | 0x31 | 0x3B, _) => neg(0x11),
            (_, _) if [0x3E, 0x1A, 0x21, 0x18].contains(&service) => neg(0x12),
            _ => neg(0x11),
        }
    }
}

impl KLine for SimKLine {
    fn set_baud(&mut self, baud: u32) -> Result<(), KwpError> {
        self.baud = baud;
        Ok(())
    }

    fn write_byte(&mut self, byte: u8) -> Result<(), KwpError> {
        if self.baud != KLINE_BAUD {
            return Err(KwpError::Line(format!(
                "the simulated ECU talks at {KLINE_BAUD} baud, the cable is at {}",
                self.baud
            )));
        }
        self.timed_out();
        if self.echo {
            self.rx.push_back(byte);
        }
        self.last_bus = Instant::now();
        if self.state == State::AwaitInvertedKb2 {
            let (keys, drop) = {
                let e = self.ecu();
                (e.keys, e.drop_inverted_address)
            };
            if byte == !keys.kb2 {
                self.state = State::Connected;
                self.last_response = Some(Instant::now());
                if !drop {
                    self.rx.push_back(!self.init_address);
                }
            } else {
                self.state = State::Idle;
                self.ignore(format!(
                    "expected inverted key byte 2 {:02X}, got {byte:02X}",
                    !keys.kb2
                ));
            }
            return Ok(());
        }
        self.frame.push(byte);
        if let Some(n) = expected_len(&self.frame)
            && self.frame.len() >= n
        {
            self.handle_frame();
        }
        Ok(())
    }

    fn read_byte(&mut self, _timeout: Duration) -> Result<Option<u8>, KwpError> {
        Ok(self.rx.pop_front())
    }

    fn send_5baud(&mut self, address: u8) -> Result<(), KwpError> {
        let (ours, support, keys) = {
            let e = self.ecu();
            (e.address, e.init, e.keys)
        };
        if !self.idle_long_enough() {
            self.ignore("5 baud address sent before the bus was idle for W5".into());
            self.last_bus = Instant::now();
            return Ok(());
        }
        self.last_bus = Instant::now();
        self.state = State::Idle;
        self.frame.clear();
        if (address != ours && address != OBD_FUNCTIONAL_ADDRESS)
            || support == InitSupport::FastOnly
        {
            return Ok(());
        }
        self.init_address = address;
        self.rx
            .extend([0x55, keys.kb1 | parity_bit(keys.kb1), keys.kb2]);
        self.state = State::AwaitInvertedKb2;
        Ok(())
    }

    fn wake_up(&mut self, low: Duration, total: Duration) -> Result<(), KwpError> {
        self.frame.clear();
        let idle = self.idle_long_enough();
        self.last_bus = Instant::now();
        if !idle {
            self.ignore("wake up pattern before the bus was idle for W5".into());
            return Ok(());
        }
        let ok_low = (Duration::from_millis(24)..=Duration::from_millis(26)).contains(&low);
        let ok_total = (Duration::from_millis(49)..=Duration::from_millis(51)).contains(&total);
        if !ok_low || !ok_total {
            self.ignore(format!(
                "wake up pattern {} ms low, {} ms total is outside 25 and 50 ms",
                low.as_millis(),
                total.as_millis()
            ));
            return Ok(());
        }
        self.state = State::Idle;
        self.woken = true;
        Ok(())
    }

    fn flush_input(&mut self) -> Result<(), KwpError> {
        self.rx.clear();
        Ok(())
    }

    fn echoes(&self) -> bool {
        self.echo
    }

    fn describe(&self) -> String {
        format!("simulated K-line ECU {:02X}", self.ecu().address)
    }
}

fn parity_bit(b: u8) -> u8 {
    if (b & 0x7F).count_ones().is_multiple_of(2) {
        0x80
    } else {
        0
    }
}
