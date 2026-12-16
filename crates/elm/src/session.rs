use std::fmt;
use std::time::Duration;

use link::{Link, LinkError};
use thiserror::Error;

use crate::frames::{FrameError, HeaderFormat, Message, parse_messages};
use crate::identify::{
    AdapterReport, Check, CheckResult, Chip, DEVICE_DESCRIPTION_GENUINE, check_version,
    parse_elm_version, version_number,
};
use crate::reply::{Fault, Notice, Reply, parse_reply};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeouts {
    pub command: Duration,
    pub reset: Duration,
    pub search: Duration,
    pub recover: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts {
            command: Duration::from_secs(3),
            reset: Duration::from_secs(5),
            search: Duration::from_secs(15),
            recover: Duration::from_secs(1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protocol {
    pub number: u8,
    pub name: String,
    pub auto: bool,
}

impl Protocol {
    pub fn header_format(&self) -> HeaderFormat {
        match self.number {
            6 | 8 | 0xB | 0xC => HeaderFormat::Can11,
            7 | 9 | 0xA => HeaderFormat::Can29,
            _ => HeaderFormat::Legacy,
        }
    }

    pub fn is_can(&self) -> bool {
        self.header_format() != HeaderFormat::Legacy
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (protocol {:X}", self.name, self.number)?;
        if self.auto {
            f.write_str(", found by automatic search")?;
        }
        f.write_str(")")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exchange {
    pub command: String,
    pub answer: String,
}

fn tried_list(tried: &[Exchange]) -> String {
    tried
        .iter()
        .map(|e| format!("{} -> {}", e.command, e.answer))
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Error)]
pub enum ElmError {
    #[error("{command}: {source}")]
    Link { command: String, source: LinkError },
    #[error("{command}: no prompt within {} ms (partial answer {partial:?})", waited.as_millis())]
    Timeout {
        command: String,
        waited: Duration,
        partial: String,
    },
    #[error("{command}: {fault}")]
    Adapter { command: String, fault: Fault },
    #[error(
        "the device on {link} does not answer like an ELM327 or STN adapter. Tried: {}",
        tried_list(tried)
    )]
    Unrecognised { link: String, tried: Vec<Exchange> },
    #[error(
        "no vehicle protocol found: {fault}. Check that the ignition is on and the adapter is fully in the OBD socket"
    )]
    NoVehicle { fault: Fault },
    #[error("{command}: {source}")]
    Frame { command: String, source: FrameError },
    #[error("{command}: {source}")]
    Decode {
        command: String,
        source: obd::DecodeError,
    },
    #[error("{0}")]
    Usage(String),
    #[error("{command}: {reason}")]
    Carrier { command: String, reason: String },
}

impl ElmError {
    pub fn fault(&self) -> Option<&Fault> {
        match self {
            ElmError::Adapter { fault, .. } | ElmError::NoVehicle { fault } => Some(fault),
            _ => None,
        }
    }
}

fn answer_text(reply: &Reply) -> String {
    let mut parts: Vec<String> = reply
        .notices
        .iter()
        .filter(|n| **n == Notice::BusInitOk)
        .map(|_| "BUS INIT: OK".to_string())
        .collect();
    parts.extend(reply.lines.iter().cloned());
    if let Some(f) = &reply.fault {
        parts.push(match f {
            Fault::NotUnderstood => "?".to_string(),
            other => other.to_string(),
        });
    }
    if parts.is_empty() {
        "(empty)".into()
    } else {
        format!("{:?}", parts.join(" | "))
    }
}

pub struct Elm<L: Link> {
    link: L,
    timeouts: Timeouts,
    protocol: Option<Protocol>,
    adapter: Option<AdapterReport>,
    transcript: Vec<Exchange>,
    notes: Vec<String>,
}

const INIT_COMMANDS: &[&str] = &["ATE0", "ATL0", "ATS0", "ATH1"];

pub const OBD_WRITE_SERVICES: &[u8] = &[0x04, 0x08];

impl<L: Link> Elm<L> {
    pub fn new(link: L) -> Self {
        Self::with_timeouts(link, Timeouts::default())
    }

    pub fn with_timeouts(link: L, timeouts: Timeouts) -> Self {
        Elm {
            link,
            timeouts,
            protocol: None,
            adapter: None,
            transcript: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn into_link(self) -> L {
        self.link
    }

    pub fn timeouts(&self) -> Timeouts {
        self.timeouts
    }

    pub fn protocol(&self) -> Option<&Protocol> {
        self.protocol.as_ref()
    }

    pub fn adapter(&self) -> Option<&AdapterReport> {
        self.adapter.as_ref()
    }

    pub fn adapter_mut(&mut self) -> Option<&mut AdapterReport> {
        self.adapter.as_mut()
    }

    pub fn transcript(&self) -> &[Exchange] {
        &self.transcript
    }

    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    fn recover(&mut self) {
        self.link.set_timeout(self.timeouts.recover);
        if self.link.send(b"\r").is_ok() {
            let _ = self.link.read_until(b'>');
        }
        let _ = self.link.discard_input();
    }

    fn exchange(&mut self, command: &str, timeout: Duration) -> Result<Reply, ElmError> {
        let describe = self.link.describe();
        log::debug!("request {describe}: {command}");
        let link_err = |source| ElmError::Link {
            command: command.to_string(),
            source,
        };
        self.link.discard_input().map_err(link_err)?;
        self.link.set_timeout(timeout);
        self.link
            .send(format!("{command}\r").as_bytes())
            .map_err(link_err)?;
        match self.link.read_until(b'>') {
            Ok(raw) => {
                let reply = parse_reply(&raw, command);
                log::debug!(
                    "response {describe}: {}",
                    crate::logged::hex(&raw)
                );
                self.transcript.push(Exchange {
                    command: command.to_string(),
                    answer: answer_text(&reply),
                });
                Ok(reply)
            }
            Err(LinkError::Timeout { partial, .. }) => {
                let partial = String::from_utf8_lossy(&partial).trim().to_string();
                log::debug!("response {describe}: no prompt within {} ms", timeout.as_millis());
                self.transcript.push(Exchange {
                    command: command.to_string(),
                    answer: format!("no prompt within {} ms", timeout.as_millis()),
                });
                self.recover();
                Err(ElmError::Timeout {
                    command: command.to_string(),
                    waited: timeout,
                    partial,
                })
            }
            Err(e) => Err(link_err(e)),
        }
    }

    pub fn command(&mut self, command: &str) -> Result<Reply, ElmError> {
        let timeout = self.timeouts.command;
        self.exchange(command, timeout)
    }

    fn expect_ok(&mut self, command: &str) -> Result<(), ElmError> {
        let reply = self.command(command)?;
        if reply.is_ok() {
            return Ok(());
        }
        Err(ElmError::Adapter {
            command: command.to_string(),
            fault: reply.fault.unwrap_or(Fault::NotUnderstood),
        })
    }

    fn probe(&mut self, command: &str, timeout: Duration) -> Option<Reply> {
        self.exchange(command, timeout).ok()
    }

    fn unrecognised(&self, from: usize) -> ElmError {
        ElmError::Unrecognised {
            link: self.link.describe(),
            tried: self.transcript[from..].to_vec(),
        }
    }

    pub fn initialize(&mut self) -> Result<&AdapterReport, ElmError> {
        let start = self.transcript.len();
        let reset_timeout = self.timeouts.reset;
        let banner = self.probe("ATZ", reset_timeout);
        let banner_version = banner
            .as_ref()
            .and_then(|r| r.lines.iter().find_map(|l| parse_elm_version(l)));
        let mut basic_failures = Vec::new();
        for cmd in INIT_COMMANDS {
            match self.probe(cmd, self.timeouts.command) {
                Some(r) if r.is_ok() => {}
                None if banner.is_none() && basic_failures.is_empty() => {
                    return Err(self.unrecognised(start));
                }
                _ => basic_failures.push(*cmd),
            }
        }
        let ati = self.probe("ATI", self.timeouts.command);
        let ati_text = ati
            .as_ref()
            .and_then(|r| r.first_line().map(str::to_string))
            .unwrap_or_default();
        let ati_version = parse_elm_version(&ati_text);
        let sti = self.probe("STI", self.timeouts.command);
        let stn_firmware = sti
            .as_ref()
            .filter(|r| r.fault.is_none())
            .and_then(|r| r.first_line())
            .filter(|l| l.to_ascii_uppercase().starts_with("STN"))
            .map(str::to_string);
        let version = ati_version.or(banner_version);
        if (version.is_none() && stn_firmware.is_none())
            || basic_failures.len() == INIT_COMMANDS.len()
        {
            return Err(self.unrecognised(start));
        }

        let mut checks = Vec::new();
        let mut maker = None;
        let chip = match stn_firmware {
            Some(firmware) => {
                let device = self
                    .probe("STDI", self.timeouts.command)
                    .filter(|r| r.fault.is_none())
                    .and_then(|r| r.first_line().map(str::to_string));
                maker = self
                    .probe("STMFR", self.timeouts.command)
                    .filter(|r| r.fault.is_none())
                    .and_then(|r| r.first_line().map(str::to_string));
                checks.push(Check {
                    name: "STI",
                    result: CheckResult::Pass,
                    detail: format!("answered {firmware:?}, an STN chip"),
                });
                Chip::Stn { firmware, device }
            }
            None => {
                let version = version.unwrap_or_default();
                checks.push(check_version(&version));
                checks.push(Check {
                    name: "STI",
                    result: CheckResult::Info,
                    detail: format!(
                        "answered {}, not an STN chip",
                        sti.as_ref()
                            .map(answer_text)
                            .unwrap_or_else(|| "nothing".into())
                    ),
                });
                Chip::Elm { version }
            }
        };

        for cmd in &basic_failures {
            checks.push(Check {
                name: "basic command",
                result: CheckResult::Fail,
                detail: format!("{cmd} was not accepted"),
            });
        }

        let description = self.probe("AT@1", self.timeouts.command);
        let description_text = description
            .as_ref()
            .filter(|r| r.fault.is_none())
            .and_then(|r| r.first_line().map(str::to_string));
        if let Chip::Elm { version } = &chip {
            checks.push(match &description_text {
                Some(d) if d == DEVICE_DESCRIPTION_GENUINE => Check {
                    name: "AT@1",
                    result: CheckResult::Pass,
                    detail: "prints the ELM327 device description".into(),
                },
                Some(d) => Check {
                    name: "AT@1",
                    result: CheckResult::Info,
                    detail: format!("prints {d:?} instead of the ELM327 text"),
                },
                None => Check {
                    name: "AT@1",
                    result: CheckResult::Fail,
                    detail: format!(
                        "answered {} although every ELM327 since v1.0 has this command",
                        description
                            .as_ref()
                            .map(answer_text)
                            .unwrap_or_else(|| "nothing".into())
                    ),
                },
            });
            if version_number(version).is_some_and(|v| v >= (2, 1)) {
                let ctm = self.probe("ATCTM1", self.timeouts.command);
                let ok = ctm.as_ref().is_some_and(Reply::is_ok);
                checks.push(Check {
                    name: "v2.1 commands",
                    result: if ok {
                        CheckResult::Pass
                    } else {
                        CheckResult::Fail
                    },
                    detail: if ok {
                        "ATCTM1 accepted".into()
                    } else {
                        format!(
                            "claims v{version} but ATCTM1 (added in v2.1) answered {}",
                            ctm.as_ref()
                                .map(answer_text)
                                .unwrap_or_else(|| "nothing".into())
                        )
                    },
                });
            }
        }

        let voltage = self
            .probe("ATRV", self.timeouts.command)
            .filter(|r| r.fault.is_none())
            .and_then(|r| r.first_line().map(str::to_string));

        let report = AdapterReport {
            chip,
            id_string: ati_text,
            description: description_text,
            maker,
            voltage,
            checks,
        };
        if report.is_suspect() {
            self.timeouts.command *= 2;
            self.notes.push(format!(
                "adapter looks like a clone, command timeout raised to {} ms",
                self.timeouts.command.as_millis()
            ));
        }
        let describe = self.link.describe();
        crate::logged::adapter(&describe, &report.title(), &report.verdict_message());
        for check in &report.checks {
            crate::logged::adapter_check(check.name, &check.result.to_string(), &check.detail);
        }
        self.adapter = Some(report);
        Ok(self.adapter.as_ref().expect("just set"))
    }

    pub fn detect_protocol(&mut self) -> Result<&Protocol, ElmError> {
        self.expect_ok("ATSP0")?;
        let search = self.timeouts.search;
        let reply = self.exchange("0100", search)?;
        if let Some(fault) = reply.fault.clone()
            && reply.lines.is_empty()
        {
            let describe = self.link.describe();
            crate::logged::protocol_refused(&describe, &fault.to_string());
            return Err(ElmError::NoVehicle { fault });
        }
        let dpn = self.command("ATDPN")?;
        let code = dpn
            .first_line()
            .map(|l| l.trim().to_ascii_uppercase())
            .unwrap_or_default();
        let auto = code.starts_with('A');
        let number = u8::from_str_radix(code.trim_start_matches('A'), 16).map_err(|_| {
            ElmError::Usage(format!("ATDPN answered {code:?}, not a protocol number"))
        })?;
        if number == 0 {
            return Err(ElmError::NoVehicle {
                fault: Fault::UnableToConnect,
            });
        }
        let name = self
            .command("ATDP")?
            .first_line()
            .map(|l| l.trim_start_matches("AUTO, ").to_string())
            .unwrap_or_default();
        self.protocol = Some(Protocol { number, name, auto });
        let describe = self.link.describe();
        crate::logged::protocol(&describe, &self.protocol.as_ref().expect("just set").to_string());
        Ok(self.protocol.as_ref().expect("just set"))
    }

    pub fn select_protocol(&mut self, number: u8) -> Result<&Protocol, ElmError> {
        self.expect_ok(&format!("ATSP{number:X}"))?;
        let name = self
            .command("ATDP")?
            .first_line()
            .map(|l| l.trim_start_matches("AUTO, ").to_string())
            .unwrap_or_default();
        self.protocol = Some(Protocol {
            number,
            name,
            auto: false,
        });
        let describe = self.link.describe();
        crate::logged::protocol(&describe, &self.protocol.as_ref().expect("just set").to_string());
        Ok(self.protocol.as_ref().expect("just set"))
    }

    pub fn header_format(&self) -> HeaderFormat {
        self.protocol
            .as_ref()
            .map(Protocol::header_format)
            .unwrap_or(HeaderFormat::None)
    }

    pub fn request(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError> {
        let describe = self.link.describe();
        if let Some(&sid) = bytes.first()
            && OBD_WRITE_SERVICES.contains(&sid)
        {
            let reason = format!(
                "mode {sid:02X} is a write to the car; writes go only through the write gate, which needs a confirmation for one control unit"
            );
            crate::logged::refused_request(&describe, bytes, &reason);
            return Err(ElmError::Usage(reason));
        }
        self.request_write(bytes)
    }

    pub fn request_write(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError> {
        if self.protocol.is_none() {
            return Err(ElmError::Usage(
                "no vehicle protocol yet, call detect_protocol first".into(),
            ));
        }
        let command: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
        let reply = self.command(&command)?;
        if let Some(fault) = reply.fault {
            return Err(ElmError::Adapter { command, fault });
        }
        parse_messages(&reply.lines, self.header_format())
            .map_err(|source| ElmError::Frame { command, source })
    }

    pub fn close(&mut self) -> Result<(), LinkError> {
        self.link.close()
    }
}
