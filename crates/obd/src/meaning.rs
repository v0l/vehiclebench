use crate::dtc::Dtc;
use crate::generic::{Description, generic_description};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Standard,
    Maker,
    Reserved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meaning {
    pub system: &'static str,
    pub range: Range,
    pub group: Option<&'static str>,
    pub description: Option<&'static Description>,
    pub maker_text: Option<String>,
    pub generic_text: Option<String>,
}

impl Meaning {
    pub fn text(&self) -> String {
        if let Some(t) = &self.maker_text {
            return t.clone();
        }
        match self.description {
            Some(d) => d.sentence(),
            None => self.generic_text.clone().unwrap_or_else(|| self.summary()),
        }
    }

    pub fn summary(&self) -> String {
        let range = match self.range {
            Range::Standard => "standard code",
            Range::Maker => "maker defined code",
            Range::Reserved => "reserved range",
        };
        match self.group {
            Some(g) => format!("{}, {range}: {g}", self.system),
            None => format!("{}, {range}", self.system),
        }
    }
}

fn powertrain_group(third: u16) -> Option<&'static str> {
    Some(match third {
        0x0..=0x2 => "fuel and air metering",
        0x3 => "ignition system or misfire",
        0x4 => "auxiliary emission controls",
        0x5 => "vehicle speed, idle control and auxiliary inputs",
        0x6 => "computer and output circuits",
        0x7..=0x9 => "transmission",
        0xA => "hybrid propulsion",
        _ => return None,
    })
}

pub fn dtc_meaning(dtc: Dtc) -> Meaning {
    let letter = dtc.0 >> 14;
    let second = (dtc.0 >> 12) & 0x3;
    let third = (dtc.0 >> 8) & 0xF;
    let system = ["powertrain", "chassis", "body", "network"][usize::from(letter)];
    let range = match (letter, second) {
        (0, 1) => Range::Maker,
        (0, 3) if third <= 0x3 => Range::Maker,
        (1..=3, 1 | 2) => Range::Maker,
        (1..=3, 3) => Range::Reserved,
        _ => Range::Standard,
    };
    let group = match (letter, second) {
        (0, 0) => powertrain_group(third),
        _ => None,
    };
    let maker_text = vehiclebench_db::make_pack_text(&dtc.to_string());
    let description = match range {
        Range::Standard => generic_description(dtc),
        _ => None,
    };
    let generic_text = if description.is_none() {
        vehiclebench_db::generic_pack_text(&dtc.to_string())
    } else {
        None
    };
    Meaning {
        system,
        range,
        group,
        description,
        maker_text,
        generic_text,
    }
}
