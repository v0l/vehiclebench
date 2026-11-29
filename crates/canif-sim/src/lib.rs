use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use canif::{Frame, Reply, encode_frame, parse_reply};
use isotp::{CanBus, CanFrame};
use link::Link;

pub mod gsusb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Closed,
    Open,
    ListenOnly,
}

#[derive(Clone, Debug, Default)]
pub struct SimStats {
    pub transmitted: Vec<CanFrame>,
    pub bitrate_code: Option<u8>,
    pub commands: Vec<String>,
}

pub struct SlcanSim {
    stop: Arc<AtomicBool>,
    stats: Arc<std::sync::Mutex<SimStats>>,
    thread: Option<JoinHandle<()>>,
}

impl SlcanSim {
    pub fn stats(&self) -> SimStats {
        self.stats.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for SlcanSim {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn spawn_on<L, B>(link: L, bus: B) -> SlcanSim
where
    L: Link + 'static,
    B: CanBus + 'static,
{
    let stop = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(std::sync::Mutex::new(SimStats::default()));
    let flag = stop.clone();
    let shared = stats.clone();
    let thread = thread::Builder::new()
        .name("slcan-sim".into())
        .spawn(move || serve(link, bus, flag, shared))
        .expect("spawn slcan-sim");
    SlcanSim {
        stop,
        stats,
        thread: Some(thread),
    }
}

fn ack(link: &mut impl Link, ok: bool) {
    let _ = link.send(if ok { b"\r" } else { &[0x07] });
}

fn serve<L: Link, B: CanBus>(
    mut link: L,
    mut bus: B,
    stop: Arc<AtomicBool>,
    stats: Arc<std::sync::Mutex<SimStats>>,
) {
    let mut mode = Mode::Closed;
    let mut have_rate = false;
    let mut line: Vec<u8> = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        if mode != Mode::Closed {
            while let Ok(Some(f)) = bus.recv(Duration::from_micros(200)) {
                let text = encode_frame(&Frame::classic(f.id, &f.data)).expect("classic frame");
                if link.send(text.as_bytes()).is_err() {
                    return;
                }
            }
        }
        let bytes = match link.read_some(Duration::from_millis(5)) {
            Ok(b) => b,
            Err(_) => return,
        };
        for b in bytes {
            if b != b'\r' {
                line.push(b);
                continue;
            }
            let text = String::from_utf8_lossy(&line).into_owned();
            line.clear();
            stats
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .commands
                .push(text.clone());
            handle(
                &text,
                &mut link,
                &mut bus,
                &mut mode,
                &mut have_rate,
                &stats,
            );
        }
    }
}

fn handle<L: Link, B: CanBus>(
    text: &str,
    link: &mut L,
    bus: &mut B,
    mode: &mut Mode,
    have_rate: &mut bool,
    stats: &Arc<std::sync::Mutex<SimStats>>,
) {
    let Some(first) = text.chars().next() else {
        ack(link, true);
        return;
    };
    match first {
        'S' => match text[1..].parse::<u8>() {
            Ok(code) if code <= 8 && *mode == Mode::Closed => {
                *have_rate = true;
                stats.lock().unwrap_or_else(|e| e.into_inner()).bitrate_code = Some(code);
                ack(link, true);
            }
            _ => ack(link, false),
        },
        'O' | 'L' => {
            if *have_rate && *mode == Mode::Closed {
                *mode = if first == 'O' {
                    Mode::Open
                } else {
                    Mode::ListenOnly
                };
                ack(link, true);
            } else {
                ack(link, false);
            }
        }
        'C' => {
            *mode = Mode::Closed;
            ack(link, true);
        }
        'F' => {
            let _ = link.send(b"F00\r");
        }
        'V' => {
            let _ = link.send(b"V1013\r");
        }
        'v' => {
            let _ = link.send(b"vCANSIM\r");
        }
        'N' => {
            let _ = link.send(b"NSIM1\r");
        }
        't' | 'T' | 'd' | 'D' | 'r' | 'R' => match parse_reply(text) {
            Ok(Reply::Frame(f)) if *mode == Mode::Open && !f.fd && !f.remote => {
                let frame = CanFrame::new(f.id, &f.data);
                stats
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .transmitted
                    .push(frame.clone());
                let _ = bus.send(&frame);
                let _ = link.send(if f.id.is_extended() { b"Z\r" } else { b"z\r" });
            }
            _ => ack(link, false),
        },
        _ => ack(link, false),
    }
}

#[cfg(unix)]
pub fn spawn_pty<B: CanBus + 'static>(bus: B) -> Result<(String, SlcanSim), String> {
    let (master, slave) = serialport::TTYPort::pair()
        .map_err(|e| format!("could not open a pseudo terminal: {e}"))?;
    let path = serialport::SerialPort::name(&slave)
        .ok_or_else(|| "the pseudo terminal has no name".to_string())?;
    let link = link::serial_from_port(Box::new(master), format!("slcan simulator pty {path}"));
    Ok((
        path,
        spawn_on(
            PtyLink {
                link,
                _slave: slave,
            },
            bus,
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
    fn send(&mut self, bytes: &[u8]) -> Result<(), link::LinkError> {
        self.link.send(bytes)
    }
    fn read_until(&mut self, delimiter: u8) -> Result<Vec<u8>, link::LinkError> {
        self.link.read_until(delimiter)
    }
    fn set_timeout(&mut self, timeout: Duration) {
        self.link.set_timeout(timeout)
    }
    fn timeout(&self) -> Duration {
        self.link.timeout()
    }
    fn discard_input(&mut self) -> Result<Vec<u8>, link::LinkError> {
        self.link.discard_input()
    }
    fn close(&mut self) -> Result<(), link::LinkError> {
        self.link.close()
    }
    fn describe(&self) -> String {
        self.link.describe()
    }
    fn read_some(&mut self, wait: Duration) -> Result<Vec<u8>, link::LinkError> {
        self.link.read_some(wait)
    }
}

#[cfg(not(unix))]
pub fn spawn_pty<B: CanBus + 'static>(_bus: B) -> Result<(String, SlcanSim), String> {
    Err("pseudo terminals exist only on Unix; use spawn_on with a pipe".into())
}
