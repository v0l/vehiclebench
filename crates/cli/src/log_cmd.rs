use std::io::Write;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use vehiclebench_log::{LOG_DIR_ENV, Setting, Store, Value, parse_level};

#[derive(Args, Clone, Debug)]
pub struct LogArgs {
    #[command(subcommand)]
    pub command: LogCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum LogCommand {
    #[command(about = "print where the log file is")]
    Path,
    #[command(about = "print the last lines of the log")]
    Tail {
        #[arg(long, default_value_t = 20, help = "how many lines to print")]
        lines: usize,
    },
    #[command(about = "copy the log, or every rotated file with it, to a destination")]
    Export {
        #[arg(long, help = "the file or directory to copy to")]
        to: std::path::PathBuf,
        #[arg(long, help = "copy every rotated file too")]
        all: bool,
    },
    #[command(about = "print the log level, or set it in the settings store")]
    Level {
        #[arg(long, help = "the new level: off, error, warn, info or debug")]
        set: Option<String>,
    },
}

pub fn run(args: &LogArgs) -> ExitCode {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    match &args.command {
        LogCommand::Path => {
            let _ = writeln!(out, "{}", vehiclebench_log::log_path().display());
            ExitCode::SUCCESS
        }
        LogCommand::Tail { lines } => match vehiclebench_log::tail(*lines) {
            Ok(kept) => {
                for line in &kept {
                    let _ = writeln!(out, "{line}");
                }
                if kept.is_empty() {
                    let _ = writeln!(out, "the log is empty");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: could not read the log: {e}");
                ExitCode::from(2)
            }
        },
        LogCommand::Export { to, all } => {
            let result = if *all {
                vehiclebench_log::export_dir_to(to)
            } else {
                vehiclebench_log::export_to(to)
            };
            match result {
                Ok(bytes) => {
                    let _ = writeln!(out, "{} bytes copied to {}", bytes, to.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: could not export the log: {e}");
                    ExitCode::from(2)
                }
            }
        }
        LogCommand::Level { set } => {
            let mut store = Store::at(settings_path());
            store.load();
            match set {
                None => {
                    let level = store
                        .get(vehiclebench_log::settings::LEVEL_KEY)
                        .map(Value::text)
                        .and_then(|t| parse_level(&t))
                        .unwrap_or(Setting::Info);
                    let _ = writeln!(out, "{}", level.name());
                    ExitCode::SUCCESS
                }
                Some(text) => match parse_level(text) {
                    None => {
                        eprintln!("error: {text:?} is not a level; use off, error, warn, info or debug");
                        ExitCode::from(2)
                    }
                    Some(level) => {
                        store.set(
                            vehiclebench_log::settings::LEVEL_KEY,
                            Value::Text(level.name().to_string()),
                        );
                        store.migrate();
                        match store.keep() {
                            Ok(()) => {
                                let _ = writeln!(out, "log level set to {}", level.name());
                                ExitCode::SUCCESS
                            }
                            Err(e) => {
                                eprintln!("error: could not keep the settings: {e}");
                                ExitCode::from(2)
                            }
                        }
                    }
                },
            }
        }
    }
}

pub fn settings_path() -> std::path::PathBuf {
    if let Some(path) = vehiclebench_log::File::from_env() {
        return path.path().to_path_buf();
    }
    std::env::var_os(LOG_DIR_ENV)
        .map(|dir| std::path::PathBuf::from(dir).join(vehiclebench_log::settings::FILE_NAME))
        .unwrap_or_else(|| {
            vehiclebench_log::data_dir().join(vehiclebench_log::settings::FILE_NAME)
        })
}