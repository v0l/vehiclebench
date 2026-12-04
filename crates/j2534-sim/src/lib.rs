#![cfg_attr(windows, allow(clippy::unnecessary_cast, clippy::useless_conversion))]

use std::collections::{BTreeMap, VecDeque};
use std::ffi::{CStr, c_char, c_ulong, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use can_net_sim::{NetPort, Network, Runner};
use isotp::{CanFrame, CanId, Fed, FlowControl, Pci, Reassembler, parse_pci, segment};
use j2534::ffi::{self, PassThruMsg, SByteArray, SConfigList};
use kline_sim::{KlineEcu, SimKLine};
use kwp::{KLine, checksum, expected_len};

pub const DEVICE_ID: c_ulong = 1;
pub const OPTIONS_ENV: &str = "VEHICLEBENCH_J2534_SIM_OPTIONS";
pub const DEFAULT_NETWORK: &str = "petrol";
pub const KLINE_BAUD: u32 = 10_400;
pub const DEFAULT_VOLTS_MV: u32 = 12_600;
const FIRST_CHANNEL: c_ulong = 0x100;
const KLINE_IDLE: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub network: String,
    pub allow_clear: bool,
    pub refuse_clear: bool,
    pub volts: Option<f32>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            network: DEFAULT_NETWORK.into(),
            allow_clear: false,
            refuse_clear: false,
            volts: None,
        }
    }
}

impl Options {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut o = Options::default();
        for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let (key, value) = part.split_once('=').unwrap_or(("network", part));
            match key.trim() {
                "network" => o.network = value.trim().to_string(),
                "allow_clear" => o.allow_clear = matches!(value.trim(), "1" | "true" | "yes"),
                "refuse_clear" => o.refuse_clear = matches!(value.trim(), "1" | "true" | "yes"),
                "volts" => {
                    o.volts = Some(
                        value
                            .trim()
                            .parse()
                            .map_err(|_| format!("volts={value} is not a number"))?,
                    )
                }
                other => return Err(format!("unknown simulator option {other:?}")),
            }
        }
        Ok(o)
    }

    pub fn text(&self) -> String {
        let mut s = format!("network={}", self.network);
        if self.allow_clear {
            s.push_str(";allow_clear=1");
        }
        if self.refuse_clear {
            s.push_str(";refuse_clear=1");
        }
        if let Some(v) = self.volts {
            s.push_str(&format!(";volts={v}"));
        }
        s
    }
}

struct Filter {
    kind: u32,
    mask: Vec<u8>,
    pattern: Vec<u8>,
    flow: Vec<u8>,
}

impl Filter {
    fn matches(&self, data: &[u8]) -> bool {
        self.mask
            .iter()
            .zip(&self.pattern)
            .enumerate()
            .all(|(i, (m, p))| data.get(i).is_some_and(|d| d & m == p & m))
    }
}

struct Out {
    rx_status: u32,
    data: Vec<u8>,
    at: Instant,
}

enum Medium {
    Can {
        port: NetPort,
        reassembly: BTreeMap<CanId, Reassembler>,
    },
    Kline {
        line: SimKLine,
        last: Option<Instant>,
    },
}

struct Chan {
    protocol: u32,
    flags: u32,
    baud: u32,
    filters: BTreeMap<u32, Filter>,
    next_filter: u32,
    queue: VecDeque<Out>,
    loopback: bool,
    block_size: u8,
    st_min: u8,
    p3_min: Duration,
    medium: Medium,
    opened: Instant,
}

struct Sim {
    runner: Option<Runner>,
    kline: Option<Arc<Mutex<KlineEcu>>>,
    volts_mv: u32,
    channels: BTreeMap<c_ulong, Arc<Mutex<Chan>>>,
    next_channel: c_ulong,
    opened: Option<Instant>,
}

static SIM: LazyLock<Mutex<Sim>> = LazyLock::new(|| {
    Mutex::new(Sim {
        runner: None,
        kline: None,
        volts_mv: DEFAULT_VOLTS_MV,
        channels: BTreeMap::new(),
        next_channel: FIRST_CHANNEL,
        opened: None,
    })
});

static LAST_ERROR: Mutex<String> = Mutex::new(String::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

type Status = Result<(), (i32, String)>;

fn fail(code: i32, why: impl Into<String>) -> (i32, String) {
    (code, why.into())
}

fn guarded(f: impl FnOnce() -> Status) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => {
            lock(&LAST_ERROR).clear();
            ffi::STATUS_NOERROR
        }
        Ok(Err((code, why))) => {
            *lock(&LAST_ERROR) = why;
            code
        }
        Err(_) => {
            *lock(&LAST_ERROR) = "the simulator panicked".into();
            ffi::ERR_FAILED
        }
    }
}

fn channel(id: c_ulong) -> Result<Arc<Mutex<Chan>>, (i32, String)> {
    lock(&SIM).channels.get(&id).cloned().ok_or_else(|| {
        fail(
            ffi::ERR_INVALID_CHANNEL_ID,
            format!("channel {id} is not open"),
        )
    })
}

fn start(options: &Options) -> Result<Runner, String> {
    let mut file = can_net_sim::shipped::resolve(&options.network).map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    if options.allow_clear || options.refuse_clear {
        for m in &mut file.modules {
            m.refuse_clear = options.refuse_clear;
        }
    }
    if let Some(v) = options.volts {
        let mv = (v * 1000.0).round().clamp(0.0, 65535.0) as u16;
        for m in &mut file.modules {
            for d in m.dids.iter_mut().filter(|d| d.id == "F442") {
                d.hex = Some(format!("{mv:04X}"));
                d.text = None;
            }
        }
    }
    Ok(Runner::start(Network::new(file)))
}

fn options_text(given: Option<String>) -> String {
    given
        .filter(|t| !t.trim().is_empty())
        .or_else(|| std::env::var(OPTIONS_ENV).ok())
        .unwrap_or_default()
}

fn open(name: *const c_void, device: *mut c_ulong) -> Status {
    if device.is_null() {
        return Err(fail(ffi::ERR_NULL_PARAMETER, "pDeviceID is null"));
    }
    let given = if name.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(name.cast::<c_char>()) }
                .to_string_lossy()
                .into_owned(),
        )
    };
    let text = options_text(given);
    let options = Options::parse(&text).map_err(|e| fail(ffi::ERR_FAILED, e))?;
    let mut sim = lock(&SIM);
    if sim.runner.is_some() {
        return Err(fail(
            ffi::ERR_DEVICE_IN_USE,
            "the simulated device is already open",
        ));
    }
    let runner = start(&options).map_err(|e| {
        fail(
            ffi::ERR_DEVICE_NOT_CONNECTED,
            format!("network {}: {e}", options.network),
        )
    })?;
    sim.runner = Some(runner);
    sim.kline = Some(Arc::new(Mutex::new(KlineEcu::default())));
    sim.volts_mv = options
        .volts
        .map(|v| (v * 1000.0).round().max(0.0) as u32)
        .unwrap_or(DEFAULT_VOLTS_MV);
    sim.opened = Some(Instant::now());
    unsafe { *device = DEVICE_ID };
    Ok(())
}

fn close(device: c_ulong) -> Status {
    let mut sim = lock(&SIM);
    if device != DEVICE_ID || sim.runner.is_none() {
        return Err(fail(
            ffi::ERR_INVALID_DEVICE_ID,
            format!("device {device} is not open"),
        ));
    }
    sim.channels.clear();
    if let Some(r) = sim.runner.take() {
        r.stop();
    }
    sim.kline = None;
    Ok(())
}

fn connect(device: c_ulong, protocol: u32, flags: u32, baud: u32, out: *mut c_ulong) -> Status {
    if out.is_null() {
        return Err(fail(ffi::ERR_NULL_PARAMETER, "pChannelID is null"));
    }
    let mut sim = lock(&SIM);
    let Some(runner) = sim.runner.clone() else {
        return Err(fail(
            ffi::ERR_INVALID_DEVICE_ID,
            format!("device {device} is not open"),
        ));
    };
    if device != DEVICE_ID {
        return Err(fail(
            ffi::ERR_INVALID_DEVICE_ID,
            format!("device {device} is not open"),
        ));
    }
    let medium = match protocol {
        ffi::CAN | ffi::ISO15765 => {
            let bitrate = runner.with(|n| n.file.buses[n.tester_bus].bitrate);
            if baud != bitrate {
                return Err(fail(
                    ffi::ERR_INVALID_BAUDRATE,
                    format!("the simulated bus runs at {bitrate} bit/s, not {baud}"),
                ));
            }
            if sim.channels.values().any(|c| lock(c).protocol == protocol) {
                return Err(fail(
                    ffi::ERR_CHANNEL_IN_USE,
                    format!("a {} channel is already open", ffi::protocol_name(protocol)),
                ));
            }
            let port = runner.port("j2534 simulator");
            port.set_listening(true);
            port.drain();
            Medium::Can {
                port,
                reassembly: BTreeMap::new(),
            }
        }
        ffi::ISO9141 | ffi::ISO14230 => {
            if baud != KLINE_BAUD {
                return Err(fail(
                    ffi::ERR_INVALID_BAUDRATE,
                    format!("the simulated K-line runs at {KLINE_BAUD} baud, not {baud}"),
                ));
            }
            if sim
                .channels
                .values()
                .any(|c| matches!(lock(c).medium, Medium::Kline { .. }))
            {
                return Err(fail(
                    ffi::ERR_CHANNEL_IN_USE,
                    "the K-line is already in use by another channel",
                ));
            }
            let ecu = sim.kline.clone().expect("set at open");
            Medium::Kline {
                line: SimKLine::attach(ecu).without_echo().with_idle_bus(),
                last: None,
            }
        }
        other => {
            return Err(fail(
                ffi::ERR_INVALID_PROTOCOL_ID,
                format!(
                    "the simulator has no {} ({other}) channel",
                    ffi::protocol_name(other)
                ),
            ));
        }
    };
    let id = sim.next_channel;
    sim.next_channel += 1;
    let opened = sim.opened.unwrap_or_else(Instant::now);
    sim.channels.insert(
        id,
        Arc::new(Mutex::new(Chan {
            protocol,
            flags,
            baud,
            filters: BTreeMap::new(),
            next_filter: 1,
            queue: VecDeque::new(),
            loopback: false,
            block_size: 0,
            st_min: 0,
            p3_min: Duration::from_millis(55),
            medium,
            opened,
        })),
    );
    unsafe { *out = id };
    Ok(())
}

fn disconnect(id: c_ulong) -> Status {
    match lock(&SIM).channels.remove(&id) {
        Some(_) => Ok(()),
        None => Err(fail(
            ffi::ERR_INVALID_CHANNEL_ID,
            format!("channel {id} is not open"),
        )),
    }
}

fn can_id(data: &[u8], flags: u32) -> Option<(CanId, &[u8])> {
    let raw = u32::from_be_bytes(data.get(..4)?.try_into().ok()?);
    let id = if flags & ffi::CAN_29BIT_ID != 0 || raw > 0x7FF {
        CanId::extended(raw)
    } else {
        CanId::standard(raw)
    };
    Some((id, &data[4..]))
}

fn functional(id: CanId) -> bool {
    id.raw() == 0x7DF || id.raw() == 0x18DB_33F1
}

impl Chan {
    fn push(&mut self, rx_status: u32, data: Vec<u8>) {
        self.queue.push_back(Out {
            rx_status,
            data,
            at: Instant::now(),
        });
    }

    fn id_status(id: CanId) -> u32 {
        if id.is_extended() {
            ffi::CAN_29BIT_ID
        } else {
            0
        }
    }

    fn passes(&self, data: &[u8]) -> bool {
        let pass = self
            .filters
            .values()
            .any(|f| f.kind != ffi::BLOCK_FILTER && f.matches(data));
        let block = self
            .filters
            .values()
            .any(|f| f.kind == ffi::BLOCK_FILTER && f.matches(data));
        pass && !block
    }

    fn flow_filter_for_rx(&self, id: CanId) -> Option<Vec<u8>> {
        let bytes = id.raw().to_be_bytes();
        self.filters
            .values()
            .find(|f| f.kind == ffi::FLOW_CONTROL_FILTER && f.matches(&bytes))
            .map(|f| f.flow.clone())
    }

    fn partner_of_tx(&self, id: CanId) -> Option<CanId> {
        let bytes = id.raw().to_be_bytes();
        self.filters
            .values()
            .find(|f| f.kind == ffi::FLOW_CONTROL_FILTER && f.flow.get(..4) == Some(&bytes[..]))
            .and_then(|f| can_id(&f.pattern, Self::id_status(id)).map(|(i, _)| i))
    }

    fn on_frame(&mut self, frame: CanFrame) {
        let mut data = frame.id.raw().to_be_bytes().to_vec();
        if self.protocol == ffi::CAN {
            data.extend_from_slice(&frame.data);
            if self.passes(&data) {
                self.push(Self::id_status(frame.id), data);
            }
            return;
        }
        let Some(flow) = self.flow_filter_for_rx(frame.id) else {
            return;
        };
        let first = frame.data.first().is_some_and(|p| p >> 4 == 1);
        let (bs, st) = (self.block_size, self.st_min);
        let Medium::Can { port, reassembly } = &mut self.medium else {
            return;
        };
        let fed = reassembly
            .entry(frame.id)
            .or_insert_with(|| Reassembler::new(bs))
            .feed(frame.id, &frame.data);
        match fed {
            Ok(Fed::Message(payload)) => {
                data.extend(payload);
                self.push(Self::id_status(frame.id), data);
            }
            Ok(Fed::SendFlowControl) => {
                if let Some((to, _)) = can_id(&flow, Self::id_status(frame.id)) {
                    let mut fc = FlowControl::continue_to_send(bs, st).encode(Some(0));
                    fc.resize(8, 0);
                    port.send_frame(CanFrame::new(to, &fc));
                }
                if first {
                    self.push(Self::id_status(frame.id) | ffi::START_OF_MESSAGE, data);
                }
            }
            _ => {}
        }
    }

    fn pump(&mut self, wait: Duration) {
        let frame = match &self.medium {
            Medium::Can { port, .. } => port.recv_frame(wait).map(|(_, f)| f),
            Medium::Kline { .. } => {
                thread::sleep(wait.min(Duration::from_millis(5)));
                None
            }
        };
        if let Some(f) = frame {
            self.on_frame(f);
        }
    }

    fn wait_flow(&mut self, from: CanId) -> Result<FlowControl, (i32, String)> {
        let deadline = Instant::now() + Duration::from_millis(1000);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(fail(
                    ffi::ERR_TIMEOUT,
                    format!("no flow control frame from {from}"),
                ));
            }
            let Medium::Can { port, .. } = &self.medium else {
                unreachable!("can only")
            };
            let Some((_, f)) = port.recv_frame(left) else {
                continue;
            };
            if f.id == from
                && let Ok(Pci::Flow(fc)) = parse_pci(&f.data)
            {
                return Ok(fc);
            }
            self.on_frame(f);
        }
    }

    fn write_iso15765(&mut self, flags: u32, data: &[u8]) -> Status {
        let Some((id, payload)) = can_id(data, flags) else {
            return Err(fail(
                ffi::ERR_INVALID_MSG,
                "the message has no 4 byte CAN id",
            ));
        };
        let pad = (flags & ffi::ISO15765_FRAME_PAD != 0).then_some(0u8);
        let frames =
            segment(payload, pad).map_err(|e| fail(ffi::ERR_INVALID_MSG, e.to_string()))?;
        let partner = self.partner_of_tx(id);
        if partner.is_none() && !(functional(id) && frames.len() == 1) {
            return Err(fail(
                ffi::ERR_NO_FLOW_CONTROL,
                format!("no flow control filter sends to {id}"),
            ));
        }
        let send = |chan: &Chan, f: &[u8]| {
            if let Medium::Can { port, .. } = &chan.medium {
                port.send_frame(CanFrame::new(id, f));
            }
        };
        let mut it = frames.into_iter();
        let first = it.next().expect("segment gives one frame at least");
        send(self, &first);
        let mut rest: Vec<Vec<u8>> = it.collect();
        while !rest.is_empty() {
            let fc = self.wait_flow(partner.expect("checked above"))?;
            let take = if fc.block_size == 0 {
                rest.len()
            } else {
                usize::from(fc.block_size).min(rest.len())
            };
            for f in rest.drain(..take) {
                send(self, &f);
                let gap = fc.separation();
                if !gap.is_zero() {
                    thread::sleep(gap);
                }
            }
        }
        self.push(
            Self::id_status(id) | ffi::TX_DONE,
            id.raw().to_be_bytes().to_vec(),
        );
        Ok(())
    }

    fn write_can(&mut self, flags: u32, data: &[u8]) -> Status {
        let Some((id, payload)) = can_id(data, flags) else {
            return Err(fail(
                ffi::ERR_INVALID_MSG,
                "the message has no 4 byte CAN id",
            ));
        };
        if payload.len() > 8 {
            return Err(fail(
                ffi::ERR_INVALID_MSG,
                format!("a CAN frame carries 8 bytes, not {}", payload.len()),
            ));
        }
        if let Medium::Can { port, .. } = &self.medium {
            port.send_frame(CanFrame::new(id, payload));
        }
        if self.loopback {
            self.push(Self::id_status(id) | ffi::TX_MSG_TYPE, data.to_vec());
        }
        Ok(())
    }

    fn kline_idle(last: &Option<Instant>, gap: Duration) {
        if let Some(t) = last {
            let wait = gap.saturating_sub(t.elapsed());
            if !wait.is_zero() {
                thread::sleep(wait);
            }
        }
    }

    fn kline_send(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, (i32, String)> {
        let checked = self.flags & ffi::ISO9141_NO_CHECKSUM == 0;
        let p3 = self.p3_min;
        let Medium::Kline { line, last } = &mut self.medium else {
            unreachable!("k-line only")
        };
        Self::kline_idle(last, p3);
        let mut frame = bytes.to_vec();
        if checked {
            frame.push(checksum(bytes));
        }
        for b in &frame {
            line.write_byte(*b)
                .map_err(|e| fail(ffi::ERR_FAILED, e.to_string()))?;
        }
        let mut got = Vec::new();
        while let Ok(Some(b)) = line.read_byte(Duration::ZERO) {
            got.push(b);
        }
        *last = Some(Instant::now());
        let mut out = Vec::new();
        let mut rest = got.as_slice();
        while let Some(n) = expected_len(rest) {
            if rest.len() < n {
                break;
            }
            let (f, tail) = rest.split_at(n);
            out.push(if checked {
                f[..n - 1].to_vec()
            } else {
                f.to_vec()
            });
            rest = tail;
        }
        Ok(out)
    }

    fn write_kline(&mut self, data: &[u8]) -> Status {
        if data.is_empty() {
            return Err(fail(ffi::ERR_INVALID_MSG, "empty message"));
        }
        for f in self.kline_send(data)? {
            self.push(0, f);
        }
        Ok(())
    }

    fn fast_init(&mut self, request: &[u8]) -> Result<Vec<u8>, (i32, String)> {
        {
            let Medium::Kline { line, last } = &mut self.medium else {
                return Err(fail(
                    ffi::ERR_NOT_SUPPORTED,
                    "FAST_INIT is for ISO 9141 and ISO 14230 channels",
                ));
            };
            Self::kline_idle(last, KLINE_IDLE);
            line.wake_up(Duration::from_millis(25), Duration::from_millis(50))
                .map_err(|e| fail(ffi::ERR_FAILED, e.to_string()))?;
        }
        let answers = self.kline_send(request)?;
        answers
            .into_iter()
            .next()
            .ok_or_else(|| fail(ffi::ERR_TIMEOUT, "no ECU answered the fast init"))
    }

    fn five_baud_init(&mut self, address: u8) -> Result<[u8; 2], (i32, String)> {
        let Medium::Kline { line, last } = &mut self.medium else {
            return Err(fail(
                ffi::ERR_NOT_SUPPORTED,
                "FIVE_BAUD_INIT is for ISO 9141 and ISO 14230 channels",
            ));
        };
        Self::kline_idle(last, KLINE_IDLE);
        let err = |e: kwp::KwpError| fail(ffi::ERR_FAILED, e.to_string());
        line.send_5baud(address).map_err(err)?;
        let mut next = || line.read_byte(Duration::ZERO).ok().flatten();
        let (Some(0x55), Some(kb1), Some(kb2)) = (next(), next(), next()) else {
            *last = Some(Instant::now());
            return Err(fail(
                ffi::ERR_TIMEOUT,
                format!("no ECU answered the 5 baud address {address:02X}"),
            ));
        };
        line.write_byte(!kb2).map_err(err)?;
        let inverted = line.read_byte(Duration::ZERO).ok().flatten();
        *last = Some(Instant::now());
        if inverted != Some(!address) {
            return Err(fail(
                ffi::ERR_FAILED,
                format!(
                    "the ECU did not send the inverted address after key bytes {kb1:02X} {kb2:02X}"
                ),
            ));
        }
        Ok([kb1, kb2])
    }
}

fn to_msg(chan: &Chan, out: Out) -> PassThruMsg {
    let mut m = PassThruMsg {
        protocol_id: chan.protocol.into(),
        rx_status: out.rx_status.into(),
        timestamp: out.at.duration_since(chan.opened).as_micros() as c_ulong,
        data_size: out.data.len().min(ffi::DATA_LEN) as c_ulong,
        ..PassThruMsg::default()
    };
    let n = out.data.len().min(ffi::DATA_LEN);
    m.data[..n].copy_from_slice(&out.data[..n]);
    m
}

fn read(id: c_ulong, msgs: *mut PassThruMsg, count: *mut c_ulong, timeout: c_ulong) -> Status {
    if msgs.is_null() || count.is_null() {
        return Err(fail(ffi::ERR_NULL_PARAMETER, "pMsg or pNumMsgs is null"));
    }
    let chan = channel(id)?;
    let mut chan = lock(&chan);
    let want = unsafe { *count } as usize;
    let deadline = Instant::now() + Duration::from_secs_f64(timeout as f64 / 1000.0);
    let mut got = 0usize;
    loop {
        while got < want
            && let Some(out) = chan.queue.pop_front()
        {
            let m = to_msg(&chan, out);
            unsafe { msgs.add(got).write(m) };
            got += 1;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if got >= want || left.is_zero() {
            break;
        }
        chan.pump(left);
    }
    unsafe { *count = got as c_ulong };
    match (got, timeout) {
        (0, 0) => Err(fail(ffi::ERR_BUFFER_EMPTY, "no message waiting")),
        (0, _) => Err(fail(ffi::ERR_TIMEOUT, "no message within the timeout")),
        _ => Ok(()),
    }
}

fn write(id: c_ulong, msgs: *const PassThruMsg, count: *mut c_ulong) -> Status {
    if msgs.is_null() || count.is_null() {
        return Err(fail(ffi::ERR_NULL_PARAMETER, "pMsg or pNumMsgs is null"));
    }
    let chan = channel(id)?;
    let mut chan = lock(&chan);
    let n = unsafe { *count } as usize;
    let mut sent = 0;
    let result = (|| {
        for i in 0..n {
            let m = unsafe { &*msgs.add(i) };
            if m.protocol_id as u32 != chan.protocol {
                return Err(fail(
                    ffi::ERR_MSG_PROTOCOL_ID,
                    format!(
                        "message protocol {} on a {} channel",
                        m.protocol_id,
                        ffi::protocol_name(chan.protocol)
                    ),
                ));
            }
            let flags = m.tx_flags as u32;
            let data = m.bytes().to_vec();
            match chan.protocol {
                ffi::ISO15765 => chan.write_iso15765(flags, &data)?,
                ffi::CAN => chan.write_can(flags, &data)?,
                _ => chan.write_kline(&data)?,
            }
            sent += 1;
        }
        Ok(())
    })();
    unsafe { *count = sent };
    result
}

fn msg_bytes(m: *const PassThruMsg) -> Option<Vec<u8>> {
    (!m.is_null()).then(|| unsafe { &*m }.bytes().to_vec())
}

fn start_filter(
    id: c_ulong,
    kind: u32,
    mask: *const PassThruMsg,
    pattern: *const PassThruMsg,
    flow: *const PassThruMsg,
    out: *mut c_ulong,
) -> Status {
    if out.is_null() {
        return Err(fail(ffi::ERR_NULL_PARAMETER, "pMsgID is null"));
    }
    let chan = channel(id)?;
    let mut chan = lock(&chan);
    let (Some(mask), Some(pattern)) = (msg_bytes(mask), msg_bytes(pattern)) else {
        return Err(fail(ffi::ERR_NULL_PARAMETER, "mask or pattern is null"));
    };
    if mask.len() != pattern.len() {
        return Err(fail(
            ffi::ERR_INVALID_MSG,
            "mask and pattern differ in length",
        ));
    }
    let flow = msg_bytes(flow).unwrap_or_default();
    match kind {
        ffi::FLOW_CONTROL_FILTER if chan.protocol != ffi::ISO15765 => {
            return Err(fail(
                ffi::ERR_INVALID_MSG,
                "a flow control filter needs an ISO 15765 channel",
            ));
        }
        ffi::FLOW_CONTROL_FILTER if flow.len() != 4 || mask.len() != 4 => {
            return Err(fail(
                ffi::ERR_INVALID_MSG,
                "a flow control filter needs 4 byte CAN ids",
            ));
        }
        ffi::PASS_FILTER | ffi::BLOCK_FILTER | ffi::FLOW_CONTROL_FILTER => {}
        other => {
            return Err(fail(
                ffi::ERR_FAILED,
                format!("filter type {other} is not pass, block or flow control"),
            ));
        }
    }
    if kind == ffi::FLOW_CONTROL_FILTER
        && chan
            .filters
            .values()
            .any(|f| f.kind == kind && (f.pattern == pattern || f.flow == flow))
    {
        return Err(fail(
            ffi::ERR_NOT_UNIQUE,
            "a flow control filter for that id is already set",
        ));
    }
    let fid = chan.next_filter;
    chan.next_filter += 1;
    chan.filters.insert(
        fid,
        Filter {
            kind,
            mask,
            pattern,
            flow,
        },
    );
    unsafe { *out = fid.into() };
    Ok(())
}

fn stop_filter(id: c_ulong, filter: c_ulong) -> Status {
    let chan = channel(id)?;
    let mut chan = lock(&chan);
    match chan.filters.remove(&(filter as u32)) {
        Some(_) => Ok(()),
        None => Err(fail(
            ffi::ERR_INVALID_FILTER_ID,
            format!("filter {filter} is not set"),
        )),
    }
}

fn config(chan: &mut Chan, list: *const SConfigList, set: bool) -> Status {
    if list.is_null() {
        return Err(fail(ffi::ERR_NULL_PARAMETER, "pInput is null"));
    }
    let list = unsafe { &*list };
    if list.config_ptr.is_null() && list.num_of_params > 0 {
        return Err(fail(ffi::ERR_NULL_PARAMETER, "ConfigPtr is null"));
    }
    for i in 0..list.num_of_params as usize {
        let item = unsafe { &mut *list.config_ptr.add(i) };
        let value = item.value as u32;
        let p = item.parameter as u32;
        match (p, set) {
            (ffi::DATA_RATE, false) => item.value = chan.baud.into(),
            (ffi::DATA_RATE, true) if value == chan.baud => {}
            (ffi::DATA_RATE, true) => {
                return Err(fail(
                    ffi::ERR_INVALID_BAUDRATE,
                    format!("the simulated bus cannot change to {value}"),
                ));
            }
            (ffi::LOOPBACK, false) => item.value = c_ulong::from(chan.loopback),
            (ffi::LOOPBACK, true) => chan.loopback = value != 0,
            (ffi::P3_MIN, false) => item.value = (chan.p3_min.as_millis() as c_ulong) * 2,
            (ffi::P3_MIN, true) => chan.p3_min = Duration::from_micros(u64::from(value) * 500),
            (ffi::ISO15765_BS, false) => item.value = chan.block_size.into(),
            (ffi::ISO15765_BS, true) => chan.block_size = value.min(255) as u8,
            (ffi::ISO15765_STMIN, false) => item.value = chan.st_min.into(),
            (ffi::ISO15765_STMIN, true) => chan.st_min = value.min(255) as u8,
            _ => {
                return Err(fail(
                    ffi::ERR_NOT_SUPPORTED,
                    format!("configuration parameter 0x{p:02X} is not simulated"),
                ));
            }
        }
    }
    Ok(())
}

fn ioctl(id: c_ulong, ioctl: u32, input: *const c_void, output: *mut c_void) -> Status {
    if ioctl == ffi::READ_VBATT {
        if output.is_null() {
            return Err(fail(ffi::ERR_NULL_PARAMETER, "pOutput is null"));
        }
        let sim = lock(&SIM);
        if sim.runner.is_none() {
            return Err(fail(
                ffi::ERR_DEVICE_NOT_CONNECTED,
                "the device is not open",
            ));
        }
        unsafe { *output.cast::<c_ulong>() = sim.volts_mv.into() };
        return Ok(());
    }
    let chan = channel(id)?;
    let mut chan = lock(&chan);
    match ioctl {
        ffi::GET_CONFIG => config(&mut chan, input.cast(), false),
        ffi::SET_CONFIG => config(&mut chan, input.cast(), true),
        ffi::CLEAR_RX_BUFFER | ffi::CLEAR_TX_BUFFER => {
            chan.queue.clear();
            if let Medium::Can { port, .. } = &chan.medium {
                port.drain();
            }
            Ok(())
        }
        ffi::CLEAR_MSG_FILTERS => {
            chan.filters.clear();
            Ok(())
        }
        ffi::FAST_INIT => {
            if input.is_null() || output.is_null() {
                return Err(fail(ffi::ERR_NULL_PARAMETER, "pInput or pOutput is null"));
            }
            let request = unsafe { &*input.cast::<PassThruMsg>() }.bytes().to_vec();
            let answer = chan.fast_init(&request)?;
            let out = Out {
                rx_status: 0,
                data: answer,
                at: Instant::now(),
            };
            let m = to_msg(&chan, out);
            unsafe { output.cast::<PassThruMsg>().write(m) };
            Ok(())
        }
        ffi::FIVE_BAUD_INIT => {
            if input.is_null() || output.is_null() {
                return Err(fail(ffi::ERR_NULL_PARAMETER, "pInput or pOutput is null"));
            }
            let inp = unsafe { &*input.cast::<SByteArray>() };
            if inp.num_of_bytes != 1 || inp.byte_ptr.is_null() {
                return Err(fail(
                    ffi::ERR_INVALID_MSG,
                    "the 5 baud init takes one address byte",
                ));
            }
            let address = unsafe { *inp.byte_ptr };
            let keys = chan.five_baud_init(address)?;
            let out = unsafe { &mut *output.cast::<SByteArray>() };
            if out.byte_ptr.is_null() || out.num_of_bytes < 2 {
                return Err(fail(
                    ffi::ERR_NULL_PARAMETER,
                    "the output needs room for 2 key bytes",
                ));
            }
            unsafe {
                *out.byte_ptr = keys[0];
                *out.byte_ptr.add(1) = keys[1];
            }
            out.num_of_bytes = 2;
            Ok(())
        }
        other => Err(fail(
            ffi::ERR_INVALID_IOCTL_ID,
            format!("ioctl 0x{other:02X} is not simulated"),
        )),
    }
}

fn write_text(dst: *mut c_char, text: &str) {
    if dst.is_null() {
        return;
    }
    let bytes = text.as_bytes();
    let n = bytes.len().min(79);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<c_char>(), dst, n);
        *dst.add(n) = 0;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruOpen(name: *const c_void, device: *mut c_ulong) -> i32 {
    guarded(|| open(name, device))
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruClose(device: c_ulong) -> i32 {
    guarded(|| close(device))
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruConnect(
    device: c_ulong,
    protocol: c_ulong,
    flags: c_ulong,
    baud: c_ulong,
    channel: *mut c_ulong,
) -> i32 {
    guarded(|| connect(device, protocol as u32, flags as u32, baud as u32, channel))
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruDisconnect(channel: c_ulong) -> i32 {
    guarded(|| disconnect(channel))
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruReadMsgs(
    channel: c_ulong,
    msgs: *mut PassThruMsg,
    count: *mut c_ulong,
    timeout: c_ulong,
) -> i32 {
    guarded(|| read(channel, msgs, count, timeout))
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruWriteMsgs(
    channel: c_ulong,
    msgs: *const PassThruMsg,
    count: *mut c_ulong,
    _timeout: c_ulong,
) -> i32 {
    guarded(|| write(channel, msgs, count))
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruStartPeriodicMsg(
    _channel: c_ulong,
    _msg: *const PassThruMsg,
    _id: *mut c_ulong,
    _interval: c_ulong,
) -> i32 {
    guarded(|| {
        Err(fail(
            ffi::ERR_NOT_SUPPORTED,
            "periodic messages are not simulated",
        ))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruStopPeriodicMsg(_channel: c_ulong, _id: c_ulong) -> i32 {
    guarded(|| {
        Err(fail(
            ffi::ERR_NOT_SUPPORTED,
            "periodic messages are not simulated",
        ))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruStartMsgFilter(
    channel: c_ulong,
    kind: c_ulong,
    mask: *const PassThruMsg,
    pattern: *const PassThruMsg,
    flow: *const PassThruMsg,
    id: *mut c_ulong,
) -> i32 {
    guarded(|| start_filter(channel, kind as u32, mask, pattern, flow, id))
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruStopMsgFilter(channel: c_ulong, id: c_ulong) -> i32 {
    guarded(|| stop_filter(channel, id))
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruSetProgrammingVoltage(
    _device: c_ulong,
    _pin: c_ulong,
    _voltage: c_ulong,
) -> i32 {
    guarded(|| {
        Err(fail(
            ffi::ERR_NOT_SUPPORTED,
            "the simulator has no programming voltage",
        ))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruReadVersion(
    _device: c_ulong,
    firmware: *mut c_char,
    dll: *mut c_char,
    api: *mut c_char,
) -> i32 {
    guarded(|| {
        write_text(firmware, "vehiclebench simulator");
        write_text(dll, env!("CARGO_PKG_VERSION"));
        write_text(api, "04.04");
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruGetLastError(text: *mut c_char) -> i32 {
    if text.is_null() {
        return ffi::ERR_NULL_PARAMETER;
    }
    let last = lock(&LAST_ERROR).clone();
    write_text(text, &last);
    ffi::STATUS_NOERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn PassThruIoctl(
    channel: c_ulong,
    id: c_ulong,
    input: *const c_void,
    output: *mut c_void,
) -> i32 {
    guarded(|| ioctl(channel, id as u32, input, output))
}

#[cfg(test)]
mod env_tests {
    use super::*;

    #[test]
    fn only_the_vehiclebench_options_variable_is_read() {
        let old = concat!("DIAG", "BENCH_J2534_SIM_OPTIONS");
        unsafe {
            std::env::remove_var(OPTIONS_ENV);
            std::env::set_var(old, "volts=9");
        }
        assert_eq!(options_text(None), "");
        unsafe { std::env::set_var(OPTIONS_ENV, "volts=12") };
        assert_eq!(options_text(None), "volts=12");
        unsafe {
            std::env::remove_var(OPTIONS_ENV);
            std::env::remove_var(old);
        }
    }
}
