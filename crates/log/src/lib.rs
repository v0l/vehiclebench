mod rotate;
mod settings;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub use rotate::{DEFAULT_MAX_BYTES, DEFAULT_MAX_FILES};
pub use settings::{File, LogSettings, Setting, parse_level};

const LOG_FILE: &str = "vehiclebench.log";
pub const VERSION_FILE: &str = "version.toml";

pub const LOG_LEVEL_ENV: &str = "VEHICLEBENCH_LOG";
pub const LOG_DIR_ENV: &str = "VEHICLEBENCH_LOG_DIR";

const LEVELS: [log::LevelFilter; 5] = [
    log::LevelFilter::Off,
    log::LevelFilter::Error,
    log::LevelFilter::Warn,
    log::LevelFilter::Info,
    log::LevelFilter::Debug,
];

static LEVEL: Mutex<log::LevelFilter> = Mutex::new(log::LevelFilter::Info);
static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
static CONSOLE: AtomicU64 = AtomicU64::new(3);
static MAX_BYTES: AtomicU64 = AtomicU64::new(DEFAULT_MAX_BYTES);
static MAX_FILES: AtomicU64 = AtomicU64::new(DEFAULT_MAX_FILES);
static READY: OnceLock<()> = OnceLock::new();

pub fn set_max_bytes(bytes: u64) {
    MAX_BYTES.store(bytes, Ordering::Relaxed);
}

pub fn set_max_files(files: u64) {
    MAX_FILES.store(files, Ordering::Relaxed);
}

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
        .unwrap_or_else(default_log_path)
}

fn default_log_path() -> PathBuf {
    data_dir().join(LOG_FILE)
}

pub fn level() -> log::LevelFilter {
    *LEVEL.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn level_name() -> &'static str {
    match level() {
        log::LevelFilter::Off => "off",
        log::LevelFilter::Error => "error",
        log::LevelFilter::Warn => "warn",
        log::LevelFilter::Info => "info",
        _ => "debug",
    }
}

pub fn set_level(filter: log::LevelFilter) {
    *LEVEL.lock().unwrap_or_else(|e| e.into_inner()) = filter;
    log::set_max_level(filter);
}

fn from_setting(setting: Setting) -> log::LevelFilter {
    LEVELS[setting as usize]
}

fn env_level() -> Option<log::LevelFilter> {
    let text = std::env::var(LOG_LEVEL_ENV).ok()?;
    parse_level(&text).map(from_setting)
}

fn console_level() -> log::LevelFilter {
    match CONSOLE.load(Ordering::Relaxed) {
        0 => log::LevelFilter::Debug,
        1 => log::LevelFilter::Info,
        2 => log::LevelFilter::Warn,
        3 => log::LevelFilter::Error,
        _ => log::LevelFilter::Off,
    }
}

pub fn start() {
    start_with(None, true);
}

pub fn start_with(store: Option<&File>, console: bool) {
    if READY.set(()).is_err() {
        return;
    }
    CONSOLE.store(if console { 0 } else { 3 }, Ordering::Relaxed);
    let settings = store.map(File::read).unwrap_or_default();
    let filter = env_level()
        .or(store.map(|_| from_setting(settings.level)))
        .unwrap_or(log::LevelFilter::Info);
    set_level(filter);
    set_max_bytes(settings.max_bytes);
    set_max_files(settings.max_files);
    *PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(settings.path);
    log::set_logger(&Sink).ok();
    record_version();
    install_crash_hook();
    write_startup();
}

fn write_startup() {
    log::info!(
        "vehiclebench {}, {} {}, log {}, level {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        log_path().display(),
        level_name()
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
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(path, text);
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

struct Sink;

impl log::Log for Sink {
    fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
        meta.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let short = record
            .target()
            .rsplit_once(':')
            .map_or(record.target(), |(_, m)| m);
        let line = format!("{} {} [{short}] {}", stamp(), record.level(), record.args());
        if record.level() <= console_level() {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}");
        }
        append(&line);
    }

    fn flush(&self) {
        let _ = std::io::stdout().flush();
    }
}

fn stamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    let (year, month, day) = civil(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{:03}",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60,
        now.subsec_millis()
    )
}

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn append(line: &str) {
    let path = log_path();
    let max = MAX_BYTES.load(Ordering::Relaxed);
    let keep = MAX_FILES.load(Ordering::Relaxed);
    if fs::metadata(&path).is_ok_and(|m| m.len() >= max) {
        let _ = rotate::roll(&path, keep);
    }
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(file, "{line}");
    }
}

pub fn tail(lines: usize) -> std::io::Result<Vec<String>> {
    tail_in(&log_path(), lines)
}

pub fn tail_in(path: &Path, lines: usize) -> std::io::Result<Vec<String>> {
    let file = fs::File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut kept: Vec<String> = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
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
    let bytes = fs::read(source)?;
    copy_to(&bytes, dest)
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
    if current.is_file() {
        out.push(current);
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().map(|n| n.to_string_lossy().to_string());
            if path.is_file() && name.is_some_and(|n| n.starts_with(&format!("{LOG_FILE}."))) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

pub fn export_dir_to(dest: &Path) -> std::io::Result<u64> {
    fs::create_dir_all(dest)?;
    let mut total = 0u64;
    for file in log_files() {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| LOG_FILE.to_string());
        let bytes = fs::read(&file)?;
        total += bytes.len() as u64;
        fs::write(dest.join(name), &bytes)?;
    }
    Ok(total)
}

fn copy_to(bytes: &[u8], dest: &Path) -> std::io::Result<u64> {
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(dest, bytes)?;
    Ok(bytes.len() as u64)
}