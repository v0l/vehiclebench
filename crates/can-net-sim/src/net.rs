use std::any::Any;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use isotp::{CanFrame, CanId};

use crate::config::{BusConfig, ErrorConfig, parse_id};
use crate::rng::Rng;
use crate::wire::{
    INTERFRAME_BITS, Nanos, RECOVERY_SEQUENCE_BITS, RECOVERY_SEQUENCES, SUSPEND_BITS,
    arbitration_key, bits_to_nanos, frame_bits,
};

pub type NodeId = usize;

pub trait Node: Send + 'static {
    fn name(&self) -> String;
    fn start(&mut self, _cx: &mut Cx) {}
    fn frame(&mut self, cx: &mut Cx, bus: usize, frame: &CanFrame);
    fn sent(&mut self, _cx: &mut Cx, _bus: usize, _frame: &CanFrame) {}
    fn timer(&mut self, _cx: &mut Cx, _token: u64) {}
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

enum Action {
    Send {
        bus: usize,
        frame: CanFrame,
        at: Nanos,
    },
    Unqueue {
        bus: usize,
        id: CanId,
    },
    Timer {
        at: Nanos,
        token: u64,
    },
}

pub struct Cx<'a> {
    pub now: Nanos,
    pub node: NodeId,
    pub started: Nanos,
    actions: Vec<Action>,
    buses: &'a mut [Bus],
}

impl Cx<'_> {
    pub fn send(&mut self, bus: usize, frame: CanFrame) {
        let at = self.now;
        self.send_at(bus, frame, at);
    }

    pub fn send_at(&mut self, bus: usize, frame: CanFrame, at: Nanos) {
        self.actions.push(Action::Send { bus, frame, at });
    }

    pub fn unqueue(&mut self, bus: usize, id: CanId) {
        self.actions.push(Action::Unqueue { bus, id });
    }

    pub fn timer(&mut self, at: Nanos, token: u64) {
        self.actions.push(Action::Timer { at, token });
    }

    pub fn sequence_fault(&mut self, bus: usize) -> bool {
        let b = &mut self.buses[bus];
        let rate = b.errors.sequence_rate;
        rate > 0.0 && b.rng.chance(rate)
    }

    pub fn bitrate(&self, bus: usize) -> u32 {
        self.buses[bus].bitrate
    }

    pub fn on_wire(&self, bus: usize, id: CanId) -> bool {
        let b = &self.buses[bus];
        b.wire.as_ref().is_some_and(|w| {
            b.controllers[w.ctrl].node == self.node
                && b.controllers[w.ctrl].queue[w.index].frame.id == id
        })
    }

    pub fn rand(&mut self, bus: usize) -> f64 {
        self.buses[bus].rng.unit()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorState {
    Active,
    Passive,
    BusOff,
}

#[derive(Clone, Debug)]
struct Pending {
    frame: CanFrame,
    ready: Nanos,
    seq: u64,
}

#[derive(Clone, Debug)]
pub struct Controller {
    pub node: NodeId,
    queue: Vec<Pending>,
    pub tec: u32,
    pub rec: u32,
    pub state: ErrorState,
    pub suspend_until: Nanos,
    recovery_left: u32,
    recovery_mark: Nanos,
    recovery_gen: u64,
    pub bus_off_count: u32,
}

impl Controller {
    fn new(node: NodeId) -> Self {
        Controller {
            node,
            queue: Vec::new(),
            tec: 0,
            rec: 0,
            state: ErrorState::Active,
            suspend_until: 0,
            recovery_left: 0,
            recovery_mark: 0,
            recovery_gen: 0,
            bus_off_count: 0,
        }
    }

    fn best(&self, now: Nanos) -> Option<usize> {
        self.queue
            .iter()
            .enumerate()
            .filter(|(_, p)| p.ready <= now)
            .min_by_key(|(_, p)| (arbitration_key(p.frame.id), p.seq))
            .map(|(i, _)| i)
    }

    fn update_state(&mut self) {
        if self.state == ErrorState::BusOff {
            return;
        }
        self.state = if self.tec > 127 || self.rec > 127 {
            ErrorState::Passive
        } else {
            ErrorState::Active
        };
    }

    pub fn queued(&self) -> usize {
        self.queue.len()
    }
}

struct OnWire {
    ctrl: usize,
    index: usize,
    start: Nanos,
    corrupted: bool,
}

pub struct Bus {
    pub name: String,
    pub bitrate: u32,
    pub errors: ErrorConfig,
    pub corrupt_ids: Vec<CanId>,
    rng: Rng,
    pub controllers: Vec<Controller>,
    wire: Option<OnWire>,
    free_at: Nanos,
    pub busy_ns: Nanos,
    pub frames: u64,
    pub error_frames: u64,
    pub dropped: u64,
    arb_at: Option<Nanos>,
}

impl Bus {
    fn new(cfg: &BusConfig, seed: u64) -> Self {
        Bus {
            name: cfg.name.clone(),
            bitrate: cfg.bitrate,
            errors: cfg.errors.clone(),
            corrupt_ids: cfg
                .errors
                .corrupt_ids
                .iter()
                .filter_map(|t| parse_id(t))
                .collect(),
            rng: Rng::new(seed),
            controllers: Vec::new(),
            wire: None,
            free_at: 0,
            busy_ns: 0,
            frames: 0,
            error_frames: 0,
            dropped: 0,
            arb_at: None,
        }
    }

    fn ctrl_of(&self, node: NodeId) -> Option<usize> {
        self.controllers.iter().position(|c| c.node == node)
    }

    pub fn bits(&self, n: u64) -> Nanos {
        bits_to_nanos(n, self.bitrate)
    }

    pub fn controller(&self, node: NodeId) -> Option<&Controller> {
        self.controllers.iter().find(|c| c.node == node)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Data,
    Error,
    BusOff,
    Recovered,
    Dropped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub at: Nanos,
    pub start: Nanos,
    pub bus: usize,
    pub node: NodeId,
    pub frame: CanFrame,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Event {
    Timer(NodeId, u64),
    Eof(usize),
    Free(usize),
    Recover(usize, usize, u64),
    Arbitrate(usize),
}

impl Event {
    fn phase(&self) -> u8 {
        match self {
            Event::Arbitrate(_) => 1,
            _ => 0,
        }
    }
}

pub struct Sim {
    now: Nanos,
    seq: u64,
    queue: BinaryHeap<Reverse<(Nanos, u8, u64, Event)>>,
    pub buses: Vec<Bus>,
    nodes: Vec<Option<Box<dyn Node>>>,
    pub log: Vec<LogEntry>,
    pub keep_log: bool,
    started: bool,
}

const ERROR_ID: u32 = 0x2000_0080;
const BUSOFF_ID: u32 = 0x2000_0040;
const RESTART_ID: u32 = 0x2000_0100;

impl Sim {
    pub fn new(buses: &[BusConfig], seed: u64) -> Self {
        Sim {
            now: 0,
            seq: 0,
            queue: BinaryHeap::new(),
            buses: buses
                .iter()
                .enumerate()
                .map(|(i, b)| Bus::new(b, seed.wrapping_mul(0x9E37_79B9).wrapping_add(i as u64)))
                .collect(),
            nodes: Vec::new(),
            log: Vec::new(),
            keep_log: true,
            started: false,
        }
    }

    pub fn now(&self) -> Nanos {
        self.now
    }

    pub fn add_node(&mut self, node: Box<dyn Node>, buses: &[usize]) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Some(node));
        for &b in buses {
            self.buses[b].controllers.push(Controller::new(id));
        }
        if self.started {
            self.call(id, |n, cx| n.start(cx));
        }
        id
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn node_name(&self, id: NodeId) -> String {
        self.nodes[id]
            .as_ref()
            .map(|n| n.name())
            .unwrap_or_default()
    }

    pub fn node<T: 'static>(&self, id: NodeId) -> Option<&T> {
        self.nodes.get(id)?.as_ref()?.as_any().downcast_ref()
    }

    pub fn node_mut<T: 'static>(&mut self, id: NodeId) -> Option<&mut T> {
        self.nodes
            .get_mut(id)?
            .as_mut()?
            .as_any_mut()
            .downcast_mut()
    }

    pub fn find<T: 'static>(&self, pred: impl Fn(&T) -> bool) -> Option<NodeId> {
        (0..self.nodes.len()).find(|&i| self.node::<T>(i).is_some_and(&pred))
    }

    fn push(&mut self, at: Nanos, e: Event) {
        self.seq += 1;
        self.queue
            .push(Reverse((at.max(self.now), e.phase(), self.seq, e)));
    }

    fn schedule_arbitration(&mut self, bus: usize, at: Nanos) {
        let at = at.max(self.now);
        let b = &mut self.buses[bus];
        if b.arb_at.is_some_and(|t| t <= at && t >= self.now) {
            return;
        }
        b.arb_at = Some(at);
        self.push(at, Event::Arbitrate(bus));
    }

    pub fn act<T: 'static>(&mut self, id: NodeId, f: impl FnOnce(&mut T, &mut Cx)) -> bool {
        let Some(mut node) = self.nodes.get_mut(id).and_then(Option::take) else {
            return false;
        };
        let mut cx = Cx {
            now: self.now,
            node: id,
            started: self.now,
            actions: Vec::new(),
            buses: &mut self.buses,
        };
        let found = match node.as_any_mut().downcast_mut::<T>() {
            Some(t) => {
                f(t, &mut cx);
                true
            }
            None => false,
        };
        let actions = std::mem::take(&mut cx.actions);
        self.nodes[id] = Some(node);
        self.apply(id, actions);
        found
    }

    fn call(&mut self, id: NodeId, f: impl FnOnce(&mut dyn Node, &mut Cx)) {
        self.call_started(id, self.now, f);
    }

    fn call_started(&mut self, id: NodeId, started: Nanos, f: impl FnOnce(&mut dyn Node, &mut Cx)) {
        let Some(mut node) = self.nodes.get_mut(id).and_then(Option::take) else {
            return;
        };
        let mut cx = Cx {
            now: self.now,
            node: id,
            started,
            actions: Vec::new(),
            buses: &mut self.buses,
        };
        f(node.as_mut(), &mut cx);
        let actions = std::mem::take(&mut cx.actions);
        self.nodes[id] = Some(node);
        self.apply(id, actions);
    }

    fn apply(&mut self, id: NodeId, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::Timer { at, token } => self.push(at, Event::Timer(id, token)),
                Action::Unqueue { bus, id: can } => {
                    let wire = self.buses[bus].wire.as_ref().map(|w| (w.ctrl, w.index));
                    if let Some(c) = self.buses[bus].ctrl_of(id) {
                        let q = &mut self.buses[bus].controllers[c].queue;
                        let mut i = 0;
                        q.retain(|p| {
                            let keep = p.frame.id != can || wire == Some((c, i));
                            i += 1;
                            keep
                        });
                    }
                }
                Action::Send { bus, frame, at } => self.enqueue(id, bus, frame, at),
            }
        }
    }

    fn enqueue(&mut self, node: NodeId, bus: usize, frame: CanFrame, at: Nanos) {
        let now = self.now;
        let b = &mut self.buses[bus];
        let Some(c) = b.ctrl_of(node) else {
            return;
        };
        if b.errors.drop_rate > 0.0 && b.rng.chance(b.errors.drop_rate) {
            b.dropped += 1;
            if self.keep_log {
                self.log.push(LogEntry {
                    at: at.max(now),
                    start: at.max(now),
                    bus,
                    node,
                    frame,
                    kind: Kind::Dropped,
                });
            }
            return;
        }
        let mut ready = at.max(now);
        if b.errors.delay_rate > 0.0 && b.rng.chance(b.errors.delay_rate) {
            ready += (b.errors.delay_ms * 1e6) as Nanos;
        }
        self.seq += 1;
        let seq = self.seq;
        self.buses[bus].controllers[c]
            .queue
            .push(Pending { frame, ready, seq });
        self.schedule_arbitration(bus, ready);
    }

    pub fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        for id in 0..self.nodes.len() {
            self.call(id, |n, cx| n.start(cx));
        }
    }

    pub fn next_event(&self) -> Option<Nanos> {
        self.queue.peek().map(|Reverse((t, ..))| *t)
    }

    pub fn step(&mut self) -> bool {
        self.start();
        let Some(Reverse((at, _, _, e))) = self.queue.pop() else {
            return false;
        };
        self.now = self.now.max(at);
        match e {
            Event::Timer(id, token) => self.call(id, |n, cx| n.timer(cx, token)),
            Event::Arbitrate(bus) => {
                if self.buses[bus].arb_at == Some(at) {
                    self.buses[bus].arb_at = None;
                }
                self.arbitrate(bus);
            }
            Event::Eof(bus) => self.eof(bus),
            Event::Free(bus) => {
                self.buses[bus].wire = None;
                let now = self.now;
                self.schedule_arbitration(bus, now);
            }
            Event::Recover(bus, ctrl, round) => self.recover(bus, ctrl, round),
        }
        true
    }

    pub fn run_until(&mut self, t: Nanos) {
        self.start();
        while let Some(next) = self.next_event() {
            if next > t {
                break;
            }
            self.step();
        }
        self.now = self.now.max(t);
    }

    pub fn run_for(&mut self, d: Nanos) {
        let t = self.now + d;
        self.run_until(t);
    }

    pub fn run_while(&mut self, limit: Nanos, mut keep: impl FnMut(&Sim) -> bool) -> bool {
        self.start();
        while keep(self) {
            match self.next_event() {
                Some(t) if t <= limit => {
                    self.step();
                }
                _ => {
                    self.now = self.now.max(limit);
                    return false;
                }
            }
        }
        true
    }

    fn arbitrate(&mut self, bus: usize) {
        let now = self.now;
        if self.buses[bus].wire.is_some() || self.buses[bus].free_at > now {
            if self.buses[bus].wire.is_none() {
                let t = self.buses[bus].free_at;
                self.schedule_arbitration(bus, t);
            }
            return;
        }
        let b = &self.buses[bus];
        let mut best: Option<((u32, bool, u32), usize, usize)> = None;
        let mut later: Option<Nanos> = None;
        for (ci, c) in b.controllers.iter().enumerate() {
            if c.state == ErrorState::BusOff {
                continue;
            }
            for p in &c.queue {
                let ready = p.ready.max(c.suspend_until);
                if ready > now {
                    later = Some(later.map_or(ready, |l: Nanos| l.min(ready)));
                }
            }
            if c.suspend_until > now {
                continue;
            }
            if let Some(i) = c.best(now) {
                let key = arbitration_key(c.queue[i].frame.id);
                if best.is_none_or(|(k, _, _)| key < k) {
                    best = Some((key, ci, i));
                }
            }
        }
        let Some((_, ci, index)) = best else {
            if let Some(t) = later {
                self.schedule_arbitration(bus, t);
            }
            return;
        };
        let b = &mut self.buses[bus];
        let frame = b.controllers[ci].queue[index].frame.clone();
        self.start_tx(bus, ci, index, frame, now);
    }

    fn start_tx(&mut self, bus: usize, ci: usize, index: usize, frame: CanFrame, now: Nanos) {
        let b = &mut self.buses[bus];
        let recovering: Vec<usize> = (0..b.controllers.len())
            .filter(|&i| b.controllers[i].state == ErrorState::BusOff)
            .collect();
        for r in recovering {
            let seq_ns = b.bits(u64::from(RECOVERY_SEQUENCE_BITS));
            let c = &mut b.controllers[r];
            let idle = now.saturating_sub(c.recovery_mark);
            let done = (idle / seq_ns.max(1)) as u32;
            c.recovery_left = c.recovery_left.saturating_sub(done);
            c.recovery_gen += 1;
        }
        let corrupted = b.corrupt_ids.contains(&frame.id)
            || (b.errors.corrupt_rate > 0.0 && b.rng.chance(b.errors.corrupt_rate));
        let bits = frame_bits(frame.id, &frame.data);
        b.wire = Some(OnWire {
            ctrl: ci,
            index,
            start: now,
            corrupted,
        });
        let at = if corrupted {
            now + b.bits(u64::from(bits.corrupted_total() - INTERFRAME_BITS))
        } else {
            now + b.bits(u64::from(bits.total - INTERFRAME_BITS))
        };
        self.push(at, Event::Eof(bus));
    }

    fn eof(&mut self, bus: usize) {
        let now = self.now;
        let Some(w) = self.buses[bus].wire.take() else {
            return;
        };
        let b = &mut self.buses[bus];
        let ifs = b.bits(u64::from(INTERFRAME_BITS));
        let free = now + ifs;
        b.busy_ns += free - w.start;
        b.free_at = free;
        let sender = b.controllers[w.ctrl].node;
        let frame = b.controllers[w.ctrl].queue[w.index].frame.clone();
        let passive_tx = b.controllers[w.ctrl].state == ErrorState::Passive;
        let mut events: Vec<(Nanos, Event)> = vec![(free, Event::Free(bus))];
        let mut logs = Vec::new();
        let mut receivers = Vec::new();
        if w.corrupted {
            b.error_frames += 1;
            logs.push(LogEntry {
                at: now,
                start: w.start,
                bus,
                node: sender,
                frame: CanFrame::new(CanId::extended(ERROR_ID), &[0; 8]),
                kind: Kind::Error,
            });
            for (i, c) in b.controllers.iter_mut().enumerate() {
                if c.state == ErrorState::BusOff {
                    continue;
                }
                if i == w.ctrl {
                    c.tec += 8;
                } else if c.rec < 128 {
                    c.rec += 1;
                }
                c.update_state();
            }
            let c = &mut b.controllers[w.ctrl];
            if c.tec > 255 {
                c.state = ErrorState::BusOff;
                c.bus_off_count += 1;
                c.recovery_left = RECOVERY_SEQUENCES;
                c.recovery_mark = free;
                c.recovery_gen += 1;
                let at = free
                    + bits_to_nanos(
                        u64::from(RECOVERY_SEQUENCES * RECOVERY_SEQUENCE_BITS),
                        b.bitrate,
                    );
                events.push((at, Event::Recover(bus, w.ctrl, c.recovery_gen)));
                logs.push(LogEntry {
                    at: now,
                    start: w.start,
                    bus,
                    node: sender,
                    frame: CanFrame::new(CanId::extended(BUSOFF_ID), &[0; 8]),
                    kind: Kind::BusOff,
                });
            } else if c.state == ErrorState::Passive {
                c.suspend_until = free + bits_to_nanos(u64::from(SUSPEND_BITS), b.bitrate);
            }
        } else {
            b.frames += 1;
            b.controllers[w.ctrl].queue.remove(w.index);
            for (i, c) in b.controllers.iter_mut().enumerate() {
                if c.state == ErrorState::BusOff {
                    continue;
                }
                if i == w.ctrl {
                    c.tec = c.tec.saturating_sub(1);
                } else {
                    c.rec = c.rec.saturating_sub(1);
                    receivers.push(c.node);
                }
                c.update_state();
            }
            if passive_tx {
                b.controllers[w.ctrl].suspend_until =
                    free + bits_to_nanos(u64::from(SUSPEND_BITS), b.bitrate);
            }
            logs.push(LogEntry {
                at: now,
                start: w.start,
                bus,
                node: sender,
                frame: frame.clone(),
                kind: Kind::Data,
            });
        }
        let seq_ns = b.bits(u64::from(RECOVERY_SEQUENCE_BITS));
        let mut recov = Vec::new();
        for (i, c) in b.controllers.iter_mut().enumerate() {
            if c.state == ErrorState::BusOff && c.recovery_mark < free && i != w.ctrl {
                c.recovery_left = c.recovery_left.saturating_sub(1);
                c.recovery_mark = free;
                c.recovery_gen += 1;
                recov.push((
                    free + seq_ns * u64::from(c.recovery_left),
                    Event::Recover(bus, i, c.recovery_gen),
                ));
            }
        }
        events.extend(recov);
        if self.keep_log {
            self.log.extend(logs);
        }
        for (t, e) in events {
            self.push(t, e);
        }
        if !w.corrupted {
            self.call_started(sender, w.start, |n, cx| n.sent(cx, bus, &frame));
            for r in receivers {
                self.call(r, |n, cx| n.frame(cx, bus, &frame));
            }
        }
    }

    fn recover(&mut self, bus: usize, ctrl: usize, round: u64) {
        let now = self.now;
        let b = &mut self.buses[bus];
        let Some(c) = b.controllers.get_mut(ctrl) else {
            return;
        };
        if c.recovery_gen != round || c.state != ErrorState::BusOff || b.wire.is_some() {
            return;
        }
        c.state = ErrorState::Active;
        c.tec = 0;
        c.rec = 0;
        c.suspend_until = now;
        let node = c.node;
        if self.keep_log {
            self.log.push(LogEntry {
                at: now,
                start: now,
                bus,
                node,
                frame: CanFrame::new(CanId::extended(RESTART_ID), &[0; 8]),
                kind: Kind::Recovered,
            });
        }
        self.schedule_arbitration(bus, now);
    }

    pub fn bus_load(&self, bus: usize) -> f64 {
        if self.now == 0 {
            return 0.0;
        }
        self.buses[bus].busy_ns as f64 / self.now as f64
    }

    pub fn controller(&self, bus: usize, node: NodeId) -> Option<&Controller> {
        self.buses[bus].controller(node)
    }

    pub fn candump(&self) -> String {
        candump(
            &self.log,
            &self
                .buses
                .iter()
                .map(|b| b.name.clone())
                .collect::<Vec<_>>(),
        )
    }

    pub fn data_frames(&self, bus: usize) -> Vec<&LogEntry> {
        self.log
            .iter()
            .filter(|e| e.bus == bus && e.kind == Kind::Data)
            .collect()
    }

    pub fn counts_by_id(&self, bus: usize) -> BTreeMap<CanId, usize> {
        let mut out = BTreeMap::new();
        for e in self.data_frames(bus) {
            *out.entry(e.frame.id).or_insert(0) += 1;
        }
        out
    }
}

pub fn candump_line(e: &LogEntry, bus: &str) -> String {
    let secs = e.at / 1_000_000_000;
    let micros = (e.at % 1_000_000_000) / 1000;
    let id = if e.frame.id.is_extended() || e.kind != Kind::Data {
        format!(
            "{:08X}",
            e.frame.id.raw() | if e.kind == Kind::Data { 0 } else { 0x2000_0000 }
        )
    } else {
        format!("{:03X}", e.frame.id.raw())
    };
    let data: String = e.frame.data.iter().map(|b| format!("{b:02X}")).collect();
    let tail = if e.kind == Kind::Dropped {
        " dropped"
    } else {
        ""
    };
    format!("({secs:010}.{micros:06}) {bus} {id}#{data}{tail}")
}

pub fn candump(log: &[LogEntry], names: &[String]) -> String {
    let mut out = String::new();
    for e in log {
        out.push_str(&candump_line(e, &names[e.bus]));
        out.push('\n');
    }
    out
}
