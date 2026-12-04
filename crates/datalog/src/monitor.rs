use std::collections::VecDeque;

use crate::profile::{Limit, Profile};

#[derive(Clone, Debug, PartialEq)]
pub struct Crossing {
    pub sample: usize,
    pub t_ms: u64,
    pub channel: usize,
    pub name: String,
    pub limit: Limit,
    pub threshold: f64,
    pub value: f64,
}

impl Crossing {
    pub fn describe(&self) -> String {
        let value = format!("{:.2}", self.value);
        let value = value.trim_end_matches('0').trim_end_matches('.');
        format!(
            "{} {} {} {}",
            self.name,
            value,
            self.limit.word(),
            self.threshold
        )
    }
}

#[derive(Clone, Debug)]
struct Rule {
    channel: usize,
    name: String,
    limit: Limit,
    value: f64,
    window_ms: u64,
    active: bool,
    recent: VecDeque<(u64, f64)>,
}

#[derive(Clone, Debug)]
pub struct Monitor {
    rules: Vec<Rule>,
}

impl Monitor {
    pub fn new(profile: &Profile) -> Monitor {
        let rules = profile
            .thresholds
            .iter()
            .filter_map(|t| {
                Some(Rule {
                    channel: profile.index_of(&t.channel)?,
                    name: t.channel.clone(),
                    limit: t.limit,
                    value: t.value,
                    window_ms: t.window_ms,
                    active: false,
                    recent: VecDeque::new(),
                })
            })
            .collect();
        Monitor { rules }
    }

    pub fn is_armed(&self) -> bool {
        !self.rules.is_empty()
    }

    pub fn feed(&mut self, sample: usize, t_ms: u64, values: &[Option<f64>]) -> Vec<Crossing> {
        let mut out = Vec::new();
        for r in &mut self.rules {
            let Some(v) = values.get(r.channel).copied().flatten() else {
                continue;
            };
            let breached = match r.limit {
                Limit::Above => v > r.value,
                Limit::Below => v < r.value,
                Limit::Drop => {
                    r.recent.push_back((t_ms, v));
                    while r
                        .recent
                        .front()
                        .is_some_and(|(t, _)| t_ms.saturating_sub(*t) > r.window_ms)
                    {
                        r.recent.pop_front();
                    }
                    let peak = r.recent.iter().map(|(_, x)| *x).fold(f64::MIN, f64::max);
                    peak - v >= r.value
                }
            };
            if breached && !r.active {
                out.push(Crossing {
                    sample,
                    t_ms,
                    channel: r.channel,
                    name: r.name.clone(),
                    limit: r.limit,
                    threshold: r.value,
                    value: v,
                });
            }
            r.active = breached;
        }
        out
    }
}
