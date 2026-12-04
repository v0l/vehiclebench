use std::net::{TcpListener, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use can_net_sim::NetPort;
use link::{Link, LinkError, PipeLink, pipe_links};

use crate::car::{Bus, Car};
use crate::engine::Engine;
use crate::profile::Profile;
use crate::replay::{Replay, serve_replay};

pub type SharedCar = Arc<Mutex<Car>>;

pub(crate) const IDLE_POLL: Duration = Duration::from_secs(3600);

pub fn serve<L: Link>(mut link: L, profile: Profile, car: SharedCar) {
    let mut engine = Engine::new(profile);
    let mut carry: Vec<u8> = Vec::new();
    loop {
        let line = {
            link.set_timeout(IDLE_POLL);
            match link.read_until(b'\r') {
                Ok(mut l) => {
                    carry.append(&mut l);
                    std::mem::take(&mut carry)
                }
                Err(LinkError::Timeout { mut partial, .. }) => {
                    carry.append(&mut partial);
                    continue;
                }
                Err(_) => return,
            }
        };
        let text: String = String::from_utf8_lossy(&line)
            .chars()
            .filter(|c| *c != '\n')
            .collect();
        let cmd: String = text
            .chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_uppercase)
            .collect();
        let port = if cmd == "ATMA" {
            car.lock()
                .unwrap_or_else(|e| e.into_inner())
                .network
                .clone()
        } else {
            None
        };
        if let Some(port) = port {
            let bus = car.lock().unwrap_or_else(|e| e.into_inner()).bus;
            if !monitor(&mut link, &engine, &port, bus, &text) {
                return;
            }
            continue;
        }
        let chunks = {
            let mut car = car.lock().unwrap_or_else(|e| e.into_inner());
            engine.handle(&text, &mut car)
        };
        for chunk in chunks {
            if !chunk.delay.is_zero() {
                link.set_timeout(chunk.delay);
                match link.read_until(b'\r') {
                    Ok(_) => {
                        if link.send(b"STOPPED\r\r>").is_err() {
                            return;
                        }
                        break;
                    }
                    Err(LinkError::Timeout { partial, .. }) => {
                        if !partial.is_empty() {
                            if link.send(b"STOPPED\r\r>").is_err() {
                                return;
                            }
                            break;
                        }
                    }
                    Err(_) => return,
                }
            }
            if link.send(&chunk.bytes).is_err() {
                return;
            }
        }
    }
}

fn monitor<L: Link>(link: &mut L, engine: &Engine, port: &NetPort, bus: Bus, raw: &str) -> bool {
    if link.send(&engine.echo(raw)).is_err() {
        return false;
    }
    port.drain();
    port.set_listening(true);
    let eol = engine.eol();
    let alive = loop {
        link.set_timeout(Duration::from_millis(1));
        match link.read_until(b'\r') {
            Ok(_) => break true,
            Err(LinkError::Timeout { partial, .. }) if !partial.is_empty() => break true,
            Err(LinkError::Timeout { .. }) => {}
            Err(_) => break false,
        }
        let mut out = String::new();
        let mut wait = Duration::from_millis(5);
        while let Some((_, f)) = port.recv_frame(wait) {
            wait = Duration::ZERO;
            if let Some(line) = engine.monitor_line(bus, f.id.raw(), &f.data) {
                out.push_str(&line);
                out.push_str(eol);
            }
        }
        if !out.is_empty() && link.send(out.as_bytes()).is_err() {
            break false;
        }
    };
    port.set_listening(false);
    alive && link.send(format!("STOPPED{eol}{eol}>").as_bytes()).is_ok()
}

pub fn spawn_network(profile: Profile, port: NetPort) -> (PipeLink, SimHandle) {
    spawn(profile, Car::on_network(port))
}

pub struct SimHandle {
    pub car: SharedCar,
    thread: Option<JoinHandle<()>>,
}

impl SimHandle {
    pub fn join(mut self) {
        if let Some(t) = self.thread.take() {
            t.join().ok();
        }
    }
}

pub fn spawn(profile: Profile, car: Car) -> (PipeLink, SimHandle) {
    let (host, device) = pipe_links(&format!("simulator ({})", profile.name));
    let car = Arc::new(Mutex::new(car));
    let shared = car.clone();
    let thread = thread::Builder::new()
        .name("elm-sim".into())
        .spawn(move || serve(device, profile, shared))
        .expect("spawn simulator thread");
    (
        host,
        SimHandle {
            car,
            thread: Some(thread),
        },
    )
}

pub fn spawn_replay(replay: Replay) -> (PipeLink, JoinHandle<Replay>) {
    let (host, device) = pipe_links(&format!("replay of {}", replay.name));
    let thread = thread::Builder::new()
        .name("elm-replay".into())
        .spawn(move || serve_replay(device, replay))
        .expect("spawn replay thread");
    (host, thread)
}

pub fn serve_tcp(
    addr: impl ToSocketAddrs,
    profile: Profile,
    car: SharedCar,
    once: bool,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr)?;
    serve_listener(listener, profile, car, once)
}

pub fn serve_listener(
    listener: TcpListener,
    profile: Profile,
    car: SharedCar,
    once: bool,
) -> std::io::Result<()> {
    for stream in listener.incoming() {
        let stream = stream?;
        let peer = stream
            .peer_addr()
            .map(|a| a.to_string())
            .unwrap_or_default();
        let link = link::StreamLink::new(TcpServerStream(stream), format!("tcp client {peer}"));
        let profile = profile.clone();
        let car = car.clone();
        if once {
            serve(link, profile, car);
            return Ok(());
        }
        thread::spawn(move || serve(link, profile, car));
    }
    Ok(())
}

pub fn serve_replay_listener(
    listener: TcpListener,
    replay: Replay,
    once: bool,
) -> std::io::Result<()> {
    for stream in listener.incoming() {
        let stream = stream?;
        let peer = stream
            .peer_addr()
            .map(|a| a.to_string())
            .unwrap_or_default();
        let link = link::StreamLink::new(TcpServerStream(stream), format!("tcp client {peer}"));
        let done = serve_replay(link, replay.clone());
        if !done.misses.is_empty() {
            eprintln!("elm-sim: no answer recorded for {}", done.misses.join(", "));
        }
        if once {
            return Ok(());
        }
    }
    Ok(())
}

pub fn tcp_link(stream: std::net::TcpStream, peer: &str) -> link::StreamLink<TcpServerStream> {
    link::StreamLink::new(TcpServerStream(stream), format!("tcp client {peer}"))
}

pub struct TcpServerStream(std::net::TcpStream);

impl link::ByteStream for TcpServerStream {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        self.0.write_all(bytes)?;
        self.0.flush()
    }

    fn read_within(&mut self, buf: &mut [u8], wait: Duration) -> std::io::Result<link::Received> {
        use std::io::{ErrorKind, Read};
        self.0
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
        match self.0.read(buf) {
            Ok(0) => Ok(link::Received::Closed),
            Ok(n) => Ok(link::Received::Bytes(n)),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                Ok(link::Received::Nothing)
            }
            Err(e) if e.kind() == ErrorKind::ConnectionReset => Ok(link::Received::Closed),
            Err(e) => Err(e),
        }
    }

    fn shutdown(&mut self) -> std::io::Result<()> {
        self.0.shutdown(std::net::Shutdown::Both).ok();
        Ok(())
    }
}
