use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::dtc::Dtc;

const TABLE: &str = include_str!("../../../data/dtc/generic.toml");

#[derive(Deserialize)]
struct Entry {
    part: String,
    fault: String,
    #[serde(default)]
    bank: Option<u8>,
    #[serde(default)]
    sensor: Option<u8>,
    #[serde(default)]
    unit: Option<u8>,
    #[serde(default)]
    cylinder: Option<u8>,
    #[serde(default)]
    letter: Option<String>,
    #[serde(default)]
    number: Option<String>,
    #[serde(default)]
    module: Option<String>,
}

#[derive(Deserialize)]
struct Table {
    parts: HashMap<String, String>,
    faults: HashMap<String, String>,
    modules: HashMap<String, String>,
    codes: HashMap<String, Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub bank: Option<u8>,
    pub sensor: Option<u8>,
    pub unit: Option<u8>,
    pub cylinder: Option<u8>,
    pub letter: Option<String>,
    pub number: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    pub part: String,
    pub fault: String,
    pub component: String,
    pub fault_text: String,
    pub location: Location,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TableError {
    Parse(String),
    BadCode(String),
    UnknownPart(String, String),
    UnknownFault(String, String),
    UnknownModule(String, String),
    UnusedField(String, &'static str),
    MissingField(String, &'static str),
}

impl std::fmt::Display for TableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TableError::Parse(e) => write!(f, "generic code table does not parse: {e}"),
            TableError::BadCode(c) => write!(f, "{c} is not a code"),
            TableError::UnknownPart(c, p) => write!(f, "{c} names part {p}, which is not listed"),
            TableError::UnknownFault(c, p) => write!(f, "{c} names fault {p}, which is not listed"),
            TableError::UnknownModule(c, p) => {
                write!(f, "{c} names module {p}, which is not listed")
            }
            TableError::UnusedField(c, k) => write!(f, "{c} gives a {k} its part has no place for"),
            TableError::MissingField(c, k) => write!(f, "{c} leaves out the {k} its part needs"),
        }
    }
}

fn fill(template: &str, key: &str, value: Option<&str>) -> String {
    let slot = format!("{{{key}}}");
    match value {
        Some(v) => template.replace(&slot, v),
        None => template.replace(&format!(" {slot}"), "").replace(&slot, ""),
    }
}

fn component(code: &str, table: &Table, e: &Entry) -> Result<String, TableError> {
    let mut text = table
        .parts
        .get(&e.part)
        .ok_or_else(|| TableError::UnknownPart(code.into(), e.part.clone()))?
        .clone();
    if text.contains("{module}") {
        let key = e
            .module
            .as_ref()
            .ok_or_else(|| TableError::MissingField(code.into(), "module"))?;
        let module = table
            .modules
            .get(key)
            .ok_or_else(|| TableError::UnknownModule(code.into(), key.clone()))?;
        text = text.replace("{module}", module);
    } else if e.module.is_some() {
        return Err(TableError::UnusedField(code.into(), "module"));
    }
    let sensor = e.sensor.map(|s| s.to_string());
    for (key, value) in [
        ("letter", e.letter.as_deref()),
        ("number", e.number.as_deref()),
        ("sensor", sensor.as_deref()),
    ] {
        let slot = format!("{{{key}}}");
        if value.is_some() && !text.contains(&slot) && key != "sensor" {
            return Err(TableError::UnusedField(code.into(), key));
        }
        text = fill(&text, key, value);
    }
    Ok(text)
}

fn build(src: &str) -> Result<HashMap<Dtc, Description>, TableError> {
    let table: Table = toml::from_str(src).map_err(|e| TableError::Parse(e.to_string()))?;
    let mut out = HashMap::new();
    for (code, e) in &table.codes {
        let dtc = Dtc::parse(code).ok_or_else(|| TableError::BadCode(code.clone()))?;
        let fault_text = table
            .faults
            .get(&e.fault)
            .ok_or_else(|| TableError::UnknownFault(code.clone(), e.fault.clone()))?
            .clone();
        let component = component(code, &table, e)?;
        let template = &table.parts[&e.part];
        let sensor_in_name = template.contains("{sensor}");
        out.insert(
            dtc,
            Description {
                part: e.part.clone(),
                fault: e.fault.clone(),
                component,
                fault_text,
                location: Location {
                    bank: e.bank,
                    sensor: if sensor_in_name { None } else { e.sensor },
                    unit: e.unit,
                    cylinder: e.cylinder,
                    letter: e.letter.clone(),
                    number: e.number.clone(),
                },
            },
        );
    }
    Ok(out)
}

pub fn parse_generic_table(src: &str) -> Result<usize, TableError> {
    build(src).map(|t| t.len())
}

fn table() -> &'static HashMap<Dtc, Description> {
    static TABLE_CELL: OnceLock<HashMap<Dtc, Description>> = OnceLock::new();
    TABLE_CELL.get_or_init(|| build(TABLE).unwrap_or_default())
}

pub fn generic_description(dtc: Dtc) -> Option<&'static Description> {
    table().get(&dtc)
}

pub fn generic_codes() -> Vec<Dtc> {
    let mut codes: Vec<Dtc> = table().keys().copied().collect();
    codes.sort();
    codes
}

impl Description {
    pub fn place(&self) -> Option<String> {
        let l = &self.location;
        let mut parts = Vec::new();
        if let Some(c) = l.cylinder {
            parts.push(format!("cylinder {c}"));
        }
        if let Some(b) = l.bank {
            parts.push(format!("bank {b}"));
        }
        if let Some(s) = l.sensor {
            parts.push(format!("sensor {s}"));
        }
        if let Some(u) = l.unit {
            parts.push(format!("unit {u}"));
        }
        if parts.is_empty() {
            return None;
        }
        let mut text = parts.join(" ");
        if let Some(first) = text.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        Some(text)
    }

    pub fn sentence(&self) -> String {
        let mut component = self.component.clone();
        if let Some(place) = self.place() {
            component = format!("{place} {component}");
        } else if let Some(first) = component.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        format!("{component}: {}", self.fault_text)
    }
}
