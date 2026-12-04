use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

use serialport::{ClearBuffer, SerialPort};

use crate::error::KwpError;
use crate::line::KLine;
use crate::pulse::{Pulse, PulsePattern, five_baud_segments, sleep_until};
use crate::timing::{InitTiming, KLINE_BAUD};

pub struct SerialKLine {
    port: Box<dyn SerialPort>,
    path: String,
    echoes: bool,
    five_baud_bit: Duration,
    pulses: Vec<PulsePattern>,
}

fn line_err(e: impl std::fmt::Display) -> KwpError {
    KwpError::Line(e.to_string())
}

impl SerialKLine {
    pub fn open(path: &str) -> Result<Self, KwpError> {
        let device = link::serial_device_path(path);
        let port = serialport::new(&device, KLINE_BAUD)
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
            five_baud_bit: InitTiming::default().five_baud_bit,
            pulses: Vec::new(),
        }
    }

    pub fn with_echo(mut self, echoes: bool) -> Self {
        self.echoes = echoes;
        self
    }

    pub fn with_five_baud_bit(mut self, bit: Duration) -> Self {
        self.five_baud_bit = bit;
        self
    }

    pub fn pulses(&self) -> &[PulsePattern] {
        &self.pulses
    }

    pub fn take_pulses(&mut self) -> Vec<PulsePattern> {
        std::mem::take(&mut self.pulses)
    }

    fn set_level(&self, low: bool) -> Result<(), KwpError> {
        if low {
            self.port.set_break().map_err(line_err)
        } else {
            self.port.clear_break().map_err(line_err)
        }
    }

    fn drive(&mut self, name: &'static str, segments: &[(bool, Duration)]) -> Result<(), KwpError> {
        let start = Instant::now();
        let mut due = start;
        let mut pulses = Vec::with_capacity(segments.len());
        let mut edges = Vec::with_capacity(segments.len() + 1);
        for &(low, wanted) in segments {
            sleep_until(due);
            let edge = Instant::now();
            self.set_level(low)?;
            let call = edge.elapsed();
            edges.push(edge);
            pulses.push(Pulse {
                low,
                wanted,
                held: Duration::ZERO,
                call,
                late: edge.saturating_duration_since(due),
            });
            due += wanted;
        }
        sleep_until(due);
        edges.push(Instant::now());
        for (i, p) in pulses.iter_mut().enumerate() {
            p.held = edges[i + 1].saturating_duration_since(edges[i]);
        }
        self.pulses.push(PulsePattern {
            name,
            pulses,
            total: start.elapsed(),
        });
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
        let segments = five_baud_segments(address, self.five_baud_bit);
        self.drive("5 baud address", &segments)?;
        self.port.clear(ClearBuffer::Input).map_err(line_err)
    }

    fn wake_up(&mut self, low: Duration, total: Duration) -> Result<(), KwpError> {
        self.drive(
            "fast init wake up",
            &[(true, low), (false, total.saturating_sub(low))],
        )?;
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

    fn timed_pulses(&self) -> Vec<PulsePattern> {
        self.pulses.clone()
    }
}
