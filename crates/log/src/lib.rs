pub mod settings;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use flexi_logger::{Cleanup, Criterion, Duplicate, FileSpec, Logger, Naming, WriteMode};

pub use settings::{File, LogSettings, Setting, Store, Value, parse_level};

pub const MEASURED_SESSION_BYTES: u64 = 327_680;

pub const MAX_FILES: u64 = 5;

pub fn default_max_bytes() -> u64 {
    MEASURED_SESSION_BYTES * MAX_FILES
}

pub const LOG_FILE: &str = "vehiclebench.log";
pub const VERSION_FILE: &str = "version.toml";

pub const LOG_LEVEL_ENV: &str = "VEHICLEBENCH_LOG";
pub const LOG_DIR_ENV: &str = "VEHICLEBENCH_LOG_DIR";

static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
static READY: OnceLock<()> = OnceLock::new();

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(LOG_DIR_ENV) {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os(if cfg!(windows) { "APPDATA" } else { "HOME" })
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("vehiclebench")
}

pub fn log_path() -> PathBuf {
    PATH.lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| data_dir().join(LOG_FILE))
}

pub fn start() {
    start_with(None, true);
}

pub fn start_with(store: Option<&File>, console: bool) {
    if READY.set(()).is_err() {
        return;
    }
    let settings = store.map(File::read).unwrap_or_default();
    let path = settings.path.clone();
    *PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
    let level = env_level().unwrap_or(settings.level);
    let builder = Logger::try_with_str(level.name())
        .expect("the level name is one this crate writes")
        .log_to_file(
            FileSpec::default()
                .directory(dir_of(&path))
                .basename(stem_of(&path))
                .suppress_timestamp(),
        )
        .rotate(
            Criterion::Size(settings.max_bytes),
            Naming::Timestamps,
            Cleanup::KeepLogFiles(settings.max_files as usize),
        )
        .append()
        .write_mode(WriteMode::Direct)
        .format_for_files(|w, now, record| {
            writeln!(
                w,
                "{} {} [{}] {}",
                now.format("%Y-%m-%d %H:%M:%S%.3f"),
                record.level(),
                short_target(record.target()),
                record.args()
            )
        });
    let builder = if console {
        builder.duplicate_to_stdout(Duplicate::Warn)
    } else {
        builder
    };
    if builder.start().is_err() {
        eprintln!(
            "warning: the log in {} could not be opened, this run is not logged",
            path.display()
        );
    }
    record_version();
    install_crash_hook();
    write_startup(&settings);
}

fn dir_of(path: &Path) -> PathBuf {
    path.parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(std::env::temp_dir)
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "vehiclebench".to_string())
}

fn short_target(target: &str) -> &str {
    target.rsplit_once(':').map_or(target, |(_, m)| m)
}

fn env_level() -> Option<Setting> {
    let text = std::env::var(LOG_LEVEL_ENV).ok()?;
    parse_level(&text)
}

fn write_startup(settings: &LogSettings) {
    log::info!(
        "vehiclebench {}, {} {}, log {}, level {}, rotation {} bytes over {} files",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        log_path().display(),
        settings.level.name(),
        settings.max_bytes,
        settings.max_files
    );
}

fn record_version() {
    let revision = std::env::var("VEHICLEBENCH_REVISION").unwrap_or_default();
    let text = format!(
        "version = \"{}\"\nrevision = \"{revision}\"\n",
        env!("CARGO_PKG_VERSION")
    );
    let path = data_dir().join(VERSION_FILE);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

fn install_crash_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let where_it = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "no location".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture();
        log::error!("panicked at {where_it}: {info}");
        log::error!("backtrace:\n{backtrace}");
        previous(info);
    }));
}

pub fn tail(lines: usize) -> std::io::Result<Vec<String>> {
    let mut kept: Vec<String> = Vec::new();
    for file in log_files() {
        let file_lines = tail_in(&file, lines)?;
        kept.extend(file_lines);
        if kept.len() > lines {
            let drop = kept.len() - lines;
            kept.drain(..drop);
        }
    }
    Ok(kept)
}

pub fn tail_in(path: &Path, lines: usize) -> std::io::Result<Vec<String>> {
    let file = std::fs::File::open(path)?;
    let mut reader = std::io::BufReader::new(file);
    let mut kept: Vec<String> = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if std::io::BufRead::read_line(&mut reader, &mut line)? == 0 {
            break;
        }
        kept.push(line.trim_end().to_string());
        if kept.len() > lines {
            kept.remove(0);
        }
    }
    Ok(kept)
}

pub fn export_to(dest: &Path) -> std::io::Result<u64> {
    export_from(&log_path(), dest)
}

pub fn export_from(source: &Path, dest: &Path) -> std::io::Result<u64> {
    let bytes = std::fs::read(source)?;
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(dest, &bytes)?;
    Ok(bytes.len() as u64)
}

pub fn log_files() -> Vec<PathBuf> {
    log_files_in(&log_path())
}

pub fn log_files_in(log: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let current = log.to_path_buf();
    let dir = current
        .parent()
        .map_or_else(std::env::temp_dir, |p| p.to_path_buf());
    let stem = current
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "vehiclebench".to_string());
    if current.is_file() {
        out.push(current);
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().map(|n| n.to_string_lossy().to_string());
            let rotated = name.is_some_and(|n| n.starts_with(&format!("{stem}_r")));
            if path.is_file() && rotated {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

pub fn export_dir_to(dest: &Path) -> std::io::Result<u64> {
    std::fs::create_dir_all(dest)?;
    let mut total = 0u64;
    for file in log_files() {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| LOG_FILE.to_string());
        let bytes = std::fs::read(&file)?;
        total += bytes.len() as u64;
        std::fs::write(dest.join(name), &bytes)?;
    }
    Ok(total)
}