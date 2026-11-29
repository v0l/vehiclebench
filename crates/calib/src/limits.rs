use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::model::Parameter;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Physical {
    pub units: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitKind {
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default)]
    pub protection: bool,
    #[serde(default, rename = "match", skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_step: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub physical: Vec<Physical>,
}

impl LimitKind {
    pub fn from_toml(text: &str) -> Result<LimitKind, Error> {
        let kind: LimitKind = toml::from_str(text).map_err(|e| Error::Toml(e.to_string()))?;
        if kind.kind.trim().is_empty() {
            return Err(Error::Invalid("a limit file needs a kind".into()));
        }
        if let (Some(min), Some(max)) = (kind.soft_min, kind.soft_max)
            && min > max
        {
            return Err(Error::Invalid(format!(
                "limit kind {:?}: soft_min {min} is above soft_max {max}",
                kind.kind
            )));
        }
        Ok(kind)
    }

    pub fn to_toml(&self) -> Result<String, Error> {
        toml::to_string(self).map_err(|e| Error::Toml(e.to_string()))
    }

    pub fn physical_for(&self, units: &str) -> Option<&Physical> {
        let units = units.trim();
        self.physical
            .iter()
            .find(|p| p.units.iter().any(|u| u.trim().eq_ignore_ascii_case(units)))
    }

    fn matches(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.patterns
            .iter()
            .any(|p| !p.trim().is_empty() && name.contains(&p.trim().to_lowercase()))
    }
}

const BUILTIN: &[&str] = &[
    include_str!("../../../data/limits/rev_limit.toml"),
    include_str!("../../../data/limits/overtemperature.toml"),
    include_str!("../../../data/limits/knock.toml"),
    include_str!("../../../data/limits/lambda_protection.toml"),
    include_str!("../../../data/limits/injection_time.toml"),
    include_str!("../../../data/limits/duty_cycle.toml"),
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LimitSet {
    pub kinds: Vec<LimitKind>,
}

impl LimitSet {
    pub fn builtin() -> LimitSet {
        let mut set = LimitSet::default();
        for text in BUILTIN {
            set.insert(LimitKind::from_toml(text).expect("shipped limit files parse"));
        }
        set
    }

    pub fn insert(&mut self, kind: LimitKind) {
        match self.kinds.iter_mut().find(|k| k.kind == kind.kind) {
            Some(slot) => *slot = kind,
            None => self.kinds.push(kind),
        }
    }

    pub fn load_dir(&mut self, dir: &Path) -> Result<(), Error> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| Error::Io(format!("{}: {e}", dir.display())))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect();
        files.sort();
        for path in files {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
            let kind = LimitKind::from_toml(&text).map_err(|e| match e {
                Error::Toml(m) | Error::Invalid(m) => {
                    Error::Invalid(format!("{}: {m}", path.display()))
                }
                other => other,
            })?;
            self.insert(kind);
        }
        Ok(())
    }

    pub fn get(&self, kind: &str) -> Option<&LimitKind> {
        self.kinds.iter().find(|k| k.kind == kind)
    }

    pub fn kind_of(&self, name: &str, explicit: Option<&str>) -> Result<Option<&LimitKind>, Error> {
        match explicit {
            Some(kind) => self.get(kind).map(Some).ok_or_else(|| {
                Error::Invalid(format!("{name}: limit kind {kind:?} has no limit file"))
            }),
            None => Ok(self.kinds.iter().find(|k| k.matches(name))),
        }
    }

    pub fn kind_for(&self, parameter: &Parameter) -> Result<Option<&LimitKind>, Error> {
        self.kind_of(&parameter.name, parameter.limits.as_deref())
    }
}
