use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::stream::{Link, LinkError};

pub type Recording = Arc<Mutex<Vec<String>>>;

pub struct RecordingLink<L: Link> {
    inner: L,
    lines: Recording,
    on: Arc<AtomicBool>,
}

fn printable_lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_text(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|b| matches!(b, b'\r' | b'\n' | 0x20..=0x7E))
}

impl<L: Link> RecordingLink<L> {
    pub fn new(inner: L) -> (Self, Recording) {
        Self::with_switch(inner, Arc::new(AtomicBool::new(true)))
    }

    pub fn with_switch(inner: L, on: Arc<AtomicBool>) -> (Self, Recording) {
        let lines = Recording::default();
        (
            RecordingLink {
                inner,
                lines: lines.clone(),
                on,
            },
            lines,
        )
    }

    fn push(&self, line: String) {
        if !self.on.load(Ordering::Relaxed) {
            return;
        }
        self.lines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(line);
    }
}

impl<L: Link> Link for RecordingLink<L> {
    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkError> {
        if !is_text(bytes) {
            let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
            self.push(format!("> {}", hex.join(" ")));
            return self.inner.send(bytes);
        }
        for l in printable_lines(bytes) {
            self.push(format!("> {l}"));
        }
        if printable_lines(bytes).is_empty() {
            self.push(">".into());
        }
        self.inner.send(bytes)
    }

    fn read_until(&mut self, delimiter: u8) -> Result<Vec<u8>, LinkError> {
        let r = self.inner.read_until(delimiter);
        match &r {
            Ok(bytes) => {
                for l in printable_lines(bytes) {
                    self.push(format!("< {l}"));
                }
            }
            Err(LinkError::Timeout { partial, .. }) => {
                for l in printable_lines(partial) {
                    self.push(format!("< {l}"));
                }
                self.push("# no prompt".into());
            }
            Err(_) => {}
        }
        r
    }

    fn set_timeout(&mut self, timeout: Duration) {
        self.inner.set_timeout(timeout)
    }

    fn timeout(&self) -> Duration {
        self.inner.timeout()
    }

    fn discard_input(&mut self) -> Result<Vec<u8>, LinkError> {
        self.inner.discard_input()
    }

    fn close(&mut self) -> Result<(), LinkError> {
        self.inner.close()
    }

    fn describe(&self) -> String {
        self.inner.describe()
    }

    fn read_some(&mut self, wait: Duration) -> Result<Vec<u8>, LinkError> {
        let r = self.inner.read_some(wait);
        if let Ok(bytes) = &r
            && !bytes.is_empty()
        {
            let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
            self.push(format!("< {}", hex.join(" ")));
        }
        r
    }
}
