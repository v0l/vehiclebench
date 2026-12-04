use crate::monitor::{Crossing, Monitor};
use crate::profile::{Profile, Role};

#[derive(Clone, Debug, PartialEq)]
pub struct ChannelInfo {
    pub name: String,
    pub unit: String,
    pub role: Role,
}

#[derive(Clone, Debug)]
pub struct Log {
    pub channels: Vec<ChannelInfo>,
    pub times_ms: Vec<u64>,
    pub rows: Vec<Vec<Option<f64>>>,
    pub crossings: Vec<Crossing>,
    monitor: Monitor,
}

fn number(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn quoted(cell: &str) -> String {
    if cell.contains([',', '"', '\n']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

impl Log {
    pub fn new(profile: &Profile) -> Log {
        Log {
            channels: profile
                .channels
                .iter()
                .map(|c| ChannelInfo {
                    name: c.name.clone(),
                    unit: c.unit.clone(),
                    role: c.role,
                })
                .collect(),
            times_ms: Vec::new(),
            rows: Vec::new(),
            crossings: Vec::new(),
            monitor: Monitor::new(profile),
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn push(&mut self, t_ms: u64, values: Vec<Option<f64>>) -> Vec<Crossing> {
        let index = self.rows.len();
        let found = self.monitor.feed(index, t_ms, &values);
        self.times_ms.push(t_ms);
        self.rows.push(values);
        self.crossings.extend(found.iter().cloned());
        found
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.channels.iter().position(|c| c.name == name)
    }

    pub fn role_index(&self, role: Role) -> Option<usize> {
        self.channels.iter().position(|c| c.role == role)
    }

    pub fn series(&self, channel: usize) -> Vec<Option<f64>> {
        self.rows
            .iter()
            .map(|r| r.get(channel).copied().flatten())
            .collect()
    }

    pub fn crossings_at(&self, sample: usize) -> Vec<&Crossing> {
        self.crossings
            .iter()
            .filter(|c| c.sample == sample)
            .collect()
    }

    pub fn csv(&self) -> String {
        let mut out = String::from("time_ms");
        for c in &self.channels {
            out.push(',');
            if c.unit.is_empty() {
                out.push_str(&quoted(&c.name));
            } else {
                out.push_str(&quoted(&format!("{} ({})", c.name, c.unit)));
            }
        }
        out.push_str(",alerts\n");
        for (i, row) in self.rows.iter().enumerate() {
            out.push_str(&self.times_ms[i].to_string());
            for v in row {
                out.push(',');
                if let Some(v) = v {
                    out.push_str(&number(*v));
                }
            }
            out.push(',');
            let alerts: Vec<String> = self.crossings_at(i).iter().map(|c| c.describe()).collect();
            out.push_str(&quoted(&alerts.join("; ")));
            out.push('\n');
        }
        out
    }
}
