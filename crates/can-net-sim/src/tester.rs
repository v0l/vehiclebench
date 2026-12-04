use std::any::Any;
use std::collections::BTreeMap;

use isotp::{CanFrame, CanId, obd_partner};

use crate::net::{Cx, Node};
use crate::tp::{Tp, TpConfig, TpError, TpEvent};
use crate::wire::{MS, Nanos};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Message { from: CanId, payload: Vec<u8> },
    Pending { from: CanId },
    Timeout { waited: Nanos, pending: bool },
    Tp { from: CanId, error: TpError },
    Sent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub at: Nanos,
    pub heard: Heard,
}

pub struct Tester {
    pub bus: usize,
    pub p2: Nanos,
    pub p2_star: Nanos,
    pub tp: TpConfig,
    physical: Option<Tp>,
    functional: BTreeMap<CanId, Tp>,
    functional_until: Nanos,
    pub notes: Vec<Note>,
    service: Option<u8>,
    deadline_round: u64,
    sent_at: Nanos,
    pending: bool,
}

const DEADLINE: u64 = 0x5100_0000_0000_0000;

impl Tester {
    pub fn new(bus: usize) -> Self {
        Tester {
            bus,
            p2: 50 * MS,
            p2_star: 5000 * MS,
            tp: TpConfig::new(CanId::standard(0x7E0), CanId::standard(0x7E8)),
            physical: None,
            functional: BTreeMap::new(),
            functional_until: 0,
            notes: Vec::new(),
            service: None,
            deadline_round: 0,
            sent_at: 0,
            pending: false,
        }
    }

    fn note(&mut self, at: Nanos, heard: Heard) {
        self.notes.push(Note { at, heard });
    }

    pub fn request(&mut self, cx: &mut Cx, tx: CanId, rx: CanId, payload: &[u8]) {
        let mut cfg = self.tp.clone();
        cfg.tx = tx;
        cfg.rx = rx;
        if let Some(old) = self.physical.as_mut() {
            old.abort(cx);
        }
        let mut tp = Tp::new(cfg, self.bus, 1);
        self.service = payload.first().copied();
        self.pending = false;
        let _ = tp.send(cx, payload);
        self.physical = Some(tp);
    }

    pub fn functional(&mut self, cx: &mut Cx, id: CanId, payload: &[u8]) {
        let mut frame = vec![payload.len() as u8];
        frame.extend_from_slice(payload);
        if let Some(p) = self.tp.padding {
            frame.resize(8, p);
        }
        self.functional.clear();
        self.functional_until = cx.now + self.p2_star;
        self.service = payload.first().copied();
        self.pending = false;
        cx.send(self.bus, CanFrame::new(id, &frame));
    }

    fn arm(&mut self, cx: &mut Cx, after: Nanos) {
        self.deadline_round += 1;
        cx.timer(cx.now + after, DEADLINE | self.deadline_round);
    }

    fn heard(&mut self, cx: &mut Cx, from: CanId, ev: TpEvent) {
        match ev {
            TpEvent::Sent => {
                self.sent_at = cx.now;
                self.note(cx.now, Heard::Sent);
                let p2 = self.p2;
                self.arm(cx, p2);
            }
            TpEvent::Error(error) => self.note(cx.now, Heard::Tp { from, error }),
            TpEvent::Message { from, payload } => {
                let pending = payload.len() >= 3
                    && payload[0] == 0x7F
                    && Some(payload[1]) == self.service
                    && payload[2] == 0x78;
                if pending {
                    self.pending = true;
                    self.note(cx.now, Heard::Pending { from });
                    let p2s = self.p2_star;
                    self.arm(cx, p2s);
                } else {
                    self.note(cx.now, Heard::Message { from, payload });
                    if self.physical.is_some() {
                        self.deadline_round += 1;
                    }
                }
            }
        }
    }

    pub fn messages(&self) -> Vec<(Nanos, CanId, Vec<u8>)> {
        self.notes
            .iter()
            .filter_map(|n| match &n.heard {
                Heard::Message { from, payload } => Some((n.at, *from, payload.clone())),
                _ => None,
            })
            .collect()
    }

    pub fn idle(&self) -> bool {
        self.physical
            .as_ref()
            .is_none_or(|t| !t.busy() && !t.receiving())
            && self.functional.values().all(|t| !t.receiving())
    }
}

impl Node for Tester {
    fn name(&self) -> String {
        "tester".into()
    }

    fn frame(&mut self, cx: &mut Cx, _bus: usize, frame: &CanFrame) {
        if let Some(tp) = self.physical.as_mut()
            && frame.id == tp.cfg.rx
        {
            if let Some(ev) = tp.frame(cx, frame) {
                self.heard(cx, frame.id, ev);
            }
            if self.physical.as_ref().is_some_and(Tp::receiving) {
                self.deadline_round += 1;
            }
            return;
        }
        if cx.now > self.functional_until {
            return;
        }
        let Some(partner) = obd_partner(frame.id) else {
            return;
        };
        let bus = self.bus;
        let mut cfg = self.tp.clone();
        cfg.tx = partner;
        cfg.rx = frame.id;
        let tp = self
            .functional
            .entry(frame.id)
            .or_insert_with(|| Tp::new(cfg, bus, 2));
        if let Some(ev) = tp.frame(cx, frame) {
            self.heard(cx, frame.id, ev);
        }
    }

    fn sent(&mut self, cx: &mut Cx, _bus: usize, frame: &CanFrame) {
        if let Some(tp) = self.physical.as_mut()
            && let Some(ev) = tp.sent(cx, frame)
        {
            let rx = tp.cfg.rx;
            self.heard(cx, rx, ev);
            return;
        }
        if frame.id == isotp::OBD_FUNCTIONAL_11 || frame.id == isotp::OBD_FUNCTIONAL_29 {
            self.sent_at = cx.now;
            self.note(cx.now, Heard::Sent);
        }
    }

    fn timer(&mut self, cx: &mut Cx, token: u64) {
        if token & 0xFF00_0000_0000_0000 == DEADLINE {
            if token & 0xFFFF_FFFF_FFFF == self.deadline_round {
                let waited = cx.now - self.sent_at;
                let pending = self.pending;
                self.note(cx.now, Heard::Timeout { waited, pending });
            }
            return;
        }
        if let Some(tp) = self.physical.as_mut()
            && let Some(ev) = tp.timer(cx, token)
        {
            let rx = tp.cfg.rx;
            self.heard(cx, rx, ev);
            return;
        }
        let mut evs = Vec::new();
        for (id, tp) in self.functional.iter_mut() {
            if let Some(ev) = tp.timer(cx, token) {
                evs.push((*id, ev));
            }
        }
        for (id, ev) in evs {
            self.heard(cx, id, ev);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub struct Peer {
    pub tp: Tp,
    pub events: Vec<(Nanos, TpEvent)>,
    pub outbox: Vec<Vec<u8>>,
}

impl Peer {
    pub fn new(cfg: TpConfig, bus: usize) -> Self {
        Peer {
            tp: Tp::new(cfg, bus, 3),
            events: Vec::new(),
            outbox: Vec::new(),
        }
    }

    fn push(&mut self, cx: &mut Cx, ev: Option<TpEvent>) {
        if let Some(ev) = ev {
            self.events.push((cx.now, ev));
        }
    }
}

impl Node for Peer {
    fn name(&self) -> String {
        format!("peer {}", self.tp.cfg.tx)
    }

    fn start(&mut self, cx: &mut Cx) {
        if !self.outbox.is_empty() {
            let p = self.outbox.remove(0);
            let _ = self.tp.send(cx, &p);
        }
    }

    fn frame(&mut self, cx: &mut Cx, _bus: usize, frame: &CanFrame) {
        let ev = self.tp.frame(cx, frame);
        self.push(cx, ev);
    }

    fn sent(&mut self, cx: &mut Cx, _bus: usize, frame: &CanFrame) {
        let ev = self.tp.sent(cx, frame);
        self.push(cx, ev);
    }

    fn timer(&mut self, cx: &mut Cx, token: u64) {
        let ev = self.tp.timer(cx, token);
        self.push(cx, ev);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub struct Probe {
    pub name: String,
    pub seen: Vec<(Nanos, usize, CanFrame)>,
    pub plan: Vec<(Nanos, usize, CanFrame)>,
    pub sent: Vec<(Nanos, CanFrame)>,
}

impl Probe {
    pub fn new(name: &str) -> Self {
        Probe {
            name: name.into(),
            seen: Vec::new(),
            plan: Vec::new(),
            sent: Vec::new(),
        }
    }

    pub fn planned(name: &str, plan: Vec<(Nanos, usize, CanFrame)>) -> Self {
        Probe {
            plan,
            ..Probe::new(name)
        }
    }
}

impl Node for Probe {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn start(&mut self, cx: &mut Cx) {
        for (at, bus, f) in std::mem::take(&mut self.plan) {
            cx.send_at(bus, f, at);
        }
    }

    fn frame(&mut self, cx: &mut Cx, bus: usize, frame: &CanFrame) {
        self.seen.push((cx.now, bus, frame.clone()));
    }

    fn sent(&mut self, cx: &mut Cx, _bus: usize, frame: &CanFrame) {
        self.sent.push((cx.now, frame.clone()));
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
