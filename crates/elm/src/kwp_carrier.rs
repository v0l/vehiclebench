use std::fmt;

use kwp::{
    KWP_NRC_BUSY, KWP_NRC_PENDING, KeyBytes, KwpError, KwpService, NEGATIVE, TESTER_ADDRESS, decode,
};
use link::Link;

use crate::reply::{Fault, Notice, Reply};
use crate::session::{Elm, ElmError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KwpInit {
    FiveBaud,
    Fast,
}

impl KwpInit {
    pub fn protocol(self) -> u8 {
        match self {
            KwpInit::FiveBaud => 4,
            KwpInit::Fast => 5,
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            KwpInit::FiveBaud => "ATSI",
            KwpInit::Fast => "ATFI",
        }
    }
}

impl fmt::Display for KwpInit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            KwpInit::FiveBaud => "5 baud init",
            KwpInit::Fast => "fast init",
        })
    }
}

pub struct KwpSetupError<L: Link> {
    pub elm: Elm<L>,
    pub error: KwpError,
}

pub struct ElmKwp<L: Link> {
    elm: Elm<L>,
    ecu: u8,
    init: KwpInit,
    keywords: Option<KeyBytes>,
    pending_seen: usize,
}

fn adapter_err(e: ElmError) -> KwpError {
    KwpError::Adapter(e.to_string())
}

pub fn parse_keywords(line: &str) -> Option<(u8, u8)> {
    let c: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    let rest = c.strip_prefix("1:")?;
    let (a, b) = rest.split_once("2:")?;
    Some((
        u8::from_str_radix(a, 16).ok()?,
        u8::from_str_radix(b, 16).ok()?,
    ))
}

fn hex_bytes(line: &str) -> Option<Vec<u8>> {
    let c: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    if c.is_empty() || !c.len().is_multiple_of(2) || !c.is_ascii() {
        return None;
    }
    (0..c.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&c[i..i + 2], 16).ok())
        .collect()
}

impl<L: Link> ElmKwp<L> {
    pub fn new(
        mut elm: Elm<L>,
        ecu: u8,
        init: KwpInit,
        init_address: u8,
    ) -> Result<Self, Box<KwpSetupError<L>>> {
        match Self::setup(&mut elm, ecu, init, init_address) {
            Ok(keywords) => Ok(ElmKwp {
                elm,
                ecu,
                init,
                keywords,
                pending_seen: 0,
            }),
            Err(error) => Err(Box::new(KwpSetupError { elm, error })),
        }
    }

    fn setup(
        elm: &mut Elm<L>,
        ecu: u8,
        init: KwpInit,
        init_address: u8,
    ) -> Result<Option<KeyBytes>, KwpError> {
        elm.select_protocol(init.protocol()).map_err(adapter_err)?;
        expect_ok(elm, "ATH1")?;
        if init == KwpInit::FiveBaud {
            expect_ok(elm, &format!("ATIIA{init_address:02X}"))?;
        }
        let reply = elm.command(init.command()).map_err(adapter_err)?;
        match &reply.fault {
            Some(Fault::BusInitError) | Some(Fault::NoData) | Some(Fault::UnableToConnect) => {
                return Err(KwpError::Adapter(format!(
                    "{} answered {}: no ECU answered the {init}. Check the ignition is on, try --init {}, or run `vehiclebench scan` in case the car is on CAN",
                    init.command(),
                    reply_text(&reply),
                    match init {
                        KwpInit::Fast => "5baud",
                        KwpInit::FiveBaud => "fast",
                    }
                )));
            }
            Some(f) => {
                return Err(KwpError::Adapter(format!("{}: {f}", init.command())));
            }
            None if !reply.notices.contains(&Notice::BusInitOk) => {
                return Err(KwpError::Adapter(format!(
                    "{} answered {}, not BUS INIT: OK",
                    init.command(),
                    reply_text(&reply)
                )));
            }
            None => {}
        }
        let keywords = elm
            .command("ATKW")
            .ok()
            .filter(|r| r.fault.is_none())
            .and_then(|r| r.first_line().and_then(parse_keywords))
            .map(|(kb1, kb2)| KeyBytes {
                kb1: kb1 & 0x7F,
                kb2,
            });
        expect_ok(elm, &format!("ATSH81{ecu:02X}{TESTER_ADDRESS:02X}"))?;
        Ok(keywords)
    }

    pub fn keywords(&self) -> Option<KeyBytes> {
        self.keywords
    }

    pub fn init(&self) -> KwpInit {
        self.init
    }

    pub fn elm(&self) -> &Elm<L> {
        &self.elm
    }

    pub fn into_elm(self) -> Elm<L> {
        self.elm
    }

    pub fn close(&mut self) -> Result<(), KwpError> {
        expect_ok(&mut self.elm, "ATPC")
    }

    fn frames(&self, command: &str, reply: &Reply) -> Result<Vec<(u8, Vec<u8>)>, KwpError> {
        let mut out = Vec::new();
        for line in &reply.lines {
            let bytes = hex_bytes(line).ok_or_else(|| {
                KwpError::Adapter(format!("{command}: could not read the line {line:?}"))
            })?;
            let frame = decode(&bytes)?;
            if frame.target.is_some_and(|t| t != TESTER_ADDRESS) {
                continue;
            }
            out.push((frame.source.unwrap_or(self.ecu), frame.data));
        }
        if out.iter().any(|(s, _)| *s == self.ecu) {
            out.retain(|(s, _)| *s == self.ecu);
        }
        Ok(out)
    }
}

fn reply_text(reply: &Reply) -> String {
    let mut parts = reply.lines.clone();
    if let Some(f) = &reply.fault {
        parts.push(f.to_string());
    }
    if parts.is_empty() {
        "nothing".into()
    } else {
        parts.join(" | ")
    }
}

fn expect_ok<L: Link>(elm: &mut Elm<L>, cmd: &str) -> Result<(), KwpError> {
    let reply = elm.command(cmd).map_err(adapter_err)?;
    if reply.is_ok() {
        return Ok(());
    }
    Err(KwpError::Adapter(format!(
        "{cmd} answered {}",
        reply_text(&reply)
    )))
}

impl<L: Link> KwpService for ElmKwp<L> {
    fn request_write(&mut self, data: &[u8]) -> Result<Vec<u8>, KwpError> {
        let Some(&service) = data.first() else {
            return Err(KwpError::TooLong { length: 0 });
        };
        if data.len() > 7 {
            return Err(KwpError::Adapter(format!(
                "an ELM327 sends at most 7 data bytes on KWP, this request has {}",
                data.len()
            )));
        }
        let command: String = data.iter().map(|b| format!("{b:02X}")).collect();
        let waited = self.elm.timeouts().command;
        for _ in 0..4 {
            let reply = self.elm.command(&command).map_err(adapter_err)?;
            match &reply.fault {
                None => {}
                Some(Fault::NoData) if reply.lines.is_empty() => {
                    return Err(KwpError::NoResponse { service, waited });
                }
                Some(Fault::DataError) => {
                    return Err(KwpError::Adapter(format!(
                        "{command}: the adapter flagged a damaged answer {} (DATA ERROR)",
                        reply.lines.join(" | ")
                    )));
                }
                Some(f) if reply.lines.is_empty() => {
                    return Err(KwpError::Adapter(format!("{command}: {f}")));
                }
                Some(_) => {}
            }
            let frames = self.frames(&command, &reply)?;
            let mut busy = false;
            let mut pending = false;
            for (source, d) in frames {
                if d.len() >= 3 && d[0] == NEGATIVE && d[1] == service {
                    match d[2] {
                        KWP_NRC_PENDING => {
                            self.pending_seen += 1;
                            pending = true;
                            continue;
                        }
                        KWP_NRC_BUSY => {
                            busy = true;
                            continue;
                        }
                        code => {
                            return Err(KwpError::Negative {
                                ecu: source,
                                service,
                                code,
                            });
                        }
                    }
                }
                if d.first() == Some(&(service | 0x40)) {
                    return Ok(d[1..].to_vec());
                }
                return Err(KwpError::WrongReply { service, got: d });
            }
            if busy {
                continue;
            }
            if pending {
                return Err(KwpError::Adapter(format!(
                    "ECU {:02X} answered response pending (NRC 78) and the adapter stopped listening before the answer came",
                    self.ecu
                )));
            }
            return Err(KwpError::NoResponse { service, waited });
        }
        Err(KwpError::Negative {
            ecu: self.ecu,
            service,
            code: KWP_NRC_BUSY,
        })
    }

    fn ecu(&self) -> u8 {
        self.ecu
    }

    fn pending_seen(&self) -> usize {
        self.pending_seen
    }

    fn describe(&self) -> String {
        format!(
            "KWP2000 to ECU {:02X} after {} through the ELM327 on {}",
            self.ecu,
            self.init,
            self.elm.link().describe()
        )
    }
}
