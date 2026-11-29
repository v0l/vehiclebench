use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use isotp::{CanBus, CanFrame, TransportError};

use crate::net::{Cx, Node, NodeId};
use crate::network::Network;
use crate::wire::{MS, Nanos};

pub const LOG_KEEP: usize = 20_000;

pub struct Port {
    pub name: String,
    pub bus: usize,
    tx: Sender<(Nanos, CanFrame)>,
    listening: Arc<AtomicBool>,
}

impl Node for Port {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn frame(&mut self, cx: &mut Cx, _bus: usize, frame: &CanFrame) {
        if self.listening.load(Ordering::SeqCst) {
            let _ = self.tx.send((cx.now, frame.clone()));
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

struct Shared {
    net: Mutex<Network>,
    wake: Condvar,
    stop: Mutex<bool>,
    epoch: Instant,
}

impl Shared {
    fn wall(&self) -> Nanos {
        self.epoch.elapsed().as_nanos() as Nanos
    }

    fn lock(&self) -> MutexGuard<'_, Network> {
        self.net.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn synced(&self) -> MutexGuard<'_, Network> {
        let mut net = self.lock();
        let t = self.wall();
        net.sim.run_until(t);
        trim(&mut net);
        net
    }
}

fn trim(net: &mut Network) {
    let n = net.sim.log.len();
    if n > LOG_KEEP * 2 {
        net.sim.log.drain(..n - LOG_KEEP);
    }
}

#[derive(Clone)]
pub struct Runner {
    shared: Arc<Shared>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl std::fmt::Debug for Runner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Runner")
    }
}

impl Runner {
    pub fn start(net: Network) -> Self {
        let shared = Arc::new(Shared {
            net: Mutex::new(net),
            wake: Condvar::new(),
            stop: Mutex::new(false),
            epoch: Instant::now(),
        });
        let s = shared.clone();
        let thread = thread::Builder::new()
            .name("can-net-sim".into())
            .spawn(move || pace(s))
            .expect("spawn the network thread");
        Runner {
            shared,
            thread: Arc::new(Mutex::new(Some(thread))),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Network) -> R) -> R {
        let r = {
            let mut net = self.shared.synced();
            f(&mut net)
        };
        self.shared.wake.notify_all();
        r
    }

    pub fn port(&self, name: &str) -> NetPort {
        let (tx, rx) = channel();
        let listening = Arc::new(AtomicBool::new(true));
        let flag = listening.clone();
        let (node, bus, name) = self.with(|net| {
            let bus = net.tester_bus;
            let node = net.sim.add_node(
                Box::new(Port {
                    name: name.to_string(),
                    bus,
                    tx,
                    listening: flag,
                }),
                &[bus],
            );
            (node, bus, name.to_string())
        });
        NetPort {
            runner: self.clone(),
            node,
            bus,
            name,
            rx: Arc::new(Mutex::new(rx)),
            listening,
        }
    }

    pub fn now(&self) -> Nanos {
        self.with(|n| n.now())
    }

    pub fn take_log(&self) -> (Vec<crate::net::LogEntry>, Vec<String>) {
        self.with(|n| {
            let names = n.sim.buses.iter().map(|b| b.name.clone()).collect();
            (std::mem::take(&mut n.sim.log), names)
        })
    }

    pub fn stop(&self) {
        *self.shared.stop.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.shared.wake.notify_all();
        let t = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = t {
            let _ = t.join();
        }
    }
}

struct FineTimer;

impl FineTimer {
    #[cfg(windows)]
    fn start() -> Self {
        unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) };
        FineTimer
    }

    #[cfg(not(windows))]
    fn start() -> Self {
        FineTimer
    }
}

#[cfg(windows)]
impl Drop for FineTimer {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Media::timeEndPeriod(1) };
    }
}

fn pace(s: Arc<Shared>) {
    let _fine_timer = FineTimer::start();
    loop {
        if *s.stop.lock().unwrap_or_else(|e| e.into_inner()) {
            return;
        }
        let net = s.synced();
        let now = s.wall();
        let wait = net
            .sim
            .next_event()
            .map(|n| n.saturating_sub(now))
            .unwrap_or(50 * MS)
            .min(50 * MS);
        let _ = s
            .wake
            .wait_timeout(net, Duration::from_nanos(wait.max(50_000)));
    }
}

#[derive(Clone)]
pub struct NetPort {
    runner: Runner,
    node: NodeId,
    bus: usize,
    name: String,
    rx: Arc<Mutex<Receiver<(Nanos, CanFrame)>>>,
    listening: Arc<AtomicBool>,
}

impl std::fmt::Debug for NetPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NetPort({})", self.name)
    }
}

impl NetPort {
    pub fn runner(&self) -> &Runner {
        &self.runner
    }

    pub fn set_listening(&self, on: bool) {
        self.listening.store(on, Ordering::SeqCst);
        if !on {
            self.drain();
        }
    }

    pub fn is_29bit(&self) -> bool {
        self.runner.with(|n| n.file.is_29bit())
    }

    pub fn send_frame(&self, frame: CanFrame) {
        let (node, bus) = (self.node, self.bus);
        self.runner.with(|net| {
            net.sim.act::<Port>(node, |_, cx| cx.send(bus, frame));
        });
    }

    pub fn recv_frame(&self, timeout: Duration) -> Option<(Nanos, CanFrame)> {
        let rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        rx.recv_timeout(timeout).ok()
    }

    pub fn drain(&self) {
        let rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        while rx.try_recv().is_ok() {}
    }
}

impl CanBus for NetPort {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        self.send_frame(frame.clone());
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        Ok(self.recv_frame(timeout).map(|(_, f)| f))
    }

    fn describe(&self) -> String {
        format!("simulated CAN network ({})", self.name)
    }
}
