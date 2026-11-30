use std::path::Path;

use isotp::CanId;
use serde::Deserialize;

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("{0}")]
    Toml(String),
    #[error("{0}")]
    Invalid(String),
    #[error("could not read {path}: {reason}")]
    Read { path: String, reason: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Session {
    #[default]
    Default,
    Extended,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Info {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub vin: Vec<String>,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default = "yes")]
    pub sweep: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusEntry {
    pub name: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayEntry {
    pub name: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleEntry {
    pub name: String,
    pub request: String,
    pub response: String,
    #[serde(default)]
    pub bus: Option<String>,
    #[serde(default = "yes")]
    pub expected: bool,
    #[serde(default)]
    pub session: Session,
}

impl ModuleEntry {
    pub fn request_id(&self) -> CanId {
        CanId::parse(&self.request).expect("validated")
    }

    pub fn response_id(&self) -> CanId {
        CanId::parse(&self.response).expect("validated")
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanProfile {
    pub profile: Info,
    #[serde(default, rename = "bus")]
    pub buses: Vec<BusEntry>,
    #[serde(default, rename = "gateway")]
    pub gateways: Vec<GatewayEntry>,
    #[serde(default, rename = "module")]
    pub modules: Vec<ModuleEntry>,
}

impl ScanProfile {
    pub fn parse(text: &str) -> Result<Self, ProfileError> {
        let p: ScanProfile = toml::from_str(text).map_err(|e| ProfileError::Toml(e.to_string()))?;
        p.validate()?;
        Ok(p)
    }

    pub fn load(path: &Path) -> Result<Self, ProfileError> {
        let text = std::fs::read_to_string(path).map_err(|e| ProfileError::Read {
            path: path.display().to_string(),
            reason: e.to_string(),
        })?;
        Self::parse(&text)
    }

    fn validate(&self) -> Result<(), ProfileError> {
        let bad = |m: String| Err(ProfileError::Invalid(m));
        if self.profile.id.trim().is_empty() {
            return bad("the profile has no id".into());
        }
        let buses: Vec<&str> = self.buses.iter().map(|b| b.name.as_str()).collect();
        for (i, b) in buses.iter().enumerate() {
            if buses[..i].contains(b) {
                return bad(format!("bus {b:?} is named twice"));
            }
        }
        for g in &self.gateways {
            for side in [&g.from, &g.to] {
                if !buses.contains(&side.as_str()) {
                    return bad(format!(
                        "gateway {:?}: bus {side:?} is not one of the [[bus]] names",
                        g.name
                    ));
                }
            }
            if g.from == g.to {
                return bad(format!("gateway {:?} joins a bus to itself", g.name));
            }
        }
        let mut seen: Vec<CanId> = Vec::new();
        for m in &self.modules {
            let (Some(req), Some(resp)) = (CanId::parse(&m.request), CanId::parse(&m.response))
            else {
                return bad(format!(
                    "module {:?}: request {:?} and response {:?} must be CAN ids such as 7E0 or 18DA10F1",
                    m.name, m.request, m.response
                ));
            };
            if req.is_extended() != resp.is_extended() {
                return bad(format!(
                    "module {:?}: request and response differ in width",
                    m.name
                ));
            }
            if seen.contains(&req) {
                return bad(format!(
                    "module {:?}: request {} is listed twice",
                    m.name, m.request
                ));
            }
            seen.push(req);
            if let Some(b) = &m.bus
                && !buses.contains(&b.as_str())
            {
                return bad(format!(
                    "module {:?}: bus {b:?} is not one of the [[bus]] names",
                    m.name
                ));
            }
        }
        Ok(())
    }

    pub fn entry(&self, request: CanId) -> Option<&ModuleEntry> {
        self.modules.iter().find(|m| m.request_id() == request)
    }

    pub fn entry_by_response(&self, response: CanId) -> Option<&ModuleEntry> {
        self.modules.iter().find(|m| m.response_id() == response)
    }

    pub fn first_bus(&self) -> Option<&str> {
        self.buses.first().map(|b| b.name.as_str())
    }

    pub fn matches_vin(&self, vin: &str) -> bool {
        let vin = vin.to_ascii_uppercase();
        self.profile
            .vin
            .iter()
            .any(|p| !p.is_empty() && vin.starts_with(&p.to_ascii_uppercase()))
    }
}

pub struct ShippedProfile {
    pub id: &'static str,
    pub file: &'static str,
    pub text: &'static str,
}

pub const SHIPPED: &[ShippedProfile] = &[
    ShippedProfile {
        id: "generic-11bit",
        file: "data/scan/generic-11bit.toml",
        text: include_str!("../../../data/scan/generic-11bit.toml"),
    },
    ShippedProfile {
        id: "generic-29bit",
        file: "data/scan/generic-29bit.toml",
        text: include_str!("../../../data/scan/generic-29bit.toml"),
    },
    ShippedProfile {
        id: "two-bus-example",
        file: "data/scan/two-bus-example.toml",
        text: include_str!("../../../data/scan/two-bus-example.toml"),
    },
    ShippedProfile {
        id: "workshop-example",
        file: "data/scan/workshop-example.toml",
        text: include_str!("../../../data/scan/workshop-example.toml"),
    },
];

pub fn shipped() -> Vec<ScanProfile> {
    SHIPPED
        .iter()
        .map(|s| ScanProfile::parse(s.text).expect("shipped scan profiles parse"))
        .collect()
}

pub fn by_id(id: &str) -> Option<ScanProfile> {
    shipped().into_iter().find(|p| p.profile.id == id)
}

pub fn by_vin(vin: &str) -> Option<ScanProfile> {
    shipped().into_iter().find(|p| p.matches_vin(vin))
}

pub fn by_network(name: &str) -> Option<ScanProfile> {
    shipped()
        .into_iter()
        .find(|p| p.profile.network.as_deref() == Some(name))
}

pub fn resolve(spec: &str) -> Result<ScanProfile, ProfileError> {
    if let Some(p) = by_id(spec) {
        return Ok(p);
    }
    let path = Path::new(spec);
    if path.exists() {
        return ScanProfile::load(path);
    }
    Err(ProfileError::Invalid(format!(
        "no scan profile {spec:?}; the shipped ones are {}, or give a file",
        SHIPPED.iter().map(|s| s.id).collect::<Vec<_>>().join(", ")
    )))
}
