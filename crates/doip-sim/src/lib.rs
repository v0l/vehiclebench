use std::collections::BTreeMap;
use std::io::Write;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use can_net_sim::{NetworkFile, Runner};
use doip::codec::{
    ACTIVATION_OK, Announcement, EntityStatus, FURTHER_ACTION_NONE, HEADER_LEN,
    HEADER_NACK_PATTERN, Header, Message, NACK_INVALID_SOURCE, NACK_UNKNOWN_TARGET, VERSION_2012,
};
use isotp::{CanChannel, CanId, IsoTpConfig, Transport};

pub const ENTITY: u16 = doip::GATEWAY_ADDRESS;
pub const FUNCTIONAL: u16 = doip::DEFAULT_FUNCTIONAL;
pub const EID: [u8; 6] = [0x02, 0x00, 0x5E, 0x13, 0x40, 0x01];
pub const NO_VIN: &str = "";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Faults {
    pub refuse_activation: Option<u8>,
    pub silent_activation: bool,
    pub no_ack: bool,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub tcp: SocketAddr,
    pub udp: Option<SocketAddr>,
    pub faults: Faults,
    pub max_sockets: usize,
    pub initial_inactivity: Duration,
    pub answer_window: Duration,
    pub pending_window: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            tcp: "127.0.0.1:0".parse().expect("address"),
            udp: Some("127.0.0.1:0".parse().expect("address")),
            faults: Faults::default(),
            max_sockets: 4,
            initial_inactivity: Duration::from_secs(2),
            answer_window: Duration::from_millis(1000),
            pending_window: Duration::from_millis(5000),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub logical: u16,
    pub request: CanId,
    pub response: CanId,
    pub functional: CanId,
    pub padding: Option<u8>,
}

pub fn logical_for(request: CanId) -> Option<u16> {
    isotp::logical_request(request).and_then(CanId::logical_address)
}

pub fn nodes(file: &NetworkFile) -> Vec<Node> {
    file.modules
        .iter()
        .filter(|m| m.gateway.is_none())
        .filter_map(|m| {
            Some(Node {
                name: m.name.clone(),
                logical: logical_for(m.request())?,
                request: m.request(),
                response: m.response(),
                functional: m.functional(),
                padding: m.pad.then_some(m.padding),
            })
        })
        .collect()
}

pub fn vin(file: &NetworkFile) -> String {
    file.modules
        .iter()
        .find_map(|m| m.vin.clone())
        .unwrap_or_else(|| NO_VIN.to_string())
}

#[derive(Default)]
struct Stats {
    activations: AtomicUsize,
    refusals: AtomicUsize,
    diagnostics: AtomicUsize,
    alive_answers: AtomicUsize,
}

struct Client {
    stream: Arc<Mutex<TcpStream>>,
    tester: Option<u16>,
}

struct Shared {
    stop: AtomicBool,
    nodes: Vec<Node>,
    vin: String,
    faults: Mutex<Faults>,
    clients: Mutex<BTreeMap<usize, Client>>,
    next: AtomicUsize,
    stats: Stats,
    config: Config,
}

pub struct SimHandle {
    shared: Arc<Shared>,
    runner: Runner,
    tcp: SocketAddr,
    udp: Option<SocketAddr>,
    threads: Vec<JoinHandle<()>>,
}

impl SimHandle {
    pub fn tcp_addr(&self) -> SocketAddr {
        self.tcp
    }

    pub fn udp_addr(&self) -> Option<SocketAddr> {
        self.udp
    }

    pub fn runner(&self) -> &Runner {
        &self.runner
    }

    pub fn nodes(&self) -> &[Node] {
        &self.shared.nodes
    }

    pub fn vin(&self) -> &str {
        &self.shared.vin
    }

    pub fn set_faults(&self, faults: Faults) {
        *self.shared.faults.lock().unwrap_or_else(|e| e.into_inner()) = faults;
    }

    pub fn activations(&self) -> usize {
        self.shared.stats.activations.load(Ordering::SeqCst)
    }

    pub fn refusals(&self) -> usize {
        self.shared.stats.refusals.load(Ordering::SeqCst)
    }

    pub fn diagnostics(&self) -> usize {
        self.shared.stats.diagnostics.load(Ordering::SeqCst)
    }

    pub fn alive_answers(&self) -> usize {
        self.shared.stats.alive_answers.load(Ordering::SeqCst)
    }

    pub fn alive_check(&self, wait: Duration) -> usize {
        let before = self.alive_answers();
        let streams: Vec<Arc<Mutex<TcpStream>>> = self
            .shared
            .clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|c| c.tester.is_some())
            .map(|c| c.stream.clone())
            .collect();
        for s in &streams {
            let _ = send(s, &Message::AliveRequest);
        }
        let end = Instant::now() + wait;
        while Instant::now() < end && self.alive_answers() - before < streams.len() {
            thread::sleep(Duration::from_millis(2));
        }
        self.alive_answers() - before
    }

    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for c in self
            .shared
            .clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
        {
            let _ = c
                .stream
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .shutdown(Shutdown::Both);
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        self.runner.stop();
    }
}

impl Drop for SimHandle {
    fn drop(&mut self) {
        if !self.threads.is_empty() {
            self.halt();
        }
    }
}

fn send(stream: &Mutex<TcpStream>, m: &Message) -> std::io::Result<()> {
    let mut s = stream.lock().unwrap_or_else(|e| e.into_inner());
    s.write_all(&m.encode(VERSION_2012))?;
    s.flush()
}

pub fn start(runner: Runner, config: Config) -> std::io::Result<SimHandle> {
    let file_nodes = runner.with(|n| nodes(&n.file));
    let vin = runner.with(|n| vin(&n.file));
    let listener = TcpListener::bind(config.tcp)?;
    listener.set_nonblocking(true)?;
    let tcp = listener.local_addr()?;
    let udp_socket = match config.udp {
        Some(mut a) => {
            if a.port() == 0 && a.ip() == tcp.ip() {
                a.set_port(tcp.port());
            }
            let s = UdpSocket::bind(a)?;
            s.set_read_timeout(Some(Duration::from_millis(50)))?;
            Some(s)
        }
        None => None,
    };
    let udp = match &udp_socket {
        Some(s) => Some(s.local_addr()?),
        None => None,
    };
    let shared = Arc::new(Shared {
        stop: AtomicBool::new(false),
        nodes: file_nodes,
        vin,
        faults: Mutex::new(config.faults),
        clients: Mutex::new(BTreeMap::new()),
        next: AtomicUsize::new(0),
        stats: Stats::default(),
        config,
    });
    let mut threads = Vec::new();
    {
        let shared = shared.clone();
        let runner = runner.clone();
        threads.push(
            thread::Builder::new()
                .name("doip-sim-accept".into())
                .spawn(move || accept_loop(listener, shared, runner))?,
        );
    }
    if let Some(socket) = udp_socket {
        let shared = shared.clone();
        threads.push(
            thread::Builder::new()
                .name("doip-sim-udp".into())
                .spawn(move || udp_loop(socket, shared))?,
        );
    }
    Ok(SimHandle {
        shared,
        runner,
        tcp,
        udp,
        threads,
    })
}

pub fn start_network(name: &str, config: Config) -> Result<SimHandle, String> {
    let file = can_net_sim::shipped::resolve(name).map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let runner = Runner::start(can_net_sim::Network::new(file));
    start(runner.clone(), config).map_err(|e| {
        runner.stop();
        format!("could not open the DoIP simulator sockets: {e}")
    })
}

fn announcement(shared: &Shared) -> Message {
    Message::Announcement(Announcement {
        vin: shared.vin.clone(),
        logical: ENTITY,
        eid: EID,
        gid: EID,
        further_action: FURTHER_ACTION_NONE,
        sync: Some(0),
    })
}

fn udp_answer(shared: &Shared, bytes: &[u8]) -> Option<Message> {
    let header = match Header::parse(bytes) {
        Ok(h) => h,
        Err(_) => return Some(Message::HeaderNack(HEADER_NACK_PATTERN)),
    };
    let end = HEADER_LEN + header.length as usize;
    if bytes.len() < end {
        return Some(Message::HeaderNack(doip::codec::HEADER_NACK_LENGTH));
    }
    match Message::decode_payload(header.payload_type, &bytes[HEADER_LEN..end]) {
        Ok(Message::IdRequest) => Some(announcement(shared)),
        Ok(Message::IdRequestVin(v)) if v == shared.vin => Some(announcement(shared)),
        Ok(Message::IdRequestEid(e)) if e == EID => Some(announcement(shared)),
        Ok(Message::IdRequestVin(_)) | Ok(Message::IdRequestEid(_)) => None,
        Ok(Message::EntityStatusRequest) => {
            let open = shared
                .clients
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .len();
            Some(Message::EntityStatusResponse(EntityStatus {
                node_type: 0,
                max_sockets: shared.config.max_sockets as u8,
                open_sockets: open as u8,
                max_data: Some(4096),
            }))
        }
        Ok(Message::PowerModeRequest) => Some(Message::PowerModeResponse(1)),
        Ok(Message::Other { .. }) => Some(Message::HeaderNack(doip::codec::HEADER_NACK_TYPE)),
        Ok(_) => None,
        Err(_) => Some(Message::HeaderNack(doip::codec::HEADER_NACK_LENGTH)),
    }
}

fn udp_loop(socket: UdpSocket, shared: Arc<Shared>) {
    let mut buf = [0u8; 1500];
    while !shared.stop.load(Ordering::SeqCst) {
        let Ok((n, from)) = socket.recv_from(&mut buf) else {
            continue;
        };
        if let Some(answer) = udp_answer(&shared, &buf[..n]) {
            let _ = socket.send_to(&answer.encode(VERSION_2012), from);
        }
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>, runner: Runner) {
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_nodelay(true);
                let shared = shared.clone();
                let runner = runner.clone();
                if let Ok(t) = thread::Builder::new()
                    .name("doip-sim-client".into())
                    .spawn(move || serve(stream, shared, runner))
                {
                    workers.push(t);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => thread::sleep(Duration::from_millis(5)),
        }
        workers.retain(|w| !w.is_finished());
    }
    for w in workers {
        let _ = w.join();
    }
}

enum Inbound {
    Message(Message),
    Bad,
    Closed,
}

fn read_loop(mut stream: TcpStream, tx: Sender<Inbound>, stop: Arc<AtomicBool>) {
    loop {
        let mut head = [0u8; HEADER_LEN];
        if !doip::read_full(&mut stream, &mut head, &stop) {
            let _ = tx.send(Inbound::Closed);
            return;
        }
        let Ok(header) = Header::parse(&head) else {
            let _ = tx.send(Inbound::Bad);
            return;
        };
        let mut payload = vec![0u8; header.length as usize];
        if !doip::read_full(&mut stream, &mut payload, &stop) {
            let _ = tx.send(Inbound::Closed);
            return;
        }
        let m = match Message::decode_payload(header.payload_type, &payload) {
            Ok(m) => Inbound::Message(m),
            Err(_) => Inbound::Bad,
        };
        if tx.send(m).is_err() {
            return;
        }
    }
}

struct Session {
    key: usize,
    stream: Arc<Mutex<TcpStream>>,
    inbound: Receiver<Inbound>,
    shared: Arc<Shared>,
    channel: CanChannel<can_net_sim::NetPort>,
    tester: Option<u16>,
    backlog: Vec<Message>,
}

fn serve(stream: TcpStream, shared: Arc<Shared>, runner: Runner) {
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let stream = Arc::new(Mutex::new(stream));
    let key = shared.next.fetch_add(1, Ordering::SeqCst);
    shared
        .clients
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            key,
            Client {
                stream: stream.clone(),
                tester: None,
            },
        );
    let (tx, inbound) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let stop = stop.clone();
        thread::Builder::new()
            .name("doip-sim-read".into())
            .spawn(move || read_loop(read_half, tx, stop))
    };
    let port = runner.port("doip gateway");
    let mut session = Session {
        key,
        stream: stream.clone(),
        inbound,
        shared: shared.clone(),
        channel: CanChannel::new(
            port,
            IsoTpConfig::physical(CanId::standard(0x7E0), CanId::standard(0x7E8)),
        ),
        tester: None,
        backlog: Vec::new(),
    };
    session.run();
    session.channel.bus_mut().set_listening(false);
    let _ = stream
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .shutdown(Shutdown::Both);
    shared
        .clients
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
    stop.store(true, Ordering::SeqCst);
    if let Ok(r) = reader {
        let _ = r.join();
    }
}

impl Session {
    fn stopped(&self) -> bool {
        self.shared.stop.load(Ordering::SeqCst)
    }

    fn reply(&self, m: &Message) -> bool {
        send(&self.stream, m).is_ok()
    }

    fn next(&mut self, wait: Duration) -> Option<Option<Message>> {
        if !self.backlog.is_empty() {
            return Some(Some(self.backlog.remove(0)));
        }
        match self.inbound.recv_timeout(wait) {
            Ok(Inbound::Message(m)) => Some(Some(m)),
            Ok(Inbound::Bad) => {
                self.reply(&Message::HeaderNack(HEADER_NACK_PATTERN));
                None
            }
            Ok(Inbound::Closed) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Some(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => None,
        }
    }

    fn run(&mut self) {
        let opened = Instant::now();
        loop {
            if self.stopped() {
                return;
            }
            if self.tester.is_none() && opened.elapsed() >= self.shared.config.initial_inactivity {
                return;
            }
            let m = match self.next(Duration::from_millis(20)) {
                None => return,
                Some(None) => continue,
                Some(Some(m)) => m,
            };
            if !self.handle(m) {
                return;
            }
        }
    }

    fn handle(&mut self, m: Message) -> bool {
        match m {
            Message::ActivationRequest {
                source, activation, ..
            } => self.activate(source, activation),
            Message::AliveResponse { .. } => {
                self.shared
                    .stats
                    .alive_answers
                    .fetch_add(1, Ordering::SeqCst);
                true
            }
            Message::Diagnostic {
                source,
                target,
                data,
            } => self.diagnostic(source, target, data),
            Message::AliveRequest => self.reply(&Message::AliveResponse { source: ENTITY }),
            Message::Other { .. } => {
                self.reply(&Message::HeaderNack(doip::codec::HEADER_NACK_TYPE))
            }
            _ => true,
        }
    }

    fn activation_code(&self, source: u16, activation: u8) -> u8 {
        let faults = *self.shared.faults.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(code) = faults.refuse_activation {
            return code;
        }
        if !(0x0E00..=0x0FFF).contains(&source) {
            return 0x00;
        }
        if let Some(t) = self.tester
            && t != source
        {
            return 0x02;
        }
        if !matches!(activation, 0x00 | 0x01) {
            return 0x06;
        }
        let clients = self
            .shared
            .clients
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if clients
            .iter()
            .any(|(k, c)| *k != self.key && c.tester == Some(source))
        {
            return 0x03;
        }
        let active = clients
            .iter()
            .filter(|(k, c)| **k != self.key && c.tester.is_some())
            .count();
        if active >= self.shared.config.max_sockets {
            return 0x01;
        }
        ACTIVATION_OK
    }

    fn activate(&mut self, source: u16, activation: u8) -> bool {
        let faults = *self.shared.faults.lock().unwrap_or_else(|e| e.into_inner());
        if faults.silent_activation {
            return true;
        }
        let code = self.activation_code(source, activation);
        let sent = self.reply(&Message::ActivationResponse {
            tester: source,
            entity: ENTITY,
            code,
            reserved: 0,
            oem: None,
        });
        if code != ACTIVATION_OK {
            self.shared.stats.refusals.fetch_add(1, Ordering::SeqCst);
            return false;
        }
        self.shared.stats.activations.fetch_add(1, Ordering::SeqCst);
        self.tester = Some(source);
        if let Some(c) = self
            .shared
            .clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&self.key)
        {
            c.tester = Some(source);
        }
        sent
    }

    fn diagnostic(&mut self, source: u16, target: u16, data: Vec<u8>) -> bool {
        let faults = *self.shared.faults.lock().unwrap_or_else(|e| e.into_inner());
        let nack = |code| Message::DiagnosticNack {
            source: target,
            target: source,
            code,
            previous: Vec::new(),
        };
        if self.tester != Some(source) {
            return self.reply(&nack(NACK_INVALID_SOURCE));
        }
        let node = self
            .shared
            .nodes
            .iter()
            .find(|n| n.logical == target)
            .cloned();
        if node.is_none() && target != FUNCTIONAL {
            return self.reply(&nack(NACK_UNKNOWN_TARGET));
        }
        self.shared.stats.diagnostics.fetch_add(1, Ordering::SeqCst);
        if !faults.no_ack
            && !self.reply(&Message::DiagnosticAck {
                source: target,
                target: source,
                code: 0,
                previous: Vec::new(),
            })
        {
            return false;
        }
        match node {
            Some(n) => self.physical(source, &n, &data),
            None => self.functional(source, &data),
        }
    }

    fn interrupted(&mut self) -> Option<bool> {
        match self.inbound.try_recv() {
            Ok(Inbound::Message(m)) => {
                let new_request = matches!(m, Message::Diagnostic { .. });
                self.backlog.push(m);
                new_request.then_some(true)
            }
            Ok(Inbound::Bad) => {
                self.reply(&Message::HeaderNack(HEADER_NACK_PATTERN));
                Some(false)
            }
            Ok(Inbound::Closed) | Err(TryRecvError::Disconnected) => Some(false),
            Err(TryRecvError::Empty) => None,
        }
    }

    fn forward(&self, tester: u16, from: u16, payload: Vec<u8>) -> bool {
        self.reply(&Message::Diagnostic {
            source: from,
            target: tester,
            data: payload,
        })
    }

    fn physical(&mut self, tester: u16, n: &Node, data: &[u8]) -> bool {
        let mut config = IsoTpConfig::physical(n.request, n.response);
        config.padding = n.padding;
        self.channel.set_config(config);
        if self.channel.send(data).is_err() {
            return true;
        }
        let mut end = Instant::now() + self.shared.config.answer_window;
        while Instant::now() < end {
            match self.interrupted() {
                Some(true) => return true,
                Some(false) => return false,
                None => {}
            }
            let Ok(Some(answer)) = self.channel.recv(Duration::from_millis(5)) else {
                continue;
            };
            let pending =
                answer.payload.len() >= 3 && answer.payload[0] == 0x7F && answer.payload[2] == 0x78;
            if !self.forward(tester, n.logical, answer.payload) {
                return false;
            }
            if !pending {
                return true;
            }
            end = Instant::now() + self.shared.config.pending_window;
        }
        true
    }

    fn functional(&mut self, tester: u16, data: &[u8]) -> bool {
        let mut ids: Vec<CanId> = Vec::new();
        for n in &self.shared.nodes {
            if !ids.contains(&n.functional) {
                ids.push(n.functional);
            }
        }
        let nodes = self.shared.nodes.clone();
        for fid in ids {
            let first = nodes.iter().find(|n| n.functional == fid).expect("listed");
            let mut config = IsoTpConfig::physical(first.request, first.response);
            config.functional_id = Some(fid);
            config.padding = first.padding;
            config.listen_ids = nodes
                .iter()
                .filter(|n| n.functional == fid)
                .map(|n| n.response)
                .collect();
            self.channel.set_config(config);
            if self.channel.send_functional(data).is_err() {
                continue;
            }
            let window = Duration::from_millis(150);
            let mut end = Instant::now() + window;
            while Instant::now() < end {
                match self.interrupted() {
                    Some(true) => return true,
                    Some(false) => return false,
                    None => {}
                }
                let Ok(Some(answer)) = self.channel.recv(Duration::from_millis(5)) else {
                    continue;
                };
                let Some(from) = nodes.iter().find(|n| n.response == answer.from) else {
                    continue;
                };
                if !self.forward(tester, from.logical, answer.payload) {
                    return false;
                }
                end = Instant::now() + window;
            }
        }
        true
    }
}
