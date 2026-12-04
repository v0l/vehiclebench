use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use crate::codec::{DEFAULT_PORT, Message, VERSION_2012, frame_len};
use crate::error::DoipError;

pub const BROADCAST: &str = "255.255.255.255";
pub const A_DOIP_CTRL: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vehicle {
    pub addr: SocketAddr,
    pub vin: String,
    pub logical: u16,
    pub eid: [u8; 6],
    pub gid: [u8; 6],
    pub further_action: u8,
}

impl Vehicle {
    pub fn eid_text(&self) -> String {
        self.eid
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":")
    }

    pub fn line(&self) -> String {
        let mut s = format!(
            "{} VIN {} logical address {:04X} EID {}",
            self.addr.ip(),
            if self.vin.is_empty() {
                "not given"
            } else {
                &self.vin
            },
            self.logical,
            self.eid_text()
        );
        if self.further_action == crate::codec::FURTHER_ACTION_CENTRAL_SECURITY {
            s.push_str(", asks for central security activation");
        }
        s
    }
}

pub fn resolve(text: &str, default_port: u16) -> Result<SocketAddr, DoipError> {
    let with_port = if text.parse::<SocketAddr>().is_ok() || has_port(text) {
        text.to_string()
    } else if text.contains(':') && !text.starts_with('[') {
        format!("[{text}]:{default_port}")
    } else {
        format!("{text}:{default_port}")
    };
    with_port
        .to_socket_addrs()
        .map_err(|e| DoipError::Address {
            addr: text.into(),
            reason: e.to_string(),
        })?
        .next()
        .ok_or_else(|| DoipError::Address {
            addr: text.into(),
            reason: "it names no address".into(),
        })
}

fn has_port(text: &str) -> bool {
    match text.rsplit_once(':') {
        Some((host, port)) => {
            !host.is_empty() && !host.contains(':') && port.parse::<u16>().is_ok()
        }
        None => false,
    }
}

pub fn discover(on: &str, wait: Duration) -> Result<Vec<Vehicle>, DoipError> {
    let target = resolve(on, DEFAULT_PORT)?;
    discover_at(target, wait)
}

pub fn discover_at(target: SocketAddr, wait: Duration) -> Result<Vec<Vehicle>, DoipError> {
    let bind: SocketAddr = if target.is_ipv4() {
        "0.0.0.0:0".parse().expect("address")
    } else {
        "[::]:0".parse().expect("address")
    };
    let io = |e: std::io::Error| DoipError::Connect {
        addr: target.to_string(),
        reason: e.to_string(),
    };
    let socket = UdpSocket::bind(bind).map_err(io)?;
    socket.set_broadcast(true).map_err(io)?;
    socket
        .send_to(&Message::IdRequest.encode(VERSION_2012), target)
        .map_err(io)?;
    let mut found: Vec<Vehicle> = Vec::new();
    let end = Instant::now() + wait;
    let mut buf = [0u8; 1500];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        socket
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .map_err(io)?;
        let (n, from) = match socket.recv_from(&mut buf) {
            Ok(r) => r,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => continue,
            Err(e) => return Err(io(e)),
        };
        let bytes = &buf[..n];
        if !matches!(frame_len(bytes), Ok(Some(_))) {
            continue;
        }
        if let Ok((_, Message::Announcement(a))) = Message::decode(bytes) {
            let addr = SocketAddr::new(from.ip(), target.port());
            if found
                .iter()
                .any(|v| v.addr == addr && v.logical == a.logical)
            {
                continue;
            }
            found.push(Vehicle {
                addr,
                vin: a.vin,
                logical: a.logical,
                eid: a.eid,
                gid: a.gid,
                further_action: a.further_action,
            });
        }
    }
    if found.is_empty() {
        return Err(DoipError::NoneFound {
            on: target.to_string(),
            waited: wait,
        });
    }
    Ok(found)
}
