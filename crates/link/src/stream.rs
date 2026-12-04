use std::io;
use std::time::{Duration, Instant};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LinkError {
    #[error("could not open {target}: {reason}")]
    Open { target: String, reason: String },
    #[error("no reply within {} ms (got {} bytes: {:?})", waited.as_millis(), partial.len(), String::from_utf8_lossy(partial))]
    Timeout { waited: Duration, partial: Vec<u8> },
    #[error("the link was closed by the other side")]
    Closed { partial: Vec<u8> },
    #[error("link error: {0}")]
    Io(#[from] io::Error),
    #[error("bluetooth LE: {0}")]
    Ble(String),
}

pub trait Link: Send {
    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkError>;
    fn read_until(&mut self, delimiter: u8) -> Result<Vec<u8>, LinkError>;
    fn set_timeout(&mut self, timeout: Duration);
    fn timeout(&self) -> Duration;
    fn discard_input(&mut self) -> Result<Vec<u8>, LinkError>;
    fn close(&mut self) -> Result<(), LinkError>;
    fn describe(&self) -> String;
    fn read_some(&mut self, wait: Duration) -> Result<Vec<u8>, LinkError> {
        let _ = wait;
        Err(LinkError::Io(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("{} cannot read raw bytes", self.describe()),
        )))
    }
}

impl<L: Link + ?Sized> Link for Box<L> {
    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkError> {
        (**self).send(bytes)
    }
    fn read_until(&mut self, delimiter: u8) -> Result<Vec<u8>, LinkError> {
        (**self).read_until(delimiter)
    }
    fn set_timeout(&mut self, timeout: Duration) {
        (**self).set_timeout(timeout)
    }
    fn timeout(&self) -> Duration {
        (**self).timeout()
    }
    fn discard_input(&mut self) -> Result<Vec<u8>, LinkError> {
        (**self).discard_input()
    }
    fn close(&mut self) -> Result<(), LinkError> {
        (**self).close()
    }
    fn describe(&self) -> String {
        (**self).describe()
    }
    fn read_some(&mut self, wait: Duration) -> Result<Vec<u8>, LinkError> {
        (**self).read_some(wait)
    }
}

pub enum Received {
    Bytes(usize),
    Nothing,
    Closed,
}

pub trait ByteStream: Send {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn read_within(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Received>;
    fn shutdown(&mut self) -> io::Result<()>;
}

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);
const DISCARD_WAIT: Duration = Duration::from_millis(5);

pub struct StreamLink<S: ByteStream> {
    stream: S,
    pending: Vec<u8>,
    timeout: Duration,
    name: String,
    closed: bool,
}

impl<S: ByteStream> StreamLink<S> {
    pub fn new(stream: S, name: impl Into<String>) -> Self {
        Self {
            stream,
            pending: Vec::new(),
            timeout: DEFAULT_TIMEOUT,
            name: name.into(),
            closed: false,
        }
    }

    pub fn stream_mut(&mut self) -> &mut S {
        &mut self.stream
    }

    fn take_through(&mut self, delimiter: u8) -> Option<Vec<u8>> {
        let end = self.pending.iter().position(|&b| b == delimiter)?;
        let rest = self.pending.split_off(end + 1);
        let mut out = std::mem::replace(&mut self.pending, rest);
        out.pop();
        Some(out)
    }
}

impl<S: ByteStream> Link for StreamLink<S> {
    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkError> {
        if self.closed {
            return Err(LinkError::Closed {
                partial: Vec::new(),
            });
        }
        self.stream.write_all(bytes)?;
        Ok(())
    }

    fn read_until(&mut self, delimiter: u8) -> Result<Vec<u8>, LinkError> {
        let start = Instant::now();
        let deadline = start + self.timeout;
        let mut buf = [0u8; 512];
        loop {
            if let Some(out) = self.take_through(delimiter) {
                return Ok(out);
            }
            if self.closed {
                return Err(LinkError::Closed {
                    partial: std::mem::take(&mut self.pending),
                });
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(LinkError::Timeout {
                    waited: start.elapsed(),
                    partial: std::mem::take(&mut self.pending),
                });
            }
            match self.stream.read_within(&mut buf, deadline - now)? {
                Received::Bytes(n) => self.pending.extend_from_slice(&buf[..n]),
                Received::Nothing => {}
                Received::Closed => self.closed = true,
            }
        }
    }

    fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    fn discard_input(&mut self) -> Result<Vec<u8>, LinkError> {
        let mut dropped = std::mem::take(&mut self.pending);
        let mut buf = [0u8; 512];
        while !self.closed {
            match self.stream.read_within(&mut buf, DISCARD_WAIT)? {
                Received::Bytes(n) => dropped.extend_from_slice(&buf[..n]),
                Received::Nothing => break,
                Received::Closed => self.closed = true,
            }
        }
        Ok(dropped)
    }

    fn close(&mut self) -> Result<(), LinkError> {
        if !self.closed {
            self.closed = true;
            self.stream.shutdown()?;
        }
        Ok(())
    }

    fn describe(&self) -> String {
        self.name.clone()
    }

    fn read_some(&mut self, wait: Duration) -> Result<Vec<u8>, LinkError> {
        if !self.pending.is_empty() {
            return Ok(std::mem::take(&mut self.pending));
        }
        if self.closed {
            return Err(LinkError::Closed {
                partial: Vec::new(),
            });
        }
        let mut buf = [0u8; 512];
        match self.stream.read_within(&mut buf, wait)? {
            Received::Bytes(n) => Ok(buf[..n].to_vec()),
            Received::Nothing => Ok(Vec::new()),
            Received::Closed => {
                self.closed = true;
                Err(LinkError::Closed {
                    partial: Vec::new(),
                })
            }
        }
    }
}

pub(crate) fn is_timeout(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}
