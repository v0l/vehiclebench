use std::io;
use std::time::{Duration, Instant};

use crate::stream::{ByteStream, Received, StreamLink};

pub const REQ_OUT_VENDOR: u8 = 0x40;
pub const REQ_IN_VENDOR: u8 = 0xC0;
pub const REQ_OUT_CLASS_INTERFACE: u8 = 0x21;
pub const REQ_OUT_VENDOR_INTERFACE: u8 = 0x41;
const CONTROL_TIMEOUT: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbChip {
    CdcAcm,
    Ftdi,
    Ch340,
    Cp210x,
}

impl UsbChip {
    pub fn name(self) -> &'static str {
        match self {
            UsbChip::CdcAcm => "CDC ACM",
            UsbChip::Ftdi => "FTDI",
            UsbChip::Ch340 => "CH340",
            UsbChip::Cp210x => "CP210x",
        }
    }
}

const FTDI: &[u16] = &[0x6001, 0x6006, 0x6014, 0x6015];
const CH340: &[u16] = &[0x5523, 0x7522, 0x7523];
const CP210X: &[u16] = &[0xEA60, 0xEA61, 0xEA70, 0xEA71, 0xEA80];

pub fn chip_for(vid: u16, pid: u16, has_cdc_data: bool) -> Option<UsbChip> {
    match vid {
        0x0403 if FTDI.contains(&pid) => Some(UsbChip::Ftdi),
        0x1A86 if CH340.contains(&pid) => Some(UsbChip::Ch340),
        0x10C4 if CP210X.contains(&pid) => Some(UsbChip::Cp210x),
        _ if has_cdc_data => Some(UsbChip::CdcAcm),
        _ => None,
    }
}

pub fn unknown_chip_reason(vid: u16, pid: u16) -> String {
    format!(
        "USB device {vid:04x}:{pid:04x} is not a serial chip vehiclebench knows; it drives CDC ACM, FTDI ({}), CH340 ({}) and CP210x ({})",
        list(0x0403, FTDI),
        list(0x1A86, CH340),
        list(0x10C4, CP210X)
    )
}

fn list(vid: u16, pids: &[u16]) -> String {
    pids.iter()
        .map(|p| format!("{vid:04x}:{p:04x}"))
        .collect::<Vec<_>>()
        .join(", ")
}

pub enum BulkIn {
    Bytes(usize),
    Gone,
}

pub trait UsbIo: Send {
    fn control_out(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
        timeout: Duration,
    ) -> io::Result<()>;
    fn control_in(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        len: usize,
        timeout: Duration,
    ) -> io::Result<Vec<u8>>;
    fn bulk_out(&mut self, data: &[u8], timeout: Duration) -> io::Result<()>;
    fn bulk_in(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<BulkIn>;
    fn interface(&self) -> u16;
    fn max_packet(&self) -> usize;
    fn close(&mut self) -> io::Result<()>;
}

pub fn ftdi_divisor(baud: u32) -> u32 {
    const FRAC: [u32; 8] = [0, 3, 2, 4, 1, 5, 6, 7];
    let baud = baud.max(1);
    let eighths = (48_000_000 + baud) / (2 * baud);
    let divisor = (eighths >> 3) | (FRAC[(eighths & 7) as usize] << 14);
    match divisor {
        1 => 0,
        0x4001 => 1,
        d => d,
    }
}

pub fn ch340_divisor(baud: u32) -> u16 {
    const CLOCK: u32 = 48_000_000;
    let clk_div = |ps: u32, fact: u32| 1u32 << (12 - 3 * ps - fact);
    let speed = baud.clamp(46, 1_500_000);
    let ps = (0..=3u32)
        .rev()
        .find(|&ps| speed > CLOCK / (clk_div(ps, 1) * 512))
        .unwrap_or(0);
    let mut fact = 1;
    let mut cd = clk_div(ps, fact);
    let mut div = CLOCK / (cd * speed);
    if !(9..=255).contains(&div) {
        div /= 2;
        cd *= 2;
        fact = 0;
    }
    let div = div.max(2);
    let up = 16 * CLOCK / (cd * div) - 16 * speed;
    let down = 16 * speed - 16 * CLOCK / (cd * (div + 1));
    let mut div = if up >= down { div + 1 } else { div };
    if fact == 1 && div % 2 == 0 {
        div /= 2;
        fact = 0;
    }
    (((0x100 - div) << 8) | (fact << 2) | ps) as u16
}

pub struct UsbSerial<U: UsbIo> {
    io: U,
    chip: UsbChip,
    buf: Vec<u8>,
    leftover: Vec<u8>,
    closed: bool,
}

pub type UsbSerialLink<U> = StreamLink<UsbSerial<U>>;

impl<U: UsbIo> UsbSerial<U> {
    pub fn open(mut io: U, chip: UsbChip, baud: u32) -> io::Result<Self> {
        configure(&mut io, chip, baud)?;
        let buf = vec![0; io.max_packet().max(8) * 4];
        Ok(UsbSerial {
            io,
            chip,
            buf,
            leftover: Vec::new(),
            closed: false,
        })
    }

    pub fn chip(&self) -> UsbChip {
        self.chip
    }

    pub fn io_mut(&mut self) -> &mut U {
        &mut self.io
    }

    fn take(&mut self, n: usize) {
        if self.chip == UsbChip::Ftdi {
            let stride = self.io.max_packet().max(3);
            for packet in self.buf[..n].chunks(stride) {
                if packet.len() > 2 {
                    self.leftover.extend_from_slice(&packet[2..]);
                }
            }
        } else {
            self.leftover.extend_from_slice(&self.buf[..n]);
        }
    }
}

pub fn usb_serial_link<U: UsbIo>(
    io: U,
    chip: UsbChip,
    baud: u32,
    name: &str,
) -> io::Result<UsbSerialLink<U>> {
    Ok(StreamLink::new(
        UsbSerial::open(io, chip, baud)?,
        format!("USB {name} ({}) at {baud} baud", chip.name()),
    ))
}

fn configure<U: UsbIo>(io: &mut U, chip: UsbChip, baud: u32) -> io::Result<()> {
    let t = CONTROL_TIMEOUT;
    let iface = io.interface();
    match chip {
        UsbChip::CdcAcm => {
            let mut coding = baud.to_le_bytes().to_vec();
            coding.extend_from_slice(&[0, 0, 8]);
            io.control_out(REQ_OUT_CLASS_INTERFACE, 0x20, 0, iface, &coding, t)?;
            io.control_out(REQ_OUT_CLASS_INTERFACE, 0x22, 0x0003, iface, &[], t)?;
        }
        UsbChip::Ftdi => {
            let d = ftdi_divisor(baud);
            io.control_out(REQ_OUT_VENDOR, 0x00, 0, 0, &[], t)?;
            io.control_out(REQ_OUT_VENDOR, 0x01, 0x0303, 0, &[], t)?;
            io.control_out(REQ_OUT_VENDOR, 0x02, 0, 0, &[], t)?;
            io.control_out(
                REQ_OUT_VENDOR,
                0x03,
                (d & 0xFFFF) as u16,
                (d >> 16) as u16,
                &[],
                t,
            )?;
            io.control_out(REQ_OUT_VENDOR, 0x04, 0x0008, 0, &[], t)?;
            io.control_out(REQ_OUT_VENDOR, 0x09, 2, 0, &[], t)?;
        }
        UsbChip::Ch340 => {
            let version = io
                .control_in(REQ_IN_VENDOR, 0x5F, 0, 0, 2, t)?
                .first()
                .copied()
                .unwrap_or(0);
            io.control_out(REQ_OUT_VENDOR, 0xA1, 0, 0, &[], t)?;
            let mut d = ch340_divisor(baud);
            if version > 0x27 {
                d |= 0x80;
            }
            io.control_out(REQ_OUT_VENDOR, 0x9A, 0x1312, d, &[], t)?;
            if version >= 0x30 {
                io.control_out(REQ_OUT_VENDOR, 0x9A, 0x2518, 0x00C3, &[], t)?;
            }
            io.control_out(REQ_OUT_VENDOR, 0xA4, !0x0060u16, 0, &[], t)?;
        }
        UsbChip::Cp210x => {
            io.control_out(REQ_OUT_VENDOR_INTERFACE, 0x00, 0x0001, iface, &[], t)?;
            io.control_out(
                REQ_OUT_VENDOR_INTERFACE,
                0x1E,
                0,
                iface,
                &baud.to_le_bytes(),
                t,
            )?;
            io.control_out(REQ_OUT_VENDOR_INTERFACE, 0x03, 0x0800, iface, &[], t)?;
            io.control_out(REQ_OUT_VENDOR_INTERFACE, 0x07, 0x0303, iface, &[], t)?;
        }
    }
    Ok(())
}

impl<U: UsbIo> ByteStream for UsbSerial<U> {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let chunk = self.io.max_packet().max(8);
        for c in bytes.chunks(chunk) {
            self.io.bulk_out(c, CONTROL_TIMEOUT)?;
        }
        Ok(())
    }

    fn read_within(&mut self, out: &mut [u8], wait: Duration) -> io::Result<Received> {
        let deadline = Instant::now() + wait;
        while self.leftover.is_empty() {
            if self.closed {
                return Ok(Received::Closed);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let slice = left
                .min(Duration::from_millis(50))
                .max(Duration::from_millis(1));
            let mut buf = std::mem::take(&mut self.buf);
            let got = self.io.bulk_in(&mut buf, slice);
            self.buf = buf;
            match got? {
                BulkIn::Bytes(n) => self.take(n),
                BulkIn::Gone => self.closed = true,
            }
            if self.leftover.is_empty() && !self.closed && Instant::now() >= deadline {
                return Ok(Received::Nothing);
            }
        }
        let n = out.len().min(self.leftover.len());
        out[..n].copy_from_slice(&self.leftover[..n]);
        self.leftover.drain(..n);
        Ok(Received::Bytes(n))
    }

    fn shutdown(&mut self) -> io::Result<()> {
        if self.chip == UsbChip::Cp210x {
            let iface = self.io.interface();
            self.io
                .control_out(
                    REQ_OUT_VENDOR_INTERFACE,
                    0x00,
                    0,
                    iface,
                    &[],
                    CONTROL_TIMEOUT,
                )
                .ok();
        }
        self.io.close()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ftdi_divisors_match_the_known_table() {
        assert_eq!(ftdi_divisor(9600), 0x4138);
        assert_eq!(ftdi_divisor(38400), 0xC04E);
        assert_eq!(ftdi_divisor(115200), 0x001A);
        assert_eq!(ftdi_divisor(3_000_000), 0);
        assert_eq!(ftdi_divisor(2_000_000), 1);
    }

    #[test]
    fn ch340_divisors_match_the_old_factor_table() {
        assert_eq!(ch340_divisor(38400), 0x6403);
        assert_eq!(ch340_divisor(115200), 0xCC03);
        assert_eq!(ch340_divisor(9600), 0xB202);
    }

    #[test]
    fn chips_are_found_by_id_and_cdc_is_the_fallback() {
        assert_eq!(chip_for(0x0403, 0x6001, false), Some(UsbChip::Ftdi));
        assert_eq!(chip_for(0x1A86, 0x7523, false), Some(UsbChip::Ch340));
        assert_eq!(chip_for(0x10C4, 0xEA60, false), Some(UsbChip::Cp210x));
        assert_eq!(chip_for(0x04D8, 0x000A, true), Some(UsbChip::CdcAcm));
        assert_eq!(chip_for(0x1234, 0x5678, false), None);
        assert!(unknown_chip_reason(0x1234, 0x5678).contains("1234:5678"));
    }
}
