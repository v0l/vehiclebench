use std::collections::VecDeque;
use std::time::{Duration, Instant};

use link::{Link, LinkError};
use thiserror::Error;

use crate::command::{Command, SETUP_DONE, batch, describe, parse_batch};
use crate::frame::{BadFrame, Deframer, Frame, FrameError, Header, MAX_ANSWER, encode, hex};

pub const ACK_MAX: usize = 16;
pub const LINK_TEST_TIMEOUT: Duration = Duration::from_millis(200);
pub const LINK_TEST_TRIES: usize = 2;
pub const FIRMWARE_TIMEOUT: Duration = Duration::from_millis(2000);

fn is_ack_shaped(payload: &[u8]) -> bool {
    payload.len() <= ACK_MAX && payload.first() == Some(&0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VciOptions {
    pub header: Header,
    pub seq_check: bool,
    pub ack_timeout: Duration,
    pub answer_timeout: Duration,
    pub max_answer: usize,
}

impl Default for VciOptions {
    fn default() -> Self {
        VciOptions {
            header: Header::Host,
            seq_check: true,
            ack_timeout: Duration::from_millis(500),
            answer_timeout: Duration::from_millis(2000),
            max_answer: MAX_ANSWER,
        }
    }
}

#[derive(Debug, Error)]
pub enum XtoolError {
    #[error("{command}: {source}")]
    Link {
        command: String,
        #[source]
        source: LinkError,
    },
    #[error("{command}: not sent, {reason}")]
    Refused { command: String, reason: String },
    #[error(
        "{command}: no acknowledge with sequence {seq:04X} within {} ms. Came back: {got}",
        waited.as_millis()
    )]
    NoAck {
        command: String,
        seq: u16,
        waited: Duration,
        got: String,
    },
    #[error(
        "{command}: acknowledged, but no data answer with sequence {seq:04X} within {} ms (an acknowledge may have been lost and the data taken for it). Came back: {got}",
        waited.as_millis()
    )]
    NoAnswer {
        command: String,
        seq: u16,
        waited: Duration,
        got: String,
    },
    #[error("{command}: the answer {answer} does not fit: {reason}")]
    BadAnswer {
        command: String,
        answer: String,
        reason: String,
    },
    #[error("{command}: the VCI said {answer}, {reason}")]
    Failed {
        command: String,
        answer: String,
        reason: String,
    },
}

impl XtoolError {
    pub fn is_timeout(&self) -> bool {
        matches!(self, XtoolError::NoAck { .. } | XtoolError::NoAnswer { .. })
    }
}

#[derive(Default)]
struct Seen {
    skipped: Vec<u16>,
    bad: Vec<BadFrame>,
    ack: Option<Vec<u8>>,
}

impl Seen {
    fn text(&self, dropped: &[u8]) -> String {
        let mut parts = Vec::new();
        if let Some(a) = &self.ack {
            parts.push(format!("the acknowledge {}", hex(a)));
        }
        if !self.skipped.is_empty() {
            let mut seqs: Vec<String> = self.skipped.iter().map(|s| format!("{s:04X}")).collect();
            seqs.dedup();
            parts.push(format!(
                "{} frame(s) with sequence {} (sequence mismatch, skipped)",
                self.skipped.len(),
                seqs.join(", ")
            ));
        }
        for b in &self.bad {
            parts.push(format!(
                "a frame dropped for {}: {}",
                b.error,
                hex(&b.bytes)
            ));
        }
        if !dropped.is_empty() {
            parts.push(format!(
                "{} bytes before any AA 55: {}",
                dropped.len(),
                hex(&dropped[..dropped.len().min(32)])
            ));
        }
        if parts.is_empty() {
            "nothing".into()
        } else {
            parts.join("; ")
        }
    }
}

pub struct Vci<L: Link> {
    link: L,
    seq: u16,
    done: Option<u16>,
    options: VciOptions,
    deframer: Deframer,
    unsolicited: VecDeque<Frame>,
    log: Vec<String>,
}

impl<L: Link> Vci<L> {
    pub fn new(link: L, options: VciOptions) -> Self {
        Vci {
            link,
            seq: 0,
            done: None,
            options,
            deframer: Deframer::new(&[crate::frame::ANSWER_START], options.max_answer),
            unsolicited: VecDeque::new(),
            log: Vec::new(),
        }
    }

    pub fn options(&self) -> VciOptions {
        self.options
    }

    pub fn set_answer_timeout(&mut self, t: Duration) {
        self.options.answer_timeout = t;
    }

    pub fn seq(&self) -> u16 {
        self.seq
    }

    pub fn log(&self) -> &[String] {
        &self.log
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn into_link(self) -> L {
        self.link
    }

    pub fn describe(&self) -> String {
        format!("XTOOL VCI on {}", self.link.describe())
    }

    pub fn link_test(&mut self) -> Result<(), XtoolError> {
        let commands = [Command::LinkTest];
        let mut last = None;
        for _ in 0..LINK_TEST_TRIES {
            match self.exchange(self.seq, &commands, LINK_TEST_TIMEOUT) {
                Ok(items) => {
                    let first = items.first().map(Vec::as_slice).unwrap_or_default();
                    if first.len() >= 2 && first[..2] == [0, 0] {
                        return Ok(());
                    }
                    return Err(XtoolError::Failed {
                        command: describe(&commands),
                        answer: hex(first),
                        reason: "not 00 00, so the VCI is not ready".into(),
                    });
                }
                Err(e) if e.is_timeout() => last = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last.expect("tried at least once"))
    }

    pub fn run(&mut self, commands: &[Command]) -> Result<Vec<Vec<u8>>, XtoolError> {
        self.run_within(commands, self.options.answer_timeout)
    }

    pub fn run_within(
        &mut self,
        commands: &[Command],
        wait: Duration,
    ) -> Result<Vec<Vec<u8>>, XtoolError> {
        self.seq = self.seq.wrapping_add(1);
        self.exchange(self.seq, commands, wait)
    }

    pub fn run_each(&mut self, commands: &[Command]) -> Result<Vec<Vec<u8>>, XtoolError> {
        let items = self.run(commands)?;
        if items.len() != commands.len() {
            return Err(XtoolError::BadAnswer {
                command: describe(commands),
                answer: format!("{} item(s)", items.len()),
                reason: format!("one item per sub-command, {}, was due", commands.len()),
            });
        }
        Ok(items)
    }

    pub fn voltage(&mut self) -> Result<f32, XtoolError> {
        let items = self.run_each(&[Command::Voltage])?;
        crate::command::voltage_volts(&items[0]).map_err(|reason| XtoolError::BadAnswer {
            command: Command::Voltage.to_string(),
            answer: hex(&items[0]),
            reason,
        })
    }

    pub fn firmware(&mut self) -> Result<String, XtoolError> {
        let items = self.run_within(&[Command::FirmwareVersion], FIRMWARE_TIMEOUT)?;
        let item = items.first().cloned().unwrap_or_default();
        crate::command::firmware_text(&item).map_err(|reason| XtoolError::BadAnswer {
            command: Command::FirmwareVersion.to_string(),
            answer: hex(&item),
            reason,
        })
    }

    pub fn take_unsolicited(&mut self) -> Option<Frame> {
        self.unsolicited.pop_front()
    }

    pub fn receive(&mut self, wait: Duration) -> Result<Option<Frame>, XtoolError> {
        if let Some(f) = self.unsolicited.pop_front() {
            return Ok(Some(f));
        }
        let deadline = Instant::now() + wait;
        let mut seen = Seen::default();
        loop {
            if let Some(f) = self.next_frame(&mut seen) {
                return Ok(Some(f));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.fill(left, "receive")?;
        }
    }

    fn next_frame(&mut self, seen: &mut Seen) -> Option<Frame> {
        loop {
            match self.deframer.pop()? {
                Ok(f) => return Some(f),
                Err(bad) => {
                    self.log
                        .push(format!("< dropped {}: {}", bad.error, hex(&bad.bytes)));
                    seen.bad.push(bad);
                }
            }
        }
    }

    fn fill(&mut self, wait: Duration, command: &str) -> Result<(), XtoolError> {
        let bytes = self
            .link
            .read_some(wait)
            .map_err(|source| XtoolError::Link {
                command: command.to_string(),
                source,
            })?;
        self.deframer.push(&bytes);
        Ok(())
    }

    fn await_seq(
        &mut self,
        seq: u16,
        command: &str,
        wait: Duration,
        seen: &mut Seen,
    ) -> Result<Option<Frame>, XtoolError> {
        let deadline = Instant::now() + wait;
        loop {
            while let Some(f) = self.next_frame(seen) {
                self.log
                    .push(format!("< {:04X} {}", f.seq, hex(&f.payload)));
                if !self.options.seq_check || f.seq == seq {
                    return Ok(Some(f));
                }
                if Some(f.seq) == self.done {
                    self.unsolicited.push_back(f);
                } else {
                    seen.skipped.push(f.seq);
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.fill(left, command)?;
        }
    }

    fn exchange(
        &mut self,
        seq: u16,
        commands: &[Command],
        wait: Duration,
    ) -> Result<Vec<Vec<u8>>, XtoolError> {
        let name = describe(commands);
        let payload = batch(commands);
        let bytes = encode(self.options.header, seq, &payload).map_err(|e| match e {
            FrameError::Refused(reason) => XtoolError::Refused {
                command: name.clone(),
                reason,
            },
            other => XtoolError::Refused {
                command: name.clone(),
                reason: other.to_string(),
            },
        })?;
        while let Some(f) = self.next_frame(&mut Seen::default()) {
            self.unsolicited.push_back(f);
        }
        self.deframer.take_dropped();
        self.log.push(format!("> {}", hex(&bytes)));
        self.link.send(&bytes).map_err(|source| XtoolError::Link {
            command: name.clone(),
            source,
        })?;
        let mut seen = Seen::default();
        if self.options.header == Header::Host {
            let ack_wait = self.options.ack_timeout.min(wait.max(LINK_TEST_TIMEOUT));
            match self.await_seq(seq, &name, ack_wait, &mut seen)? {
                Some(ack) if ack.payload.len() <= ACK_MAX => {
                    seen.ack = Some(ack.payload);
                }
                Some(ack) => {
                    let got = format!(
                        "a {} byte frame {} where an acknowledge of at most {ACK_MAX} bytes was due; {}",
                        ack.payload.len(),
                        hex(&ack.payload[..ack.payload.len().min(32)]),
                        seen.text(&self.deframer.take_dropped())
                    );
                    return Err(XtoolError::NoAck {
                        command: name,
                        seq,
                        waited: ack_wait,
                        got,
                    });
                }
                None => {
                    let got = seen.text(&self.deframer.take_dropped());
                    return Err(XtoolError::NoAck {
                        command: name,
                        seq,
                        waited: ack_wait,
                        got,
                    });
                }
            }
        }
        let Some(data) = self.await_seq(seq, &name, wait, &mut seen)? else {
            let got = seen.text(&self.deframer.take_dropped());
            return Err(XtoolError::NoAnswer {
                command: name,
                seq,
                waited: wait,
                got,
            });
        };
        self.done = Some(seq);
        if commands.iter().all(Command::is_setup) && is_ack_shaped(&data.payload) {
            return Ok(vec![vec![SETUP_DONE]; commands.len()]);
        }
        parse_batch(&data.payload).map_err(|reason| XtoolError::BadAnswer {
            command: name,
            answer: hex(&data.payload),
            reason,
        })
    }

    pub fn close(&mut self) -> Result<(), LinkError> {
        self.link.close()
    }
}
