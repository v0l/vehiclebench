use std::io;
use std::time::Duration;

use serialport::SerialPort;

use crate::LinkError;
use crate::stream::{ByteStream, Received, StreamLink, is_timeout};

pub const DEFAULT_BAUD: u32 = 38400;

pub fn is_com_name(text: &str) -> bool {
    let t = text.trim();
    let t = t.strip_prefix(r"\\.\").unwrap_or(t);
    t.len() > 3
        && t[..3].eq_ignore_ascii_case("COM")
        && t[3..].chars().all(|c| c.is_ascii_digit())
        && t[3..].parse::<u32>().is_ok_and(|n| n > 0)
}

pub fn serial_device_path(text: &str) -> String {
    let t = text.trim();
    if cfg!(windows) && is_com_name(t) && !t.starts_with('\\') {
        format!(r"\\.\{}", t.to_ascii_uppercase())
    } else {
        t.to_string()
    }
}

pub fn short_com_name(text: &str) -> String {
    text.trim()
        .strip_prefix(r"\\.\")
        .unwrap_or(text.trim())
        .to_ascii_uppercase()
}

pub fn parse_pnp_port_names(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let open = line.rfind("(COM")?;
            let close = line.rfind(')')?;
            if close <= open {
                return None;
            }
            let port = line[open + 1..close].to_string();
            let name = line[..open].trim().to_string();
            (is_com_name(&port) && !name.is_empty()).then_some((port, name))
        })
        .collect()
}

#[cfg(windows)]
pub fn friendly_port_names() -> Vec<(String, String)> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let script =
        "Get-CimInstance Win32_PnPEntity -Filter \"PNPClass='Ports'\" | ForEach-Object { $_.Name }";
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()
        .map(|o| parse_pnp_port_names(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

#[cfg(not(windows))]
pub fn friendly_port_names() -> Vec<(String, String)> {
    Vec::new()
}

pub struct SerialByteStream {
    port: Box<dyn SerialPort>,
}

pub type SerialLink = StreamLink<SerialByteStream>;

pub fn open_serial(path: &str, baud: u32) -> Result<SerialLink, LinkError> {
    let device = serial_device_path(path);
    let port = serialport::new(&device, baud)
        .timeout(Duration::from_millis(50))
        .open()
        .map_err(|e| LinkError::Open {
            target: format!("serial {path} at {baud} baud"),
            reason: e.to_string(),
        })?;
    Ok(StreamLink::new(
        SerialByteStream { port },
        format!("serial {path} at {baud} baud"),
    ))
}

pub fn serial_from_port(port: Box<dyn SerialPort>, name: impl Into<String>) -> SerialLink {
    StreamLink::new(SerialByteStream { port }, name)
}

impl ByteStream for SerialByteStream {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.port.write_all(bytes)?;
        self.port.flush()
    }

    fn read_within(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Received> {
        self.port
            .set_timeout(wait.max(Duration::from_millis(1)))
            .map_err(io::Error::from)?;
        match self.port.read(buf) {
            Ok(0) => Ok(Received::Nothing),
            Ok(n) => Ok(Received::Bytes(n)),
            Err(e) if is_timeout(&e) => Ok(Received::Nothing),
            Err(e) => Err(e),
        }
    }

    fn shutdown(&mut self) -> io::Result<()> {
        Ok(())
    }
}
