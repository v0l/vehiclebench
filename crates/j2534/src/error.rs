use std::path::PathBuf;

use thiserror::Error;

use crate::ffi::status_name;

#[derive(Debug, Error)]
pub enum J2534Error {
    #[error("no J2534 library at {}: {reason}", path.display())]
    Missing { path: PathBuf, reason: String },
    #[error("could not load the J2534 library {}: {reason}", path.display())]
    Load { path: PathBuf, reason: String },
    #[error("{} is not a J2534 library: it has no {symbol} function", path.display())]
    NotPassThru { path: PathBuf, symbol: &'static str },
    #[error(
        "{function} on {device} failed with {} (0x{code:02X}){}",
        status_name(*.code),
        last_error_text(last_error)
    )]
    Status {
        device: String,
        function: &'static str,
        code: i32,
        last_error: String,
    },
    #[error("no J2534 device called {name:?}. {}", known_text(known))]
    UnknownDevice { name: String, known: Vec<String> },
    #[error("{device}: {reason}")]
    Device { device: String, reason: String },
}

fn last_error_text(text: &str) -> String {
    if text.trim().is_empty() {
        String::new()
    } else {
        format!(": {}", text.trim())
    }
}

fn known_text(known: &[String]) -> String {
    if known.is_empty() {
        if cfg!(windows) {
            "No J2534 device is installed: vehiclebench reads HKLM\\SOFTWARE\\PassThruSupport.04.04 in the 64 and 32 bit registry views, and %USERPROFILE%\\.passthru\\*.json. Install the adapter's driver, or give the path to the library's .dll file instead".into()
        } else {
            "No J2534 device is installed: vehiclebench looks in ~/.passthru/*.json, /usr/share/passthru/*.json and /usr/share/passthru/0404/devices/*.toml. Give the path to the library's .so file instead".into()
        }
    } else {
        format!(
            "Installed: {}. Run `vehiclebench j2534 list`, or give the path to the library's {} file",
            known.join(", "),
            if cfg!(windows) { ".dll" } else { ".so" }
        )
    }
}

impl J2534Error {
    pub fn code(&self) -> Option<i32> {
        match self {
            J2534Error::Status { code, .. } => Some(*code),
            _ => None,
        }
    }

    pub fn code_name(&self) -> Option<&'static str> {
        self.code().map(status_name)
    }
}
