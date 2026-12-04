use crate::pids::{DecodeError, check_negative};

pub const SERVICE_MONITOR_TESTS: u8 = 0x06;

pub const LEGACY_TEST_NOTE: &str = "on protocols older than CAN the test ids, component ids and scaling are set by the maker, so values are shown raw";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Uas {
    pub id: u8,
    pub signed: bool,
    pub scale: f64,
    pub offset: f64,
    pub unit: &'static str,
}

const fn u(id: u8, scale: f64, unit: &'static str) -> Uas {
    Uas {
        id,
        signed: id & 0x80 != 0,
        scale,
        offset: 0.0,
        unit,
    }
}

const UAS_TABLE: &[Uas] = &[
    u(0x01, 1.0, "count"),
    u(0x02, 0.1, "count"),
    u(0x03, 0.01, "count"),
    u(0x04, 0.001, "count"),
    u(0x05, 0.0000305, "count"),
    u(0x06, 0.000305, "count"),
    u(0x07, 0.25, "rpm"),
    u(0x08, 0.01, "km/h"),
    u(0x09, 1.0, "km/h"),
    u(0x0A, 0.122, "mV"),
    u(0x0B, 0.001, "V"),
    u(0x0C, 0.01, "V"),
    u(0x0D, 0.00390625, "mA"),
    u(0x0E, 0.001, "A"),
    u(0x0F, 0.01, "A"),
    u(0x10, 1.0, "ms"),
    u(0x11, 100.0, "ms"),
    u(0x12, 1.0, "s"),
    u(0x13, 1.0, "mOhm"),
    u(0x14, 1.0, "Ohm"),
    u(0x15, 1.0, "kOhm"),
    Uas {
        offset: -40.0,
        ..u(0x16, 0.1, "C")
    },
    u(0x17, 0.01, "kPa"),
    u(0x18, 0.0117, "kPa"),
    u(0x19, 0.079, "kPa"),
    u(0x1A, 1.0, "kPa"),
    u(0x1B, 10.0, "kPa"),
    u(0x1C, 0.01, "degrees"),
    u(0x1D, 0.5, "degrees"),
    u(0x1E, 0.0000305, "ratio"),
    u(0x1F, 0.05, "ratio"),
    u(0x20, 0.00390625, "ratio"),
    u(0x21, 1.0, "mHz"),
    u(0x22, 1.0, "Hz"),
    u(0x23, 1.0, "kHz"),
    u(0x24, 1.0, "count"),
    u(0x25, 1.0, "km"),
    u(0x26, 0.1, "mV/ms"),
    u(0x27, 0.01, "g/s"),
    u(0x28, 1.0, "g/s"),
    u(0x29, 0.25, "Pa/s"),
    u(0x2A, 0.001, "kg/h"),
    u(0x2B, 1.0, "count"),
    u(0x2C, 0.01, "g per cylinder"),
    u(0x2D, 0.01, "mg per stroke"),
    u(0x2F, 0.01, "%"),
    u(0x30, 0.001526, "%"),
    u(0x31, 0.001, "L"),
    u(0x32, 0.0000305, "inch"),
    u(0x33, 0.00024414, "ratio"),
    u(0x34, 1.0, "min"),
    u(0x35, 10.0, "ms"),
    u(0x36, 0.01, "g"),
    u(0x37, 0.1, "g"),
    u(0x38, 1.0, "g"),
    Uas {
        offset: -327.68,
        ..u(0x39, 0.01, "%")
    },
    u(0x3A, 0.001, "g"),
    u(0x3B, 0.0001, "g"),
    u(0x3C, 0.1, "us"),
    u(0x3D, 0.01, "mA"),
    u(0x3E, 0.00006103516, "mm2"),
    u(0x3F, 0.01, "L"),
    u(0x40, 1.0, "ppm"),
    u(0x41, 0.01, "uA"),
    u(0x81, 1.0, "count"),
    u(0x82, 0.1, "count"),
    u(0x83, 0.01, "count"),
    u(0x84, 0.001, "count"),
    u(0x85, 0.0000305, "count"),
    u(0x86, 0.000305, "count"),
    u(0x87, 1.0, "ppm"),
    u(0x8A, 0.122, "mV"),
    u(0x8B, 0.001, "V"),
    u(0x8C, 0.01, "V"),
    u(0x8D, 0.00390625, "mA"),
    u(0x8E, 0.001, "A"),
    u(0x90, 1.0, "ms"),
    u(0x96, 0.1, "C"),
    u(0x99, 0.1, "kPa"),
    u(0x9C, 0.01, "degrees"),
    u(0x9D, 0.5, "degrees"),
    u(0xA8, 1.0, "g/s"),
    u(0xA9, 0.25, "Pa/s"),
    u(0xAD, 0.01, "mg per stroke"),
    u(0xAE, 0.1, "mg per stroke"),
    u(0xAF, 0.01, "%"),
    u(0xB0, 0.003052, "%"),
    u(0xB1, 2.0, "mV/s"),
    u(0xFC, 0.01, "kPa"),
    u(0xFD, 0.001, "kPa"),
    u(0xFE, 0.25, "Pa"),
];

pub fn uas(id: u8) -> Option<&'static Uas> {
    UAS_TABLE.iter().find(|x| x.id == id)
}

impl Uas {
    pub fn value(&self, raw: u16) -> f64 {
        let n = if self.signed {
            f64::from(raw as i16)
        } else {
            f64::from(raw)
        };
        n * self.scale + self.offset
    }

    pub fn raw(&self, value: f64) -> u16 {
        let n = ((value - self.offset) / self.scale).round();
        if self.signed {
            n.clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16 as u16
        } else {
            n.clamp(0.0, f64::from(u16::MAX)) as u16
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TestResult {
    pub mid: u8,
    pub tid: u8,
    pub uas: u8,
    pub raw: [u16; 3],
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub unit: &'static str,
}

impl TestResult {
    pub fn passed(&self) -> bool {
        self.value >= self.min && self.value <= self.max
    }

    pub fn monitor(&self) -> String {
        mid_name(self.mid).unwrap_or_else(|| format!("monitor {:02X}", self.mid))
    }

    pub fn test(&self) -> String {
        match tid_name(self.tid) {
            Some(n) => n.to_string(),
            None if self.tid >= 0x80 => format!("maker defined test {:02X}", self.tid),
            None => format!("test {:02X}", self.tid),
        }
    }
}

fn wrong(pid: u8, payload: &[u8]) -> DecodeError {
    DecodeError::WrongReply {
        service: SERVICE_MONITOR_TESTS,
        pid,
        got: payload.to_vec(),
    }
}

pub fn decode_tests(payload: &[u8]) -> Result<Vec<TestResult>, DecodeError> {
    check_negative(SERVICE_MONITOR_TESTS, payload)?;
    if payload.first() != Some(&0x46) {
        return Err(wrong(0, payload));
    }
    let body = &payload[1..];
    let (records, rest) = body.as_chunks::<9>();
    if records.is_empty() || !rest.is_empty() {
        return Err(DecodeError::Short {
            pid: body.first().copied().unwrap_or(0),
            need: 9 * (records.len() + 1),
            got: body.len(),
        });
    }
    Ok(records
        .iter()
        .map(|r| {
            let raw = [
                u16::from_be_bytes([r[3], r[4]]),
                u16::from_be_bytes([r[5], r[6]]),
                u16::from_be_bytes([r[7], r[8]]),
            ];
            let (value, min, max, unit) = match uas(r[2]) {
                Some(x) => (x.value(raw[0]), x.value(raw[1]), x.value(raw[2]), x.unit),
                None => (
                    f64::from(raw[0]),
                    f64::from(raw[1]),
                    f64::from(raw[2]),
                    "raw",
                ),
            };
            TestResult {
                mid: r[0],
                tid: r[1],
                uas: r[2],
                raw,
                value,
                min,
                max,
                unit,
            }
        })
        .collect())
}

pub fn encode_tests(mid: u8, tests: &[TestSpec]) -> Option<Vec<u8>> {
    let mut out = vec![0x46];
    for t in tests.iter().filter(|t| t.mid == mid) {
        let x = uas(t.uas)?;
        out.extend([mid, t.tid, t.uas]);
        for v in [t.value, t.min, t.max] {
            out.extend(x.raw(v).to_be_bytes());
        }
    }
    (out.len() > 1).then_some(out)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TestSpec {
    pub mid: u8,
    pub tid: u8,
    pub uas: u8,
    pub value: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    Min,
    Max,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyTest {
    pub tid: u8,
    pub cid: u8,
    pub value: u16,
    pub limit: u16,
    pub limit_kind: LimitKind,
}

impl LegacyTest {
    pub fn passed(&self) -> bool {
        match self.limit_kind {
            LimitKind::Min => self.value >= self.limit,
            LimitKind::Max => self.value <= self.limit,
        }
    }
}

pub fn decode_legacy_tests(payloads: &[Vec<u8>]) -> Result<Vec<LegacyTest>, DecodeError> {
    let mut out = Vec::new();
    for p in payloads {
        check_negative(SERVICE_MONITOR_TESTS, p)?;
        if p.first() != Some(&0x46) {
            return Err(wrong(0, p));
        }
        if p.len() < 7 {
            return Err(DecodeError::Short {
                pid: p.get(1).copied().unwrap_or(0),
                need: 6,
                got: p.len() - 1,
            });
        }
        out.push(LegacyTest {
            tid: p[1],
            cid: p[2] & 0x7F,
            value: u16::from_be_bytes([p[3], p[4]]),
            limit: u16::from_be_bytes([p[5], p[6]]),
            limit_kind: if p[2] & 0x80 != 0 {
                LimitKind::Min
            } else {
                LimitKind::Max
            },
        });
    }
    Ok(out)
}

pub fn encode_legacy_test(t: &LegacyTest) -> Vec<u8> {
    let mut out = vec![0x46, t.tid];
    let flag = if t.limit_kind == LimitKind::Min {
        0x80
    } else {
        0
    };
    out.push(flag | (t.cid & 0x7F));
    out.extend(t.value.to_be_bytes());
    out.extend(t.limit.to_be_bytes());
    out
}

pub fn tid_name(tid: u8) -> Option<&'static str> {
    Some(match tid {
        0x01 => "rich to lean threshold voltage",
        0x02 => "lean to rich threshold voltage",
        0x03 => "low voltage for switch time",
        0x04 => "high voltage for switch time",
        0x05 => "rich to lean switch time",
        0x06 => "lean to rich switch time",
        0x07 => "minimum voltage in test cycle",
        0x08 => "maximum voltage in test cycle",
        0x09 => "time between transitions",
        0x0A => "sensor period",
        0x0B => "misfire average of last ten cycles",
        0x0C => "misfire count this cycle",
        _ => return None,
    })
}

pub fn mid_name(mid: u8) -> Option<String> {
    let n = |base: u8| mid - base + 1;
    let bank_sensor = |base: u8| {
        let i = mid - base;
        format!("bank {} sensor {}", i / 4 + 1, i % 4 + 1)
    };
    Some(match mid {
        0x01..=0x10 => format!("O2 sensor {}", bank_sensor(0x01)),
        0x21..=0x24 => format!("catalyst bank {}", n(0x21)),
        0x31..=0x34 => format!("EGR bank {}", n(0x31)),
        0x35..=0x38 => format!("VVT bank {}", n(0x35)),
        0x39 => "EVAP 0.150 inch leak".into(),
        0x3A => "EVAP 0.090 inch leak".into(),
        0x3B => "EVAP 0.040 inch leak".into(),
        0x3C => "EVAP 0.020 inch leak".into(),
        0x3D => "purge flow".into(),
        0x41..=0x50 => format!("O2 sensor heater {}", bank_sensor(0x41)),
        0x61..=0x64 => format!("heated catalyst bank {}", n(0x61)),
        0x71..=0x74 => format!("secondary air {}", n(0x71)),
        0x81..=0x84 => format!("fuel system bank {}", n(0x81)),
        0x85..=0x86 => format!("boost pressure bank {}", n(0x85)),
        0x90..=0x91 => format!("NOx absorber bank {}", n(0x90)),
        0x98..=0x99 => format!("NOx catalyst bank {}", n(0x98)),
        0xA1 => "misfire general".into(),
        0xA2..=0xAD => format!("misfire cylinder {}", mid - 0xA1),
        0xB0..=0xB1 => format!("particulate filter bank {}", n(0xB0)),
        _ => return None,
    })
}
