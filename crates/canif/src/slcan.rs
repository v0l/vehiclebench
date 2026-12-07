use std::collections::VecDeque;
use std::time::{Duration, Instant};

use isotp::{CanBus, CanFrame, TransportError};
use link::{Link, LinkError};

use crate::slcan_codec::{
    Command, Frame, Reply, StatusFlags, encode_command, encode_frame, parse_reply,
};

const BELL: u8 = 0x07;
const SETUP_WAIT: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlcanConfig {
    pub bitrate: u32,
    pub listen_only: bool,
}

impl Default for SlcanConfig {
    fn default() -> Self {
        SlcanConfig {
            bitrate: 500_000,
            listen_only: false,
        }
    }
}

pub struct SlcanBus<L: Link> {
    link: L,
    config: SlcanConfig,
    partial: Vec<u8>,
    frames: VecDeque<Frame>,
    replies: VecDeque<Reply>,
    status: Option<StatusFlags>,
    closed: bool,
}

fn bus_err(e: impl std::fmt::Display) -> TransportError {
    TransportError::Bus(e.to_string())
}

fn link_err(e: LinkError) -> TransportError {
    match e {
        LinkError::Closed { .. } => TransportError::Closed,
        other => TransportError::Adapter(other.to_string()),
    }
}

impl<L: Link> SlcanBus<L> {
    pub fn open(link: L, config: SlcanConfig) -> Result<Self, TransportError> {
        let mut bus = SlcanBus {
            link,
            config,
            partial: Vec::new(),
            frames: VecDeque::new(),
            replies: VecDeque::new(),
            status: None,
            closed: false,
        };
        bus.link.discard_input().map_err(link_err)?;
        bus.command(Command::Close, false)?;
        bus.command(Command::Bitrate(config.bitrate), true)?;
        let start = if config.listen_only {
            Command::ListenOnly
        } else {
            Command::Open
        };
        bus.command(start, true)?;
        Ok(bus)
    }

    pub fn open_loopback(link: L, bitrate: u32) -> Result<Self, TransportError> {
        let mut bus = SlcanBus {
            link,
            config: SlcanConfig {
                bitrate,
                listen_only: false,
            },
            partial: Vec::new(),
            frames: VecDeque::new(),
            replies: VecDeque::new(),
            status: None,
            closed: false,
        };
        bus.link.discard_input().map_err(link_err)?;
        bus.command(Command::Close, false)?;
        bus.command(Command::Bitrate(bitrate), true)?;
        bus.command(Command::Loopback, true)?;
        Ok(bus)
    }

    pub fn firmware_version(&mut self) -> Option<String> {
        self.link.discard_input().ok();
        self.partial.clear();
        self.write(Command::FirmwareVersion).ok()?;
        let deadline = Instant::now() + SETUP_WAIT;
        while Instant::now() < deadline {
            self.pump(Duration::from_millis(20)).ok()?;
            if let Some(i) = self
                .replies
                .iter()
                .position(|r| matches!(r, Reply::Text(_)))
                && let Some(Reply::Text(t)) = self.replies.remove(i)
            {
                return Some(t);
            }
        }
        None
    }

    pub fn config(&self) -> SlcanConfig {
        self.config
    }

    pub fn last_status(&self) -> Option<StatusFlags> {
        self.status
    }

    pub fn version(&mut self) -> Option<String> {
        self.link.discard_input().ok();
        self.partial.clear();
        self.write(Command::Version).ok()?;
        let deadline = Instant::now() + SETUP_WAIT;
        while Instant::now() < deadline {
            self.pump(Duration::from_millis(20)).ok()?;
            if let Some(i) = self
                .replies
                .iter()
                .position(|r| matches!(r, Reply::Text(_)))
                && let Some(Reply::Text(t)) = self.replies.remove(i)
            {
                return Some(t);
            }
        }
        None
    }

    pub fn status(&mut self) -> Result<StatusFlags, TransportError> {
        self.write(Command::Status)?;
        let deadline = Instant::now() + SETUP_WAIT;
        while Instant::now() < deadline {
            self.pump(Duration::from_millis(20))?;
            if let Some(i) = self
                .replies
                .iter()
                .position(|r| matches!(r, Reply::Status(_)))
                && let Some(Reply::Status(s)) = self.replies.remove(i)
            {
                self.status = Some(s);
                return Ok(s);
            }
        }
        Err(TransportError::Adapter(
            "the slcan adapter did not answer F with its status flags".into(),
        ))
    }

    fn write(&mut self, command: Command) -> Result<(), TransportError> {
        let text = encode_command(command).map_err(bus_err)?;
        self.link.send(text.as_bytes()).map_err(link_err)
    }

    fn command(&mut self, command: Command, must_ack: bool) -> Result<(), TransportError> {
        self.replies.clear();
        self.write(command)?;
        let deadline = Instant::now() + SETUP_WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return if must_ack {
                    Err(TransportError::Adapter(format!(
                        "the slcan adapter did not answer {:?}. Check the port, that it runs slcan firmware and not candleLight, and the baud rate",
                        encode_command(command).unwrap_or_default().trim_end()
                    )))
                } else {
                    Ok(())
                };
            }
            self.pump(left.min(Duration::from_millis(20)))?;
            if let Some(i) = self
                .replies
                .iter()
                .position(|r| matches!(r, Reply::Ok | Reply::Error))
            {
                return match self.replies.remove(i) {
                    Some(Reply::Error) if must_ack => Err(TransportError::Adapter(format!(
                        "the slcan adapter refused {:?}",
                        encode_command(command).unwrap_or_default().trim_end()
                    ))),
                    _ => Ok(()),
                };
            }
        }
    }

    fn pump(&mut self, wait: Duration) -> Result<(), TransportError> {
        let bytes = self.link.read_some(wait).map_err(link_err)?;
        for b in bytes {
            match b {
                b'\r' => {
                    let line = String::from_utf8_lossy(&self.partial).into_owned();
                    self.partial.clear();
                    self.accept(parse_reply(&line));
                }
                BELL => {
                    self.partial.clear();
                    self.replies.push_back(Reply::Error);
                }
                b'\n' => {}
                other => {
                    if self.partial.len() < 256 {
                        self.partial.push(other);
                    }
                }
            }
        }
        Ok(())
    }

    fn accept(&mut self, parsed: Result<Reply, crate::SlcanError>) {
        match parsed {
            Ok(Reply::Frame(f)) => self.frames.push_back(f),
            Ok(Reply::Status(s)) => {
                self.status = Some(s);
                self.replies.push_back(Reply::Status(s));
            }
            Ok(Reply::TxAck { .. }) => {}
            Ok(other) => self.replies.push_back(other),
            Err(_) => {}
        }
    }
}

impl<L: Link> CanBus for SlcanBus<L> {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        if self.config.listen_only {
            return Err(TransportError::Unsupported(
                "this slcan adapter is in listen only mode and never transmits".into(),
            ));
        }
        let text = encode_frame(&Frame::classic(frame.id, &frame.data)).map_err(bus_err)?;
        self.link.send(text.as_bytes()).map_err(link_err)
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        let deadline = Instant::now() + timeout;
        loop {
            while let Some(f) = self.frames.pop_front() {
                if !f.fd && !f.remote {
                    return Ok(Some(CanFrame::new(f.id, &f.data)));
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if self.closed {
                return Err(TransportError::Closed);
            }
            let wait = left.max(Duration::from_millis(1));
            self.pump(wait)?;
            if self.frames.is_empty() && Instant::now() >= deadline {
                return Ok(None);
            }
        }
    }

    fn describe(&self) -> String {
        let mode = if self.config.listen_only {
            "listen only"
        } else {
            "normal"
        };
        format!(
            "slcan {} at {} bit/s, {mode}",
            self.link.describe(),
            self.config.bitrate
        )
    }
}

impl<L: Link> Drop for SlcanBus<L> {
    fn drop(&mut self) {
        let _ = self.write(Command::Close);
        let _ = self.link.close();
    }
}
