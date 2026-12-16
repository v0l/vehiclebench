use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "settings.toml";
pub const SETTINGS_ENV: &str = "VEHICLEBENCH_SETTINGS";
pub const LEVEL_KEY: &str = "log.level";
pub const MAX_BYTES_KEY: &str = "log.max_bytes";
pub const MAX_FILES_KEY: &str = "log.max_files";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Setting {
    Off,
    Error,
    Warn,
    Info,
    Debug,
}

impl Setting {
    pub fn name(self) -> &'static str {
        match self {
            Setting::Off => "off",
            Setting::Error => "error",
            Setting::Warn => "warn",
            Setting::Info => "info",
            Setting::Debug => "debug",
        }
    }
}

pub fn parse_level(text: &str) -> Option<Setting> {
    match text.trim().to_ascii_lowercase().as_str() {
        "off" | "0" => Some(Setting::Off),
        "error" | "err" => Some(Setting::Error),
        "warn" | "warning" => Some(Setting::Warn),
        "info" | "information" => Some(Setting::Info),
        "debug" | "trace" => Some(Setting::Debug),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct File {
    pub path: PathBuf,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct LogSettings {
    pub level: Setting,
    pub max_bytes: u64,
    pub max_files: u64,
    pub path: PathBuf,
}

impl Default for LogSettings {
    fn default() -> Self {
        LogSettings {
            level: Setting::Info,
            max_bytes: crate::rotate::DEFAULT_MAX_BYTES,
            max_files: crate::rotate::DEFAULT_MAX_FILES,
            path: crate::data_dir().join(crate::LOG_FILE),
        }
    }
}

impl File {
    pub fn new(path: PathBuf) -> Self {
        File { path }
    }

    pub fn in_dir(dir: &Path) -> Self {
        File {
            path: dir.join(FILE_NAME),
        }
    }

    pub fn from_env() -> Option<Self> {
        std::env::var_os(SETTINGS_ENV).map(|p| File::new(PathBuf::from(p)))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    pub fn read(&self) -> LogSettings {
        let text = fs::read_to_string(&self.path).unwrap_or_default();
        let defaults = LogSettings::default();
        let Some(parsed) = toml::from_str::<Raw>(&text).ok() else {
            return defaults;
        };
        LogSettings {
            level: parsed
                .log
                .as_ref()
                .and_then(|l| l.level.as_deref())
                .and_then(parse_level)
                .unwrap_or(defaults.level),
            max_bytes: parsed
                .log
                .as_ref()
                .and_then(|l| l.max_bytes)
                .filter(|b| *b > 0)
                .unwrap_or(defaults.max_bytes),
            max_files: parsed
                .log
                .as_ref()
                .and_then(|l| l.max_files)
                .filter(|n| *n > 0)
                .unwrap_or(defaults.max_files),
            path: defaults.path,
        }
    }

    pub fn keep(&self, settings: &LogSettings) -> std::io::Result<()> {
        let raw = Raw {
            log: Some(RawLog {
                level: Some(settings.level.name().to_string()),
                max_bytes: Some(settings.max_bytes),
                max_files: Some(settings.max_files),
            }),
        };
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("toml.new");
        fs::write(&tmp, toml::to_string(&raw).map_err(std::io::Error::other)?)?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct Raw {
    #[serde(default)]
    log: Option<RawLog>,
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct RawLog {
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    max_bytes: Option<u64>,
    #[serde(default)]
    max_files: Option<u64>,
}