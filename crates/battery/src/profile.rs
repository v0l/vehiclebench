use isotp::CanId;
use serde::Deserialize;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProfileError {
    #[error("vehicle profile does not parse: {0}")]
    Parse(String),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Clone, Debug, Deserialize)]
pub struct Profile {
    pub vehicle: Vehicle,
    #[serde(rename = "ecu")]
    pub ecus: Vec<Ecu>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vehicle {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub wmi: Vec<String>,
    pub source: String,
    #[serde(default)]
    pub confirmed: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ecu {
    pub name: String,
    pub request: String,
    pub response: String,
    #[serde(default, rename = "did")]
    pub dids: Vec<Did>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Did {
    pub id: String,
    #[serde(default = "one")]
    pub span: u16,
    #[serde(default, rename = "signal")]
    pub signals: Vec<Signal>,
    pub cells: Option<Cells>,
}

fn one() -> u16 {
    1
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signal {
    pub name: String,
    pub start: usize,
    pub length: usize,
    #[serde(default)]
    pub signed: bool,
    #[serde(default = "unit_scale")]
    pub scale: f64,
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub unit: String,
}

fn unit_scale() -> f64 {
    1.0
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cells {
    pub start: usize,
    pub count: usize,
    pub length: usize,
    pub scale: f64,
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub first: usize,
}

impl Signal {
    pub fn decode(&self, data: &[u8]) -> Option<f64> {
        decode_field(
            data,
            self.start,
            self.length,
            self.signed,
            self.scale,
            self.offset,
        )
    }
}

impl Cells {
    pub fn decode(&self, data: &[u8]) -> Vec<f64> {
        (0..self.count)
            .map_while(|i| {
                decode_field(
                    data,
                    self.start + i * self.length,
                    self.length,
                    false,
                    self.scale,
                    self.offset,
                )
            })
            .collect()
    }
}

pub fn decode_field(
    data: &[u8],
    start: usize,
    length: usize,
    signed: bool,
    scale: f64,
    offset: f64,
) -> Option<f64> {
    let bytes = data.get(start..start.checked_add(length)?)?;
    let mut raw: u64 = 0;
    for b in bytes {
        raw = (raw << 8) | u64::from(*b);
    }
    let value = if signed {
        let shift = 64 - 8 * length as u32;
        (((raw << shift) as i64) >> shift) as f64
    } else {
        raw as f64
    };
    Some(value * scale + offset)
}

pub fn parse_hex_id(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim_start_matches("0x"), 16).ok()
}

impl Did {
    pub fn number(&self) -> u16 {
        parse_hex_id(&self.id)
            .and_then(|v| u16::try_from(v).ok())
            .unwrap_or(0)
    }
}

impl Ecu {
    pub fn request_id(&self) -> CanId {
        CanId::parse(&self.request).expect("checked by Profile::parse")
    }

    pub fn response_id(&self) -> CanId {
        CanId::parse(&self.response).expect("checked by Profile::parse")
    }
}

impl Profile {
    pub fn parse(text: &str) -> Result<Profile, ProfileError> {
        let profile: Profile =
            toml::from_str(text).map_err(|e| ProfileError::Parse(e.to_string()))?;
        profile.check()?;
        Ok(profile)
    }

    fn check(&self) -> Result<(), ProfileError> {
        let bad = |m: String| Err(ProfileError::Invalid(format!("{}: {m}", self.vehicle.id)));
        if self.ecus.is_empty() {
            return bad("no ecu".into());
        }
        for ecu in &self.ecus {
            if CanId::parse(&ecu.request).is_none() || CanId::parse(&ecu.response).is_none() {
                return bad(format!("ecu {} has a bad CAN id", ecu.name));
            }
            for did in &ecu.dids {
                if parse_hex_id(&did.id).is_none_or(|v| v > 0xFFFF) || did.span == 0 {
                    return bad(format!(
                        "ecu {} did {:?} is not a 16 bit hex id",
                        ecu.name, did.id
                    ));
                }
                for s in &did.signals {
                    if !(1..=4).contains(&s.length) || s.scale == 0.0 || s.name.is_empty() {
                        return bad(format!("signal {:?} in did {}", s.name, did.id));
                    }
                }
                if let Some(c) = &did.cells
                    && (!(1..=2).contains(&c.length) || c.count == 0 || c.scale == 0.0)
                {
                    return bad(format!("cells in did {}", did.id));
                }
            }
        }
        Ok(())
    }

    pub fn matches_vin(&self, vin: &str) -> bool {
        let wmi: String = vin.chars().take(3).collect::<String>().to_uppercase();
        self.vehicle.wmi.iter().any(|w| *w == wmi)
    }
}

pub const SHIPPED: &[(&str, &str)] = &[
    (
        "kia-egmp",
        include_str!("../../../data/vehicles/kia-egmp.toml"),
    ),
    ("vw-meb", include_str!("../../../data/vehicles/vw-meb.toml")),
];

pub fn shipped() -> Vec<Profile> {
    SHIPPED
        .iter()
        .map(|(n, t)| Profile::parse(t).unwrap_or_else(|e| panic!("{n}: {e}")))
        .collect()
}

pub fn by_id(id: &str) -> Option<Profile> {
    shipped().into_iter().find(|p| p.vehicle.id == id)
}

pub fn by_vin(vin: &str) -> Option<Profile> {
    shipped().into_iter().find(|p| p.matches_vin(vin))
}
