use serde::{Deserialize, Serialize, Serializer};

use isotp::CanId;

pub const DID_SPARE_PART: u16 = 0xF187;
pub const DID_SUPPLIER: u16 = 0xF18A;
pub const DID_SERIAL: u16 = 0xF18C;
pub const DID_VIN: u16 = 0xF190;
pub const DID_HARDWARE: u16 = 0xF191;
pub const DID_SOFTWARE: u16 = 0xF195;
pub const DID_SYSTEM_NAME: u16 = 0xF197;

pub const IDENTITY_DIDS: &[(u16, &str)] = &[
    (DID_SPARE_PART, "spare part"),
    (DID_SUPPLIER, "supplier"),
    (DID_SERIAL, "serial"),
    (DID_HARDWARE, "hardware"),
    (DID_SOFTWARE, "software"),
    (DID_SYSTEM_NAME, "system name"),
    (DID_VIN, "vin"),
];

pub fn identity_label(did: u16) -> &'static str {
    IDENTITY_DIDS
        .iter()
        .find(|(d, _)| *d == did)
        .map(|(_, n)| *n)
        .unwrap_or("identifier")
}

pub fn hex_id<S: Serializer>(id: &CanId, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&id.hex())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaks {
    Uds,
    Kwp,
    ObdOnly,
    Unknown,
}

impl Speaks {
    pub fn label(self) -> &'static str {
        match self {
            Speaks::Uds => "UDS",
            Speaks::Kwp => "KWP",
            Speaks::ObdOnly => "OBD only",
            Speaks::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    Faults,
    NoAnswer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameFrom {
    Ecu,
    Profile,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoundBy {
    Functional,
    Sweep,
    Profile,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum IdValue {
    Read(String),
    Missing,
    Refused(String),
    NoAnswer,
}

impl IdValue {
    pub fn text(&self) -> Option<&str> {
        match self {
            IdValue::Read(t) => Some(t),
            _ => None,
        }
    }

    pub fn shown(&self) -> String {
        match self {
            IdValue::Read(t) => t.clone(),
            IdValue::Missing => "missing".into(),
            IdValue::Refused(r) => format!("refused: {r}"),
            IdValue::NoAnswer => "no answer".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Identity {
    #[serde(serialize_with = "did_hex")]
    pub did: u16,
    pub label: &'static str,
    #[serde(flatten)]
    pub value: IdValue,
}

fn did_hex<S: Serializer>(did: &u16, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&format!("{did:04X}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Faults {
    pub count: u32,
    pub confirmed: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Module {
    #[serde(serialize_with = "hex_id")]
    pub request: CanId,
    #[serde(serialize_with = "hex_id")]
    pub response: CanId,
    pub name: String,
    pub name_from: NameFrom,
    pub profile_name: Option<String>,
    pub bus: String,
    pub state: State,
    pub speaks: Option<Speaks>,
    pub obd: bool,
    pub found_by: FoundBy,
    pub expected: bool,
    pub identity: Vec<Identity>,
    pub faults: Option<Faults>,
    pub faults_problem: Option<String>,
    pub notes: Vec<String>,
}

impl Module {
    pub fn answered(&self) -> bool {
        self.state != State::NoAnswer
    }

    pub fn id(&self, did: u16) -> Option<&str> {
        self.identity
            .iter()
            .find(|i| i.did == did)
            .and_then(|i| i.value.text())
    }

    pub fn part(&self) -> Option<&str> {
        self.id(DID_SPARE_PART)
    }

    pub fn software(&self) -> Option<&str> {
        self.id(DID_SOFTWARE)
    }

    pub fn fault_count(&self) -> u32 {
        self.faults.map(|f| f.count).unwrap_or(0)
    }

    pub fn address(&self) -> String {
        format!("{} > {}", self.request.hex(), self.response.hex())
    }

    pub fn faults_text(&self) -> String {
        match (self.state, self.faults) {
            (State::NoAnswer, _) => "no answer".into(),
            (_, Some(f)) if f.count == 0 => "none".into(),
            (_, Some(f)) => f.count.to_string(),
            (_, None) => "not read".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Bus {
    pub name: String,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gateway {
    pub name: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Scan {
    pub link: String,
    pub profile: Option<String>,
    pub vin: Option<String>,
    pub buses: Vec<Bus>,
    pub gateways: Vec<Gateway>,
    pub modules: Vec<Module>,
    pub cancelled: bool,
    pub notes: Vec<String>,
    pub requests: usize,
    pub millis: u64,
}

impl Scan {
    pub fn answered(&self) -> usize {
        self.modules.iter().filter(|m| m.answered()).count()
    }

    pub fn silent(&self) -> usize {
        self.modules.len() - self.answered()
    }

    pub fn total_faults(&self) -> u32 {
        self.modules.iter().map(Module::fault_count).sum()
    }

    pub fn on_bus<'a>(&'a self, bus: &'a str) -> impl Iterator<Item = &'a Module> + 'a {
        self.modules.iter().filter(move |m| m.bus == bus)
    }

    pub fn module(&self, request: CanId) -> Option<&Module> {
        self.modules.iter().find(|m| m.request == request)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Address,
    Faults,
}

pub fn sorted(modules: &[Module], sort: Sort) -> Vec<&Module> {
    let mut out: Vec<&Module> = modules.iter().collect();
    match sort {
        Sort::Address => out.sort_by_key(|m| (m.request.is_extended(), m.request.raw())),
        Sort::Faults => out.sort_by_key(|m| {
            (
                std::cmp::Reverse(m.faults.map(|f| f.confirmed).unwrap_or(0)),
                std::cmp::Reverse(m.fault_count()),
                !m.answered(),
                m.request.is_extended(),
                m.request.raw(),
            )
        }),
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Functional,
    Sweep,
    Identity,
    Faults,
    Done,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Functional => "functional request",
            Stage::Sweep => "address sweep",
            Stage::Identity => "identity",
            Stage::Faults => "fault count",
            Stage::Done => "done",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub stage: Stage,
    pub done: usize,
    pub total: usize,
    pub at: String,
    pub found: usize,
}

impl Progress {
    pub fn line(&self) -> String {
        if self.stage == Stage::Done {
            return format!("done, {} found", self.found);
        }
        format!(
            "{} {} of {}: {}, {} found",
            self.stage.label(),
            (self.done + 1).min(self.total),
            self.total,
            self.at,
            self.found
        )
    }
}
