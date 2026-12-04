use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use can_net_sim::{NetPort, Network, Runner};
use isotp::{CanFrame, CanId};
use kline_sim::{KlineEcu, SimKLine};
use kwp::{KLine, expected_len};
use link::{Link, LinkError, PipeLink, pipe_links};
use xtool::{
    CommTimes, Command, Deframer, Frame, Header, PROTOCOL_CAN, PROTOCOL_ISO9141, PROTOCOL_KWP2000,
    SETUP_DONE, batch_raw, encode_raw, hex, pack_can, parse_batch, refuse_item, unpack_can,
    voltage_item,
};

pub const DEFAULT_NETWORK: &str = "petrol";
pub const DEFAULT_VOLTS: f32 = 12.6;
pub const FIRMWARE: [u8; 4] = [0x00, 0x00, 0x02, 0x15];
pub const ACK_PAYLOAD: [u8; 4] = [0x01, 0x00, 0x01, 0x00];
pub const SETUP_REFUSED: u8 = 0x01;
pub const CAN_FIRST_WAIT: Duration = Duration::from_millis(30);
pub const CAN_GAP: Duration = Duration::from_millis(5);
pub const KLINE_IDLE: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(2);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    #[default]
    Never,
    Every,
    Frame(u32),
}

impl When {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "all" | "every" | "0" => Ok(When::Every),
            n => n
                .parse::<u32>()
                .map(When::Frame)
                .map_err(|_| format!("{text:?} is not a frame number or all")),
        }
    }

    fn hits(self, n: u32) -> bool {
        match self {
            When::Never => false,
            When::Every => true,
            When::Frame(k) => k == n,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Faults {
    pub lose_ack: When,
    pub bad_check: When,
    pub wrong_seq: When,
}

#[derive(Clone, Debug)]
pub struct SimConfig {
    pub network: Option<String>,
    pub volts: f32,
    pub faults: Faults,
    pub kline: KlineEcu,
}

impl Default for SimConfig {
    fn default() -> Self {
        SimConfig {
            network: Some(DEFAULT_NETWORK.into()),
            volts: DEFAULT_VOLTS,
            faults: Faults::default(),
            kline: KlineEcu::default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub frames: u32,
    pub dropped: Vec<String>,
    pub commands: Vec<String>,
    pub refused: Vec<String>,
}

pub type SharedStats = Arc<Mutex<Stats>>;

enum Bus {
    None,
    Can {
        port: NetPort,
        bitrate: u32,
        wanted: u32,
    },
    Kline {
        line: SimKLine,
        fast: bool,
        woken: bool,
        last: Option<Instant>,
        t3: Duration,
    },
}

pub struct Vci {
    runner: Option<Runner>,
    kline: Arc<Mutex<KlineEcu>>,
    volts: f32,
    faults: Faults,
    bus: Bus,
    timing: CommTimes,
    last_seq: u16,
    stats: SharedStats,
}

pub fn diagnostic_answer(id: CanId) -> bool {
    if id.is_extended() {
        id.raw() & 0x1FFF_FF00 == 0x18DA_F100
    } else {
        (0x7E8..=0x7EF).contains(&id.raw())
    }
}

fn start_network(spec: &str) -> Result<Runner, String> {
    let file = can_net_sim::shipped::resolve(spec).map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    Ok(Runner::start(Network::new(file)))
}

impl Vci {
    pub fn new(config: SimConfig) -> Result<Self, String> {
        let runner = match &config.network {
            Some(n) => Some(start_network(n)?),
            None => None,
        };
        Ok(Self::with_runner(runner, config))
    }

    pub fn with_runner(runner: Option<Runner>, config: SimConfig) -> Self {
        Vci {
            runner,
            kline: Arc::new(Mutex::new(config.kline)),
            volts: config.volts,
            faults: config.faults,
            bus: Bus::None,
            timing: CommTimes {
                t1: 20,
                t2: 50,
                t3: 55,
                t4: 5,
            },
            last_seq: 0,
            stats: SharedStats::default(),
        }
    }

    pub fn stats(&self) -> SharedStats {
        self.stats.clone()
    }

    pub fn runner(&self) -> Option<&Runner> {
        self.runner.as_ref()
    }

    pub fn kline_ecu(&self) -> Arc<Mutex<KlineEcu>> {
        self.kline.clone()
    }

    fn note(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.stats.lock().unwrap_or_else(|e| e.into_inner()));
    }

    pub fn answer_items(&mut self, payload: &[u8]) -> Vec<Vec<u8>> {
        let items = match parse_batch(payload) {
            Ok(i) => i,
            Err(e) => {
                self.note(|s| s.dropped.push(format!("bad batch {}: {e}", hex(payload))));
                return vec![vec![SETUP_REFUSED]];
            }
        };
        let mut out = Vec::new();
        for item in items {
            if let Err(e) = refuse_item(&item) {
                self.note(|s| s.refused.push(e));
                out.push(vec![SETUP_REFUSED]);
                continue;
            }
            match Command::parse(&item) {
                Ok(c) => {
                    self.note(|s| s.commands.push(c.to_string()));
                    out.extend(self.run(c));
                }
                Err(e) => {
                    self.note(|s| s.dropped.push(e));
                    out.push(vec![SETUP_REFUSED]);
                }
            }
        }
        out
    }

    fn run(&mut self, c: Command) -> Vec<Vec<u8>> {
        let ok = || vec![vec![SETUP_DONE]];
        match c {
            Command::LinkTest => vec![vec![0x00, 0x00]],
            Command::Voltage => vec![voltage_item(self.volts)],
            Command::FirmwareVersion => vec![FIRMWARE.to_vec()],
            Command::SelectProtocol { protocol, flag } => self.select(protocol, flag),
            Command::CanSpeed { nominal, .. } => match &mut self.bus {
                Bus::Can { wanted, .. } => {
                    *wanted = nominal;
                    ok()
                }
                _ => vec![vec![SETUP_REFUSED]],
            },
            Command::SerialSpeed { baud, .. } => match &mut self.bus {
                Bus::Kline { line, .. } => match line.set_baud(baud) {
                    Ok(()) => ok(),
                    Err(_) => vec![vec![SETUP_REFUSED]],
                },
                _ => vec![vec![SETUP_REFUSED]],
            },
            Command::Timing(t) => {
                self.timing = t;
                if let Bus::Kline { t3, .. } = &mut self.bus {
                    *t3 = Duration::from_millis(u64::from(t.t3));
                }
                ok()
            }
            Command::FlowControl(false) => ok(),
            Command::FlowControl(true) => vec![vec![SETUP_REFUSED]],
            Command::Termination(_) | Command::KlinePin(_) => ok(),
            Command::FiveBaudInit { address, .. } => vec![self.five_baud(address)],
            Command::SendFrame { frame, .. } => self.send_frame(&frame),
        }
    }

    fn select(&mut self, protocol: u8, flag: u8) -> Vec<Vec<u8>> {
        self.bus = match protocol {
            PROTOCOL_CAN => {
                let Some(runner) = &self.runner else {
                    return vec![vec![SETUP_REFUSED]];
                };
                let bitrate = runner.with(|n| n.file.buses[n.tester_bus].bitrate);
                let port = runner.port("xtool simulator");
                port.set_listening(true);
                port.drain();
                Bus::Can {
                    port,
                    bitrate,
                    wanted: bitrate,
                }
            }
            PROTOCOL_KWP2000 | PROTOCOL_ISO9141 => Bus::Kline {
                line: SimKLine::attach(self.kline.clone())
                    .without_echo()
                    .with_idle_bus(),
                fast: protocol == PROTOCOL_KWP2000 && flag == xtool::FAST_INIT_FLAG,
                woken: false,
                last: None,
                t3: Duration::from_millis(u64::from(self.timing.t3)),
            },
            _ => return vec![vec![SETUP_REFUSED]],
        };
        vec![vec![SETUP_DONE]]
    }

    fn five_baud(&mut self, address: u8) -> Vec<u8> {
        let Bus::Kline { line, last, .. } = &mut self.bus else {
            return Vec::new();
        };
        wait_idle(last, KLINE_IDLE);
        if line.send_5baud(address).is_err() {
            return Vec::new();
        }
        let mut next = || line.read_byte(Duration::ZERO).ok().flatten();
        let (Some(0x55), Some(kb1), Some(kb2)) = (next(), next(), next()) else {
            *last = Some(Instant::now());
            return Vec::new();
        };
        let _ = line.write_byte(!kb2);
        let _ = line.read_byte(Duration::ZERO);
        *last = Some(Instant::now());
        vec![0x55, kb1, kb2]
    }

    fn send_frame(&mut self, frame: &[u8]) -> Vec<Vec<u8>> {
        match &mut self.bus {
            Bus::None => Vec::new(),
            Bus::Can {
                port,
                bitrate,
                wanted,
            } => {
                let Ok((id, data)) = unpack_can(frame) else {
                    return Vec::new();
                };
                if wanted != bitrate {
                    return Vec::new();
                }
                port.send_frame(CanFrame::new(id, &data));
                let mut out = Vec::new();
                let mut wait = CAN_FIRST_WAIT;
                let mut deadline = Instant::now() + wait;
                loop {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    let Some((_, f)) = port.recv_frame(left) else {
                        break;
                    };
                    if diagnostic_answer(f.id) {
                        out.push(pack_can(f.id, &f.data));
                        wait = CAN_GAP;
                        deadline = Instant::now() + wait;
                    }
                }
                out
            }
            Bus::Kline {
                line,
                fast,
                woken,
                last,
                t3,
            } => {
                if *fast && !*woken {
                    wait_idle(last, KLINE_IDLE);
                    let _ = line.wake_up(Duration::from_millis(25), Duration::from_millis(50));
                    *woken = true;
                } else {
                    wait_idle(last, *t3);
                }
                for b in frame {
                    if line.write_byte(*b).is_err() {
                        return Vec::new();
                    }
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
                    out.push(f.to_vec());
                    rest = tail;
                }
                out
            }
        }
    }

    pub fn idle_items(&mut self) -> Vec<Vec<u8>> {
        let Bus::Can {
            port,
            bitrate,
            wanted,
        } = &self.bus
        else {
            return Vec::new();
        };
        if wanted != bitrate {
            port.drain();
            return Vec::new();
        }
        let mut out = Vec::new();
        while let Some((_, f)) = port.recv_frame(Duration::ZERO) {
            if diagnostic_answer(f.id) {
                out.push(pack_can(f.id, &f.data));
            }
        }
        out
    }

    pub fn answer_frames(&mut self, request: &Frame) -> Vec<Vec<u8>> {
        let n = {
            let mut s = self.stats.lock().unwrap_or_else(|e| e.into_inner());
            s.frames += 1;
            s.frames
        };
        self.last_seq = request.seq;
        let mut out = Vec::new();
        if request.header == Header::Host && !self.faults.lose_ack.hits(n) {
            out.push(encode_raw(Header::Answer, request.seq, &ACK_PAYLOAD).expect("small"));
        }
        let items = self.answer_items(&request.payload);
        let seq = if self.faults.wrong_seq.hits(n) {
            request.seq.wrapping_add(0x0100)
        } else {
            request.seq
        };
        let mut data = encode_raw(Header::Answer, seq, &batch_raw(&items)).expect("fits");
        if self.faults.bad_check.hits(n)
            && let Some(last) = data.last_mut()
        {
            *last ^= 0x5A;
        }
        out.push(data);
        out
    }

    pub fn unsolicited_frame(&mut self) -> Option<Vec<u8>> {
        let items = self.idle_items();
        if items.is_empty() {
            return None;
        }
        Some(encode_raw(Header::Answer, self.last_seq, &batch_raw(&items)).expect("fits"))
    }
}

fn wait_idle(last: &Option<Instant>, gap: Duration) {
    if let Some(t) = last {
        let wait = gap.saturating_sub(t.elapsed());
        if !wait.is_zero() {
            thread::sleep(wait);
        }
    }
}

pub fn serve<L: Link>(mut link: L, mut vci: Vci, stop: Arc<AtomicBool>) -> Result<(), LinkError> {
    let mut deframer = Deframer::requests();
    while !stop.load(Ordering::Relaxed) {
        let bytes = match link.read_some(POLL) {
            Ok(b) => b,
            Err(LinkError::Closed { .. }) => return Ok(()),
            Err(e) => return Err(e),
        };
        deframer.push(&bytes);
        while let Some(next) = deframer.pop() {
            match next {
                Ok(frame) => {
                    for a in vci.answer_frames(&frame) {
                        link.send(&a)?;
                    }
                }
                Err(bad) => vci.note(|s| {
                    s.dropped
                        .push(format!("{}: {}", bad.error, hex(&bad.bytes)))
                }),
            }
        }
        let dropped = deframer.take_dropped();
        if !dropped.is_empty() {
            vci.note(|s| s.dropped.push(format!("noise {}", hex(&dropped))));
        }
        if let Some(f) = vci.unsolicited_frame() {
            link.send(&f)?;
        }
    }
    Ok(())
}

pub struct SimHandle {
    pub stats: SharedStats,
    pub runner: Option<Runner>,
    pub kline: Arc<Mutex<KlineEcu>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), LinkError>>>,
}

impl SimHandle {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if let Some(r) = self.runner.take() {
            r.stop();
        }
    }

    pub fn stats(&self) -> Stats {
        self.stats.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for SimHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn spawn_on<L: Link + 'static>(link: L, vci: Vci) -> SimHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stats = vci.stats();
    let runner = vci.runner().cloned();
    let kline = vci.kline_ecu();
    let flag = stop.clone();
    let thread = thread::Builder::new()
        .name("xtool-sim".into())
        .spawn(move || serve(link, vci, flag))
        .expect("spawn xtool-sim");
    SimHandle {
        stats,
        runner,
        kline,
        stop,
        thread: Some(thread),
    }
}

pub fn spawn(config: SimConfig) -> Result<(PipeLink, SimHandle), String> {
    let vci = Vci::new(config)?;
    let (host, device) = pipe_links("xtool simulator pipe");
    Ok((host, spawn_on(device, vci)))
}

#[cfg(unix)]
pub fn spawn_pty(config: SimConfig) -> Result<(String, SimHandle), String> {
    let vci = Vci::new(config)?;
    let (master, slave) = serialport::TTYPort::pair()
        .map_err(|e| format!("could not open a pseudo terminal: {e}"))?;
    let path = serialport::SerialPort::name(&slave)
        .ok_or_else(|| "the pseudo terminal has no name".to_string())?;
    let link = link::serial_from_port(Box::new(master), format!("xtool simulator pty {path}"));
    Ok((
        path,
        spawn_on(
            PtyLink {
                link,
                _slave: slave,
            },
            vci,
        ),
    ))
}

#[cfg(unix)]
struct PtyLink {
    link: link::SerialLink,
    _slave: serialport::TTYPort,
}

#[cfg(unix)]
impl Link for PtyLink {
    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkError> {
        self.link.send(bytes)
    }
    fn read_until(&mut self, delimiter: u8) -> Result<Vec<u8>, LinkError> {
        self.link.read_until(delimiter)
    }
    fn set_timeout(&mut self, timeout: Duration) {
        self.link.set_timeout(timeout)
    }
    fn timeout(&self) -> Duration {
        self.link.timeout()
    }
    fn discard_input(&mut self) -> Result<Vec<u8>, LinkError> {
        self.link.discard_input()
    }
    fn close(&mut self) -> Result<(), LinkError> {
        self.link.close()
    }
    fn describe(&self) -> String {
        self.link.describe()
    }
    fn read_some(&mut self, wait: Duration) -> Result<Vec<u8>, LinkError> {
        self.link.read_some(wait)
    }
}

#[cfg(not(unix))]
pub fn spawn_pty(_config: SimConfig) -> Result<(String, SimHandle), String> {
    Err("pseudo terminals exist only on Unix; use the pipe simulator or a TCP link on this platform".into())
}

pub fn probe_frames() -> [(&'static str, Vec<u8>); 3] {
    let f = |seq, c| xtool::encode(Header::Host, seq, &xtool::batch(&[c])).expect("read only");
    [
        ("link test", f(1, Command::LinkTest)),
        ("battery voltage", f(2, Command::Voltage)),
        ("firmware version", f(3, Command::FirmwareVersion)),
    ]
}
