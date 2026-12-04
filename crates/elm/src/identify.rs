use std::fmt;

pub const GENUINE_VERSIONS: &[&str] = &[
    "1.0", "1.0a", "1.1", "1.2", "1.2a", "1.3", "1.3a", "1.4", "1.4b", "2.0", "2.1", "2.3",
];

pub const DEVICE_DESCRIPTION_GENUINE: &str = "OBDII to RS232 Interpreter";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckResult {
    Pass,
    Fail,
    Info,
}

impl fmt::Display for CheckResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CheckResult::Pass => "pass",
            CheckResult::Fail => "FAIL",
            CheckResult::Info => "info",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: &'static str,
    pub result: CheckResult,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chip {
    Elm {
        version: String,
    },
    Stn {
        firmware: String,
        device: Option<String>,
    },
    PassThru {
        device: String,
        firmware: String,
        api: String,
    },
    Vci {
        device: String,
        firmware: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Stn,
    LooksGenuine,
    LikelyClone { reasons: Vec<String> },
    PassThru,
    Vci,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterReport {
    pub chip: Chip,
    pub id_string: String,
    pub description: Option<String>,
    pub maker: Option<String>,
    pub voltage: Option<String>,
    pub checks: Vec<Check>,
}

impl AdapterReport {
    pub fn verdict(&self) -> Verdict {
        if matches!(self.chip, Chip::Stn { .. }) {
            return Verdict::Stn;
        }
        if matches!(self.chip, Chip::PassThru { .. }) {
            return Verdict::PassThru;
        }
        if matches!(self.chip, Chip::Vci { .. }) {
            return Verdict::Vci;
        }
        let reasons: Vec<String> = self
            .checks
            .iter()
            .filter(|c| c.result == CheckResult::Fail)
            .map(|c| format!("{}: {}", c.name, c.detail))
            .collect();
        if reasons.is_empty() {
            Verdict::LooksGenuine
        } else {
            Verdict::LikelyClone { reasons }
        }
    }

    pub fn is_suspect(&self) -> bool {
        matches!(self.verdict(), Verdict::LikelyClone { .. })
    }

    pub fn title(&self) -> String {
        match &self.chip {
            Chip::Elm { version } => format!("ELM327 v{version}"),
            Chip::Stn { firmware, device } => match device {
                Some(d) => format!("{d} ({firmware})"),
                None => firmware.clone(),
            },
            Chip::PassThru { device, .. } => format!("J2534 {device}"),
            Chip::Vci { device, .. } => device.clone(),
        }
    }

    pub fn verdict_message(&self) -> String {
        match self.verdict() {
            Verdict::Stn => "STN chip (OBDLink family): ELM327 command set plus ST commands".into(),
            Verdict::PassThru => {
                "a J2534 pass-thru device: no ELM327 commands, no clone checks".into()
            }
            Verdict::Vci => {
                "a vehicle interface with its own frame protocol: no ELM327 commands, no clone checks"
                    .into()
            }
            Verdict::LooksGenuine => {
                "no clone sign found (these checks cannot prove a chip genuine)".into()
            }
            Verdict::LikelyClone { reasons } => format!(
                "this adapter is likely a clone ({}). vehiclebench keeps going with longer timeouts; \
                 long multi-frame answers may be incomplete",
                reasons.join("; ")
            ),
        }
    }
}

pub fn parse_elm_version(text: &str) -> Option<String> {
    let upper = text.to_ascii_uppercase();
    let at = upper.find("ELM327")?;
    let rest = &text[at + 6..];
    let v = rest.trim_start().strip_prefix(['v', 'V'])?;
    let version: String = v
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
        .collect();
    (!version.is_empty()).then_some(version)
}

pub fn version_number(version: &str) -> Option<(u32, u32)> {
    let (major, minor) = version.split_once('.')?;
    let minor: String = minor.chars().take_while(|c| c.is_ascii_digit()).collect();
    Some((major.parse().ok()?, minor.parse().ok()?))
}

pub fn check_version(version: &str) -> Check {
    let genuine = GENUINE_VERSIONS
        .iter()
        .any(|v| v.eq_ignore_ascii_case(version));
    if genuine {
        Check {
            name: "version string",
            result: CheckResult::Pass,
            detail: format!("v{version} is an Elm Electronics release"),
        }
    } else {
        Check {
            name: "version string",
            result: CheckResult::Fail,
            detail: format!(
                "v{version} was never released by Elm Electronics (releases: {})",
                GENUINE_VERSIONS.join(", ")
            ),
        }
    }
}
