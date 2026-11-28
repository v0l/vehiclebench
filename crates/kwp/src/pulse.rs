use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pulse {
    pub low: bool,
    pub wanted: Duration,
    pub held: Duration,
    pub call: Duration,
    pub late: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PulsePattern {
    pub name: &'static str,
    pub pulses: Vec<Pulse>,
    pub total: Duration,
}

fn ms(d: Duration) -> String {
    format!("{:.1}", d.as_secs_f64() * 1000.0)
}

impl PulsePattern {
    pub fn worst_error(&self) -> Duration {
        self.pulses
            .iter()
            .map(|p| p.held.abs_diff(p.wanted))
            .max()
            .unwrap_or_default()
    }

    pub fn slowest_call(&self) -> Duration {
        self.pulses
            .iter()
            .map(|p| p.call)
            .max()
            .unwrap_or_default()
    }

    pub fn wanted_total(&self) -> Duration {
        self.pulses.iter().map(|p| p.wanted).sum()
    }

    pub fn summary(&self) -> String {
        format!(
            "{}: {} edges, {} ms wanted, {} ms taken, worst level off by {} ms, slowest break call {} ms (host side)",
            self.name,
            self.pulses.len(),
            ms(self.wanted_total()),
            ms(self.total),
            ms(self.worst_error()),
            ms(self.slowest_call())
        )
    }

    pub fn rows(&self) -> Vec<String> {
        self.pulses
            .iter()
            .map(|p| {
                format!(
                    "{} wanted {} ms held {} ms (break call {} ms, started {} ms late)",
                    if p.low { "low " } else { "high" },
                    ms(p.wanted),
                    ms(p.held),
                    ms(p.call),
                    ms(p.late)
                )
            })
            .collect()
    }
}

pub fn five_baud_segments(address: u8, bit: Duration) -> Vec<(bool, Duration)> {
    let mut levels = vec![true];
    levels.extend((0..8).map(|i| address & (1 << i) == 0));
    levels.push(false);
    let mut out: Vec<(bool, Duration)> = Vec::new();
    for low in levels {
        match out.last_mut() {
            Some((l, d)) if *l == low => *d += bit,
            _ => out.push((low, bit)),
        }
    }
    out
}

pub fn sleep_until(due: Instant) {
    loop {
        let now = Instant::now();
        if now >= due {
            return;
        }
        let left = due - now;
        if left > Duration::from_millis(2) {
            thread::sleep(left - Duration::from_millis(1));
        } else {
            std::hint::spin_loop();
        }
    }
}
