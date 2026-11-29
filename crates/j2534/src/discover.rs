use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::J2534Error;

pub const SIM_NAME: &str = "sim";
#[cfg(windows)]
pub const SIM_FILE: &str = "j2534_sim.dll";
#[cfg(target_os = "macos")]
pub const SIM_FILE: &str = "libj2534_sim.dylib";
#[cfg(not(any(windows, target_os = "macos")))]
pub const SIM_FILE: &str = "libj2534_sim.so";
pub const DIRS_ENV: &str = "VEHICLEBENCH_J2534_DIRS";
pub const SIM_ENV: &str = "VEHICLEBENCH_J2534_SIM_LIBRARY";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceEntry {
    pub name: String,
    pub vendor: String,
    pub library: PathBuf,
    pub protocols: Vec<String>,
    pub source: String,
    pub problem: Option<String>,
}

impl DeviceEntry {
    pub fn label(&self) -> String {
        if self.vendor.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.vendor)
        }
    }

    pub fn from_library(path: &Path) -> Self {
        DeviceEntry {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string()),
            vendor: String::new(),
            library: path.to_path_buf(),
            protocols: Vec::new(),
            source: "given as a path".into(),
            problem: (!path.exists()).then(|| "the library file does not exist".into()),
        }
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn expand(text: &str) -> PathBuf {
    match (text.strip_prefix("~/"), home()) {
        (Some(rest), Some(h)) => h.join(rest),
        _ => PathBuf::from(text),
    }
}

const JSON_PROTOCOLS: &[&str] = &[
    "CAN",
    "ISO15765",
    "ISO14230",
    "ISO9141",
    "J1850PWM",
    "J1850VPW",
    "SCI_A_ENGINE",
    "SCI_A_TRANS",
    "SCI_B_ENGINE",
    "SCI_B_TRANS",
];

pub fn parse_json(text: &str, source: &Path) -> Result<DeviceEntry, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let field = |key: &str| v.get(key).and_then(|x| x.as_str()).map(str::to_string);
    let library = field("FUNCTION_LIB").ok_or("no FUNCTION_LIB")?;
    let name = field("NAME").ok_or("no NAME")?;
    let vendor = field("VENDOR").unwrap_or_default();
    let protocols = JSON_PROTOCOLS
        .iter()
        .filter(|p| match v.get(**p) {
            Some(serde_json::Value::Bool(b)) => *b,
            Some(serde_json::Value::Number(n)) => n.as_u64().is_some_and(|n| n != 0),
            Some(serde_json::Value::String(s)) => s == "true" || s == "1",
            _ => false,
        })
        .map(|p| p.to_string())
        .collect();
    let library = expand(&library);
    Ok(DeviceEntry {
        problem: (!library.exists()).then(|| format!("{} does not exist", library.display())),
        name,
        vendor,
        library,
        protocols,
        source: source.display().to_string(),
    })
}

#[derive(Deserialize)]
struct TomlDevice {
    name: String,
    #[serde(default)]
    vendor: String,
    library: String,
    #[serde(default)]
    protocols: Vec<String>,
}

pub fn library_dirs(api: &str) -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from(format!("/usr/lib/passthru/{api}")),
        PathBuf::from(format!("/usr/local/lib/passthru/{api}")),
    ];
    if let Some(p) = std::env::var_os("PASSTHRU_LIBRARY_PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    dirs
}

pub fn parse_toml(text: &str, source: &Path, api: &str) -> Result<DeviceEntry, String> {
    let d: TomlDevice = toml::from_str(text).map_err(|e| e.to_string())?;
    let given = PathBuf::from(&d.library);
    let library = if given.is_absolute() {
        given
    } else {
        library_dirs(api)
            .into_iter()
            .map(|dir| dir.join(&d.library))
            .find(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from(&d.library))
    };
    Ok(DeviceEntry {
        problem: (!library.exists()).then(|| {
            format!(
                "{} is not in /usr/lib/passthru/{api}, /usr/local/lib/passthru/{api} or $PASSTHRU_LIBRARY_PATH",
                d.library
            )
        }),
        name: d.name,
        vendor: d.vendor,
        library,
        protocols: d.protocols,
        source: source.display().to_string(),
    })
}

fn files(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = read
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == ext))
        .collect();
    out.sort();
    out
}

fn broken(path: &Path, reason: String) -> DeviceEntry {
    DeviceEntry {
        name: path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        vendor: String::new(),
        library: PathBuf::new(),
        protocols: Vec::new(),
        source: path.display().to_string(),
        problem: Some(format!("could not read the file: {reason}")),
    }
}

fn env_with_fallback(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name).or_else(|| {
        name.strip_prefix("VEHICLEBENCH_")
            .and_then(|rest| std::env::var_os(format!("DIAGBENCH_{rest}")))
    })
}

pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(p) = env_with_fallback(DIRS_ENV) {
        dirs.extend(std::env::split_paths(&p));
    }
    if let Some(h) = home() {
        dirs.push(h.join(".passthru"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("vehiclebench").join("passthru"));
    }
    dirs.push(PathBuf::from("/usr/share/passthru"));
    dirs
}

pub fn discover_in(json_dirs: &[PathBuf], toml_root: Option<&Path>) -> Vec<DeviceEntry> {
    let mut out = Vec::new();
    for dir in json_dirs {
        for f in files(dir, "json") {
            let entry = std::fs::read_to_string(&f)
                .map_err(|e| e.to_string())
                .and_then(|t| parse_json(&t, &f));
            out.push(entry.unwrap_or_else(|e| broken(&f, e)));
        }
        for f in files(dir, "toml") {
            let entry = std::fs::read_to_string(&f)
                .map_err(|e| e.to_string())
                .and_then(|t| parse_toml(&t, &f, "0404"));
            out.push(entry.unwrap_or_else(|e| broken(&f, e)));
        }
    }
    if let Some(root) = toml_root {
        for api in ["0404", "0500"] {
            for f in files(&root.join(api).join("devices"), "toml") {
                let entry = std::fs::read_to_string(&f)
                    .map_err(|e| e.to_string())
                    .and_then(|t| parse_toml(&t, &f, api));
                out.push(entry.unwrap_or_else(|e| broken(&f, e)));
            }
        }
    }
    out
}

pub fn simulator_library() -> Option<PathBuf> {
    if let Some(p) = env_with_fallback(SIM_ENV) {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    dir.ancestors().take(6).find_map(|d| {
        [d.join(SIM_FILE), d.join("deps").join(SIM_FILE)]
            .into_iter()
            .find(|p| p.exists())
            .or_else(|| in_build_layout(d))
            .or_else(|| in_build_layout(&d.join("build")))
    })
}

fn in_build_layout(root: &Path) -> Option<PathBuf> {
    let read = std::fs::read_dir(root.join("j2534-sim")).ok()?;
    read.filter_map(|e| e.ok())
        .map(|e| e.path().join("out").join(SIM_FILE))
        .find(|p| p.exists())
}

pub fn simulator_entry() -> Option<DeviceEntry> {
    let library = simulator_library()?;
    Some(DeviceEntry {
        name: SIM_NAME.into(),
        vendor: "vehiclebench simulator".into(),
        problem: (!library.exists()).then(|| format!("{} does not exist", library.display())),
        library,
        protocols: ["CAN", "ISO15765", "ISO9141", "ISO14230"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        source: "built with vehiclebench".into(),
    })
}

pub fn discover() -> Vec<DeviceEntry> {
    let mut out: Vec<DeviceEntry> = simulator_entry().into_iter().collect();
    out.extend(crate::registry::read_registry());
    out.extend(discover_in(
        &search_dirs(),
        Some(Path::new("/usr/share/passthru")),
    ));
    out
}

pub fn looks_like_path(spec: &str) -> bool {
    spec.contains('/') || spec.contains('\\') || spec.ends_with(".so") || spec.ends_with(".dll")
}

pub fn resolve_in(spec: &str, known: &[DeviceEntry]) -> Result<DeviceEntry, J2534Error> {
    let spec = spec.trim();
    if looks_like_path(spec) {
        let path = expand(spec);
        if !path.exists() {
            return Err(J2534Error::Missing {
                path,
                reason: "the file does not exist".into(),
            });
        }
        return Ok(DeviceEntry::from_library(&path));
    }
    let lower = spec.to_ascii_lowercase();
    let exact = known
        .iter()
        .find(|d| d.name.eq_ignore_ascii_case(spec))
        .or_else(|| {
            known.iter().find(|d| {
                d.name.to_ascii_lowercase().contains(&lower)
                    || d.vendor.to_ascii_lowercase().contains(&lower)
            })
        });
    match exact {
        Some(d) => match &d.problem {
            Some(p) if d.library.exists() => Err(J2534Error::Load {
                path: d.library.clone(),
                reason: format!("{} (listed in {})", p, d.source),
            }),
            Some(p) => Err(J2534Error::Missing {
                path: d.library.clone(),
                reason: format!("{} (listed in {})", p, d.source),
            }),
            None => Ok(d.clone()),
        },
        None if spec == SIM_NAME => Err(J2534Error::Missing {
            path: PathBuf::from(SIM_FILE),
            reason: format!(
                "the simulator library was not built beside this program; run `cargo build -p j2534-sim` or set {SIM_ENV}"
            ),
        }),
        None => Err(J2534Error::UnknownDevice {
            name: spec.to_string(),
            known: known.iter().map(|d| d.name.clone()).collect(),
        }),
    }
}

pub fn resolve(spec: &str) -> Result<DeviceEntry, J2534Error> {
    resolve_in(spec, &discover())
}

#[cfg(test)]
mod legacy_env_tests {
    use super::*;

    #[test]
    fn old_dirs_variable_is_read_when_new_is_unset() {
        unsafe {
            std::env::remove_var(DIRS_ENV);
            std::env::set_var("DIAGBENCH_J2534_DIRS", "/tmp/old-dirs");
        }
        assert_eq!(
            env_with_fallback(DIRS_ENV),
            Some(std::ffi::OsString::from("/tmp/old-dirs"))
        );
        unsafe { std::env::set_var(DIRS_ENV, "/tmp/new-dirs") };
        assert_eq!(
            env_with_fallback(DIRS_ENV),
            Some(std::ffi::OsString::from("/tmp/new-dirs"))
        );
        unsafe {
            std::env::remove_var(DIRS_ENV);
            std::env::remove_var("DIAGBENCH_J2534_DIRS");
        }
    }
}
