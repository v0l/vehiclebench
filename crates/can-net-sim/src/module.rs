use std::any::Any;
use std::collections::VecDeque;

use isotp::{CanFrame, CanId};

use crate::config::{
    BroadcastConfig, ByteOrder, GatewayConfig, ModuleConfig, PackedSignal, packed_bits, parse_id,
};
use crate::ecu::{Answer, Ecu, NEGATIVE, NRC_PENDING};
use crate::net::{Cx, Node};
use crate::tp::{Tp, TpConfig, TpEvent};
use crate::wire::{MS, Nanos};

const ANSWER: u64 = 0x1000_0000_0000_0000;
const S3: u64 = 0x1100_0000_0000_0000;
const BROADCAST: u64 = 0x1200_0000_0000_0000;
const POWER: u64 = 0x1300_0000_0000_0000;
const LOW: u64 = 0x0000_FFFF_FFFF_FFFF;
pub const POWER_OFF_MS: u32 = 500;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BroadcastStats {
    pub id: u32,
    pub queued: u64,
    pub sent: u64,
    pub overruns: u64,
    pub slips: Vec<Nanos>,
    pub starts: Vec<Nanos>,
}

struct Broadcast {
    cfg: BroadcastConfig,
    id: CanId,
    period: Nanos,
    jitter: Nanos,
    phase: Nanos,
    tick: u64,
    nominal: VecDeque<Nanos>,
    in_queue: bool,
    stats: BroadcastStats,
}

pub struct Module {
    pub ecu: Ecu,
    pub bus: usize,
    pub online: bool,
    tp: Tp,
    functional: CanId,
    due: VecDeque<(Nanos, Vec<u8>)>,
    ready: VecDeque<Vec<u8>>,
    answer_round: u64,
    s3_round: u64,
    pub session_ended: Vec<Nanos>,
    broadcasts: Vec<Broadcast>,
    pub answered: Vec<(Nanos, Vec<u8>)>,
    pub power_cuts: Vec<Nanos>,
}

impl Module {
    pub fn new(cfg: &ModuleConfig, bus: usize, seed: u64) -> Self {
        let mut tp = TpConfig::new(cfg.response(), cfg.request());
        tp.block_size = cfg.block_size;
        tp.st_min = cfg.st_min;
        tp.n_as = Ecu::ms(cfg.n_as_ms);
        tp.n_bs = Ecu::ms(cfg.n_bs_ms);
        tp.n_cr = Ecu::ms(cfg.n_cr_ms);
        tp.max_wait = cfg.max_wait;
        tp.fc_waits = cfg.fc_waits;
        tp.drop_flow_control = cfg.drop_flow_control;
        tp.padding = cfg.pad.then_some(cfg.padding);
        let mut tp = Tp::new(tp, bus, 4);
        let functional = cfg.functional();
        tp.listen.push(functional);
        let broadcasts = cfg
            .broadcasts
            .iter()
            .filter_map(|b| {
                let id = parse_id(&b.id)?;
                Some(Broadcast {
                    cfg: b.clone(),
                    id,
                    period: Ecu::ms(b.period_ms).max(1),
                    jitter: Ecu::ms(b.jitter_ms),
                    phase: Ecu::ms(b.phase_ms),
                    tick: 0,
                    nominal: VecDeque::new(),
                    in_queue: false,
                    stats: BroadcastStats {
                        id: id.raw(),
                        ..BroadcastStats::default()
                    },
                })
            })
            .collect();
        Module {
            ecu: Ecu::new(cfg, seed),
            bus,
            online: cfg.online,
            tp,
            functional,
            due: VecDeque::new(),
            ready: VecDeque::new(),
            answer_round: 0,
            s3_round: 0,
            session_ended: Vec::new(),
            broadcasts,
            answered: Vec::new(),
            power_cuts: Vec::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.ecu.cfg.name
    }

    pub fn broadcast_stats(&self) -> Vec<BroadcastStats> {
        self.broadcasts.iter().map(|b| b.stats.clone()).collect()
    }

    pub fn set_online(&mut self, cx: &mut Cx, on: bool) {
        if self.online == on {
            return;
        }
        self.online = on;
        if on {
            self.ecu.reset_session();
            let now = cx.now;
            for i in 0..self.broadcasts.len() {
                let b = &mut self.broadcasts[i];
                b.tick = (now.saturating_sub(b.phase)).div_ceil(b.period);
                b.nominal.clear();
                b.in_queue = false;
                self.arm_broadcast(cx, i);
            }
        } else {
            self.tp.abort(cx);
            self.due.clear();
            self.ready.clear();
            self.answer_round += 1;
            for b in &mut self.broadcasts {
                if b.in_queue {
                    cx.unqueue(self.bus, b.id);
                }
                b.in_queue = false;
                b.nominal.clear();
            }
        }
    }

    fn plan(&mut self, cx: &mut Cx, service: u8, a: Answer) {
        let delay = Ecu::ms(self.ecu.cfg.answer_delay_ms);
        let interval = Ecu::ms(
            self.ecu
                .cfg
                .pending_interval_ms
                .unwrap_or(self.ecu.cfg.p2_star_ms * 0.9),
        );
        self.due.clear();
        self.ready.clear();
        let mut at = cx.now + delay;
        for _ in 0..a.pending {
            self.due
                .push_back((at, vec![NEGATIVE, service, NRC_PENDING]));
            at += interval;
        }
        self.due.push_back((at, a.reply));
        self.answer_round += 1;
        self.arm_next(cx);
    }

    fn arm_next(&mut self, cx: &mut Cx) {
        if let Some((at, _)) = self.due.front() {
            cx.timer(*at, ANSWER | (self.answer_round & LOW));
        }
    }

    fn flush(&mut self, cx: &mut Cx) {
        if self.tp.busy() {
            return;
        }
        if let Some(p) = self.ready.pop_front() {
            self.answered.push((cx.now, p.clone()));
            let _ = self.tp.send(cx, &p);
        }
    }

    fn arm_s3(&mut self, cx: &mut Cx) {
        if self.ecu.session == 1 {
            return;
        }
        self.s3_round += 1;
        let at = cx.now + Ecu::ms(self.ecu.cfg.s3_ms);
        cx.timer(at, S3 | (self.s3_round & LOW));
    }

    fn request(&mut self, cx: &mut Cx, from: CanId, payload: Vec<u8>) {
        let functional = from == self.functional;
        let Some(&service) = payload.first() else {
            return;
        };
        let before = self.ecu.session;
        let answer = self.ecu.handle(&payload, functional, cx.now);
        if service > 0x0A {
            self.arm_s3(cx);
        }
        if before != 1 && self.ecu.session == 1 {
            self.session_ended.push(cx.now);
        }
        let lost = self
            .ecu
            .flash
            .as_mut()
            .map(|f| std::mem::take(&mut f.power_lost))
            .unwrap_or(false);
        if lost {
            let off = self
                .ecu
                .flash
                .as_ref()
                .and_then(|f| f.cfg.faults.power_back_ms)
                .unwrap_or(POWER_OFF_MS);
            self.set_online(cx, false);
            self.power_cuts.push(cx.now);
            cx.timer(cx.now + Ecu::ms(f64::from(off)), POWER);
            return;
        }
        if let Some(a) = answer {
            self.plan(cx, service, a);
        }
    }

    fn arm_broadcast(&mut self, cx: &mut Cx, i: usize) {
        let b = &mut self.broadcasts[i];
        let nominal = b.phase + b.tick * b.period;
        let jitter = if b.jitter > 0 {
            let r = cx.rand(self.bus) * 2.0 - 1.0;
            (r * b.jitter as f64).round() as i64
        } else {
            0
        };
        let at = (nominal as i64 + jitter).max(0) as Nanos;
        cx.timer(
            at.max(cx.now),
            BROADCAST | ((i as u64) << 40) | (b.tick & 0xFF_FFFF_FFFF),
        );
    }

    fn fire_broadcast(&mut self, cx: &mut Cx, i: usize, tick: u64) {
        if !self.online || self.broadcasts[i].tick != tick {
            return;
        }
        let data = self.pack(cx.now, i);
        let bus = self.bus;
        let b = &mut self.broadcasts[i];
        let nominal = b.phase + b.tick * b.period;
        let waiting = b.nominal.len() > usize::from(cx.on_wire(bus, b.id));
        if waiting {
            b.stats.overruns += 1;
            b.nominal.pop_back();
            cx.unqueue(bus, b.id);
        }
        b.nominal.push_back(nominal);
        b.in_queue = true;
        b.stats.queued += 1;
        cx.send(bus, CanFrame::new(b.id, &data));
        b.tick += 1;
        self.arm_broadcast(cx, i);
    }

    fn pack(&mut self, now: Nanos, i: usize) -> Vec<u8> {
        let cfg = self.broadcasts[i].cfg.clone();
        let mut data = vec![0u8; usize::from(cfg.dlc)];
        for s in &cfg.signals {
            let v = match (&s.signal, s.value) {
                (Some(n), _) => self.ecu.signals.value(n, now).unwrap_or(0.0),
                (None, Some(v)) => v,
                _ => 0.0,
            };
            pack_signal(&mut data, s, v, cfg.dlc);
        }
        data
    }
}

pub fn pack_signal(data: &mut [u8], s: &PackedSignal, value: f64, dlc: u8) {
    let Some(bits) = packed_bits(s, dlc) else {
        return;
    };
    let max = if s.length >= 64 {
        u64::MAX as f64
    } else {
        ((1u128 << s.length) - 1) as f64
    };
    let raw = ((value - s.offset) / s.scale).round().clamp(0.0, max) as u64;
    let n = bits.len();
    for (k, pos) in bits.into_iter().enumerate() {
        let bit = match s.byte_order {
            ByteOrder::Little => k,
            ByteOrder::Big => n - 1 - k,
        };
        let on = (raw >> bit) & 1 == 1;
        let (byte, b) = (pos / 8, pos % 8);
        if on {
            data[byte] |= 1 << b;
        } else {
            data[byte] &= !(1 << b);
        }
    }
}

pub fn unpack_signal(data: &[u8], s: &PackedSignal, dlc: u8) -> Option<f64> {
    let bits = packed_bits(s, dlc)?;
    let n = bits.len();
    let mut raw: u64 = 0;
    for (k, pos) in bits.into_iter().enumerate() {
        let bit = match s.byte_order {
            ByteOrder::Little => k,
            ByteOrder::Big => n - 1 - k,
        };
        if data.get(pos / 8)? >> (pos % 8) & 1 == 1 {
            raw |= 1 << bit;
        }
    }
    Some(raw as f64 * s.scale + s.offset)
}

impl Node for Module {
    fn name(&self) -> String {
        self.ecu.cfg.name.clone()
    }

    fn start(&mut self, cx: &mut Cx) {
        if !self.online {
            return;
        }
        for i in 0..self.broadcasts.len() {
            self.arm_broadcast(cx, i);
        }
    }

    fn frame(&mut self, cx: &mut Cx, _bus: usize, frame: &CanFrame) {
        if !self.online {
            return;
        }
        let functional = frame.id == self.functional;
        if functional && frame.data.first().is_none_or(|p| p >> 4 != 0) {
            return;
        }
        match self.tp.frame(cx, frame) {
            Some(TpEvent::Message { from, payload }) => self.request(cx, from, payload),
            Some(TpEvent::Sent) => self.flush(cx),
            Some(TpEvent::Error(_)) | None => {}
        }
    }

    fn sent(&mut self, cx: &mut Cx, _bus: usize, frame: &CanFrame) {
        if let Some(i) = self.broadcasts.iter().position(|b| b.id == frame.id) {
            let b = &mut self.broadcasts[i];
            b.in_queue = false;
            b.stats.sent += 1;
            let start = cx.started;
            b.stats.starts.push(start);
            if let Some(n) = b.nominal.pop_front() {
                b.stats.slips.push(start.saturating_sub(n));
            }
            return;
        }
        if let Some(ev) = self.tp.sent(cx, frame)
            && ev == TpEvent::Sent
        {
            self.flush(cx);
        }
    }

    fn timer(&mut self, cx: &mut Cx, token: u64) {
        match token & 0xFF00_0000_0000_0000 {
            ANSWER => {
                if token & LOW != self.answer_round & LOW || !self.online {
                    return;
                }
                while self.due.front().is_some_and(|(at, _)| *at <= cx.now) {
                    let (_, p) = self.due.pop_front().expect("checked");
                    self.ready.push_back(p);
                }
                self.flush(cx);
                self.arm_next(cx);
            }
            S3 => {
                if token & LOW != self.s3_round & LOW {
                    return;
                }
                if self.ecu.session != 1 {
                    self.ecu.reset_session();
                    self.session_ended.push(cx.now);
                }
            }
            BROADCAST => {
                let i = ((token >> 40) & 0xFFFF) as usize;
                self.fire_broadcast(cx, i, token & 0xFF_FFFF_FFFF);
            }
            POWER => self.set_online(cx, true),
            _ => {
                let _ = self.tp.timer(cx, token);
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub struct Gateway {
    pub name: String,
    pub buses: [usize; 2],
    pub online: bool,
    pub routes: [Vec<CanId>; 2],
    pub delay: Nanos,
    pub forwarded: u64,
}

impl Gateway {
    pub fn new(
        name: &str,
        cfg: &GatewayConfig,
        buses: [usize; 2],
        routes: [Vec<CanId>; 2],
    ) -> Self {
        Gateway {
            name: name.to_string(),
            buses,
            online: true,
            routes,
            delay: (cfg.delay_ms * MS as f64).round() as Nanos,
            forwarded: 0,
        }
    }
}

impl Node for Gateway {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn frame(&mut self, cx: &mut Cx, bus: usize, frame: &CanFrame) {
        if !self.online {
            return;
        }
        let Some(side) = self.buses.iter().position(|b| *b == bus) else {
            return;
        };
        if !self.routes[side].contains(&frame.id) {
            return;
        }
        let to = self.buses[1 - side];
        self.forwarded += 1;
        cx.send_at(to, frame.clone(), cx.now + self.delay);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
