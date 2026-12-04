use std::collections::HashMap;
use std::sync::OnceLock;

use vehiclebench_db::Pack;

use crate::dtc::Dtc;
use crate::vocab::{FAULTS, MODULES, PARTS};

const PACK: &[u8] = include_bytes!("../../../data/dtc/generic.vldb");

const PART: usize = 0;
const FAULT: usize = 1;
const BANK: usize = 2;
const SENSOR: usize = 3;
const UNIT: usize = 4;
const CYLINDER: usize = 5;
const LETTER: usize = 6;
const NUMBER: usize = 7;
const MODULE: usize = 8;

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
    BadPack(String),
    BadRow(String),
    UnknownPart(String, String),
    UnknownFault(String, String),
    UnknownModule(String, String),
    UnusedField(String, &'static str),
    MissingField(String, &'static str),
}

impl std::fmt::Display for TableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TableError::BadPack(e) => write!(f, "generic code pack does not load: {e}"),
            TableError::BadRow(c) => write!(f, "{c} has a row the reader cannot split"),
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

fn part_text(key: &str) -> Option<&'static str> {
    PARTS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn fault_text(key: &str) -> Option<&'static str> {
    FAULTS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn module_text(key: &str) -> Option<&'static str> {
    MODULES.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn fields_of(value: &[u8]) -> Option<Vec<&str>> {
    let text = std::str::from_utf8(value).ok()?;
    Some(text.split('|').collect())
}

fn num(fields: &[&str], at: usize) -> Option<u8> {
    fields[at].parse().ok()
}

fn text_at(fields: &[&str], at: usize) -> Option<String> {
    let v = fields[at];
    (!v.is_empty()).then(|| v.to_string())
}

fn build(pack: &Pack) -> Result<HashMap<Dtc, Description>, TableError> {
    let mut out = HashMap::new();
    for key in pack.keys() {
        let Some(value) = pack
            .get(key)
            .map_err(|e| TableError::BadPack(e.to_string()))?
        else {
            continue;
        };
        let Some(fields) = fields_of(&value) else {
            return Err(TableError::BadRow(key.to_string()));
        };
        if fields.len() != 9 {
            return Err(TableError::BadRow(key.to_string()));
        }
        let Some(dtc) = Dtc::parse(key) else {
            return Err(TableError::BadRow(key.to_string()));
        };
        let part = fields[PART].to_string();
        let fault_key = fields[FAULT].to_string();
        let Some(template) = part_text(&part) else {
            return Err(TableError::UnknownPart(key.to_string(), part.clone()));
        };
        let Some(fault_text) = fault_text(&fault_key) else {
            return Err(TableError::UnknownFault(key.to_string(), fault_key.clone()));
        };
        let fault_text = fault_text.to_string();
        let letter = text_at(&fields, LETTER);
        let number = text_at(&fields, NUMBER);
        let sensor = num(&fields, SENSOR);
        let module_key = text_at(&fields, MODULE);
        let mut text = template.to_string();
        if text.contains("{module}") {
            let Some(module_key) = &module_key else {
                return Err(TableError::MissingField(key.to_string(), "module"));
            };
            let Some(module) = module_text(module_key) else {
                return Err(TableError::UnknownModule(
                    key.to_string(),
                    module_key.clone(),
                ));
            };
            text = text.replace("{module}", module);
        } else if module_key.is_some() {
            return Err(TableError::UnusedField(key.to_string(), "module"));
        }
        for (key_name, value) in [
            ("letter", letter.as_deref()),
            ("number", number.as_deref()),
            ("sensor", sensor.map(|s| s.to_string()).as_deref()),
        ] {
            let slot = format!("{{{key_name}}}");
            if value.is_some() && !text.contains(&slot) && key_name != "sensor" {
                return Err(TableError::UnusedField(key.to_string(), key_name));
            }
            match value {
                Some(v) => text = text.replace(&slot, v),
                None => {
                    text = text.replace(&format!(" {slot}"), "").replace(&slot, "");
                }
            }
        }
        let sensor_in_name = template.contains("{sensor}");
        out.insert(
            dtc,
            Description {
                part,
                fault: fault_key,
                component: text,
                fault_text,
                location: Location {
                    bank: num(&fields, BANK),
                    sensor: if sensor_in_name { None } else { sensor },
                    unit: num(&fields, UNIT),
                    cylinder: num(&fields, CYLINDER),
                    letter,
                    number,
                },
            },
        );
    }
    Ok(out)
}

pub fn parse_generic_table(src: &[u8]) -> Result<usize, TableError> {
    let pack = Pack::from_bytes(src.to_vec()).map_err(|e| TableError::BadPack(e.to_string()))?;
    build(&pack).map(|t| t.len())
}

fn table() -> &'static HashMap<Dtc, Description> {
    static TABLE_CELL: OnceLock<HashMap<Dtc, Description>> = OnceLock::new();
    TABLE_CELL.get_or_init(|| {
        let pack = Pack::from_bytes(PACK.to_vec()).expect("the shipped generic pack loads");
        build(&pack).unwrap_or_default()
    })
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
