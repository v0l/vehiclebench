use std::collections::BTreeMap;

use crate::config::{SignalConfig, SignalKind};
use crate::rng::Rng;
use crate::wire::{MS, Nanos};

#[derive(Clone, Debug)]
struct Walk {
    value: f64,
    steps: u64,
    rng: Rng,
}

#[derive(Clone, Debug)]
pub struct Signals {
    configs: Vec<SignalConfig>,
    overrides: BTreeMap<String, f64>,
    walks: BTreeMap<String, Walk>,
}

impl Signals {
    pub fn new(configs: &[SignalConfig], seed: u64) -> Self {
        let walks = configs
            .iter()
            .enumerate()
            .filter(|(_, c)| c.kind == SignalKind::RandomWalk)
            .map(|(i, c)| {
                (
                    c.name.clone(),
                    Walk {
                        value: c.value.clamp(c.min, c.max),
                        steps: 0,
                        rng: Rng::new(seed.wrapping_add(i as u64 * 7919)),
                    },
                )
            })
            .collect();
        Signals {
            configs: configs.to_vec(),
            overrides: BTreeMap::new(),
            walks,
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.configs.iter().map(|c| c.name.clone()).collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.configs.iter().any(|c| c.name == name)
    }

    pub fn set(&mut self, name: &str, value: f64) -> bool {
        if !self.has(name) {
            return false;
        }
        self.overrides.insert(name.to_string(), value);
        true
    }

    pub fn release(&mut self, name: &str) -> bool {
        self.overrides.remove(name).is_some()
    }

    pub fn value(&mut self, name: &str, now: Nanos) -> Option<f64> {
        self.eval(name, now, 0)
    }

    fn eval(&mut self, name: &str, now: Nanos, depth: usize) -> Option<f64> {
        if depth > self.configs.len() {
            return None;
        }
        if let Some(v) = self.overrides.get(name) {
            return Some(*v);
        }
        let c = self.configs.iter().find(|c| c.name == name)?.clone();
        let t = now as f64 / MS as f64 + c.phase_ms;
        Some(match c.kind {
            SignalKind::Constant => c.value,
            SignalKind::Ramp => {
                let frac = (t.rem_euclid(c.period_ms)) / c.period_ms;
                c.min + (c.max - c.min) * frac
            }
            SignalKind::Sine => {
                let mid = (c.max + c.min) / 2.0;
                let amp = (c.max - c.min) / 2.0;
                mid + amp * (std::f64::consts::TAU * t / c.period_ms).sin()
            }
            SignalKind::RandomWalk => {
                let every = ((c.every_ms * MS as f64) as Nanos).max(1);
                let target = now / every;
                let w = self.walks.get_mut(name)?;
                while w.steps < target {
                    let up = w.rng.chance(0.5);
                    let d = if up { c.step } else { -c.step };
                    w.value = (w.value + d).clamp(c.min, c.max);
                    w.steps += 1;
                }
                w.value
            }
            SignalKind::Points => {
                let at = t.rem_euclid(c.period_ms);
                let pts = &c.points;
                let first = pts.first()?;
                let last = pts.last()?;
                if at <= first[0] {
                    first[1]
                } else if at >= last[0] {
                    last[1]
                } else {
                    let i = pts.iter().position(|p| p[0] > at)?;
                    let (a, b) = (pts[i - 1], pts[i]);
                    a[1] + (b[1] - a[1]) * (at - a[0]) / (b[0] - a[0])
                }
            }
            SignalKind::Follows => {
                let src = c.source.clone()?;
                self.eval(&src, now, depth + 1)? * c.factor + c.offset
            }
        })
    }
}
