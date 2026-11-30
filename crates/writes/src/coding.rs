use std::collections::BTreeSet;
use std::fmt::Write as _;

use isotp::CanId;
use serde::Deserialize;

use crate::function::{Function, ROUTINE_START, SESSION_DEFAULT, SESSION_EXTENDED};
use crate::gate::{Gate, Outcome, Report, WriteTarget, hex};
use crate::targets::response_id;

pub const SHIPPED_CODING: &[(&str, &str)] = &[
    (
        "engine.toml",
        include_str!("../../../data/sim/coding/engine.toml"),
    ),
    (
        "body.toml",
        include_str!("../../../data/sim/coding/body.toml"),
    ),
];

const DEFAULT_SOFTWARE_DID: u16 = 0xF188;

pub trait CodingTarget: WriteTarget {
    fn read(&mut self, did: u16) -> Result<Vec<u8>, String>;
    fn enter_session(&mut self, session: u8) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub value: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Number {
        bytes: usize,
        min: f64,
        max: f64,
        step: f64,
        scale: f64,
        offset: f64,
    },
    Choice {
        bytes: usize,
        options: Vec<Named>,
    },
    Bits {
        byte: usize,
        bit: u8,
        length: u8,
        options: Vec<Named>,
    },
    Routine {
        routine: u16,
        bytes: usize,
        scale: f64,
        offset: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub id: String,
    pub title: String,
    pub group: String,
    pub did: u16,
    pub session: u8,
    pub units: String,
    pub protection: bool,
    pub note: String,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub name: String,
    pub title: String,
    pub ecu: CanId,
    pub answers: CanId,
    pub software_did: u16,
    pub software: Vec<String>,
    pub source: String,
    pub settings: Vec<Setting>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    module: RawModule,
    #[serde(default, rename = "setting")]
    settings: Vec<RawSetting>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModule {
    name: String,
    #[serde(default)]
    title: String,
    request_id: String,
    #[serde(default)]
    response_id: Option<String>,
    #[serde(default)]
    software_did: Option<String>,
    #[serde(default)]
    software: Vec<String>,
    #[serde(default)]
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOption {
    value: u32,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSetting {
    id: String,
    title: String,
    #[serde(default)]
    group: String,
    kind: String,
    did: Option<String>,
    routine: Option<String>,
    bytes: Option<usize>,
    byte: Option<usize>,
    bit: Option<u8>,
    length: Option<u8>,
    #[serde(default)]
    units: String,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
    scale: Option<f64>,
    offset: Option<f64>,
    session: Option<u8>,
    #[serde(default)]
    protection: bool,
    #[serde(default)]
    note: String,
    #[serde(default, rename = "option")]
    options: Vec<RawOption>,
}

fn options(raw: &[RawOption]) -> Vec<Named> {
    raw.iter()
        .map(|o| Named {
            value: o.value,
            text: o.text.clone(),
        })
        .collect()
}

fn fits(raw: f64, bytes: usize) -> bool {
    raw >= 0.0 && raw < 256f64.powi(bytes as i32) && (raw - raw.round()).abs() < 1e-6
}

fn setting(r: &RawSetting, errors: &mut Vec<String>) -> Option<Setting> {
    let label = format!("setting {:?}", r.id);
    let mut bad = |m: String| errors.push(format!("{label}: {m}"));
    if r.id.trim().is_empty() || r.title.trim().is_empty() {
        bad("needs an id and a title".into());
    }
    let session = r.session.unwrap_or(SESSION_EXTENDED);
    if session == 0 || session > 0x7F {
        bad(format!("session {session:02X} is not a UDS session"));
    }
    let did = r.did.as_deref().and_then(uds::parse_did);
    if did.is_none() {
        bad(format!(
            "did {:?} is not a 16 bit hex identifier such as 0110",
            r.did.as_deref().unwrap_or("")
        ));
    }
    let scale = r.scale.unwrap_or(1.0);
    let offset = r.offset.unwrap_or(0.0);
    if scale == 0.0 || !scale.is_finite() {
        bad("scale is 0".into());
    }
    let bytes = r.bytes.unwrap_or(1);
    let kind = match r.kind.as_str() {
        "number" => {
            if !(1..=4).contains(&bytes) {
                bad(format!("bytes {bytes} is not 1 to 4"));
            }
            let (Some(min), Some(max)) = (r.min, r.max) else {
                bad("a number needs min and max".into());
                return None;
            };
            if min > max {
                bad(format!("min {min} is above max {max}"));
            }
            let step = r.step.unwrap_or(scale);
            if step <= 0.0 {
                bad(format!("step {step} is not above 0"));
            }
            for v in [min, max] {
                if scale != 0.0 && !fits((v - offset) / scale, bytes) {
                    bad(format!("{v} does not fit {bytes} bytes with this scale"));
                }
            }
            Kind::Number {
                bytes,
                min,
                max,
                step,
                scale,
                offset,
            }
        }
        "choice" => {
            if !(1..=4).contains(&bytes) {
                bad(format!("bytes {bytes} is not 1 to 4"));
            }
            if r.options.is_empty() {
                bad("a choice has no options".into());
            }
            for o in &r.options {
                if !fits(f64::from(o.value), bytes) {
                    bad(format!("option {} does not fit {bytes} bytes", o.value));
                }
            }
            Kind::Choice {
                bytes,
                options: options(&r.options),
            }
        }
        "bits" => {
            let byte = r.byte.unwrap_or(0);
            let bit = r.bit.unwrap_or(0);
            let length = r.length.unwrap_or(1);
            if length == 0 || u16::from(bit) + u16::from(length) > 8 {
                bad(format!(
                    "bit {bit} with length {length} does not fit in one byte"
                ));
            }
            if r.options.is_empty() {
                bad("a bit field has no options".into());
            }
            for o in &r.options {
                if length < 32 && o.value >= 1 << length.min(31) {
                    bad(format!("option {} does not fit {length} bits", o.value));
                }
            }
            Kind::Bits {
                byte,
                bit,
                length,
                options: options(&r.options),
            }
        }
        "routine" => {
            let routine = r.routine.as_deref().and_then(uds::parse_did);
            if routine.is_none() {
                bad(format!(
                    "routine {:?} is not a 16 bit hex identifier",
                    r.routine.as_deref().unwrap_or("")
                ));
            }
            if !(1..=4).contains(&bytes) {
                bad(format!("bytes {bytes} is not 1 to 4"));
            }
            Kind::Routine {
                routine: routine.unwrap_or(0),
                bytes,
                scale,
                offset,
            }
        }
        other => {
            bad(format!(
                "kind {other:?} is not number, choice, bits or routine"
            ));
            return None;
        }
    };
    Some(Setting {
        id: r.id.clone(),
        title: r.title.clone(),
        group: r.group.clone(),
        did: did?,
        session,
        units: r.units.clone(),
        protection: r.protection,
        note: r.note.clone(),
        kind,
    })
}

pub fn parse_module(name: &str, text: &str) -> Result<Module, Vec<String>> {
    let raw: RawFile = toml::from_str(text).map_err(|e| vec![format!("{name}: {e}")])?;
    let mut errors = Vec::new();
    let ecu = CanId::parse(&raw.module.request_id);
    if ecu.is_none() {
        errors.push(format!(
            "request_id {:?} is not a CAN id such as 7E0",
            raw.module.request_id
        ));
    }
    let answers = match &raw.module.response_id {
        Some(r) => {
            let id = CanId::parse(r);
            if id.is_none() {
                errors.push(format!("response_id {r:?} is not a CAN id such as 7E8"));
            }
            id
        }
        None => {
            let id = ecu.and_then(response_id);
            if ecu.is_some() && id.is_none() {
                errors.push(format!(
                    "request_id {} has no standard answer id; give response_id",
                    raw.module.request_id
                ));
            }
            id
        }
    };
    let software_did = match &raw.module.software_did {
        Some(d) => uds::parse_did(d).unwrap_or_else(|| {
            errors.push(format!("software_did {d:?} is not a 16 bit hex identifier"));
            DEFAULT_SOFTWARE_DID
        }),
        None => DEFAULT_SOFTWARE_DID,
    };
    if raw.module.software.iter().all(|s| s.trim().is_empty()) {
        errors.push(
            "the module lists no software versions; settings are only written to software the file was made for"
                .into(),
        );
    }
    let mut ids = BTreeSet::new();
    let mut settings = Vec::new();
    for r in &raw.settings {
        if !ids.insert(r.id.clone()) {
            errors.push(format!("setting {:?} is listed twice", r.id));
        }
        if let Some(s) = setting(r, &mut errors) {
            settings.push(s);
        }
    }
    if raw.settings.is_empty() {
        errors.push("the file has no settings".into());
    }
    if !errors.is_empty() {
        return Err(errors.into_iter().map(|e| format!("{name}: {e}")).collect());
    }
    Ok(Module {
        name: raw.module.name.clone(),
        title: if raw.module.title.is_empty() {
            raw.module.name
        } else {
            raw.module.title
        },
        ecu: ecu.expect("checked"),
        answers: answers.expect("checked"),
        software_did,
        software: raw.module.software,
        source: raw.module.source,
        settings,
    })
}

pub fn shipped_modules() -> Vec<Module> {
    SHIPPED_CODING
        .iter()
        .map(|(n, t)| parse_module(n, t).expect("shipped coding files parse"))
        .collect()
}

fn number_text(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn with_units(v: f64, units: &str) -> String {
    if units.is_empty() {
        number_text(v)
    } else {
        format!("{} {units}", number_text(v))
    }
}

fn be(data: &[u8]) -> u64 {
    data.iter().fold(0, |a, b| (a << 8) | u64::from(*b))
}

fn named(options: &[Named], value: u32) -> String {
    options
        .iter()
        .find(|o| o.value == value)
        .map(|o| o.text.clone())
        .unwrap_or_else(|| format!("unknown value {value}"))
}

fn field(byte: usize, bit: u8, length: u8, data: &[u8]) -> Option<u32> {
    let b = *data.get(byte)?;
    let mask = ((1u16 << length) - 1) as u8;
    Some(u32::from((b >> bit) & mask))
}

impl Named {
    fn list(options: &[Named]) -> String {
        options
            .iter()
            .map(|o| format!("{} ({})", o.text, o.value))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Setting {
    pub fn decode(&self, data: &[u8]) -> Result<String, String> {
        match &self.kind {
            Kind::Number {
                bytes,
                scale,
                offset,
                ..
            }
            | Kind::Routine {
                bytes,
                scale,
                offset,
                ..
            } => {
                if data.len() != *bytes {
                    return Err(format!("{} bytes read, the file says {bytes}", data.len()));
                }
                Ok(with_units(be(data) as f64 * scale + offset, &self.units))
            }
            Kind::Choice { bytes, options } => {
                if data.len() != *bytes {
                    return Err(format!("{} bytes read, the file says {bytes}", data.len()));
                }
                Ok(named(options, be(data) as u32))
            }
            Kind::Bits {
                byte,
                bit,
                length,
                options,
            } => field(*byte, *bit, *length, data)
                .map(|v| named(options, v))
                .ok_or_else(|| format!("{} bytes read, byte {byte} is not there", data.len())),
        }
    }

    pub fn allowed(&self) -> String {
        match &self.kind {
            Kind::Number { min, max, step, .. } => format!(
                "{} to {}, in steps of {}",
                number_text(*min),
                with_units(*max, &self.units),
                number_text(*step)
            ),
            Kind::Choice { options, .. } | Kind::Bits { options, .. } => options
                .iter()
                .map(|o| o.text.clone())
                .collect::<Vec<_>>()
                .join(", "),
            Kind::Routine { routine, .. } => format!("runs routine {routine:04X}"),
        }
    }

    pub fn function(&self, data: Vec<u8>) -> Function {
        match &self.kind {
            Kind::Routine { routine, .. } => Function::UdsRoutine {
                control: ROUTINE_START,
                routine: *routine,
                data,
                session: self.session,
            },
            _ => Function::UdsWriteDid {
                did: self.did,
                data,
                session: self.session,
            },
        }
    }

    fn check(&self, wanted: &Wanted) -> Result<String, String> {
        match (&self.kind, wanted) {
            (_, Wanted::Restore(bytes)) => Ok(self.decode(bytes).unwrap_or_else(|_| hex(bytes))),
            (Kind::Routine { .. }, Wanted::Run) => Ok("run".into()),
            (Kind::Routine { .. }, _) => Err("a routine is run, it takes no value".into()),
            (_, Wanted::Run) => Err("this setting takes a value".into()),
            (
                Kind::Number {
                    bytes,
                    min,
                    max,
                    step,
                    scale,
                    offset,
                },
                Wanted::Number(v),
            ) => {
                let v = *v;
                if !v.is_finite() || v < *min || v > *max {
                    return Err(format!(
                        "{} is outside the allowed {}",
                        number_text(v),
                        self.allowed()
                    ));
                }
                let steps = (v - min) / step;
                if (steps - steps.round()).abs() > 1e-6 {
                    return Err(format!(
                        "{} is not a step of {} from {}",
                        number_text(v),
                        number_text(*step),
                        number_text(*min)
                    ));
                }
                if !fits((v - offset) / scale, *bytes) {
                    return Err(format!(
                        "{} cannot be stored in {bytes} bytes",
                        number_text(v)
                    ));
                }
                Ok(with_units(v, &self.units))
            }
            (Kind::Choice { options, .. } | Kind::Bits { options, .. }, Wanted::Choice(c)) => {
                match options.iter().find(|o| o.value == *c) {
                    Some(o) => Ok(o.text.clone()),
                    None => Err(format!("{c} is not one of {}", Named::list(options))),
                }
            }
            (Kind::Number { .. }, Wanted::Choice(_)) => Err("this setting takes a number".into()),
            (Kind::Choice { .. } | Kind::Bits { .. }, Wanted::Number(_)) => {
                Err("this setting takes one of its options".into())
            }
        }
    }

    fn encode(&self, wanted: &Wanted, current: &[u8]) -> Result<Vec<u8>, String> {
        match (&self.kind, wanted) {
            (_, Wanted::Restore(bytes)) => {
                if bytes.len() != current.len() {
                    return Err(format!(
                        "the saved value has {} bytes, the control unit now has {}",
                        bytes.len(),
                        current.len()
                    ));
                }
                Ok(bytes.clone())
            }
            (Kind::Routine { .. }, _) => Ok(Vec::new()),
            (
                Kind::Number {
                    bytes,
                    scale,
                    offset,
                    ..
                },
                Wanted::Number(v),
            ) => {
                let raw = ((v - offset) / scale).round() as u64;
                Ok(raw.to_be_bytes()[8 - bytes..].to_vec())
            }
            (Kind::Choice { bytes, .. }, Wanted::Choice(c)) => {
                Ok(u64::from(*c).to_be_bytes()[8 - bytes..].to_vec())
            }
            (
                Kind::Bits {
                    byte, bit, length, ..
                },
                Wanted::Choice(c),
            ) => {
                let mut out = current.to_vec();
                let Some(b) = out.get_mut(*byte) else {
                    return Err(format!(
                        "the coding block has {} bytes, byte {byte} is not there",
                        current.len()
                    ));
                };
                let mask = (((1u16 << length) - 1) as u8) << bit;
                *b = (*b & !mask) | (((*c as u8) << bit) & mask);
                Ok(out)
            }
            _ => Err("the value does not match the setting".into()),
        }
    }
}

impl Module {
    pub fn setting(&self, id: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| s.id == id)
    }

    pub fn groups(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in &self.settings {
            if !out.contains(&s.group) {
                out.push(s.group.clone());
            }
        }
        out
    }

    fn dids(&self) -> Vec<u16> {
        let mut out = Vec::new();
        for s in &self.settings {
            if !out.contains(&s.did) {
                out.push(s.did);
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModuleRead {
    pub module: Module,
    pub software: Result<String, String>,
    pub known: bool,
    pub values: Vec<(u16, Result<Vec<u8>, String>)>,
}

fn ascii(data: &[u8]) -> String {
    data.iter()
        .filter(|b| **b != 0)
        .map(|b| *b as char)
        .collect::<String>()
        .trim()
        .to_string()
}

fn software_of(target: &mut dyn CodingTarget, module: &Module) -> (Result<String, String>, bool) {
    let software = target
        .read(module.software_did)
        .map(|d| ascii(&d))
        .map_err(|e| format!("{:04X}: {e}", module.software_did));
    let known = software
        .as_ref()
        .is_ok_and(|s| module.software.iter().any(|k| k.trim() == s));
    (software, known)
}

pub fn read_module(target: &mut dyn CodingTarget, module: &Module) -> ModuleRead {
    let (software, known) = software_of(target, module);
    let values = module
        .dids()
        .into_iter()
        .map(|d| (d, target.read(d)))
        .collect();
    ModuleRead {
        module: module.clone(),
        software,
        known,
        values,
    }
}

impl ModuleRead {
    pub fn raw(&self, did: u16) -> Option<&Result<Vec<u8>, String>> {
        self.values.iter().find(|(d, _)| *d == did).map(|(_, v)| v)
    }

    pub fn value(&self, id: &str) -> Result<String, String> {
        let s = self
            .module
            .setting(id)
            .ok_or_else(|| format!("no setting {id}"))?;
        match self.raw(s.did) {
            Some(Ok(d)) => s.decode(d),
            Some(Err(e)) => Err(e.clone()),
            None => Err("not read".into()),
        }
    }

    pub fn text(&self, id: &str) -> String {
        self.value(id).unwrap_or_else(|e| e)
    }

    pub fn store(&mut self, did: u16, data: Vec<u8>) {
        match self.values.iter_mut().find(|(d, _)| *d == did) {
            Some(slot) => slot.1 = Ok(data),
            None => self.values.push((did, Ok(data))),
        }
    }

    pub fn backup(&self) -> String {
        let module = &self.module;
        let mut out = String::new();
        let _ = writeln!(out, "module = {:?}", module.name);
        let _ = writeln!(out, "ecu = \"{}\"", module.ecu);
        match &self.software {
            Ok(s) => {
                let _ = writeln!(out, "software = {s:?}");
            }
            Err(e) => {
                let _ = writeln!(out, "software_unread = {e:?}");
            }
        }
        for (did, v) in &self.values {
            let _ = writeln!(out, "\n[[value]]\ndid = \"{did:04X}\"");
            match v {
                Ok(d) => {
                    let h: String = d.iter().map(|b| format!("{b:02X}")).collect();
                    let _ = writeln!(out, "hex = \"{h}\"");
                }
                Err(e) => {
                    let _ = writeln!(out, "unread = {e:?}");
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    Number(f64),
    Choice(u32),
    Run,
    Restore(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub setting: String,
    pub wanted: Wanted,
    pub typed_ecu: String,
    pub typed_value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CodingOutcome {
    NotSent(String),
    NotDone { why: String, nrc: Option<u8> },
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CodingReport {
    pub ecu: CanId,
    pub module: String,
    pub setting: String,
    pub title: String,
    pub routine: bool,
    pub wanted_text: Option<String>,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
    pub before_text: Option<String>,
    pub after_text: Option<String>,
    pub gate: Option<Report>,
    pub outcome: CodingOutcome,
}

impl CodingReport {
    fn new(module: &Module, id: &str) -> Self {
        let s = module.setting(id);
        CodingReport {
            ecu: module.ecu,
            module: module.name.clone(),
            setting: id.to_string(),
            title: s.map(|s| s.title.clone()).unwrap_or_else(|| id.to_string()),
            routine: s.is_some_and(|s| matches!(s.kind, Kind::Routine { .. })),
            wanted_text: None,
            before: None,
            after: None,
            before_text: None,
            after_text: None,
            gate: None,
            outcome: CodingOutcome::NotSent(String::new()),
        }
    }

    fn not_sent(mut self, why: impl Into<String>) -> Self {
        self.outcome = CodingOutcome::NotSent(why.into());
        self
    }

    pub fn done(&self) -> bool {
        self.outcome == CodingOutcome::Done
    }

    pub fn sent(&self) -> bool {
        self.gate.as_ref().is_some_and(|g| g.sent())
    }

    pub fn nrc(&self) -> Option<u8> {
        match &self.outcome {
            CodingOutcome::NotDone { nrc, .. } => *nrc,
            _ => None,
        }
    }

    pub fn headline(&self) -> &'static str {
        match self.outcome {
            CodingOutcome::Done => "done",
            CodingOutcome::NotDone { .. } => "not done",
            CodingOutcome::NotSent(_) => "not sent",
        }
    }

    pub fn text(&self) -> String {
        let what = format!("{} on {}", self.title, self.ecu);
        let before = self.before_text.as_deref().unwrap_or("unread");
        let after = self.after_text.as_deref().unwrap_or("unread");
        match &self.outcome {
            CodingOutcome::NotSent(why) => format!("not sent: {what}: {why}"),
            CodingOutcome::NotDone { why, .. } => format!("not done: {what}: {why}"),
            CodingOutcome::Done if self.routine => {
                format!("done: {what} ran, it now reads {after}, it read {before} before")
            }
            CodingOutcome::Done => {
                format!("done: {what} changed from {before} to {after}, read back {after}")
            }
        }
    }

    pub fn undo(&self) -> Option<Ask> {
        if self.routine {
            return None;
        }
        let changed_or_unsure = match &self.outcome {
            CodingOutcome::Done => true,
            CodingOutcome::NotDone { .. } => self.sent(),
            CodingOutcome::NotSent(_) => false,
        };
        let refused = self.nrc().is_some();
        if !changed_or_unsure || refused {
            return None;
        }
        let before = self.before.clone()?;
        Some(Ask {
            setting: self.setting.clone(),
            wanted: Wanted::Restore(before),
            typed_ecu: self.ecu.to_string(),
            typed_value: self.before_text.clone().unwrap_or_default(),
        })
    }
}

fn typed_matches(typed: &str, wanted: &Wanted, shown: &str) -> bool {
    let t = typed.trim();
    if t.eq_ignore_ascii_case(shown.trim()) {
        return true;
    }
    match wanted {
        Wanted::Number(v) => t.parse::<f64>().is_ok_and(|x| (x - v).abs() < 1e-9),
        _ => false,
    }
}

pub fn write(
    gate: &mut Gate,
    target: &mut dyn CodingTarget,
    module: &Module,
    ask: &Ask,
) -> CodingReport {
    let report = CodingReport::new(module, &ask.setting);
    let Some(setting) = module.setting(&ask.setting) else {
        return report.not_sent(format!("{} has no setting {:?}", module.title, ask.setting));
    };
    if target.ecu() != module.ecu {
        return report.not_sent(format!(
            "the connection goes to {}, but the file is for {}",
            target.ecu(),
            module.ecu
        ));
    }
    let shown = match setting.check(&ask.wanted) {
        Ok(s) => s,
        Err(e) => return report.not_sent(e),
    };
    let mut report = CodingReport {
        wanted_text: Some(shown.clone()),
        ..report
    };
    let restoring = matches!(ask.wanted, Wanted::Restore(_));
    if setting.protection && !restoring && !typed_matches(&ask.typed_value, &ask.wanted, &shown) {
        return report.not_sent(format!(
            "this is a protection limit; type {} to confirm the new value",
            match ask.wanted {
                Wanted::Number(v) => number_text(v),
                _ => shown,
            }
        ));
    }
    let placeholder = setting.function(Vec::new());
    let allow = match gate.allow(module.ecu, &placeholder, &ask.typed_ecu) {
        Ok(a) => a,
        Err(r) => return report.not_sent(r.to_string()),
    };
    let (software, known) = software_of(target, module);
    match software {
        Err(e) => {
            return report.not_sent(format!(
                "could not read the control unit software, so nothing is written: {e}"
            ));
        }
        Ok(s) if !known => {
            return report.not_sent(format!(
                "the control unit software is {s}, not one this file was made for ({})",
                module.software.join(", ")
            ));
        }
        Ok(_) => {}
    }
    let before = match target.read(setting.did) {
        Ok(b) => b,
        Err(e) => {
            return report.not_sent(format!(
                "could not read {:04X} before the change, so there is nothing to restore: {e}",
                setting.did
            ));
        }
    };
    report.before_text = Some(setting.decode(&before).unwrap_or_else(|_| hex(&before)));
    report.before = Some(before.clone());
    let data = match setting.encode(&ask.wanted, &before) {
        Ok(d) => d,
        Err(e) => return report.not_sent(e),
    };
    let entered = setting.session != SESSION_DEFAULT;
    if entered && let Err(e) = target.enter_session(setting.session) {
        return report.not_sent(format!(
            "this setting needs session {:02X} ({}), and the control unit did not enter it: {e}",
            setting.session,
            uds::session_name(setting.session)
        ));
    }
    let function = setting.function(data.clone());
    let g = gate.run(target, Some(&allow), &function);
    let outcome = g.outcome.clone();
    report.gate = Some(g);
    match outcome {
        Outcome::Refused(r) => {
            report.outcome = CodingOutcome::NotSent(r.to_string());
        }
        Outcome::NotDone(n) => {
            report.outcome = CodingOutcome::NotDone {
                why: n.to_string(),
                nrc: n.nrc(),
            };
        }
        Outcome::Done { .. } => {
            report.outcome = match target.read(setting.did) {
                Err(e) => CodingOutcome::NotDone {
                    why: format!(
                        "the control unit confirmed it, but {:04X} could not be read back: {e}",
                        setting.did
                    ),
                    nrc: None,
                },
                Ok(after) => {
                    report.after_text =
                        Some(setting.decode(&after).unwrap_or_else(|_| hex(&after)));
                    let routine = matches!(setting.kind, Kind::Routine { .. });
                    let same = routine || after == data;
                    report.after = Some(after.clone());
                    if same {
                        CodingOutcome::Done
                    } else {
                        CodingOutcome::NotDone {
                            why: format!(
                                "the control unit confirmed it, but {:04X} reads back {}, not {}",
                                setting.did,
                                hex(&after),
                                hex(&data)
                            ),
                            nrc: None,
                        }
                    }
                }
            };
        }
    }
    if entered {
        let _ = target.enter_session(SESSION_DEFAULT);
    }
    report
}
