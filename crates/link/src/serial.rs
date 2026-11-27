use std::io;
use std::time::Duration;

use serialport::SerialPort;

use crate::LinkError;
use crate::stream::{ByteStream, Received, StreamLink, is_timeout};

pub const DEFAULT_BAUD: u32 = 38400;

pub struct SerialByteStream {
    port: Box<dyn SerialPort>,
}

pub type SerialLink = StreamLink<SerialByteStream>;

pub fn open_serial(path: &str, baud: u32) -> Result<SerialLink, LinkError> {
    let port = serialport::new(path, baud)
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
