use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use isotp::{CanBus, SocketCanBus, TransportError};

use crate::realtime::Runner;

pub struct Bridge {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Bridge {
    pub fn open(runner: &Runner, interface: &str) -> Result<Self, TransportError> {
        let mut sock = SocketCanBus::open(interface)?;
        let port = runner.port(&format!("vcan bridge {interface}"));
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::Builder::new()
            .name("vcan-bridge".into())
            .spawn(move || {
                while !flag.load(Ordering::SeqCst) {
                    while let Some((_, f)) = port.recv_frame(Duration::ZERO) {
                        let _ = sock.send(&f);
                    }
                    if let Ok(Some(f)) = sock.recv(Duration::from_micros(200)) {
                        port.send_frame(f);
                    }
                }
            })
            .expect("spawn the vcan bridge");
        Ok(Bridge {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
