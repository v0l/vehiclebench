use std::time::Duration;

#[derive(Clone, Debug)]
pub struct StnInfo {
    pub firmware: String,
    pub device: String,
    pub maker: String,
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub name: &'static str,
    pub banner: Option<String>,
    pub device_description: Option<String>,
    pub stn: Option<StnInfo>,
    pub v21_commands: bool,
    pub drops_consecutive_frames: bool,
    pub answers_everything_with: Option<String>,
    pub voltage: String,
    pub reset_delay: Duration,
    pub reply_delay: Duration,
    pub search_delay: Duration,
}

pub const PROFILE_NAMES: &[&str] = &["genuine", "clone", "clone-v15", "stn", "slow", "unknown"];

impl Profile {
    pub fn genuine() -> Self {
        Profile {
            name: "genuine",
            banner: Some("ELM327 v2.1".into()),
            device_description: Some("OBDII to RS232 Interpreter".into()),
            stn: None,
            v21_commands: true,
            drops_consecutive_frames: false,
            answers_everything_with: None,
            voltage: "12.6V".into(),
            reset_delay: Duration::ZERO,
            reply_delay: Duration::ZERO,
            search_delay: Duration::ZERO,
        }
    }

    pub fn clone_v21() -> Self {
        Profile {
            name: "clone",
            device_description: None,
            v21_commands: false,
            drops_consecutive_frames: true,
            voltage: "12.0V".into(),
            ..Self::genuine()
        }
    }

    pub fn clone_v15() -> Self {
        Profile {
            name: "clone-v15",
            banner: Some("ELM327 v1.5".into()),
            v21_commands: false,
            ..Self::genuine()
        }
    }

    pub fn stn() -> Self {
        Profile {
            name: "stn",
            banner: Some("ELM327 v1.4b".into()),
            device_description: Some("OBDLink MX+".into()),
            stn: Some(StnInfo {
                firmware: "STN2232 v5.10.3".into(),
                device: "OBDLink MX+ r3.2.1".into(),
                maker: "OBD Solutions LLC".into(),
            }),
            v21_commands: false,
            ..Self::genuine()
        }
    }

    pub fn slow() -> Self {
        Profile {
            name: "slow",
            reset_delay: Duration::from_millis(150),
            reply_delay: Duration::from_millis(300),
            search_delay: Duration::from_millis(300),
            ..Self::genuine()
        }
    }

    pub fn unknown() -> Self {
        Profile {
            name: "unknown",
            banner: None,
            device_description: None,
            answers_everything_with: Some("ERROR".into()),
            ..Self::genuine()
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "genuine" => Self::genuine(),
            "clone" => Self::clone_v21(),
            "clone-v15" => Self::clone_v15(),
            "stn" => Self::stn(),
            "slow" => Self::slow(),
            "unknown" => Self::unknown(),
            _ => return None,
        })
    }
}
