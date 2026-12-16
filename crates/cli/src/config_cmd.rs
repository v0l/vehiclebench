use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use vehiclebench_log::{Store, Value};

use crate::log_cmd::settings_path;

#[derive(Args, Clone, Debug)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum ConfigCommand {
    #[command(about = "print one setting, or every setting when no key is given")]
    Get {
        #[arg(help = "the setting key, such as log.level or target.kind")]
        key: Option<String>,
        #[arg(long, help = "print the whole store as JSON")]
        json: bool,
    },
    #[command(about = "set one setting in the store")]
    Set {
        #[arg(help = "the setting key, such as log.level")]
        key: String,
        #[arg(help = "the value: a number, true or false, or text")]
        value: String,
    },
    #[command(about = "copy the whole store to a file")]
    Export {
        #[arg(long, help = "the file to write")]
        to: PathBuf,
    },
    #[command(about = "read a settings file into the store; keys already in the store win")]
    Import {
        #[arg(help = "the settings file to read")]
        from: PathBuf,
    },
}

pub fn run(args: &ConfigArgs) -> ExitCode {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut store = Store::at(settings_path());
    store.load();
    match &args.command {
        ConfigCommand::Get { key, json } => {
            if *json {
                let pairs: Vec<String> = store
                    .list()
                    .iter()
                    .map(|(k, v)| format!("\"{k}\": \"{}\"", v.text()))
                    .collect();
                let _ = writeln!(out, "{{{}}}", pairs.join(", "));
                return ExitCode::SUCCESS;
            }
            match key {
                None => {
                    for (k, v) in store.list() {
                        let _ = writeln!(out, "{k} = {}", v.text());
                    }
                    ExitCode::SUCCESS
                }
                Some(k) => match store.get(k) {
                    Some(v) => {
                        let _ = writeln!(out, "{}", v.text());
                        ExitCode::SUCCESS
                    }
                    None => {
                        eprintln!("error: {k} is not in the store");
                        ExitCode::from(2)
                    }
                },
            }
        }
        ConfigCommand::Set { key, value } => {
            let parsed: Value = value.parse().unwrap_or(Value::Text(value.clone()));
            store.set(key, parsed);
            store.migrate();
            match store.keep() {
                Ok(()) => {
                    let _ = writeln!(out, "{key} set");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: could not keep the settings: {e}");
                    ExitCode::from(2)
                }
            }
        }
        ConfigCommand::Export { to } => {
            store.migrate();
            match store.keep() {
                Ok(()) => {}
                Err(e) => {
                    eprintln!("error: could not keep the settings: {e}");
                    return ExitCode::from(2);
                }
            }
            match copy_store(&store, to) {
                Ok(()) => {
                    let _ = writeln!(out, "settings copied to {}", to.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: could not export the settings: {e}");
                    ExitCode::from(2)
                }
            }
        }
        ConfigCommand::Import { from } => {
            if !from.is_file() {
                eprintln!("error: {} is not a file", from.display());
                return ExitCode::from(2);
            }
            match store.seed_from(from) {
                Ok(added) => {
                    store.migrate();
                    match store.keep() {
                        Ok(()) => {
                            let _ = writeln!(out, "{added} setting(s) added to the store");
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!("error: could not keep the settings: {e}");
                            ExitCode::from(2)
                        }
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::from(2)
                }
            }
        }
    }
}

fn copy_store(store: &Store, to: &std::path::Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::copy(store.path(), to).map(|_| ())
}