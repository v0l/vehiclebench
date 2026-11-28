use std::io;
use std::time::Duration;

use crate::LinkError;
use crate::ble_layout::{CharProps, ChosenLayout, GattChar, GattService, choose_layout};
use crate::stream::{ByteStream, Received, StreamLink};

pub const SPP_UUID: &str = "00001101-0000-1000-8000-00805F9B34FB";
pub const GATT_WRITE_CHUNK: usize = 20;

pub enum Packet {
    Bytes(Vec<u8>),
    Nothing,
    Closed,
}

pub trait PacketIo: Send {
    fn write_packet(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn read_packet(&mut self, wait: Duration) -> io::Result<Packet>;
    fn close(&mut self) -> io::Result<()>;
}

pub trait GattIo: PacketIo {
    fn services(&mut self) -> io::Result<Vec<GattService>>;
    fn start(&mut self, layout: &ChosenLayout) -> io::Result<()>;
}

pub struct PacketStream<P: PacketIo> {
    io: P,
    chunk: Option<usize>,
    leftover: Vec<u8>,
}

impl<P: PacketIo> PacketStream<P> {
    pub fn new(io: P, chunk: Option<usize>) -> Self {
        PacketStream {
            io,
            chunk,
            leftover: Vec::new(),
        }
    }

    pub fn io_mut(&mut self) -> &mut P {
        &mut self.io
    }
}

impl<P: PacketIo> ByteStream for PacketStream<P> {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self.chunk {
            Some(n) => bytes
                .chunks(n.max(1))
                .try_for_each(|c| self.io.write_packet(c)),
            None => self.io.write_packet(bytes),
        }
    }

    fn read_within(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Received> {
        while self.leftover.is_empty() {
            match self.io.read_packet(wait)? {
                Packet::Bytes(b) if b.is_empty() => continue,
                Packet::Bytes(b) => self.leftover = b,
                Packet::Nothing => return Ok(Received::Nothing),
                Packet::Closed => return Ok(Received::Closed),
            }
        }
        let n = buf.len().min(self.leftover.len());
        buf[..n].copy_from_slice(&self.leftover[..n]);
        self.leftover.drain(..n);
        Ok(Received::Bytes(n))
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.io.close()
    }
}

pub type PacketLink<P> = StreamLink<PacketStream<P>>;

pub fn rfcomm_link<P: PacketIo>(io: P, address: &str) -> PacketLink<P> {
    StreamLink::new(
        PacketStream::new(io, None),
        format!("Bluetooth classic {address}"),
    )
}

pub fn gatt_link<G: GattIo>(mut io: G, target: &str) -> Result<PacketLink<G>, LinkError> {
    let services = io.services()?;
    let layout = choose_layout(&services).map_err(|reason| LinkError::Open {
        target: format!("ble {target}"),
        reason,
    })?;
    io.start(&layout)?;
    Ok(StreamLink::new(
        PacketStream::new(io, Some(GATT_WRITE_CHUNK)),
        format!("BLE {target} via {}", layout.name),
    ))
}

pub const PROP_WRITE_WITHOUT_RESPONSE: u32 = 0x04;
pub const PROP_WRITE: u32 = 0x08;
pub const PROP_NOTIFY: u32 = 0x10;
pub const PROP_INDICATE: u32 = 0x20;

pub fn android_props(bits: u32) -> CharProps {
    CharProps {
        notify: bits & PROP_NOTIFY != 0,
        indicate: bits & PROP_INDICATE != 0,
        write: bits & PROP_WRITE != 0,
        write_without_response: bits & PROP_WRITE_WITHOUT_RESPONSE != 0,
    }
}

pub fn parse_services(text: &str) -> Result<Vec<GattService>, String> {
    let mut services: Vec<GattService> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut parts = line.split_whitespace();
        let bad = || format!("line {}: {line:?}", n + 1);
        match (parts.next(), parts.next(), parts.next()) {
            (None, _, _) => {}
            (Some("S"), Some(uuid), None) => services.push(GattService {
                uuid: uuid.parse().map_err(|_| bad())?,
                chars: Vec::new(),
            }),
            (Some("C"), Some(uuid), Some(props)) => {
                let service = services.last_mut().ok_or_else(bad)?;
                service.chars.push(GattChar {
                    uuid: uuid.parse().map_err(|_| bad())?,
                    props: android_props(props.parse().map_err(|_| bad())?),
                });
            }
            _ => return Err(bad()),
        }
    }
    Ok(services)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uuid16;

    #[test]
    fn android_service_listing_parses() {
        let text = "S 00001800-0000-1000-8000-00805f9b34fb\nC 00002a00-0000-1000-8000-00805f9b34fb 2\nS 0000fff0-0000-1000-8000-00805f9b34fb\nC 0000fff1-0000-1000-8000-00805f9b34fb 16\nC 0000fff2-0000-1000-8000-00805f9b34fb 12\n";
        let s = parse_services(text).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].uuid, uuid16(0xFFF0));
        assert!(s[1].chars[0].props.notify);
        assert!(s[1].chars[1].props.write && s[1].chars[1].props.write_without_response);
        let l = choose_layout(&s).unwrap();
        assert_eq!(l.write, uuid16(0xFFF2));
        assert!(!l.write_with_response);
    }

    #[test]
    fn a_characteristic_before_any_service_is_refused() {
        assert!(
            parse_services("C 0000fff1-0000-1000-8000-00805f9b34fb 16")
                .unwrap_err()
                .contains("line 1")
        );
        assert!(parse_services("S nonsense").is_err());
    }
}
