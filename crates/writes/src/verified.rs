use isotp::CanId;
use serde::Deserialize;

use crate::function::FUNCTION_IDS;

pub const NEVER_VERIFIED: &str = "never verified on a real car";

pub const SHIPPED: &[(&str, &str)] = &[
    (
        "obd_clear.toml",
        include_str!("../../../data/verified/obd_clear.toml"),
    ),
    (
        "uds_clear.toml",
        include_str!("../../../data/verified/uds_clear.toml"),
    ),
    (
        "uds_routine.toml",
        include_str!("../../../data/verified/uds_routine.toml"),
    ),
    (
        "uds_write_did.toml",
        include_str!("../../../data/verified/uds_write_did.toml"),
    ),
    (
        "uds_flash.toml",
        include_str!("../../../data/verified/uds_flash.toml"),
    ),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    #[serde(default)]
    pub ecu: Option<String>,
    #[serde(default)]
    pub make: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub family: Option<String>,
    pub adapter: String,
    pub date: String,
    pub who: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedFile {
    pub function: String,
    #[serde(default)]
    pub records: Vec<Record>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verified {
    files: Vec<VerifiedFile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Car<'a> {
    pub ecu: Option<CanId>,
    pub make: Option<&'a str>,
    pub model: Option<&'a str>,
    pub family: Option<&'a str>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

impl Record {
    fn check(&self) -> Result<(), String> {
        if self.ecu.is_none() && self.make.is_none() && self.family.is_none() {
            return Err("a record names an ECU address, a make or a control unit family".into());
        }
        if let Some(e) = &self.ecu
            && CanId::parse(e).is_none()
        {
            return Err(format!("{e:?} is not a CAN id such as 7E0"));
        }
        for (name, v) in [
            ("adapter", &self.adapter),
            ("date", &self.date),
            ("who", &self.who),
        ] {
            if v.trim().is_empty() {
                return Err(format!("a record needs {name}"));
            }
        }
        let d = self.date.as_bytes();
        let iso = d.len() == 10
            && d[4] == b'-'
            && d[7] == b'-'
            && d.iter()
                .enumerate()
                .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
        if !iso {
            return Err(format!("date {:?} is not YYYY-MM-DD", self.date));
        }
        Ok(())
    }

    pub fn matches(&self, car: &Car) -> bool {
        if let (Some(e), Some(want)) = (&self.ecu, car.ecu)
            && CanId::parse(e) != Some(want)
        {
            return false;
        }
        if let Some(m) = &self.make {
            match car.make {
                Some(have) if same(m, have) => {}
                _ => return false,
            }
        }
        if let Some(m) = &self.model {
            match car.model {
                Some(have) if same(m, have) => {}
                _ => return false,
            }
        }
        if let Some(f) = &self.family {
            match car.family {
                Some(have) if same(f, have) => {}
                _ => return false,
            }
        }
        self.ecu.is_none() || car.ecu.is_some()
    }

    pub fn text(&self) -> String {
        let mut on = Vec::new();
        if let Some(m) = &self.make {
            on.push(m.clone());
        }
        if let Some(m) = &self.model {
            on.push(m.clone());
        }
        if let Some(f) = &self.family {
            on.push(format!("family {f}"));
        }
        if let Some(e) = &self.ecu {
            on.push(format!("ECU {e}"));
        }
        format!(
            "verified on {} with {} on {} by {}",
            on.join(" "),
            self.adapter,
            self.date,
            self.who
        )
    }
}

pub fn parse(name: &str, text: &str) -> Result<VerifiedFile, String> {
    let file: VerifiedFile = toml::from_str(text).map_err(|e| format!("{name}: {e}"))?;
    if !FUNCTION_IDS.contains(&file.function.as_str()) {
        return Err(format!(
            "{name}: function {:?} is not one of {}",
            file.function,
            FUNCTION_IDS.join(", ")
        ));
    }
    for r in &file.records {
        r.check().map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(file)
}

impl Verified {
    pub fn shipped() -> Self {
        let files = SHIPPED
            .iter()
            .map(|(name, text)| parse(name, text).expect("shipped verified records parse"))
            .collect();
        Verified { files }
    }

    pub fn from_texts(texts: &[(&str, &str)]) -> Result<Self, String> {
        let files = texts
            .iter()
            .map(|(n, t)| parse(n, t))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Verified { files })
    }

    pub fn records(&self, function: &str) -> impl Iterator<Item = &Record> {
        self.files
            .iter()
            .filter(move |f| f.function == function)
            .flat_map(|f| f.records.iter())
    }

    pub fn matching(&self, function: &str, car: &Car) -> Vec<&Record> {
        self.records(function).filter(|r| r.matches(car)).collect()
    }

    pub fn status(&self, function: &str, car: &Car) -> String {
        match self.matching(function, car).first() {
            Some(r) => r.text(),
            None => NEVER_VERIFIED.into(),
        }
    }
}
