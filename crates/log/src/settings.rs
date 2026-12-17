use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "settings.toml";
pub const SETTINGS_ENV: &str = "VEHICLEBENCH_SETTINGS";
pub const LEVEL_KEY: &str = "log.level";
pub const MAX_BYTES_KEY: &str = "log.max_bytes";
pub const MAX_FILES_KEY: &str = "log.max_files";
pub const SCHEMA_KEY: &str = "schema";
pub const SCHEMA: u32 = 1;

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(i64),
    Flag(bool),
    Text(String),
}

impl Value {
    pub fn text(&self) -> String {
        match self {
            Value::Number(n) => n.to_string(),
            Value::Flag(b) => b.to_string(),
            Value::Text(t) => t.clone(),
        }
    }

    fn as_number(&self) -> Option<i64> {
        match self {
            Value::Number(n) => Some(*n),
            Value::Text(t) => t.parse().ok(),
            Value::Flag(_) => None,
        }
    }
}

impl std::str::FromStr for Value {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "true" | "yes" | "on" => Ok(Value::Flag(true)),
            "false" | "no" | "off" => Ok(Value::Flag(false)),
            other => match other.parse::<i64>() {
                Ok(n) => Ok(Value::Number(n)),
                Err(_) => Ok(Value::Text(other.to_string())),
            },
        }
    }
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct Raw {
    #[serde(default)]
    schema: Option<u32>,
    #[serde(default)]
    log: Option<RawLog>,
    #[serde(default)]
    target: Option<BTreeMap<String, Value>>,
    #[serde(default)]
    timing: Option<BTreeMap<String, Value>>,
    #[serde(default)]
    live: Option<Vec<Value>>,
    #[serde(default)]
    scrub: Option<Value>,
    #[serde(default)]
    alert_sounds: Option<Value>,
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

fn flatten(raw: Raw) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    if let Some(schema) = raw.schema {
        out.insert(SCHEMA_KEY.to_string(), Value::Number(schema as i64));
    }
    if let Some(log) = raw.log {
        if let Some(level) = log.level {
            out.insert(LEVEL_KEY.to_string(), Value::Text(level));
        }
        if let Some(bytes) = log.max_bytes {
            out.insert(MAX_BYTES_KEY.to_string(), Value::Number(bytes as i64));
        }
        if let Some(files) = log.max_files {
            out.insert(MAX_FILES_KEY.to_string(), Value::Number(files as i64));
        }
    }
    for (section, table) in [
        ("target", raw.target),
        ("timing", raw.timing),
    ] {
        for (k, v) in table.unwrap_or_default() {
            out.insert(format!("{section}.{k}"), v);
        }
    }
    if let Some(live) = raw.live {
        out.insert(
            "live".to_string(),
            Value::Text(
                live.iter()
                    .map(Value::text)
                    .collect::<Vec<_>>()
                    .join(","),
            ),
        );
    }
    if let Some(scrub) = raw.scrub {
        out.insert("scrub".to_string(), scrub);
    }
    if let Some(alerts) = raw.alert_sounds {
        out.insert("alert_sounds".to_string(), alerts);
    }
    out
}

fn unflatten(values: &BTreeMap<String, Value>) -> Raw {
    let mut raw = Raw::default();
    let mut log = RawLog::default();
    let mut target = BTreeMap::new();
    let mut timing = BTreeMap::new();
    let mut live: Vec<Value> = Vec::new();
    for (key, value) in values {
        match (key.as_str(), value) {
            (SCHEMA_KEY, Value::Number(n)) => raw.schema = Some(*n as u32),
            (LEVEL_KEY, Value::Text(t)) => log.level = Some(t.clone()),
            (MAX_BYTES_KEY, Value::Number(n)) => log.max_bytes = Some(*n as u64),
            (MAX_FILES_KEY, Value::Number(n)) => log.max_files = Some(*n as u64),
            (k, v) if k.starts_with("target.") => {
                target.insert(k["target.".len()..].to_string(), v.clone());
            }
            (k, v) if k.starts_with("timing.") => {
                timing.insert(k["timing.".len()..].to_string(), v.clone());
            }
            ("live", Value::Text(t)) => {
                live = t
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(|s| Value::Text(s.to_string()))
                    .collect()
            }
            ("scrub", v) => raw.scrub = Some(v.clone()),
            ("alert_sounds", v) => raw.alert_sounds = Some(v.clone()),
            _ => {}
        }
    }
    if !target.is_empty() {
        raw.target = Some(target);
    }
    if !timing.is_empty() {
        raw.timing = Some(timing);
    }
    if !live.is_empty() {
        raw.live = Some(live);
    }
    if log.level.is_some() || log.max_bytes.is_some() || log.max_files.is_some() {
        raw.log = Some(log);
    }
    raw
}

#[derive(Clone, Debug)]
pub struct File {
    path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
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
            max_bytes: crate::default_max_bytes(),
            max_files: crate::MAX_FILES,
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
        let defaults = LogSettings::default();
        let Some(store) = self.read_store() else {
            return defaults;
        };
        let mut settings = defaults;
        if let Some(level) = store.get(LEVEL_KEY).map(Value::text)
            && let Some(level) = parse_level(&level)
        {
            settings.level = level;
        }
        if let Some(bytes) = store.get(MAX_BYTES_KEY).and_then(Value::as_number)
            && bytes > 0
        {
            settings.max_bytes = bytes as u64;
        }
        if let Some(files) = store.get(MAX_FILES_KEY).and_then(Value::as_number)
            && files > 0
        {
            settings.max_files = files as u64;
        }
        settings
    }

    fn read_store(&self) -> Option<Store> {
        let mut store = Store::at(self.path.clone());
        store.load();
        Some(store)
    }

    pub fn keep(&self, settings: &LogSettings) -> std::io::Result<()> {
        let mut store = Store::at(self.path.clone());
        store.set(LEVEL_KEY, Value::Text(settings.level.name().to_string()));
        store.set(MAX_BYTES_KEY, Value::Number(settings.max_bytes as i64));
        store.set(MAX_FILES_KEY, Value::Number(settings.max_files as i64));
        store.migrate();
        store.keep()
    }
}

pub struct Store {
    path: PathBuf,
    values: BTreeMap<String, Value>,
    version: u32,
}

impl Store {
    pub fn in_dir(dir: &Path) -> Self {
        Store::at(dir.join(FILE_NAME))
    }

    pub fn at(path: PathBuf) -> Self {
        Store {
            path,
            values: BTreeMap::new(),
            version: 0,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn load(&mut self) {
        let text = fs::read_to_string(&self.path).unwrap_or_default();
        self.values = toml::from_str::<Raw>(&text)
            .map(flatten)
            .unwrap_or_default();
        self.version = self
            .values
            .get(SCHEMA_KEY)
            .and_then(Value::as_number)
            .map(|n| n as u32)
            .unwrap_or(0);
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.values.insert(key.to_string(), value);
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.values.remove(key)
    }

    pub fn list(&self) -> BTreeMap<String, Value> {
        self.values.clone()
    }

    pub fn keep(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut values = self.values.clone();
        values.insert(SCHEMA_KEY.to_string(), Value::Number(self.version.max(SCHEMA) as i64));
        let tmp = self.path.with_extension("toml.new");
        fs::write(
            &tmp,
            toml::to_string(&unflatten(&values)).map_err(std::io::Error::other)?,
        )?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn seed_from(&mut self, seed: &Path) -> std::io::Result<usize> {
        let text = fs::read_to_string(seed)
            .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", seed.display())))?;
        let parsed: Raw = toml::from_str(&text).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{}: {e}", seed.display()),
            )
        })?;
        let incoming = flatten(parsed);
        let mut added = 0;
        for (k, v) in incoming {
            if let std::collections::btree_map::Entry::Vacant(e) = self.values.entry(k) {
                e.insert(v);
                added += 1;
            }
        }
        Ok(added)
    }

    pub fn migrate(&mut self) -> bool {
        if self.version < SCHEMA {
            self.version = SCHEMA;
            true
        } else {
            false
        }
    }
}