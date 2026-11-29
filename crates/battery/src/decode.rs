use std::collections::BTreeMap;

use isotp::Transport;
use uds::{UdsClient, UdsError};

use crate::profile::{Did, Profile};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub signals: BTreeMap<String, f64>,
    pub cells: Vec<Option<f64>>,
    pub failures: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub soc_display: Option<f64>,
    pub soc_real: Option<f64>,
    pub soh: Option<f64>,
    pub pack_voltage: Option<f64>,
    pub pack_current: Option<f64>,
    pub power_kw: Option<f64>,
    pub cell_min: Option<f64>,
    pub cell_max: Option<f64>,
    pub cell_spread: Option<f64>,
    pub cell_count: usize,
    pub temperatures: Vec<(String, f64)>,
    pub charged_kwh: Option<f64>,
    pub discharged_kwh: Option<f64>,
    pub odometer_km: Option<f64>,
}

impl Snapshot {
    pub fn apply(&mut self, did: &Did, data: &[u8]) {
        for s in &did.signals {
            match s.decode(data) {
                Some(v) => {
                    self.signals.insert(s.name.clone(), v);
                }
                None => self.failures.push(format!(
                    "{:04X} is {} bytes, {} needs bytes {} to {}",
                    did.number(),
                    data.len(),
                    s.name,
                    s.start,
                    s.start + s.length
                )),
            }
        }
        if let Some(c) = &did.cells {
            let values = c.decode(data);
            let end = c.first + values.len();
            if self.cells.len() < end {
                self.cells.resize(end, None);
            }
            for (i, v) in values.into_iter().enumerate() {
                self.cells[c.first + i] = Some(v);
            }
        }
    }

    pub fn summary(&self) -> Summary {
        let get = |n: &str| self.signals.get(n).copied();
        let seen: Vec<f64> = self.cells.iter().flatten().copied().collect();
        let (mut cell_min, mut cell_max) = (get("cell_min"), get("cell_max"));
        if !seen.is_empty() {
            cell_min = seen.iter().copied().reduce(f64::min);
            cell_max = seen.iter().copied().reduce(f64::max);
        }
        let mut temperatures: Vec<(String, f64)> = self
            .signals
            .iter()
            .filter(|(n, _)| n.starts_with("temp_") && n[5..].chars().all(|c| c.is_ascii_digit()))
            .map(|(n, v)| (n.clone(), *v))
            .collect();
        temperatures.sort_by_key(|(n, _)| n[5..].parse::<u32>().unwrap_or(0));
        let pack_voltage = get("pack_voltage");
        let pack_current = get("pack_current");
        Summary {
            soc_display: get("soc_display").or_else(|| get("soc_bms")),
            soc_real: get("soc_bms"),
            soh: get("soh"),
            pack_voltage,
            pack_current,
            power_kw: pack_voltage.zip(pack_current).map(|(v, a)| v * a / 1000.0),
            cell_min,
            cell_max,
            cell_spread: cell_min.zip(cell_max).map(|(a, b)| b - a),
            cell_count: seen.len(),
            temperatures,
            charged_kwh: get("charged_kwh"),
            discharged_kwh: get("discharged_kwh"),
            odometer_km: get("odometer"),
        }
    }
}

pub fn poll_ecu<T: Transport>(
    client: &mut UdsClient<T>,
    profile: &Profile,
    ecu: usize,
) -> Snapshot {
    let mut snap = Snapshot::default();
    for did in &profile.ecus[ecu].dids {
        let spread = did.cells.is_some() && did.span > 1;
        let reads = if spread { did.span } else { 1 };
        for i in 0..reads {
            let id = did.number().wrapping_add(i);
            match client.read_did(id) {
                Ok(data) => {
                    let mut at = did.clone();
                    if spread && let Some(c) = at.cells.as_mut() {
                        c.first += usize::from(i);
                    }
                    snap.apply(&at, &data);
                }
                Err(e) => {
                    snap.failures.push(format!("{id:04X}: {}", short(&e)));
                    if spread {
                        break;
                    }
                }
            }
        }
    }
    snap
}

fn short(e: &UdsError) -> String {
    e.to_string()
}

pub fn poll<T: Transport>(client: &mut UdsClient<T>, profile: &Profile) -> Snapshot {
    poll_ecu(client, profile, 0)
}
