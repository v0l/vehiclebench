use std::time::Duration;

use elm::{EcuId, Elm, ElmError, Fault};
use isotp::{CanId, OBD_FUNCTIONAL_11, OBD_FUNCTIONAL_29, Retarget};
use link::Link;

pub type Answer = (CanId, Vec<u8>);

#[derive(Debug, thiserror::Error)]
pub enum ProbeError {
    #[error("not sent, the module scan only reads: {0}")]
    Refused(String),
    #[error("{0}")]
    Adapter(String),
}

const IDENTITY_DID_BYTES: &[[u8; 2]] = &[
    [0xF1, 0x87],
    [0xF1, 0x8A],
    [0xF1, 0x8C],
    [0xF1, 0x90],
    [0xF1, 0x91],
    [0xF1, 0x95],
    [0xF1, 0x97],
];

pub fn read_only(request: &[u8], extended_allowed: bool) -> Result<(), ProbeError> {
    let ok = match request {
        [0x01, _] | [0x09, _] | [0x03] => true,
        [0x3E, sub] => matches!(sub, 0x00 | 0x80 | 0x01 | 0x02),
        [0x22, hi, lo] => IDENTITY_DID_BYTES.contains(&[*hi, *lo]),
        [0x19, 0x01, _] | [0x19, 0x02, _] => true,
        [0x1A, option] => (0x80..=0x9F).contains(option),
        [0x18, 0x02, 0xFF, 0x00] => true,
        [0x10, 0x01] => true,
        [0x10, 0x03] => extended_allowed,
        _ => false,
    };
    if ok {
        return Ok(());
    }
    let hex: Vec<String> = request.iter().map(|b| format!("{b:02X}")).collect();
    Err(ProbeError::Refused(hex.join(" ")))
}

pub fn is_pending(payload: &[u8]) -> bool {
    payload.len() >= 3 && payload[0] == 0x7F && payload[2] == 0x78
}

pub trait Probe {
    fn describe(&self) -> String;
    fn extended(&self) -> bool;
    fn set_functional_width(&mut self, extended: bool) -> Result<bool, ProbeError>;
    fn functional(&mut self, request: &[u8]) -> Result<Vec<Answer>, ProbeError>;
    fn physical(
        &mut self,
        tx: CanId,
        rx: CanId,
        request: &[u8],
        wait: Duration,
    ) -> Result<Option<Vec<u8>>, ProbeError>;
    fn finish(&mut self);
    fn logical(&self) -> bool {
        false
    }
}

pub struct ElmProbe<'a, L: Link> {
    elm: &'a mut Elm<L>,
    base: u8,
    now: u8,
    header: Option<CanId>,
    st: Option<u8>,
    flow: bool,
}

fn partner_protocol(p: u8) -> Option<u8> {
    match p {
        6 => Some(7),
        7 => Some(6),
        8 => Some(9),
        9 => Some(8),
        _ => None,
    }
}

fn is_29(p: u8) -> bool {
    matches!(p, 7 | 9 | 0xA)
}

fn adapter(e: ElmError) -> ProbeError {
    ProbeError::Adapter(e.to_string())
}

impl<'a, L: Link> ElmProbe<'a, L> {
    pub fn new(elm: &'a mut Elm<L>) -> Self {
        let base = elm.protocol().map(|p| p.number).unwrap_or(6);
        ElmProbe {
            elm,
            base,
            now: base,
            header: None,
            st: None,
            flow: false,
        }
    }

    fn ok(&mut self, cmd: &str) -> Result<(), ProbeError> {
        let r = self.elm.command(cmd).map_err(adapter)?;
        if r.is_ok() {
            Ok(())
        } else {
            Err(ProbeError::Adapter(format!(
                "{cmd}: the adapter answered {:?}",
                r.lines.join(" ")
            )))
        }
    }

    fn select(&mut self, extended: bool) -> Result<bool, ProbeError> {
        let want = if extended == is_29(self.base) {
            self.base
        } else {
            match partner_protocol(self.base) {
                Some(p) => p,
                None => return Ok(false),
            }
        };
        if want != self.now {
            self.elm.select_protocol(want).map_err(adapter)?;
            self.now = want;
            self.header = None;
            self.functional_headers()?;
        }
        Ok(true)
    }

    fn functional_headers(&mut self) -> Result<(), ProbeError> {
        self.ok("ATCRA")?;
        if is_29(self.now) {
            self.ok("ATCP18")?;
            self.ok("ATSHDB33F1")?;
        } else {
            self.ok("ATSH7DF")?;
        }
        self.header = None;
        Ok(())
    }

    fn timeout(&mut self, wait: Duration) -> Result<(), ProbeError> {
        let st = (wait.as_millis().div_ceil(4)).clamp(1, 255) as u8;
        if self.st != Some(st) {
            self.ok(&format!("ATST{st:02X}"))?;
            self.st = Some(st);
        }
        Ok(())
    }

    fn answers(&mut self, request: &[u8]) -> Result<Vec<Answer>, ProbeError> {
        match self.elm.request(request) {
            Ok(messages) => Ok(messages
                .into_iter()
                .filter_map(|m| match m.ecu {
                    EcuId::Can(raw) => Some((
                        if raw > 0x7FF || is_29(self.now) {
                            CanId::extended(raw)
                        } else {
                            CanId::standard(raw)
                        },
                        m.payload,
                    )),
                    _ => None,
                })
                .collect()),
            Err(ElmError::Adapter {
                fault: Fault::NoData,
                ..
            })
            | Err(ElmError::Timeout { .. }) => Ok(Vec::new()),
            Err(e) => Err(adapter(e)),
        }
    }
}

impl<L: Link> Probe for ElmProbe<'_, L> {
    fn describe(&self) -> String {
        match self.elm.protocol() {
            Some(p) => format!("{} on {}", p.name, self.elm.link().describe()),
            None => self.elm.link().describe(),
        }
    }

    fn extended(&self) -> bool {
        is_29(self.base)
    }

    fn set_functional_width(&mut self, extended: bool) -> Result<bool, ProbeError> {
        if !self.select(extended)? {
            return Ok(false);
        }
        self.functional_headers()?;
        Ok(true)
    }

    fn functional(&mut self, request: &[u8]) -> Result<Vec<Answer>, ProbeError> {
        if self.header.is_some() {
            self.functional_headers()?;
        }
        let mut out: Vec<Answer> = Vec::new();
        for (id, p) in self.answers(request)? {
            if !is_pending(&p) {
                out.push((id, p));
            }
        }
        Ok(out)
    }

    fn physical(
        &mut self,
        tx: CanId,
        rx: CanId,
        request: &[u8],
        wait: Duration,
    ) -> Result<Option<Vec<u8>>, ProbeError> {
        if !self.select(tx.is_extended())? {
            return Ok(None);
        }
        if self.header != Some(tx) {
            if tx.is_extended() {
                let raw = tx.raw();
                self.ok(&format!("ATCP{:02X}", (raw >> 24) & 0x1F))?;
                self.ok(&format!("ATSH{:06X}", raw & 0xFF_FFFF))?;
            } else {
                self.ok(&format!("ATSH{}", tx.hex()))?;
            }
            self.ok(&format!("ATCRA{}", rx.hex()))?;
            self.ok(&format!("ATFCSH{}", tx.hex()))?;
            if !self.flow {
                self.ok("ATFCSD300000")?;
                self.ok("ATFCSM1")?;
                self.flow = true;
            }
            self.header = Some(tx);
        }
        self.timeout(wait)?;
        Ok(self
            .answers(request)?
            .into_iter()
            .filter(|(id, p)| *id == rx && !is_pending(p))
            .map(|(_, p)| p)
            .next_back())
    }

    fn finish(&mut self) {
        if self.now != self.base {
            let _ = self.elm.select_protocol(self.base);
            self.now = self.base;
        }
        let _ = self.ok("ATFCSM0");
        self.flow = false;
        let _ = self.functional_headers();
        let _ = self.ok("ATST32");
        self.st = None;
    }
}

pub struct CanProbe<'a, T: Retarget> {
    obd: &'a mut elm::CanObd<T>,
    timing: elm::CanObdTiming,
    functional_id: Option<CanId>,
}

impl<'a, T: Retarget> CanProbe<'a, T> {
    pub fn new(obd: &'a mut elm::CanObd<T>) -> Self {
        let timing = obd.timing();
        let functional_id = obd.transport().functional_id();
        CanProbe {
            obd,
            timing,
            functional_id,
        }
    }
}

impl<T: Retarget> Probe for CanProbe<'_, T> {
    fn logical(&self) -> bool {
        self.obd.transport().logical()
    }

    fn describe(&self) -> String {
        use elm::ObdReads;
        format!(
            "{} on {}",
            self.obd.protocol().name,
            self.obd.obd_describe()
        )
    }

    fn extended(&self) -> bool {
        self.functional_id.is_some_and(|f| f.is_extended())
            || self.obd.header_format() == elm::HeaderFormat::Can29
    }

    fn set_functional_width(&mut self, extended: bool) -> Result<bool, ProbeError> {
        let id = if extended {
            OBD_FUNCTIONAL_29
        } else {
            OBD_FUNCTIONAL_11
        };
        if self.obd.transport().functional_id() == Some(id) {
            return Ok(true);
        }
        let native = extended == self.extended();
        Ok(self.obd.transport_mut().set_functional_id(Some(id)).is_ok() || native)
    }

    fn functional(&mut self, request: &[u8]) -> Result<Vec<Answer>, ProbeError> {
        use elm::ObdReads;
        let mut timing = self.timing;
        timing.first = timing.first.min(Duration::from_millis(500));
        self.obd.set_timing(timing);
        let answers = match self.obd.obd_request(request) {
            Ok(m) => m,
            Err(ElmError::Adapter {
                fault: Fault::NoData,
                ..
            }) => Vec::new(),
            Err(e) => return Err(adapter(e)),
        };
        Ok(answers
            .into_iter()
            .filter_map(|m| match m.ecu {
                EcuId::Can(raw) => Some((
                    if raw > 0x7FF {
                        CanId::extended(raw)
                    } else {
                        CanId::standard(raw)
                    },
                    m.payload,
                )),
                _ => None,
            })
            .collect())
    }

    fn physical(
        &mut self,
        tx: CanId,
        rx: CanId,
        request: &[u8],
        wait: Duration,
    ) -> Result<Option<Vec<u8>>, ProbeError> {
        let mut timing = self.timing;
        timing.first = wait;
        self.obd.set_timing(timing);
        self.obd
            .physical_request(tx, rx, request)
            .map(|r| r.map(|r| r.payload))
            .map_err(adapter)
    }

    fn finish(&mut self) {
        self.obd.set_timing(self.timing);
        if self.obd.transport().functional_id() != self.functional_id {
            let _ = self
                .obd
                .transport_mut()
                .set_functional_id(self.functional_id);
        }
    }
}
