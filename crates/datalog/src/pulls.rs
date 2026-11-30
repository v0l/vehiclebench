use crate::log::Log;
use crate::profile::{PullRules, Role};

#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub channel: usize,
    pub name: String,
    pub unit: String,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KnockEvent {
    pub first: usize,
    pub last: usize,
    pub t_ms: u64,
    pub peak: f64,
    pub rpm: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LambdaReport {
    pub leanest_over: f64,
    pub richest_under: f64,
    pub worst_sample: usize,
    pub compared: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pull {
    pub first: usize,
    pub last: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub stats: Vec<Stat>,
    pub knock: Vec<KnockEvent>,
    pub lambda: Option<LambdaReport>,
}

impl Pull {
    pub fn seconds(&self) -> f64 {
        (self.end_ms - self.start_ms) as f64 / 1000.0
    }

    pub fn stat(&self, name: &str) -> Option<&Stat> {
        self.stats.iter().find(|s| s.name == name)
    }
}

fn wide_open(log: &Log, rules: &PullRules) -> Vec<(usize, usize)> {
    let Some(gate) = log
        .role_index(Role::Throttle)
        .or_else(|| log.role_index(Role::Load))
    else {
        return Vec::new();
    };
    let mut runs = Vec::new();
    let mut start = None;
    for (i, row) in log.rows.iter().enumerate() {
        let open = row
            .get(gate)
            .copied()
            .flatten()
            .is_some_and(|v| v >= rules.throttle_min);
        match (open, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                runs.push((s, i - 1));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push((s, log.len() - 1));
    }
    runs
}

fn rise(log: &Log, rpm: usize, first: usize, last: usize) -> f64 {
    let at = |i: usize| log.rows[i].get(rpm).copied().flatten();
    let start = (first..=last).find_map(at);
    let end = (first..=last).rev().find_map(at);
    match (start, end) {
        (Some(a), Some(b)) => b - a,
        _ => 0.0,
    }
}

fn stats(log: &Log, first: usize, last: usize) -> Vec<Stat> {
    let mut out = Vec::new();
    for (c, info) in log.channels.iter().enumerate() {
        let values: Vec<f64> = (first..=last)
            .filter_map(|i| log.rows[i].get(c).copied().flatten())
            .collect();
        if values.is_empty() {
            continue;
        }
        out.push(Stat {
            channel: c,
            name: info.name.clone(),
            unit: info.unit.clone(),
            min: values.iter().copied().fold(f64::INFINITY, f64::min),
            max: values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        });
    }
    out
}

fn knock_events(log: &Log, first: usize, last: usize) -> Vec<KnockEvent> {
    let Some(k) = log.role_index(Role::Knock) else {
        return Vec::new();
    };
    let rpm = log.role_index(Role::Rpm);
    let mut out: Vec<KnockEvent> = Vec::new();
    for i in first..=last {
        let Some(v) = log.rows[i].get(k).copied().flatten() else {
            continue;
        };
        if v == 0.0 {
            continue;
        }
        match out.last_mut() {
            Some(e) if e.last + 1 == i => {
                e.last = i;
                if v.abs() > e.peak.abs() {
                    e.peak = v;
                }
            }
            _ => out.push(KnockEvent {
                first: i,
                last: i,
                t_ms: log.times_ms[i],
                peak: v,
                rpm: rpm.and_then(|r| log.rows[i].get(r).copied().flatten()),
            }),
        }
    }
    out
}

fn lambda_report(log: &Log, first: usize, last: usize) -> Option<LambdaReport> {
    let actual = log.role_index(Role::Lambda)?;
    let target = log.role_index(Role::LambdaTarget)?;
    let mut report: Option<LambdaReport> = None;
    for (i, row) in log.rows.iter().enumerate().take(last + 1).skip(first) {
        let (Some(a), Some(t)) = (
            row.get(actual).copied().flatten(),
            row.get(target).copied().flatten(),
        ) else {
            continue;
        };
        let d = a - t;
        let r = report.get_or_insert(LambdaReport {
            leanest_over: f64::NEG_INFINITY,
            richest_under: f64::INFINITY,
            worst_sample: i,
            compared: 0,
        });
        r.compared += 1;
        if d > r.leanest_over {
            r.leanest_over = d;
            r.worst_sample = i;
        }
        r.richest_under = r.richest_under.min(d);
    }
    report
}

pub fn find_pulls(log: &Log, rules: &PullRules) -> Vec<Pull> {
    let Some(rpm) = log.role_index(Role::Rpm) else {
        return Vec::new();
    };
    wide_open(log, rules)
        .into_iter()
        .filter(|(f, l)| log.times_ms[*l] - log.times_ms[*f] >= rules.min_ms)
        .filter(|(f, l)| rise(log, rpm, *f, *l) >= rules.rpm_rise)
        .map(|(first, last)| Pull {
            first,
            last,
            start_ms: log.times_ms[first],
            end_ms: log.times_ms[last],
            stats: stats(log, first, last),
            knock: knock_events(log, first, last),
            lambda: lambda_report(log, first, last),
        })
        .collect()
}
