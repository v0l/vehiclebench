use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;

use crate::bus::CanBus;
use crate::error::TransportError;
use crate::frame::{CanFrame, CanId};

const CAN_RAW: libc::c_int = 1;
const EFF_FLAG: u32 = 0x8000_0000;
const RTR_FLAG: u32 = 0x4000_0000;
const ERR_FLAG: u32 = 0x2000_0000;
const FRAME_LEN: usize = 16;

pub struct SocketCanBus {
    fd: OwnedFd,
    interface: String,
}

fn bus_err(e: impl std::fmt::Display) -> TransportError {
    TransportError::Bus(e.to_string())
}

fn open_socket(interface: &str) -> io::Result<OwnedFd> {
    if interface.is_empty() || interface.len() >= libc::IFNAMSIZ {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "interface name is empty or too long",
        ));
    }
    let raw = unsafe { libc::socket(libc::AF_CAN, libc::SOCK_RAW, CAN_RAW) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let mut req: libc::ifreq = unsafe { std::mem::zeroed() };
    for (slot, byte) in req.ifr_name.iter_mut().zip(interface.bytes()) {
        *slot = byte as libc::c_char;
    }
    if unsafe { libc::ioctl(fd.as_raw_fd(), libc::SIOCGIFINDEX as _, &mut req) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let index = unsafe { req.ifr_ifru.ifru_ifindex };
    let mut addr = [0u8; 24];
    addr[0..2].copy_from_slice(&(libc::AF_CAN as u16).to_ne_bytes());
    addr[4..8].copy_from_slice(&index.to_ne_bytes());
    let bound = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            addr.as_ptr().cast::<libc::sockaddr>(),
            addr.len() as libc::socklen_t,
        )
    };
    if bound < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

impl SocketCanBus {
    pub fn open(interface: &str) -> Result<Self, TransportError> {
        let fd = open_socket(interface).map_err(|e| {
            TransportError::Bus(format!(
                "could not open {interface}: {e}. The interface must exist and be up, and this app needs permission to open CAN sockets"
            ))
        })?;
        Ok(SocketCanBus {
            fd,
            interface: interface.to_string(),
        })
    }
}

impl CanBus for SocketCanBus {
    fn send(&mut self, frame: &CanFrame) -> Result<(), TransportError> {
        if frame.data.len() > 8 {
            return Err(bus_err(format!("cannot build a CAN frame from {frame}")));
        }
        let mut raw = [0u8; FRAME_LEN];
        let id = if frame.id.is_extended() {
            frame.id.raw() | EFF_FLAG
        } else {
            frame.id.raw()
        };
        raw[0..4].copy_from_slice(&id.to_ne_bytes());
        raw[4] = frame.data.len() as u8;
        raw[8..8 + frame.data.len()].copy_from_slice(&frame.data);
        let sent = unsafe { libc::write(self.fd.as_raw_fd(), raw.as_ptr().cast(), FRAME_LEN) };
        if sent < 0 {
            return Err(bus_err(io::Error::last_os_error()));
        }
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<CanFrame>, TransportError> {
        let millis = timeout.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        let mut poll = libc::pollfd {
            fd: self.fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut poll, 1, millis) };
        if ready < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::Interrupted {
                Ok(None)
            } else {
                Err(bus_err(e))
            };
        }
        if ready == 0 {
            return Ok(None);
        }
        let mut raw = [0u8; FRAME_LEN];
        let got = unsafe { libc::read(self.fd.as_raw_fd(), raw.as_mut_ptr().cast(), FRAME_LEN) };
        if got < 0 {
            return Err(bus_err(io::Error::last_os_error()));
        }
        let id = u32::from_ne_bytes([raw[0], raw[1], raw[2], raw[3]]);
        if id & (ERR_FLAG | RTR_FLAG) != 0 {
            return Ok(None);
        }
        let len = usize::from(raw[4]).min(8);
        let id = if id & EFF_FLAG != 0 {
            CanId::extended(id & 0x1FFF_FFFF)
        } else {
            CanId::standard(id & 0x7FF)
        };
        Ok(Some(CanFrame::new(id, &raw[8..8 + len])))
    }

    fn describe(&self) -> String {
        format!("SocketCAN {}", self.interface)
    }
}
