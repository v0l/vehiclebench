use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use can_net_sim::NetPort;
use kline_sim::{InitSupport, KlineEcu};
use obd::{Dtc, bitmap_from_supported, encode_calibration_ids, encode_cvns};

use crate::uds_ecu::UdsEcu;

pub type SharedKlineEcu = Arc<Mutex<KlineEcu>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Can11,
    Can29,
    Iso9141,
    Kwp5Baud,
    KwpFast,
    Absent,
}

impl Bus {
    pub fn protocol(self) -> Option<u8> {
        match self {
            Bus::Can11 => Some(6),
            Bus::Can29 => Some(7),
            Bus::Iso9141 => Some(3),
            Bus::Kwp5Baud => Some(4),
            Bus::KwpFast => Some(5),
            Bus::Absent => None,
        }
    }

    pub fn is_kwp(self) -> bool {
        matches!(self, Bus::Kwp5Baud | Bus::KwpFast)
    }

    pub fn kline_ecu(self) -> KlineEcu {
        KlineEcu {
            init: match self {
                Bus::Kwp5Baud => InitSupport::FiveBaudOnly,
                Bus::KwpFast => InitSupport::FastOnly,
                _ => InitSupport::Both,
            },
            ..KlineEcu::default()
        }
    }

    pub fn is_can(self) -> bool {
        matches!(self, Bus::Can11 | Bus::Can29)
    }

    pub fn is_29bit(self) -> bool {
        self == Bus::Can29
    }

    pub fn functional_id(self) -> u32 {
        if self.is_29bit() { 0x18DB_33F1 } else { 0x7DF }
    }

    pub fn request_id(self) -> u32 {
        if self.is_29bit() { 0x18DA_10F1 } else { 0x7E0 }
    }

    pub fn response_id(self) -> u32 {
        if self.is_29bit() { 0x18DA_F110 } else { 0x7E8 }
    }
}

#[derive(Clone, Debug)]
pub struct Car {
    pub bus: Bus,
    pub values: BTreeMap<u8, Vec<u8>>,
    pub stored: Vec<Dtc>,
    pub pending: Vec<Dtc>,
    pub permanent: Vec<Dtc>,
    pub vin: String,
    pub calibration_ids: Vec<String>,
    pub cvns: Vec<[u8; 4]>,
    pub allow_clear: bool,
    pub clears: usize,
    pub uds: Option<UdsEcu>,
    pub kline: Option<SharedKlineEcu>,
    pub bus_log: Vec<String>,
    pub moving: bool,
    pub ticks: u32,
    pub network: Option<NetPort>,
}

pub const SIM_VIN: &str = "1D4GP00R55B123456";
pub const SIM_CALIBRATION_IDS: &[&str] = &["SIMCAL0001", "SIMCAL0002"];
pub const SIM_CVNS: &[[u8; 4]] = &[[0x12, 0x34, 0xAB, 0xCD], [0x0F, 0x1E, 0x2D, 0x3C]];

impl Default for Car {
    fn default() -> Self {
        let values = BTreeMap::from([
            (0x04, vec![0x40]),
            (0x05, vec![0x82]),
            (0x0C, vec![0x1A, 0xF8]),
            (0x0D, vec![0x32]),
            (0x0F, vec![0x41]),
            (0x11, vec![0x26]),
            (0x1C, vec![0x06]),
            (0x1F, vec![0x01, 0x2C]),
            (0x2F, vec![0x80]),
            (0x42, vec![0x36, 0x0A]),
        ]);
        Car {
            bus: Bus::Can11,
            values,
            stored: vec![Dtc(0x0133), Dtc(0x0420)],
            pending: vec![Dtc(0x0300)],
            permanent: vec![Dtc(0x0420)],
            vin: SIM_VIN.to_string(),
            calibration_ids: SIM_CALIBRATION_IDS.iter().map(|s| s.to_string()).collect(),
            cvns: SIM_CVNS.to_vec(),
            allow_clear: false,
            clears: 0,
            uds: Some(UdsEcu::new(SIM_VIN)),
            kline: None,
            bus_log: Vec::new(),
            moving: false,
            ticks: 0,
            network: None,
        }
    }
}

const NEGATIVE: u8 = 0x7F;
const SERVICE_NOT_SUPPORTED: u8 = 0x11;
const CONDITIONS_NOT_CORRECT: u8 = 0x22;

impl Car {
    pub fn on_network(port: NetPort) -> Self {
        let bus = if port.is_29bit() {
            Bus::Can29
        } else {
            Bus::Can11
        };
        port.set_listening(false);
        Car {
            bus,
            uds: None,
            network: Some(port),
            ..Car::default()
        }
    }

    fn supported(&self) -> Vec<u8> {
        let mut pids: Vec<u8> = self.values.keys().copied().collect();
        pids.push(0x01);
        let highest = pids.iter().copied().max().unwrap_or(0);
        for base in [0x00u8, 0x20, 0x40, 0x60] {
            if base > 0 && highest > base {
                pids.push(base);
            }
        }
        pids.sort_unstable();
        pids
    }

    fn monitor_status(&self) -> Vec<u8> {
        let count = self.stored.len().min(0x7F) as u8;
        let mil = if count > 0 { 0x80 } else { 0 };
        vec![mil | count, 0x07, 0xE5, 0x00]
    }

    fn pid_value(&self, pid: u8) -> Option<Vec<u8>> {
        if pid.is_multiple_of(0x20) {
            let supported = self.supported();
            if pid != 0 && !supported.contains(&pid) {
                return None;
            }
            return Some(bitmap_from_supported(pid, &supported).to_vec());
        }
        if pid == 0x01 {
            return Some(self.monitor_status());
        }
        let base = self.values.get(&pid).cloned()?;
        Some(if self.moving {
            self.moved(pid, base)
        } else {
            base
        })
    }

    fn moved(&self, pid: u8, base: Vec<u8>) -> Vec<u8> {
        let step = self.ticks % 16;
        match (pid, base.as_slice()) {
            (0x0C, [a, b]) => {
                let raw = u16::from_be_bytes([*a, *b]).saturating_add(step as u16 * 160);
                raw.to_be_bytes().to_vec()
            }
            (0x0D, [a]) => vec![a.saturating_add(step as u8 * 2)],
            (0x04 | 0x11, [a]) => vec![a.saturating_add(step as u8 * 3)],
            _ => base,
        }
    }

    fn mode01(&self, pids: &[u8]) -> Option<Vec<Vec<u8>>> {
        if pids.is_empty() || (!self.bus.is_can() && pids.len() > 1) || pids.len() > 6 {
            return None;
        }
        let mut out = vec![0x41];
        for &pid in pids {
            if let Some(v) = self.pid_value(pid) {
                out.push(pid);
                out.extend(v);
            }
        }
        (out.len() > 1).then(|| vec![out])
    }

    fn dtcs(&self, service: u8, codes: &[Dtc]) -> Vec<Vec<u8>> {
        if self.bus.is_can() {
            let mut out = vec![service + 0x40, codes.len() as u8];
            for c in codes {
                out.extend(c.to_bytes());
            }
            return vec![out];
        }
        if codes.is_empty() {
            return vec![vec![service + 0x40, 0, 0, 0, 0, 0, 0]];
        }
        codes
            .chunks(3)
            .map(|chunk| {
                let mut out = vec![service + 0x40];
                for c in chunk {
                    out.extend(c.to_bytes());
                }
                out.resize(7, 0);
                out
            })
            .collect()
    }

    fn info_messages(&self, pid: u8) -> Option<Vec<Vec<u8>>> {
        let can = self.bus.is_can();
        match pid {
            0x00 => Some(vec![vec![0x49, 0x00, 0x54, 0x00, 0x00, 0x00]]),
            0x02 => Some(self.vin_messages()),
            0x04 => {
                let ids: Vec<&str> = self.calibration_ids.iter().map(String::as_str).collect();
                Some(encode_calibration_ids(&ids, can))
            }
            0x06 => Some(encode_cvns(&self.cvns, can)),
            _ => None,
        }
    }

    fn vin_messages(&self) -> Vec<Vec<u8>> {
        let vin = self.vin.as_bytes();
        if self.bus.is_can() {
            let mut out = vec![0x49, 0x02, 0x01];
            out.extend_from_slice(vin);
            return vec![out];
        }
        let mut padded = vec![0u8; 20usize.saturating_sub(vin.len())];
        padded.extend_from_slice(vin);
        padded
            .chunks(4)
            .enumerate()
            .map(|(i, chunk)| {
                let mut out = vec![0x49, 0x02, i as u8 + 1];
                out.extend_from_slice(chunk);
                out
            })
            .collect()
    }

    pub fn answer(&mut self, request: &[u8]) -> Option<Vec<Vec<u8>>> {
        let (&service, rest) = request.split_first()?;
        match service {
            0x01 => {
                self.ticks = self.ticks.wrapping_add(1);
                self.mode01(rest)
            }
            0x03 => Some(self.dtcs(0x03, &self.stored.clone())),
            0x07 => Some(self.dtcs(0x07, &self.pending.clone())),
            0x0A => Some(self.dtcs(0x0A, &self.permanent.clone())),
            0x04 => {
                if self.allow_clear {
                    self.stored.clear();
                    self.pending.clear();
                    self.clears += 1;
                    Some(vec![vec![0x44]])
                } else {
                    Some(vec![vec![NEGATIVE, 0x04, CONDITIONS_NOT_CORRECT]])
                }
            }
            0x09 => match rest {
                [pid] => self.info_messages(*pid),
                _ => None,
            },
            _ if self.bus.is_can() => Some(vec![vec![NEGATIVE, service, SERVICE_NOT_SUPPORTED]]),
            _ => None,
        }
    }
}
