use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use crate::stream::{ByteStream, Received, StreamLink};

pub struct PipeEnd {
    tx: Option<Sender<Vec<u8>>>,
    rx: Receiver<Vec<u8>>,
    leftover: Vec<u8>,
}

pub fn pipe() -> (PipeEnd, PipeEnd) {
    let (a_tx, b_rx) = mpsc::channel();
    let (b_tx, a_rx) = mpsc::channel();
    (
        PipeEnd {
            tx: Some(a_tx),
            rx: a_rx,
            leftover: Vec::new(),
        },
        PipeEnd {
            tx: Some(b_tx),
            rx: b_rx,
            leftover: Vec::new(),
        },
    )
}

pub type PipeLink = StreamLink<PipeEnd>;

pub fn pipe_links(name: &str) -> (PipeLink, PipeLink) {
    let (a, b) = pipe();
    (
        StreamLink::new(a, format!("{name} (host side)")),
        StreamLink::new(b, format!("{name} (device side)")),
    )
}

impl ByteStream for PipeEnd {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let tx = self
            .tx
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        tx.send(bytes.to_vec())
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))
    }

    fn read_within(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Received> {
        if self.leftover.is_empty() {
            match self.rx.recv_timeout(wait) {
                Ok(chunk) => self.leftover = chunk,
                Err(RecvTimeoutError::Timeout) => return Ok(Received::Nothing),
                Err(RecvTimeoutError::Disconnected) => return Ok(Received::Closed),
            }
        }
        let n = buf.len().min(self.leftover.len());
        buf[..n].copy_from_slice(&self.leftover[..n]);
        self.leftover.drain(..n);
        Ok(Received::Bytes(n))
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.tx = None;
        Ok(())
    }
}
