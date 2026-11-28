use isotp::{CanFrame, CanId, FlowControl, FlowStatus, Pci, parse_pci, segment, st_min_duration};

use crate::net::Cx;
use crate::wire::{MS, Nanos};

#[derive(Clone, Debug, PartialEq)]
pub struct TpConfig {
    pub tx: CanId,
    pub rx: CanId,
    pub block_size: u8,
    pub st_min: u8,
    pub n_as: Nanos,
    pub n_bs: Nanos,
    pub n_cr: Nanos,
    pub max_wait: u32,
    pub padding: Option<u8>,
    pub fc_waits: u32,
    pub fc_wait_gap: Nanos,
    pub drop_flow_control: bool,
}

impl TpConfig {
    pub fn new(tx: CanId, rx: CanId) -> Self {
        TpConfig {
            tx,
            rx,
            block_size: 0,
            st_min: 0,
            n_as: 1000 * MS,
            n_bs: 1000 * MS,
            n_cr: 1000 * MS,
            max_wait: 10,
            padding: Some(0xAA),
            fc_waits: 0,
            fc_wait_gap: 20 * MS,
            drop_flow_control: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpError {
    As,
    Bs,
    Cr,
    WrongSequence { expected: u8, got: u8 },
    TooManyWaits(u32),
    Overflow,
}

impl std::fmt::Display for TpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TpError::As => f.write_str("N_As timeout: the frame did not get onto the bus"),
            TpError::Bs => f.write_str("N_Bs timeout: no flow control came"),
            TpError::Cr => f.write_str("N_Cr timeout: the next consecutive frame did not come"),
            TpError::WrongSequence { expected, got } => {
                write!(
                    f,
                    "wrong sequence number: expected {expected:X}, got {got:X}"
                )
            }
            TpError::TooManyWaits(n) => write!(f, "{n} flow control WAIT frames, over the limit"),
            TpError::Overflow => f.write_str("flow control overflow"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TpEvent {
    Message { from: CanId, payload: Vec<u8> },
    Sent,
    Error(TpError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timer {
    As,
    Bs,
    Cr,
    NextCf,
    FcWait,
}

impl Timer {
    fn code(self) -> u64 {
        match self {
            Timer::As => 1,
            Timer::Bs => 2,
            Timer::Cr => 3,
            Timer::NextCf => 4,
            Timer::FcWait => 5,
        }
    }

    fn from_code(c: u64) -> Option<Timer> {
        Some(match c {
            1 => Timer::As,
            2 => Timer::Bs,
            3 => Timer::Cr,
            4 => Timer::NextCf,
            5 => Timer::FcWait,
            _ => return None,
        })
    }
}

#[derive(Debug, Default)]
struct Tx {
    frames: Vec<Vec<u8>>,
    next: usize,
    in_flight: Option<usize>,
    block_left: u32,
    gap: Nanos,
    waits: u32,
    waiting_fc: bool,
}

#[derive(Debug)]
struct Rx {
    from: CanId,
    length: usize,
    data: Vec<u8>,
    next: u8,
    in_block: u8,
    waits_left: u32,
}

pub struct Tp {
    pub cfg: TpConfig,
    pub bus: usize,
    tag: u64,
    round: [u64; 6],
    tx: Option<Tx>,
    rx: Option<Rx>,
    pub listen: Vec<CanId>,
    pub corrupt_next_sequence: bool,
}

impl Tp {
    pub fn new(cfg: TpConfig, bus: usize, tag: u8) -> Self {
        Tp {
            cfg,
            bus,
            tag: u64::from(tag),
            round: [0; 6],
            tx: None,
            rx: None,
            listen: Vec::new(),
            corrupt_next_sequence: false,
        }
    }

    pub fn owns(&self, token: u64) -> bool {
        token >> 56 == 0x70 | self.tag && Timer::from_code((token >> 48) & 0xFF).is_some()
    }

    fn arm(&mut self, cx: &mut Cx, t: Timer, at: Nanos) {
        let i = t.code() as usize;
        self.round[i] += 1;
        let token =
            ((0x70 | self.tag) << 56) | (t.code() << 48) | (self.round[i] & 0xFFFF_FFFF_FFFF);
        cx.timer(at, token);
    }

    fn disarm(&mut self, t: Timer) {
        self.round[t.code() as usize] += 1;
    }

    pub fn busy(&self) -> bool {
        self.tx.is_some()
    }

    pub fn receiving(&self) -> bool {
        self.rx.is_some()
    }

    fn put(&mut self, cx: &mut Cx, data: &[u8]) {
        let frame = CanFrame::new(self.cfg.tx, data);
        cx.send(self.bus, frame);
        let at = cx.now + self.cfg.n_as;
        self.arm(cx, Timer::As, at);
    }

    pub fn send(&mut self, cx: &mut Cx, payload: &[u8]) -> Result<(), TpError> {
        let frames = segment(payload, self.cfg.padding).map_err(|_| TpError::Overflow)?;
        self.tx = Some(Tx {
            frames,
            next: 1,
            in_flight: Some(0),
            ..Tx::default()
        });
        let first = self.tx.as_ref().expect("set").frames[0].clone();
        self.put(cx, &first);
        Ok(())
    }

    pub fn send_raw(&mut self, cx: &mut Cx, data: &[u8]) {
        cx.send(self.bus, CanFrame::new(self.cfg.tx, data));
    }

    pub fn abort(&mut self, cx: &mut Cx) {
        if self.tx.take().is_some() {
            cx.unqueue(self.bus, self.cfg.tx);
        }
        for t in [Timer::As, Timer::Bs, Timer::NextCf] {
            self.disarm(t);
        }
    }

    pub fn sent(&mut self, cx: &mut Cx, frame: &CanFrame) -> Option<TpEvent> {
        if frame.id != self.cfg.tx {
            return None;
        }
        if frame.data.first().is_some_and(|p| p >> 4 == 3) {
            if self.rx.is_some() {
                let at = cx.now + self.cfg.n_cr;
                self.arm(cx, Timer::Cr, at);
            }
            return None;
        }
        let tx = self.tx.as_mut()?;
        tx.in_flight?;
        tx.in_flight = None;
        self.disarm(Timer::As);
        let tx = self.tx.as_mut().expect("checked");
        if tx.next >= tx.frames.len() {
            self.tx = None;
            return Some(TpEvent::Sent);
        }
        if tx.next == 1 {
            tx.waiting_fc = true;
            let at = cx.now + self.cfg.n_bs;
            self.arm(cx, Timer::Bs, at);
            return None;
        }
        if tx.block_left == 1 {
            tx.waiting_fc = true;
            let at = cx.now + self.cfg.n_bs;
            self.arm(cx, Timer::Bs, at);
            return None;
        }
        tx.block_left = tx.block_left.saturating_sub(1);
        let at = cx.now + tx.gap;
        self.arm(cx, Timer::NextCf, at);
        None
    }

    fn next_cf(&mut self, cx: &mut Cx) {
        let Some(tx) = self.tx.as_mut() else { return };
        let i = tx.next;
        tx.next += 1;
        tx.in_flight = Some(i);
        let mut data = tx.frames[i].clone();
        if std::mem::take(&mut self.corrupt_next_sequence) || cx.sequence_fault(self.bus) {
            data[0] = 0x20 | ((data[0].wrapping_add(1)) & 0x0F);
        }
        self.put(cx, &data);
    }

    fn flow(&mut self, cx: &mut Cx, fc: FlowControl) -> Option<TpEvent> {
        let tx = self.tx.as_mut()?;
        if !tx.waiting_fc {
            return None;
        }
        match fc.status {
            FlowStatus::ContinueToSend => {
                tx.waiting_fc = false;
                tx.waits = 0;
                tx.block_left = u32::from(fc.block_size);
                tx.gap = st_min_duration(fc.st_min).as_nanos() as Nanos;
                self.disarm(Timer::Bs);
                self.next_cf(cx);
                None
            }
            FlowStatus::Wait => {
                tx.waits += 1;
                if tx.waits > self.cfg.max_wait {
                    let n = tx.waits;
                    self.abort(cx);
                    return Some(TpEvent::Error(TpError::TooManyWaits(n)));
                }
                let at = cx.now + self.cfg.n_bs;
                self.arm(cx, Timer::Bs, at);
                None
            }
            FlowStatus::Overflow => {
                self.abort(cx);
                Some(TpEvent::Error(TpError::Overflow))
            }
        }
    }

    fn accepts(&self, id: CanId) -> bool {
        id == self.cfg.rx || self.listen.contains(&id)
    }

    fn send_fc(&mut self, cx: &mut Cx, status: FlowStatus) {
        let fc = FlowControl {
            status,
            block_size: self.cfg.block_size,
            st_min: self.cfg.st_min,
        }
        .encode(self.cfg.padding);
        self.send_raw(cx, &fc);
    }

    fn fc_after_first(&mut self, cx: &mut Cx) {
        if self.cfg.drop_flow_control {
            return;
        }
        let waits = self.rx.as_ref().map_or(0, |r| r.waits_left);
        if waits > 0 {
            self.send_fc(cx, FlowStatus::Wait);
            let at = cx.now + self.cfg.fc_wait_gap;
            self.arm(cx, Timer::FcWait, at);
        } else {
            self.send_fc(cx, FlowStatus::ContinueToSend);
        }
    }

    pub fn frame(&mut self, cx: &mut Cx, frame: &CanFrame) -> Option<TpEvent> {
        if !self.accepts(frame.id) {
            return None;
        }
        let pci = parse_pci(&frame.data).ok()?;
        match pci {
            Pci::Flow(fc) if frame.id == self.cfg.rx => self.flow(cx, fc),
            Pci::Flow(_) => None,
            Pci::Single(payload) => {
                self.rx = None;
                self.disarm(Timer::Cr);
                Some(TpEvent::Message {
                    from: frame.id,
                    payload: payload.to_vec(),
                })
            }
            Pci::First { length, data } => {
                if frame.id != self.cfg.rx {
                    return None;
                }
                let take = data.len().min(length);
                self.rx = Some(Rx {
                    from: frame.id,
                    length,
                    data: data[..take].to_vec(),
                    next: 1,
                    in_block: 0,
                    waits_left: self.cfg.fc_waits,
                });
                self.fc_after_first(cx);
                None
            }
            Pci::Consecutive { sequence, data } => {
                let rx = self.rx.as_mut()?;
                if rx.from != frame.id {
                    return None;
                }
                if sequence != rx.next {
                    let expected = rx.next;
                    self.rx = None;
                    self.disarm(Timer::Cr);
                    return Some(TpEvent::Error(TpError::WrongSequence {
                        expected,
                        got: sequence,
                    }));
                }
                let want = rx.length - rx.data.len();
                rx.data.extend_from_slice(&data[..data.len().min(want)]);
                rx.next = (rx.next + 1) & 0x0F;
                if rx.data.len() >= rx.length {
                    let done = self.rx.take().expect("checked");
                    self.disarm(Timer::Cr);
                    return Some(TpEvent::Message {
                        from: done.from,
                        payload: done.data,
                    });
                }
                rx.in_block = rx.in_block.wrapping_add(1);
                let bs = self.cfg.block_size;
                if bs != 0 && rx.in_block == bs {
                    rx.in_block = 0;
                    self.send_fc(cx, FlowStatus::ContinueToSend);
                }
                let at = cx.now + self.cfg.n_cr;
                self.arm(cx, Timer::Cr, at);
                None
            }
        }
    }

    pub fn timer(&mut self, cx: &mut Cx, token: u64) -> Option<TpEvent> {
        if !self.owns(token) {
            return None;
        }
        let t = Timer::from_code((token >> 48) & 0xFF)?;
        if self.round[t.code() as usize] & 0xFFFF_FFFF_FFFF != token & 0xFFFF_FFFF_FFFF {
            return None;
        }
        match t {
            Timer::As => {
                self.abort(cx);
                Some(TpEvent::Error(TpError::As))
            }
            Timer::Bs => {
                self.abort(cx);
                Some(TpEvent::Error(TpError::Bs))
            }
            Timer::Cr => {
                self.rx = None;
                Some(TpEvent::Error(TpError::Cr))
            }
            Timer::NextCf => {
                self.next_cf(cx);
                None
            }
            Timer::FcWait => {
                if let Some(rx) = self.rx.as_mut() {
                    rx.waits_left -= 1;
                }
                self.fc_after_first(cx);
                None
            }
        }
    }
}
