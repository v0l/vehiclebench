use std::collections::BTreeSet;
use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::time::{Duration, Instant};

use isotp::CanId;

use crate::function::Function;

pub const TOKEN_LIFETIME: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatteryRange {
    pub min: f32,
    pub max: f32,
}

impl Default for BatteryRange {
    fn default() -> Self {
        BatteryRange {
            min: 11.5,
            max: 15.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allow {
    ecu: CanId,
    function: &'static str,
    nonce: u64,
    issued: Instant,
}

impl Allow {
    pub fn ecu(&self) -> CanId {
        self.ecu
    }

    pub fn function(&self) -> &'static str {
        self.function
    }

    pub fn nonce(&self) -> u64 {
        self.nonce
    }

    pub fn expires(&self) -> Instant {
        self.issued + TOKEN_LIFETIME
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    WritesOff,
    NotConfirmed { ecu: CanId, typed: String },
    NoToken,
    Expired { ecu: CanId },
    OtherEcu { allowed: CanId, target: CanId },
    OtherFunction { allowed: String, wanted: String },
    UnknownToken,
    Session { have: u8, need: Vec<u8> },
    SessionUnknown(String),
    BatteryLow { volts: f32, min: f32 },
    BatteryHigh { volts: f32, max: f32 },
    BatteryUnknown(String),
    BatteryNotSet,
    Unsupported(String),
}

fn hex_list(sessions: &[u8]) -> String {
    sessions
        .iter()
        .map(|s| format!("{s:02X} ({})", uds::session_name(*s)))
        .collect::<Vec<_>>()
        .join(" or ")
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::WritesOff => f.write_str("writes to the car are off"),
            Refusal::NotConfirmed { ecu, typed } => write!(
                f,
                "the confirmation {typed:?} does not name the control unit {ecu}; type {ecu} to confirm"
            ),
            Refusal::NoToken => f.write_str(
                "no confirmation for this write; each write needs a confirmation that names the control unit",
            ),
            Refusal::Expired { ecu } => write!(
                f,
                "the confirmation for {ecu} is older than {} s; confirm again",
                TOKEN_LIFETIME.as_secs()
            ),
            Refusal::OtherEcu { allowed, target } => write!(
                f,
                "the confirmation names control unit {allowed}, but this write goes to {target}"
            ),
            Refusal::OtherFunction { allowed, wanted } => write!(
                f,
                "the confirmation is for {allowed}, not for {wanted}"
            ),
            Refusal::UnknownToken => f.write_str(
                "the confirmation was already used or was not given by this session; confirm again",
            ),
            Refusal::Session { have, need } => write!(
                f,
                "the control unit is in session {have:02X} ({}), this write needs session {}",
                uds::session_name(*have),
                hex_list(need)
            ),
            Refusal::SessionUnknown(e) => {
                write!(f, "could not read the control unit's active session: {e}")
            }
            Refusal::BatteryLow { volts, min } => write!(
                f,
                "the battery reads {volts:.1} V, below {min:.1} V; charge it or connect a charger first"
            ),
            Refusal::BatteryHigh { volts, max } => write!(
                f,
                "the battery reads {volts:.1} V, above {max:.1} V; check the charger"
            ),
            Refusal::BatteryUnknown(e) => write!(f, "could not read the battery voltage: {e}"),
            Refusal::BatteryNotSet => f.write_str(
                "no battery range is set for flashing; set the lowest battery voltage you accept for a flash in the settings first",
            ),
            Refusal::Unsupported(e) => f.write_str(e),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotDone {
    Negative { from: String, code: u8 },
    NoReply,
    Unexpected(Vec<u8>),
    Link(String),
}

impl NotDone {
    pub fn nrc(&self) -> Option<u8> {
        match self {
            NotDone::Negative { code, .. } => Some(*code),
            _ => None,
        }
    }
}

impl fmt::Display for NotDone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotDone::Negative { from, code } => write!(
                f,
                "{from} refused it with NRC {code:02X} {}",
                uds::nrc_name(*code)
            ),
            NotDone::NoReply => f.write_str("no reply came from the control unit"),
            NotDone::Unexpected(bytes) => {
                write!(f, "the reply {} does not confirm it", hex(bytes))
            }
            NotDone::Link(e) => write!(f, "the request could not be sent: {e}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Refused(Refusal),
    NotDone(NotDone),
    Done { reply: Vec<u8> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub ecu: CanId,
    pub function: Function,
    pub battery: Option<f32>,
    pub session: Option<u8>,
    pub sent: Option<Vec<u8>>,
    pub outcome: Outcome,
}

impl Report {
    pub fn refused(ecu: CanId, function: &Function, refusal: Refusal) -> Self {
        Report {
            ecu,
            function: function.clone(),
            battery: None,
            session: None,
            sent: None,
            outcome: Outcome::Refused(refusal),
        }
    }

    pub fn done(&self) -> bool {
        matches!(self.outcome, Outcome::Done { .. })
    }

    pub fn sent(&self) -> bool {
        self.sent.is_some()
    }

    pub fn nrc(&self) -> Option<u8> {
        match &self.outcome {
            Outcome::NotDone(n) => n.nrc(),
            _ => None,
        }
    }

    pub fn headline(&self) -> String {
        match &self.outcome {
            Outcome::Done { .. } => "done".into(),
            Outcome::NotDone(_) => "not done".into(),
            Outcome::Refused(_) => "not sent".into(),
        }
    }

    pub fn text(&self) -> String {
        match &self.outcome {
            Outcome::Done { reply } => format!(
                "done: control unit {} confirmed {} (positive reply {})",
                self.ecu,
                self.function,
                hex(reply)
            ),
            Outcome::NotDone(n) => format!("not done: {} on {}: {n}", self.function, self.ecu),
            Outcome::Refused(r) => {
                format!("not sent: {} on {}: {r}", self.function, self.ecu)
            }
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text())
    }
}

pub enum Sent {
    Reply { from: String, payload: Vec<u8> },
    Nothing,
}

pub trait WriteTarget {
    fn ecu(&self) -> CanId;
    fn battery_volts(&mut self) -> Result<f32, String>;
    fn active_session(&mut self) -> Result<u8, String>;
    fn send(&mut self, request: &[u8]) -> Result<Sent, String>;
}

pub struct Gate {
    enabled: bool,
    battery: BatteryRange,
    issued: BTreeSet<u64>,
    hasher: RandomState,
    counter: u64,
}

impl Default for Gate {
    fn default() -> Self {
        Self::off()
    }
}

pub fn same_ecu(typed: &str, ecu: CanId) -> bool {
    CanId::parse(typed.trim()).is_some_and(|t| t == ecu)
}

impl Gate {
    pub fn off() -> Self {
        Gate {
            enabled: false,
            battery: BatteryRange::default(),
            issued: BTreeSet::new(),
            hasher: RandomState::new(),
            counter: 0,
        }
    }

    pub fn on() -> Self {
        Gate {
            enabled: true,
            ..Self::off()
        }
    }

    pub fn with_battery(mut self, range: BatteryRange) -> Self {
        self.battery = range;
        self
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.issued.clear();
        }
    }

    pub fn battery(&self) -> BatteryRange {
        self.battery
    }

    pub fn set_battery(&mut self, range: BatteryRange) {
        self.battery = range;
    }

    fn nonce(&mut self) -> u64 {
        loop {
            self.counter = self.counter.wrapping_add(1);
            let mut h = self.hasher.build_hasher();
            h.write_u64(self.counter);
            h.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
            );
            let n = h.finish();
            if !self.issued.contains(&n) {
                return n;
            }
        }
    }

    pub fn allow(
        &mut self,
        ecu: CanId,
        function: &Function,
        typed: &str,
    ) -> Result<Allow, Refusal> {
        self.allow_at(ecu, function, typed, Instant::now())
    }

    pub fn allow_at(
        &mut self,
        ecu: CanId,
        function: &Function,
        typed: &str,
        now: Instant,
    ) -> Result<Allow, Refusal> {
        if !self.enabled {
            return Err(Refusal::WritesOff);
        }
        if !same_ecu(typed, ecu) {
            return Err(Refusal::NotConfirmed {
                ecu,
                typed: typed.to_string(),
            });
        }
        let nonce = self.nonce();
        self.issued.insert(nonce);
        Ok(Allow {
            ecu,
            function: function.id(),
            nonce,
            issued: now,
        })
    }

    fn check(
        &mut self,
        ecu: CanId,
        allow: Option<&Allow>,
        function: &Function,
        now: Instant,
    ) -> Result<(), Refusal> {
        let outcome = self.check_inner(ecu, allow, function, now);
        if let Err(r) = &outcome {
            log::warn!(
                "write to {} refused before it was sent: {}: {r}",
                ecu,
                function.id()
            );
        }
        outcome
    }

    fn check_inner(
        &mut self,
        ecu: CanId,
        allow: Option<&Allow>,
        function: &Function,
        now: Instant,
    ) -> Result<(), Refusal> {
        if !self.enabled {
            return Err(Refusal::WritesOff);
        }
        let Some(allow) = allow else {
            return Err(Refusal::NoToken);
        };
        if !self.issued.contains(&allow.nonce) {
            return Err(Refusal::UnknownToken);
        }
        if now.saturating_duration_since(allow.issued) > TOKEN_LIFETIME || now < allow.issued {
            self.issued.remove(&allow.nonce);
            return Err(Refusal::Expired { ecu: allow.ecu });
        }
        if allow.ecu != ecu {
            return Err(Refusal::OtherEcu {
                allowed: allow.ecu,
                target: ecu,
            });
        }
        if allow.function != function.id() {
            return Err(Refusal::OtherFunction {
                allowed: allow.function.to_string(),
                wanted: function.id().to_string(),
            });
        }
        Ok(())
    }

    pub fn run(
        &mut self,
        target: &mut dyn WriteTarget,
        allow: Option<&Allow>,
        function: &Function,
    ) -> Report {
        self.run_at(target, allow, function, Instant::now())
    }

    pub fn run_at(
        &mut self,
        target: &mut dyn WriteTarget,
        allow: Option<&Allow>,
        function: &Function,
        now: Instant,
    ) -> Report {
        let ecu = target.ecu();
        let mut report = Report {
            ecu,
            function: function.clone(),
            battery: None,
            session: None,
            sent: None,
            outcome: Outcome::Refused(Refusal::NoToken),
        };
        let admitted = self.admit_at(target, allow, function, now);
        report.battery = admitted.battery;
        report.session = admitted.session;
        if let Err(r) = admitted.result {
            report.outcome = Outcome::Refused(r);
            return report;
        }
        let request = function.request();
        report.sent = Some(request.clone());
        log::info!(
            "write sent to {}: {} {}",
            ecu,
            function.id(),
            hex(&request)
        );
        report.outcome = match target.send(&request) {
            Err(e) => Outcome::NotDone(NotDone::Link(e)),
            Ok(Sent::Nothing) => Outcome::NotDone(NotDone::NoReply),
            Ok(Sent::Reply { from, payload }) => interpret(function, from, payload),
        };
        match &report.outcome {
            Outcome::Done { reply } => log::info!(
                "write confirmed by {}: {} {}",
                ecu,
                function.id(),
                hex(reply)
            ),
            Outcome::NotDone(n) => {
                log::error!("write to {} not done: {}: {n}", ecu, function.id())
            }
            Outcome::Refused(r) => {
                log::warn!("write to {} refused: {}: {r}", ecu, function.id())
            }
        }
        report
    }

    pub fn precheck(
        &mut self,
        ecu: CanId,
        allow: Option<&Allow>,
        function: &Function,
    ) -> Result<(), Refusal> {
        self.check(ecu, allow, function, Instant::now())
    }

    pub fn admit(
        &mut self,
        target: &mut dyn WriteTarget,
        allow: Option<&Allow>,
        function: &Function,
    ) -> Admitted {
        self.admit_at(target, allow, function, Instant::now())
    }

    pub fn admit_at(
        &mut self,
        target: &mut dyn WriteTarget,
        allow: Option<&Allow>,
        function: &Function,
        now: Instant,
    ) -> Admitted {
        let ecu = target.ecu();
        let mut out = Admitted {
            battery: None,
            session: None,
            result: Ok(()),
        };
        if let Err(r) = self.check(ecu, allow, function, now) {
            out.result = Err(r);
            return out;
        }
        let allow = allow.expect("checked");
        self.issued.remove(&allow.nonce);
        let volts = match target.battery_volts() {
            Ok(v) => v,
            Err(e) => {
                let refusal = Refusal::BatteryUnknown(e);
                log::warn!("write to {} refused before it was sent: {}: {refusal}", ecu, function.id());
                out.result = Err(refusal);
                return out;
            }
        };
        out.battery = Some(volts);
        if volts < self.battery.min {
            let refusal = Refusal::BatteryLow {
                volts,
                min: self.battery.min,
            };
            log::warn!("write to {} refused before it was sent: {}: {refusal}", ecu, function.id());
            out.result = Err(refusal);
            return out;
        }
        if volts > self.battery.max {
            let refusal = Refusal::BatteryHigh {
                volts,
                max: self.battery.max,
            };
            log::warn!("write to {} refused before it was sent: {}: {refusal}", ecu, function.id());
            out.result = Err(refusal);
            return out;
        }
        let need = function.sessions();
        if !need.is_empty() {
            let have = match target.active_session() {
                Ok(s) => s,
                Err(e) => {
                    let refusal = Refusal::SessionUnknown(e);
                    log::warn!("write to {} refused before it was sent: {}: {refusal}", ecu, function.id());
                    out.result = Err(refusal);
                    return out;
                }
            };
            out.session = Some(have);
            if !need.contains(&have) {
                let refusal = Refusal::Session { have, need };
                log::warn!("write to {} refused before it was sent: {}: {refusal}", ecu, function.id());
                out.result = Err(refusal);
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Admitted {
    pub battery: Option<f32>,
    pub session: Option<u8>,
    pub result: Result<(), Refusal>,
}

fn interpret(function: &Function, from: String, payload: Vec<u8>) -> Outcome {
    if payload.len() >= 3 && payload[0] == 0x7F && payload[1] == function.service() {
        return Outcome::NotDone(NotDone::Negative {
            from,
            code: payload[2],
        });
    }
    if function.confirmed_by(&payload) {
        return Outcome::Done { reply: payload };
    }
    Outcome::NotDone(NotDone::Unexpected(payload))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}
