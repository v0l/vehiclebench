use std::time::Duration;

use crate::error::KwpError;
use crate::pulse::PulsePattern;

pub trait KLine: Send {
    fn set_baud(&mut self, baud: u32) -> Result<(), KwpError>;
    fn write_byte(&mut self, byte: u8) -> Result<(), KwpError>;
    fn read_byte(&mut self, timeout: Duration) -> Result<Option<u8>, KwpError>;
    fn send_5baud(&mut self, address: u8) -> Result<(), KwpError>;
    fn wake_up(&mut self, low: Duration, total: Duration) -> Result<(), KwpError>;
    fn flush_input(&mut self) -> Result<(), KwpError>;
    fn echoes(&self) -> bool;
    fn describe(&self) -> String;
    fn timed_pulses(&self) -> Vec<PulsePattern> {
        Vec::new()
    }
}

impl<K: KLine + ?Sized> KLine for Box<K> {
    fn set_baud(&mut self, baud: u32) -> Result<(), KwpError> {
        (**self).set_baud(baud)
    }
    fn write_byte(&mut self, byte: u8) -> Result<(), KwpError> {
        (**self).write_byte(byte)
    }
    fn read_byte(&mut self, timeout: Duration) -> Result<Option<u8>, KwpError> {
        (**self).read_byte(timeout)
    }
    fn send_5baud(&mut self, address: u8) -> Result<(), KwpError> {
        (**self).send_5baud(address)
    }
    fn wake_up(&mut self, low: Duration, total: Duration) -> Result<(), KwpError> {
        (**self).wake_up(low, total)
    }
    fn flush_input(&mut self) -> Result<(), KwpError> {
        (**self).flush_input()
    }
    fn echoes(&self) -> bool {
        (**self).echoes()
    }
    fn describe(&self) -> String {
        (**self).describe()
    }
    fn timed_pulses(&self) -> Vec<PulsePattern> {
        (**self).timed_pulses()
    }
}
