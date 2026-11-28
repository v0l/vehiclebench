use crate::pids::{DecodeError, pid_data};

pub const PID_MONITOR_STATUS: u8 = 0x01;
pub const PID_DRIVE_CYCLE: u8 = 0x41;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ignition {
    Spark,
    Compression,
}

impl Ignition {
    pub fn name(self) -> &'static str {
        match self {
            Ignition::Spark => "spark",
            Ignition::Compression => "compression",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MonitorId {
    Misfire,
    FuelSystem,
    Components,
    Catalyst,
    HeatedCatalyst,
    Evap,
    SecondaryAir,
    AcRefrigerant,
    OxygenSensor,
    OxygenHeater,
    NmhcCatalyst,
    NoxScr,
    BoostPressure,
    ExhaustSensor,
    PmFilter,
    EgrVvt,
}

const BASE: [MonitorId; 3] = [
    MonitorId::Misfire,
    MonitorId::FuelSystem,
    MonitorId::Components,
];

pub const ALL_MONITORS: [MonitorId; 16] = [
    MonitorId::Misfire,
    MonitorId::FuelSystem,
    MonitorId::Components,
    MonitorId::Catalyst,
    MonitorId::HeatedCatalyst,
    MonitorId::Evap,
    MonitorId::SecondaryAir,
    MonitorId::AcRefrigerant,
    MonitorId::OxygenSensor,
    MonitorId::OxygenHeater,
    MonitorId::NmhcCatalyst,
    MonitorId::NoxScr,
    MonitorId::BoostPressure,
    MonitorId::ExhaustSensor,
    MonitorId::PmFilter,
    MonitorId::EgrVvt,
];

const SPARK: [Option<MonitorId>; 8] = [
    Some(MonitorId::Catalyst),
    Some(MonitorId::HeatedCatalyst),
    Some(MonitorId::Evap),
    Some(MonitorId::SecondaryAir),
    Some(MonitorId::AcRefrigerant),
    Some(MonitorId::OxygenSensor),
    Some(MonitorId::OxygenHeater),
    Some(MonitorId::EgrVvt),
];

const COMPRESSION: [Option<MonitorId>; 8] = [
    Some(MonitorId::NmhcCatalyst),
    Some(MonitorId::NoxScr),
    None,
    Some(MonitorId::BoostPressure),
    None,
    Some(MonitorId::ExhaustSensor),
    Some(MonitorId::PmFilter),
    Some(MonitorId::EgrVvt),
];

impl MonitorId {
    pub fn name(self) -> &'static str {
        match self {
            MonitorId::Misfire => "misfire",
            MonitorId::FuelSystem => "fuel system",
            MonitorId::Components => "comprehensive components",
            MonitorId::Catalyst => "catalyst",
            MonitorId::HeatedCatalyst => "heated catalyst",
            MonitorId::Evap => "evaporative system",
            MonitorId::SecondaryAir => "secondary air",
            MonitorId::AcRefrigerant => "A/C refrigerant",
            MonitorId::OxygenSensor => "oxygen sensor",
            MonitorId::OxygenHeater => "oxygen sensor heater",
            MonitorId::NmhcCatalyst => "NMHC catalyst",
            MonitorId::NoxScr => "NOx and SCR aftertreatment",
            MonitorId::BoostPressure => "boost pressure",
            MonitorId::ExhaustSensor => "exhaust gas sensor",
            MonitorId::PmFilter => "particulate filter",
            MonitorId::EgrVvt => "EGR and VVT",
        }
    }

    pub fn ignition(self) -> Option<Ignition> {
        if BASE.contains(&self) || self == MonitorId::EgrVvt {
            None
        } else if SPARK.contains(&Some(self)) {
            Some(Ignition::Spark)
        } else {
            Some(Ignition::Compression)
        }
    }

    pub fn from_key(text: &str) -> Option<Self> {
        let want = text.trim().to_ascii_lowercase().replace(['_', '-'], " ");
        ALL_MONITORS.iter().copied().find(|m| m.key() == want)
    }

    pub fn key(self) -> &'static str {
        match self {
            MonitorId::Misfire => "misfire",
            MonitorId::FuelSystem => "fuel",
            MonitorId::Components => "components",
            MonitorId::Catalyst => "catalyst",
            MonitorId::HeatedCatalyst => "heated catalyst",
            MonitorId::Evap => "evap",
            MonitorId::SecondaryAir => "secondary air",
            MonitorId::AcRefrigerant => "ac refrigerant",
            MonitorId::OxygenSensor => "oxygen sensor",
            MonitorId::OxygenHeater => "oxygen heater",
            MonitorId::NmhcCatalyst => "nmhc catalyst",
            MonitorId::NoxScr => "nox scr",
            MonitorId::BoostPressure => "boost pressure",
            MonitorId::ExhaustSensor => "exhaust sensor",
            MonitorId::PmFilter => "pm filter",
            MonitorId::EgrVvt => "egr vvt",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub id: MonitorId,
    pub supported: bool,
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Readiness {
    pub mil: bool,
    pub dtc_count: u8,
    pub ignition: Ignition,
    pub monitors: Vec<Monitor>,
}

impl Readiness {
    pub fn not_complete(&self) -> usize {
        self.monitors
            .iter()
            .filter(|m| m.supported && !m.complete)
            .count()
    }
}

fn group(ignition: Ignition) -> &'static [Option<MonitorId>; 8] {
    match ignition {
        Ignition::Spark => &SPARK,
        Ignition::Compression => &COMPRESSION,
    }
}

fn monitors(ignition: Ignition, b: u8, c: u8, d: u8) -> Vec<Monitor> {
    let mut out = Vec::new();
    for (bit, id) in BASE.iter().enumerate() {
        out.push(Monitor {
            id: *id,
            supported: b & (1 << bit) != 0,
            complete: b & (0x10 << bit) == 0,
        });
    }
    for (bit, id) in group(ignition).iter().enumerate() {
        if let Some(id) = id {
            out.push(Monitor {
                id: *id,
                supported: c & (1 << bit) != 0,
                complete: d & (1 << bit) == 0,
            });
        }
    }
    out
}

fn four(pid: u8, payload: &[u8]) -> Result<[u8; 4], DecodeError> {
    let data = pid_data(0x01, pid, payload)?;
    data.get(..4)
        .and_then(|d| d.try_into().ok())
        .ok_or(DecodeError::Short {
            pid,
            need: 4,
            got: data.len(),
        })
}

pub fn decode_readiness(payload: &[u8]) -> Result<Readiness, DecodeError> {
    let [a, b, c, d] = four(PID_MONITOR_STATUS, payload)?;
    let ignition = if b & 0x08 != 0 {
        Ignition::Compression
    } else {
        Ignition::Spark
    };
    Ok(Readiness {
        mil: a & 0x80 != 0,
        dtc_count: a & 0x7F,
        ignition,
        monitors: monitors(ignition, b, c, d),
    })
}

pub fn decode_drive_cycle(payload: &[u8], ignition: Ignition) -> Result<Vec<Monitor>, DecodeError> {
    let [_, b, c, d] = four(PID_DRIVE_CYCLE, payload)?;
    Ok(monitors(ignition, b, c, d))
}

pub fn encode_monitors(
    ignition: Ignition,
    supported: &[MonitorId],
    incomplete: &[MonitorId],
) -> [u8; 3] {
    let mut b = if ignition == Ignition::Compression {
        0x08
    } else {
        0
    };
    let (mut c, mut d) = (0u8, 0u8);
    for (bit, id) in BASE.iter().enumerate() {
        if supported.contains(id) {
            b |= 1 << bit;
            if incomplete.contains(id) {
                b |= 0x10 << bit;
            }
        }
    }
    for (bit, id) in group(ignition).iter().enumerate() {
        if let Some(id) = id
            && supported.contains(id)
        {
            c |= 1 << bit;
            if incomplete.contains(id) {
                d |= 1 << bit;
            }
        }
    }
    [b, c, d]
}

const CONTINUOUS: [MonitorId; 3] = BASE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorSetup {
    pub ignition: Ignition,
    pub supported: Vec<MonitorId>,
    pub incomplete: Vec<MonitorId>,
    pub this_cycle: Option<Vec<MonitorId>>,
}

impl Default for MonitorSetup {
    fn default() -> Self {
        MonitorSetup {
            ignition: Ignition::Spark,
            supported: vec![
                MonitorId::Misfire,
                MonitorId::FuelSystem,
                MonitorId::Components,
                MonitorId::Catalyst,
                MonitorId::Evap,
                MonitorId::OxygenSensor,
                MonitorId::OxygenHeater,
                MonitorId::EgrVvt,
            ],
            incomplete: Vec::new(),
            this_cycle: None,
        }
    }
}

impl MonitorSetup {
    pub fn pid01(&self, mil: bool, dtc_count: usize) -> [u8; 4] {
        let a = u8::from(mil) << 7 | dtc_count.min(0x7F) as u8;
        let [b, c, d] = encode_monitors(self.ignition, &self.supported, &self.incomplete);
        [a, b, c, d]
    }

    pub fn pid41(&self) -> Option<[u8; 4]> {
        let incomplete = self.this_cycle.as_ref()?;
        let [b, c, d] = encode_monitors(self.ignition, &self.supported, incomplete);
        Some([0, b, c, d])
    }

    pub fn after_clear(&mut self) {
        let reset: Vec<MonitorId> = self
            .supported
            .iter()
            .copied()
            .filter(|m| !CONTINUOUS.contains(m))
            .collect();
        self.incomplete = reset.clone();
        if self.this_cycle.is_some() {
            self.this_cycle = Some(reset);
        }
    }

    pub fn fits(&self, id: MonitorId) -> bool {
        id.ignition().is_none_or(|i| i == self.ignition)
    }
}
