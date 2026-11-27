use std::io::{ErrorKind, Read, Write};
use std::thread;
use std::time::{Duration, Instant};

use serialport::{ClearBuffer, SerialPort};

use crate::error::KwpError;
use crate::line::KLine;
use crate::timing::KLINE_BAUD;

pub struct SerialKLine {
    port: Box<dyn SerialPort>,
    path: String,
    echoes: bool,
}

fn line_err(e: impl std::fmt::Display) -> KwpError {
    KwpError::Line(e.to_string())
}

impl SerialKLine {
    pub fn open(path: &str) -> Result<Self, KwpError> {
        let port = serialport::new(path, KLINE_BAUD)
            .timeout(Duration::from_millis(10))
            .open()
            .map_err(|e| KwpError::Line(format!("could not open {path}: {e}")))?;
        Ok(Self::from_port(port, path))
    }

    pub fn from_port(port: Box<dyn SerialPort>, path: &str) -> Self {
        SerialKLine {
            port,
            path: path.to_string(),
            echoes: true,
        }
    }

    pub fn with_echo(mut self, echoes: bool) -> Self {
        self.echoes = echoes;
        self
    }

    fn hold(&self, low: bool, time: Duration) -> Result<(), KwpError> {
        if low {
            self.port.set_break().map_err(line_err)?;
        } else {
            self.port.clear_break().map_err(line_err)?;
        }
        thread::sleep(time);
        Ok(())
    }
}

impl KLine for SerialKLine {
    fn set_baud(&mut self, baud: u32) -> Result<(), KwpError> {
        self.port.set_baud_rate(baud).map_err(line_err)
    }

    fn write_byte(&mut self, byte: u8) -> Result<(), KwpError> {
        self.port.write_all(&[byte]).map_err(line_err)?;
        self.port.flush().map_err(line_err)
    }

    fn read_byte(&mut self, timeout: Duration) -> Result<Option<u8>, KwpError> {
        let deadline = Instant::now() + timeout;
        let mut b = [0u8; 1];
        loop {
            match self.port.read(&mut b) {
                Ok(1) => return Ok(Some(b[0])),
                Ok(_) => {}
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
                Err(e) => return Err(line_err(e)),
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
        }
    }

    fn send_5baud(&mut self, address: u8) -> Result<(), KwpError> {
        let bit = Duration::from_millis(200);
        self.hold(true, bit)?;
        for i in 0..8 {
            self.hold(address & (1 << i) == 0, bit)?;
        }
        self.hold(false, bit)?;
        self.port.clear(ClearBuffer::Input).map_err(line_err)
    }

    fn wake_up(&mut self, low: Duration, total: Duration) -> Result<(), KwpError> {
        self.hold(true, low)?;
        self.hold(false, total.saturating_sub(low))?;
        self.port.clear(ClearBuffer::Input).map_err(line_err)
    }

    fn flush_input(&mut self) -> Result<(), KwpError> {
        self.port.clear(ClearBuffer::Input).map_err(line_err)
    }

    fn echoes(&self) -> bool {
        self.echoes
    }

    fn describe(&self) -> String {
        format!("K-line cable on {}", self.path)
    }
}
