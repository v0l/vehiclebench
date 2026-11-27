use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::error::TransportError;
use crate::frame::CanFrame;

pub trait CanBus: Send {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError>;
    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError>;
    fn describe(&self) -> String;
}

impl<B: CanBus + ?Sized> CanBus for Box<B> {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        (**self).send(frame)
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        (**self).recv(timeout)
    }
    fn describe(&self) -> String {
        (**self).describe()
    }
}

struct Member {
    id: usize,
    tx: Sender<CanFrame>,
}

#[derive(Clone, Default)]
pub struct VirtualBus {
    members: Arc<Mutex<Vec<Member>>>,
    log: Arc<Mutex<Vec<(String, CanFrame)>>>,
    next: Arc<Mutex<usize>>,
}

pub struct VirtualPort {
    bus: VirtualBus,
    id: usize,
    name: String,
    rx: Receiver<CanFrame>,
}

impl VirtualBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn port(&self, name: &str) -> VirtualPort {
        let (tx, rx) = channel();
        let id = {
            let mut n = self.next.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            *n
        };
        self.members
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Member { id, tx });
        VirtualPort {
            bus: self.clone(),
            id,
            name: name.to_string(),
            rx,
        }
    }

    pub fn log(&self) -> Vec<(String, CanFrame)> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn clear_log(&self) {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl Drop for VirtualPort {
    fn drop(&mut self) {
        self.bus
            .members
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|m| m.id != self.id);
    }
}

impl CanBus for VirtualPort {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        self.bus
            .log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((self.name.clone(), frame.clone()));
        let members = self.bus.members.lock().unwrap_or_else(|e| e.into_inner());
        for m in members.iter().filter(|m| m.id != self.id) {
            let _ = m.tx.send(frame.clone());
        }
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        match self.rx.recv_timeout(timeout) {
            Ok(f) => Ok(Some(f)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(TransportError::Closed),
        }
    }

    fn describe(&self) -> String {
        format!("in-process CAN bus ({})", self.name)
    }
}
