use isotp::CanId;
use serde::Deserialize;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProfileError {
    #[error("logging profile does not parse: {0}")]
    Parse(String),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    #[default]
    Elm,
    Can,
    J2534,
}

impl Link {
    pub fn name(self) -> &'static str {
        match self {
            Link::Elm => "ELM327",
            Link::Can => "CAN",
            Link::J2534 => "J2534",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Rpm,
    Load,
    Throttle,
    Boost,
    Lambda,
    LambdaTarget,
    Ignition,
    Knock,
    Iat,
    Coolant,
    FuelPressure,
    InjectorDuty,
    #[default]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Pid(u8),
    Did {
        id: u16,
        bytes: usize,
        scale: f64,
        offset: f64,
        signed: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub name: String,
    pub role: Role,
    pub source: Source,
    pub unit: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Above,
    Below,
    Drop,
}

impl Limit {
    pub fn word(self) -> &'static str {
        match self {
            Limit::Above => "above",
            Limit::Below => "below",
            Limit::Drop => "drop of",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Threshold {
    pub channel: String,
    pub limit: Limit,
    pub value: f64,
    pub window_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PullRules {
    pub throttle_min: f64,
    pub min_ms: u64,
    pub rpm_rise: f64,
}

impl Default for PullRules {
    fn default() -> Self {
        PullRules {
            throttle_min: 90.0,
            min_ms: 1000,
            rpm_rise: 1000.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub rate_ms: u64,
    pub link: Link,
    pub request: Option<CanId>,
    pub response: Option<CanId>,
    pub channels: Vec<Channel>,
    pub thresholds: Vec<Threshold>,
    pub pulls: PullRules,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    profile: Head,
    #[serde(default, rename = "channel")]
    channels: Vec<RawChannel>,
    #[serde(default, rename = "threshold")]
    thresholds: Vec<RawThreshold>,
    #[serde(default)]
    pulls: PullRules,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    name: String,
    rate_ms: u64,
    #[serde(default)]
    link: Link,
    request: Option<String>,
    response: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawChannel {
    name: String,
    #[serde(default)]
    role: Role,
    pid: Option<u8>,
    did: Option<String>,
    #[serde(default = "two")]
    bytes: usize,
    #[serde(default = "one")]
    scale: f64,
    #[serde(default)]
    offset: f64,
    #[serde(default)]
    signed: bool,
    unit: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawThreshold {
    channel: String,
    above: Option<f64>,
    below: Option<f64>,
    drop: Option<f64>,
    #[serde(default = "window")]
    window_ms: u64,
}

fn one() -> f64 {
    1.0
}

fn two() -> usize {
    2
}

fn window() -> u64 {
    1000
}

pub const MIN_RATE_MS: u64 = 20;

fn invalid<T>(text: String) -> Result<T, ProfileError> {
    Err(ProfileError::Invalid(text))
}

impl Threshold {
    fn from_raw(r: RawThreshold) -> Result<Threshold, ProfileError> {
        let set = [r.above, r.below, r.drop];
        if set.iter().flatten().count() != 1 {
            return invalid(format!(
                "threshold on {:?} needs exactly one of above, below or drop",
                r.channel
            ));
        }
        let (limit, value) = match (r.above, r.below, r.drop) {
            (Some(v), _, _) => (Limit::Above, v),
            (_, Some(v), _) => (Limit::Below, v),
            (_, _, Some(v)) => (Limit::Drop, v),
            _ => unreachable!(),
        };
        if limit == Limit::Drop && (value <= 0.0 || r.window_ms == 0) {
            return invalid(format!(
                "threshold on {:?}: a drop needs an amount above 0 and a window above 0",
                r.channel
            ));
        }
        Ok(Threshold {
            channel: r.channel,
            limit,
            value,
            window_ms: r.window_ms,
        })
    }
}

impl Channel {
    fn from_raw(r: RawChannel) -> Result<Channel, ProfileError> {
        let name = r.name.clone();
        let (source, unit) = match (r.pid, &r.did) {
            (Some(pid), None) => {
                let info = obd::pid_info(pid).ok_or_else(|| {
                    ProfileError::Invalid(format!(
                        "channel {name:?}: PID {pid:02X} has no decoder in this build"
                    ))
                })?;
                (
                    Source::Pid(pid),
                    r.unit.unwrap_or_else(|| info.unit.to_string()),
                )
            }
            (None, Some(did)) => {
                let id =
                    u16::from_str_radix(did.trim().trim_start_matches("0x"), 16).map_err(|_| {
                        ProfileError::Invalid(format!("channel {name:?}: DID {did:?} is not hex"))
                    })?;
                if !(1..=4).contains(&r.bytes) {
                    return invalid(format!("channel {name:?}: bytes must be 1 to 4"));
                }
                (
                    Source::Did {
                        id,
                        bytes: r.bytes,
                        scale: r.scale,
                        offset: r.offset,
                        signed: r.signed,
                    },
                    r.unit.unwrap_or_default(),
                )
            }
            _ => {
                return invalid(format!("channel {name:?} needs exactly one of pid or did"));
            }
        };
        Ok(Channel {
            name: r.name,
            role: r.role,
            source,
            unit,
        })
    }
}

impl Profile {
    pub fn parse(text: &str) -> Result<Profile, ProfileError> {
        let file: File = toml::from_str(text).map_err(|e| ProfileError::Parse(e.to_string()))?;
        let id = |label: &str, v: &Option<String>| -> Result<Option<CanId>, ProfileError> {
            match v {
                None => Ok(None),
                Some(t) => CanId::parse(t)
                    .map(Some)
                    .ok_or_else(|| ProfileError::Invalid(format!("{label} {t:?} is not a CAN id"))),
            }
        };
        let request = id("request", &file.profile.request)?;
        let response = id("response", &file.profile.response)?;
        if file.profile.rate_ms < MIN_RATE_MS {
            return invalid(format!("rate_ms must be at least {MIN_RATE_MS}"));
        }
        if file.channels.is_empty() {
            return invalid("a logging profile needs at least one channel".into());
        }
        let channels = file
            .channels
            .into_iter()
            .map(Channel::from_raw)
            .collect::<Result<Vec<_>, _>>()?;
        for (i, c) in channels.iter().enumerate() {
            if c.name.trim().is_empty() || channels[..i].iter().any(|o| o.name == c.name) {
                return invalid(format!("channel name {:?} is empty or used twice", c.name));
            }
        }
        let uses_did = channels
            .iter()
            .any(|c| matches!(c.source, Source::Did { .. }));
        if uses_did && (request.is_none() || response.is_none()) {
            return invalid("DID channels need request and response ids in [profile]".into());
        }
        let thresholds = file
            .thresholds
            .into_iter()
            .map(Threshold::from_raw)
            .collect::<Result<Vec<_>, _>>()?;
        let p = Profile {
            name: file.profile.name,
            rate_ms: file.profile.rate_ms,
            link: file.profile.link,
            request,
            response,
            channels,
            thresholds,
            pulls: file.pulls,
        };
        for t in &p.thresholds {
            p.check_threshold(t)?;
        }
        Ok(p)
    }

    pub fn check_threshold(&self, t: &Threshold) -> Result<(), ProfileError> {
        if self.index_of(&t.channel).is_none() {
            return invalid(format!(
                "threshold names channel {:?}, which the profile does not log",
                t.channel
            ));
        }
        Ok(())
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.channels.iter().position(|c| c.name == name)
    }

    pub fn role_index(&self, role: Role) -> Option<usize> {
        self.channels.iter().position(|c| c.role == role)
    }

    pub fn pids(&self) -> Vec<(usize, u8)> {
        self.channels
            .iter()
            .enumerate()
            .filter_map(|(i, c)| match c.source {
                Source::Pid(p) => Some((i, p)),
                _ => None,
            })
            .collect()
    }
}

pub fn decode_did(source: &Source, data: &[u8]) -> Option<f64> {
    let Source::Did {
        bytes,
        scale,
        offset,
        signed,
        ..
    } = source
    else {
        return None;
    };
    if data.len() < *bytes {
        return None;
    }
    let raw = data[..*bytes]
        .iter()
        .fold(0u64, |a, b| a << 8 | u64::from(*b));
    let value = if *signed {
        let shift = 64 - 8 * *bytes as u32;
        ((raw << shift) as i64 >> shift) as f64
    } else {
        raw as f64
    };
    Some(value * scale + offset)
}

pub struct Shipped {
    pub name: &'static str,
    pub file: &'static str,
    pub text: &'static str,
}

pub const SHIPPED: &[Shipped] = &[
    Shipped {
        name: "generic-obd",
        file: "data/logging/generic-obd.toml",
        text: include_str!("../../../data/logging/generic-obd.toml"),
    },
    Shipped {
        name: "sim-pull",
        file: "data/logging/sim-pull.toml",
        text: include_str!("../../../data/logging/sim-pull.toml"),
    },
];

pub fn shipped(name: &str) -> Option<Profile> {
    let s = SHIPPED.iter().find(|s| s.name == name)?;
    Profile::parse(s.text).ok()
}
