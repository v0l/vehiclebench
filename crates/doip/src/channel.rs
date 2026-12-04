use std::collections::VecDeque;
use std::io::Write;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use elm::{CanObd, CanObdTiming, Protocol};
use isotp::{CanId, Received, Retarget, Transport, TransportError};

use crate::codec::{
    ACTIVATION_DEFAULT, ACTIVATION_OK, CodecError, HEADER_LEN, Header, Message, VERSION_2012, hex,
    type_name,
};
use crate::error::DoipError;
use crate::stream::read_full;

pub const DEFAULT_TESTER: u16 = 0x0E80;
pub const DEFAULT_FUNCTIONAL: u16 = 0xE400;
pub const PROTOCOL_NUMBER: u8 = 0x0D;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub tester: u16,
    pub activation: u8,
    pub functional: u16,
    pub version: u8,
    pub connect_timeout: Duration,
    pub activation_timeout: Duration,
    pub ack_timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            tester: DEFAULT_TESTER,
            activation: ACTIVATION_DEFAULT,
            functional: DEFAULT_FUNCTIONAL,
            version: VERSION_2012,
            connect_timeout: Duration::from_secs(2),
            activation_timeout: Duration::from_secs(2),
            ack_timeout: Duration::from_secs(2),
        }
    }
}

enum Inbound {
    Message(Message),
    Broken(CodecError),
    Closed,
}

pub struct DoipChannel {
    addr: SocketAddr,
    writer: Arc<Mutex<TcpStream>>,
    inbound: Receiver<Inbound>,
    reader: Option<JoinHandle<()>>,
    opts: Options,
    entity: u16,
    target: u16,
    functional: u16,
    functional_until: Option<Instant>,
    queue: VecDeque<Received>,
    closed: bool,
    alive_answered: Arc<Mutex<u32>>,
    stop: Arc<AtomicBool>,
    log: Vec<String>,
}

pub fn id(address: u16) -> CanId {
    CanId::logical(address)
}

fn write_message(stream: &Mutex<TcpStream>, message: &Message, version: u8) -> std::io::Result<()> {
    let bytes = message.encode(version);
    let mut s = stream.lock().unwrap_or_else(|e| e.into_inner());
    s.write_all(&bytes)?;
    s.flush()
}

fn read_loop(
    mut stream: TcpStream,
    writer: Arc<Mutex<TcpStream>>,
    tx: Sender<Inbound>,
    tester: u16,
    version: u8,
    alive: Arc<Mutex<u32>>,
    stop: Arc<AtomicBool>,
) {
    loop {
        let mut head = [0u8; HEADER_LEN];
        if !read_full(&mut stream, &mut head, &stop) {
            let _ = tx.send(Inbound::Closed);
            return;
        }
        let header = match Header::parse(&head) {
            Ok(h) => h,
            Err(e) => {
                let _ = tx.send(Inbound::Broken(e));
                let _ = tx.send(Inbound::Closed);
                return;
            }
        };
        let mut payload = vec![0u8; header.length as usize];
        if !read_full(&mut stream, &mut payload, &stop) {
            let _ = tx.send(Inbound::Closed);
            return;
        }
        match Message::decode_payload(header.payload_type, &payload) {
            Ok(Message::AliveRequest) => {
                if write_message(&writer, &Message::AliveResponse { source: tester }, version)
                    .is_ok()
                {
                    *alive.lock().unwrap_or_else(|e| e.into_inner()) += 1;
                }
            }
            Ok(m) => {
                if tx.send(Inbound::Message(m)).is_err() {
                    return;
                }
            }
            Err(e) => {
                if tx.send(Inbound::Broken(e)).is_err() {
                    return;
                }
            }
        }
    }
}

impl DoipChannel {
    pub fn connect(addr: SocketAddr, opts: Options) -> Result<DoipChannel, DoipError> {
        let stream = TcpStream::connect_timeout(&addr, opts.connect_timeout).map_err(|e| {
            DoipError::Connect {
                addr: addr.to_string(),
                reason: e.to_string(),
            }
        })?;
        let _ = stream.set_nodelay(true);
        let io = |e: std::io::Error| DoipError::Io {
            addr,
            reason: e.to_string(),
        };
        let read_half = stream.try_clone().map_err(io)?;
        let writer = Arc::new(Mutex::new(stream));
        let (tx, inbound) = channel();
        let alive = Arc::new(Mutex::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let reader = {
            let writer = writer.clone();
            let alive = alive.clone();
            let stop = stop.clone();
            thread::Builder::new()
                .name("doip-reader".into())
                .spawn(move || {
                    read_loop(
                        read_half,
                        writer,
                        tx,
                        opts.tester,
                        opts.version,
                        alive,
                        stop,
                    )
                })
                .map_err(io)?
        };
        let mut channel = DoipChannel {
            addr,
            writer,
            inbound,
            reader: Some(reader),
            opts,
            entity: 0,
            target: 0,
            functional: opts.functional,
            functional_until: None,
            queue: VecDeque::new(),
            closed: false,
            alive_answered: alive,
            stop,
            log: Vec::new(),
        };
        channel.activate()?;
        Ok(channel)
    }

    fn activate(&mut self) -> Result<(), DoipError> {
        self.write(&Message::ActivationRequest {
            source: self.opts.tester,
            activation: self.opts.activation,
            reserved: 0,
            oem: None,
        })?;
        let started = Instant::now();
        let end = started + self.opts.activation_timeout;
        loop {
            let Some(m) = self.next(end)? else {
                return Err(DoipError::ActivationTimeout {
                    addr: self.addr,
                    waited: started.elapsed(),
                });
            };
            match m {
                Message::ActivationResponse { entity, code, .. } => {
                    if code != ACTIVATION_OK {
                        self.shutdown();
                        return Err(DoipError::Refused {
                            addr: self.addr,
                            code,
                            tester: self.opts.tester,
                            activation: self.opts.activation,
                        });
                    }
                    self.entity = entity;
                    self.target = entity;
                    return Ok(());
                }
                Message::HeaderNack(code) => {
                    return Err(DoipError::HeaderNack {
                        addr: self.addr,
                        code,
                    });
                }
                other => {
                    self.log.push(format!(
                        "ignored {} before activation",
                        type_name(other.payload_type())
                    ));
                }
            }
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn entity(&self) -> u16 {
        self.entity
    }

    pub fn tester(&self) -> u16 {
        self.opts.tester
    }

    pub fn options(&self) -> Options {
        self.opts
    }

    pub fn target_address(&self) -> u16 {
        self.target
    }

    pub fn set_target(&mut self, address: u16) {
        self.target = address;
        self.functional_until = None;
    }

    pub fn alive_checks_answered(&self) -> u32 {
        *self
            .alive_answered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn log(&self) -> &[String] {
        &self.log
    }

    fn write(&mut self, m: &Message) -> Result<(), DoipError> {
        if self.closed {
            return Err(DoipError::Closed { addr: self.addr });
        }
        write_message(&self.writer, m, self.opts.version).map_err(|e| {
            self.closed = true;
            DoipError::Io {
                addr: self.addr,
                reason: e.to_string(),
            }
        })
    }

    fn next(&mut self, until: Instant) -> Result<Option<Message>, DoipError> {
        if self.closed {
            return Err(DoipError::Closed { addr: self.addr });
        }
        let wait = until.saturating_duration_since(Instant::now());
        match self.inbound.recv_timeout(wait) {
            Ok(Inbound::Message(m)) => Ok(Some(m)),
            Ok(Inbound::Broken(error)) => Err(DoipError::Codec {
                addr: self.addr,
                error,
            }),
            Ok(Inbound::Closed) | Err(RecvTimeoutError::Disconnected) => {
                self.closed = true;
                Err(DoipError::Closed { addr: self.addr })
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
        }
    }

    fn keep(&mut self, source: u16, target: u16, data: Vec<u8>) {
        if target != self.opts.tester {
            self.log.push(format!(
                "ignored a diagnostic message from {source:04X} to {target:04X}"
            ));
            return;
        }
        self.queue.push_back(Received {
            from: id(source),
            payload: data,
        });
    }

    fn diagnostic(&mut self, target: u16, data: &[u8]) -> Result<(), DoipError> {
        self.write(&Message::Diagnostic {
            source: self.opts.tester,
            target,
            data: data.to_vec(),
        })?;
        let started = Instant::now();
        let end = started + self.opts.ack_timeout;
        loop {
            let Some(m) = self.next(end)? else {
                return Err(DoipError::AckTimeout {
                    target,
                    waited: started.elapsed(),
                });
            };
            match m {
                Message::DiagnosticAck { source, .. } if source == target => return Ok(()),
                Message::DiagnosticNack { source, code, .. } if source == target => {
                    return Err(DoipError::Nack { target, code });
                }
                Message::Diagnostic {
                    source,
                    target: to,
                    data,
                } => self.keep(source, to, data),
                Message::HeaderNack(code) => {
                    return Err(DoipError::HeaderNack {
                        addr: self.addr,
                        code,
                    });
                }
                other => self.log.push(format!(
                    "ignored {} while waiting for the acknowledge",
                    type_name(other.payload_type())
                )),
            }
        }
    }

    fn accepts(&self, from: CanId) -> bool {
        from == id(self.target)
            || self
                .functional_until
                .is_some_and(|until| Instant::now() < until)
    }

    fn shutdown(&mut self) {
        self.closed = true;
        self.stop.store(true, Ordering::SeqCst);
        let _ = self
            .writer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .shutdown(Shutdown::Both);
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

impl std::fmt::Debug for DoipChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DoipChannel({})", self.addr)
    }
}

impl Drop for DoipChannel {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Transport for DoipChannel {
    fn send(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        if payload.is_empty() {
            return Err(TransportError::Empty);
        }
        self.functional_until = None;
        self.queue.clear();
        let target = self.target;
        self.diagnostic(target, payload).map_err(Into::into)
    }

    fn send_functional(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        if payload.is_empty() {
            return Err(TransportError::Empty);
        }
        self.queue.clear();
        let functional = self.functional;
        self.diagnostic(functional, payload)?;
        self.functional_until = Some(Instant::now() + Duration::from_secs(10));
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Received>, TransportError> {
        let end = Instant::now() + timeout;
        loop {
            while let Some(r) = self.queue.pop_front() {
                if self.accepts(r.from) {
                    return Ok(Some(r));
                }
                self.log.push(format!(
                    "ignored an answer from {} {}",
                    r.from,
                    hex(&r.payload)
                ));
            }
            if Instant::now() >= end {
                return Ok(None);
            }
            let Some(m) = self.next(end)? else {
                return Ok(None);
            };
            match m {
                Message::Diagnostic {
                    source,
                    target,
                    data,
                } => self.keep(source, target, data),
                Message::DiagnosticAck { .. } | Message::DiagnosticNack { .. } => {}
                other => self.log.push(format!(
                    "ignored {} while waiting for an answer",
                    type_name(other.payload_type())
                )),
            }
        }
    }

    fn target(&self) -> CanId {
        id(self.target)
    }

    fn describe(&self) -> String {
        format!(
            "DoIP {:04X} at {} (gateway {:04X}, tester {:04X})",
            self.target, self.addr, self.entity, self.opts.tester
        )
    }
}

fn not_logical(id: CanId) -> TransportError {
    TransportError::Unsupported(format!(
        "{id} is a CAN id; over DoIP name a control unit by its logical address, such as doip:07E0"
    ))
}

impl Retarget for DoipChannel {
    fn retarget(&mut self, tx: CanId, _rx: CanId) -> Result<(), TransportError> {
        let address = tx.logical_address().ok_or_else(|| not_logical(tx))?;
        self.set_target(address);
        Ok(())
    }

    fn functional_id(&self) -> Option<CanId> {
        Some(id(self.functional))
    }

    fn set_functional_id(&mut self, wanted: Option<CanId>) -> Result<(), TransportError> {
        match wanted {
            Some(w) => {
                self.functional = w.logical_address().ok_or_else(|| not_logical(w))?;
                Ok(())
            }
            None => Err(TransportError::Unsupported(
                "a DoIP link always has a functional address".into(),
            )),
        }
    }

    fn logical(&self) -> bool {
        true
    }
}

pub fn protocol(channel: &DoipChannel) -> Protocol {
    Protocol {
        number: PROTOCOL_NUMBER,
        name: format!(
            "ISO 13400 DoIP over Ethernet, gateway {} logical address {:04X}",
            channel.addr().ip(),
            channel.entity()
        ),
        auto: false,
    }
}

pub fn open_obd(channel: DoipChannel, first: Duration) -> CanObd<DoipChannel> {
    let protocol = protocol(&channel);
    CanObd::new(channel, protocol).with_timing(CanObdTiming {
        first: first.min(Duration::from_millis(1500)),
        ..CanObdTiming::default()
    })
}
