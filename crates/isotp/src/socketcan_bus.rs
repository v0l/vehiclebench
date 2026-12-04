use std::time::Duration;

use socketcan::{CanDataFrame, CanSocket, EmbeddedFrame, ExtendedId, Id, Socket, StandardId};

use crate::bus::CanBus;
use crate::error::TransportError;
use crate::frame::{CanFrame, CanId};

pub struct SocketCanBus {
    socket: CanSocket,
    interface: String,
}

fn bus_err(e: impl std::fmt::Display) -> TransportError {
    TransportError::Bus(e.to_string())
}

impl SocketCanBus {
    pub fn open(interface: &str) -> Result<Self, TransportError> {
        let socket = CanSocket::open(interface).map_err(|e| {
            TransportError::Bus(format!(
                "could not open {interface}: {e}. Check `ip link show {interface}` and that it is up"
            ))
        })?;
        Ok(SocketCanBus {
            socket,
            interface: interface.to_string(),
        })
    }
}

fn to_id(id: CanId) -> Result<Id, TransportError> {
    if id.is_extended() {
        ExtendedId::new(id.raw())
            .map(Id::Extended)
            .ok_or_else(|| bus_err(format!("{id} is not a 29 bit id")))
    } else {
        StandardId::new(id.raw() as u16)
            .map(Id::Standard)
            .ok_or_else(|| bus_err(format!("{id} is not an 11 bit id")))
    }
}

impl CanBus for SocketCanBus {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        let out = CanDataFrame::new(to_id(frame.id)?, &frame.data)
            .ok_or_else(|| bus_err(format!("cannot build a CAN frame from {frame}")))?;
        self.socket.write_frame(&out).map_err(bus_err)
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        match self
            .socket
            .read_frame_timeout(timeout.max(Duration::from_micros(100)))
        {
            Ok(socketcan::CanFrame::Data(f)) => {
                let id = match f.id() {
                    Id::Standard(s) => CanId::standard(u32::from(s.as_raw())),
                    Id::Extended(e) => CanId::extended(e.as_raw()),
                };
                Ok(Some(CanFrame::new(id, f.data())))
            }
            Ok(_) => Ok(None),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(bus_err(e)),
        }
    }

    fn describe(&self) -> String {
        format!("SocketCAN {}", self.interface)
    }
}
