use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use can_net_sim::NetPort;
use isotp::{CanFrame, CanId, Fed, Reassembler};
use kline_sim::SimKLine;
use kwp::{KLine, KwpTiming, checksum, expected_len};

use crate::car::{Bus, Car};
use crate::profile::Profile;
use crate::uds_ecu::UdsEcu;

#[derive(Clone, Debug)]
struct Settings {
    echo: bool,
    linefeeds: bool,
    spaces: bool,
    headers: bool,
    formatting: bool,
    protocol: u8,
    auto: bool,
    connected: Option<u8>,
    header: Option<(u32, usize)>,
    priority: u8,
    receive_address: Option<u32>,
    responses: bool,
    flow_mode: u8,
    flow_header: Option<u32>,
    flow_data: Option<Vec<u8>>,
    init_address: u8,
    keywords: Option<(u8, u8)>,
    can_filter: Option<u32>,
    can_mask: Option<u32>,
    timeout_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            echo: true,
            linefeeds: true,
            spaces: true,
            headers: false,
            formatting: true,
            protocol: 0,
            auto: true,
            connected: None,
            header: None,
            priority: 0x18,
            receive_address: None,
            responses: true,
            flow_mode: 0,
            flow_header: None,
            flow_data: None,
            init_address: kwp::OBD_FUNCTIONAL_ADDRESS,
            keywords: None,
            can_filter: None,
            can_mask: None,
            timeout_ms: 200,
        }
    }
}

#[derive(Clone, Debug)]
struct Incoming {
    length: usize,
    data: Vec<u8>,
    next: u8,
    in_block: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub delay: Duration,
    pub bytes: Vec<u8>,
}

pub struct Engine {
    pub profile: Profile,
    settings: Settings,
    incoming: Option<Incoming>,
    kline: Option<SimKLine>,
    kline_last: Option<Instant>,
}

fn protocol_name(p: u8) -> &'static str {
    match p {
        1 => "SAE J1850 PWM",
        2 => "SAE J1850 VPW",
        3 => "ISO 9141-2",
        4 => "ISO 14230-4 (KWP 5BAUD)",
        5 => "ISO 14230-4 (KWP FAST)",
        6 => "ISO 15765-4 (CAN 11/500)",
        7 => "ISO 15765-4 (CAN 29/500)",
        8 => "ISO 15765-4 (CAN 11/250)",
        9 => "ISO 15765-4 (CAN 29/250)",
        0xA => "SAE J1939 (CAN 29/250)",
        _ => "AUTO",
    }
}

fn bus_init_text(protocol: u8, ok: bool) -> &'static str {
    match (protocol == 5, ok) {
        (true, true) => "BUS INIT: OK",
        (true, false) => "BUS INIT: ERROR",
        (false, true) => "BUS INIT: ...OK",
        (false, false) => "BUS INIT: ...ERROR",
    }
}

fn five_baud_init(line: &mut SimKLine, address: u8) -> Option<(u8, u8)> {
    line.send_5baud(address).ok()?;
    let wait = Duration::ZERO;
    if line.read_byte(wait).ok()?? != 0x55 {
        return None;
    }
    let kb1 = line.read_byte(wait).ok()??;
    let kb2 = line.read_byte(wait).ok()??;
    line.write_byte(!kb2).ok()?;
    (line.read_byte(wait).ok()?? == !address).then_some((kb1, kb2))
}

fn fast_init(line: &mut SimKLine, start: &[u8]) -> Option<(u8, u8)> {
    line.wake_up(Duration::from_millis(25), Duration::from_millis(50))
        .ok()?;
    for b in start {
        line.write_byte(*b).ok()?;
    }
    let mut bytes = Vec::new();
    while let Ok(Some(b)) = line.read_byte(Duration::ZERO) {
        bytes.push(b);
    }
    let frame = kwp::decode(&bytes).ok()?;
    match frame.data.as_slice() {
        [0xC1, kb1, kb2] => Some((*kb1, *kb2)),
        _ => None,
    }
}

fn hex_plain(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_hex(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() || !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

enum Outcome {
    Lines(Vec<String>),
    Obd { searching: bool, lines: Vec<String> },
}

#[derive(PartialEq, Eq)]
enum Connect {
    Quiet,
    Searched,
    BusInit,
}

impl Engine {
    pub fn new(profile: Profile) -> Self {
        Engine {
            profile,
            settings: Settings::default(),
            incoming: None,
            kline: None,
            kline_last: None,
        }
    }

    fn hex(&self, bytes: &[u8]) -> String {
        let sep = if self.settings.spaces { " " } else { "" };
        bytes
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(sep)
    }

    fn ok(&self) -> Outcome {
        Outcome::Lines(vec!["OK".into()])
    }

    fn question(&self) -> Outcome {
        Outcome::Lines(vec!["?".into()])
    }

    fn banner(&self) -> Vec<String> {
        self.profile.banner.iter().cloned().collect()
    }

    fn at(&mut self, cmd: &str) -> Outcome {
        let s = &mut self.settings;
        match cmd {
            "Z" | "WS" | "D" => {
                *s = Settings::default();
                Outcome::Lines(self.banner())
            }
            "I" => Outcome::Lines(self.banner()),
            "E0" => {
                s.echo = false;
                self.ok()
            }
            "E1" => {
                s.echo = true;
                self.ok()
            }
            "L0" => {
                s.linefeeds = false;
                self.ok()
            }
            "L1" => {
                s.linefeeds = true;
                self.ok()
            }
            "S0" => {
                s.spaces = false;
                self.ok()
            }
            "S1" => {
                s.spaces = true;
                self.ok()
            }
            "H0" => {
                s.headers = false;
                self.ok()
            }
            "H1" => {
                s.headers = true;
                self.ok()
            }
            "CAF0" => {
                s.formatting = false;
                self.ok()
            }
            "CAF1" => {
                s.formatting = true;
                self.ok()
            }
            "AT0" | "AT1" | "AT2" | "M0" | "M1" | "AL" | "NL" | "CFC1" | "KW0" | "KW1" => self.ok(),
            "PC" => {
                s.connected = None;
                s.keywords = None;
                self.kline = None;
                self.ok()
            }
            "CRA" | "AR" => {
                s.receive_address = None;
                s.can_filter = None;
                s.can_mask = None;
                self.ok()
            }
            "R0" => {
                s.responses = false;
                self.ok()
            }
            "R1" => {
                s.responses = true;
                self.ok()
            }
            "FCSM0" => {
                s.flow_mode = 0;
                self.ok()
            }
            "FCSM1" => {
                if s.flow_header.is_none() || s.flow_data.is_none() {
                    return self.question();
                }
                s.flow_mode = 1;
                self.ok()
            }
            "CTM1" | "CTM5" if self.profile.v21_commands => self.ok(),
            "DP" => {
                let p = s.connected.unwrap_or(s.protocol);
                let name = protocol_name(p);
                let line = if s.auto && p != 0 {
                    format!("AUTO, {name}")
                } else {
                    name.to_string()
                };
                Outcome::Lines(vec![line])
            }
            "DPN" => {
                let p = s.connected.unwrap_or(s.protocol);
                let line = if s.auto {
                    format!("A{p:X}")
                } else {
                    format!("{p:X}")
                };
                Outcome::Lines(vec![line])
            }
            "RV" => Outcome::Lines(vec![self.profile.voltage.clone()]),
            "@1" => match &self.profile.device_description {
                Some(d) => Outcome::Lines(vec![d.clone()]),
                None => self.question(),
            },
            _ => {
                if let Some(rest) = cmd.strip_prefix("SP").or_else(|| cmd.strip_prefix("TP")) {
                    let (auto, digit) = match rest.strip_prefix('A') {
                        Some(d) => (true, d),
                        None => (false, rest),
                    };
                    if let Ok(p) = u8::from_str_radix(digit, 16)
                        && p <= 0xC
                        && digit.len() == 1
                    {
                        s.protocol = p;
                        s.auto = auto || p == 0;
                        s.connected = None;
                        s.keywords = None;
                        self.kline = None;
                        return self.ok();
                    }
                    return self.question();
                }
                if let Some(rest) = cmd.strip_prefix("IIA")
                    && rest.len() == 2
                    && let Ok(v) = u8::from_str_radix(rest, 16)
                {
                    s.init_address = v;
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("ST")
                    && rest.len() == 2
                    && let Ok(v) = u8::from_str_radix(rest, 16)
                {
                    s.timeout_ms = if v == 0 { 200 } else { u64::from(v) * 4 };
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("CF")
                    && matches!(rest.len(), 3 | 8)
                    && let Ok(v) = u32::from_str_radix(rest, 16)
                {
                    s.can_filter = Some(v);
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("CM")
                    && matches!(rest.len(), 3 | 8)
                    && let Ok(v) = u32::from_str_radix(rest, 16)
                {
                    s.can_mask = Some(v);
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("SH")
                    && matches!(rest.len(), 3 | 6 | 8)
                    && let Ok(v) = u32::from_str_radix(rest, 16)
                {
                    s.header = Some((v, rest.len()));
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("CRA")
                    && matches!(rest.len(), 3 | 8)
                    && let Ok(v) = u32::from_str_radix(rest, 16)
                {
                    s.receive_address = Some(v);
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("CP")
                    && rest.len() == 2
                    && let Ok(v) = u8::from_str_radix(rest, 16)
                {
                    s.priority = v & 0x1F;
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("FCSH")
                    && matches!(rest.len(), 3 | 8)
                    && let Ok(v) = u32::from_str_radix(rest, 16)
                {
                    s.flow_header = Some(v);
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("FCSD")
                    && let Some(bytes) = parse_hex(rest)
                    && (1..=5).contains(&bytes.len())
                {
                    s.flow_data = Some(bytes);
                    return self.ok();
                }
                self.question()
            }
        }
    }

    fn st(&self, cmd: &str) -> Outcome {
        let Some(stn) = &self.profile.stn else {
            return self.question();
        };
        match cmd {
            "I" => Outcome::Lines(vec![stn.firmware.clone()]),
            "DI" => Outcome::Lines(vec![stn.device.clone()]),
            "MFR" => Outcome::Lines(vec![stn.maker.clone()]),
            _ => self.question(),
        }
    }

    fn connect(&mut self, car: &mut Car) -> Result<Connect, Vec<String>> {
        if self.settings.connected.is_some() {
            return Ok(Connect::Quiet);
        }
        let want = self.settings.protocol;
        let auto = self.settings.auto;
        let car_p = car.bus.protocol();
        if want == 0 || (auto && car_p != Some(want)) {
            return match car_p {
                Some(p) if car.bus.is_kwp() && !self.kline_init(car, p) => {
                    Err(vec!["SEARCHING...".into(), "UNABLE TO CONNECT".into()])
                }
                Some(p) => {
                    self.settings.connected = Some(p);
                    Ok(Connect::Searched)
                }
                None => Err(vec!["SEARCHING...".into(), "UNABLE TO CONNECT".into()]),
            };
        }
        if car.bus.is_kwp() && matches!(want, 4 | 5) {
            if !self.kline_init(car, want) {
                return Err(vec![bus_init_text(want, false).into()]);
            }
            self.settings.connected = Some(want);
            return Ok(if auto {
                Connect::Quiet
            } else {
                Connect::BusInit
            });
        }
        let s = &mut self.settings;
        if car_p == Some(want) {
            s.connected = Some(want);
            return Ok(if (3..=5).contains(&want) && !s.auto {
                Connect::BusInit
            } else {
                Connect::Quiet
            });
        }
        Err(vec![match want {
            3..=5 => bus_init_text(want, false).into(),
            6..=0xC if car.bus.is_can() => "NO DATA".into(),
            6..=0xC => "CAN ERROR".into(),
            _ => "NO DATA".into(),
        }])
    }

    fn kline_init(&mut self, car: &mut Car, protocol: u8) -> bool {
        let bus = car.bus;
        let ecu = car
            .kline
            .get_or_insert_with(|| Arc::new(Mutex::new(bus.kline_ecu())))
            .clone();
        let mut line = SimKLine::attach(ecu).without_echo().with_idle_bus();
        self.kline = None;
        self.settings.keywords = None;
        let keywords = match protocol {
            4 => five_baud_init(&mut line, self.settings.init_address),
            5 => {
                let start = self.kwp_frame(&[kwp::SID_START_COMMUNICATION]);
                fast_init(&mut line, &start)
            }
            _ => None,
        };
        let Some(keywords) = keywords else {
            return false;
        };
        car.bus_log.push(format!(
            "kline init protocol {protocol} key bytes {:02X} {:02X}",
            keywords.0, keywords.1
        ));
        self.settings.keywords = Some(keywords);
        self.kline = Some(line);
        self.kline_last = Some(Instant::now());
        true
    }

    fn kwp_header(&self) -> (u8, u8, u8) {
        match self.settings.header {
            Some((v, 6)) => ((v >> 16) as u8, (v >> 8) as u8, v as u8),
            _ => (0xC1, kwp::OBD_FUNCTIONAL_ADDRESS, kwp::TESTER_ADDRESS),
        }
    }

    fn kwp_frame(&self, data: &[u8]) -> Vec<u8> {
        let (fmt, target, source) = self.kwp_header();
        let mut out = if fmt & 0x0F == 0 {
            vec![fmt & 0xC0, target, source, data.len() as u8]
        } else {
            vec![(fmt & 0xC0) | data.len() as u8, target, source]
        };
        out.extend_from_slice(data);
        out.push(checksum(&out));
        out
    }

    fn kwp_line(&self, frame: &[u8]) -> String {
        match kwp::decode(frame) {
            Ok(f) if !self.settings.headers => self.hex(&f.data),
            Ok(_) => self.hex(frame),
            Err(_) => format!("{} <DATA ERROR", self.hex(frame)),
        }
    }

    fn kline_request(&mut self, request: &[u8], car: &mut Car) -> Vec<String> {
        let wakeup = Duration::from_secs(3);
        if self.kline_last.is_some_and(|t| t.elapsed() >= wakeup)
            && let Some(p) = self.settings.connected
            && !self.kline_init(car, p)
        {
            return vec!["NO DATA".into()];
        }
        let gap = KwpTiming::default().p3_min;
        if let Some(t) = self.kline_last {
            let since = t.elapsed();
            if since < gap {
                thread::sleep(gap - since);
            }
        }
        let frame = self.kwp_frame(request);
        car.bus_log.push(format!("tester {}", hex_plain(&frame)));
        let Some(line) = self.kline.as_mut() else {
            return vec!["NO DATA".into()];
        };
        for b in &frame {
            if line.write_byte(*b).is_err() {
                return vec!["BUS ERROR".into()];
            }
        }
        let mut bytes = Vec::new();
        while let Ok(Some(b)) = line.read_byte(Duration::ZERO) {
            bytes.push(b);
        }
        self.kline_last = Some(Instant::now());
        let mut lines = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let rest = &bytes[at..];
            let n = expected_len(rest).unwrap_or(rest.len()).min(rest.len());
            car.bus_log.push(format!("ecu {}", hex_plain(&rest[..n])));
            lines.push(self.kwp_line(&rest[..n]));
            at += n;
        }
        if lines.is_empty() {
            lines.push("NO DATA".into());
        }
        lines
    }

    fn kwp_obd_lines(&self, messages: Vec<Vec<u8>>) -> Vec<String> {
        let keys = kwp::KeyBytes {
            kb1: 0x8F,
            kb2: 0x8F,
        };
        messages
            .iter()
            .filter_map(|m| {
                kwp::encode(
                    m,
                    Some((kwp::Addressing::Physical, kwp::TESTER_ADDRESS, 0x10)),
                    keys,
                )
                .ok()
            })
            .map(|f| self.kwp_line(&f))
            .collect()
    }

    fn kline_at(&mut self, cmd: &str, car: &mut Car) -> Option<Outcome> {
        let line = match cmd {
            "FI" => {
                if self.settings.protocol != 5 {
                    return Some(self.question());
                }
                let ok = car.bus.is_kwp() && self.kline_init(car, 5);
                self.settings.connected = ok.then_some(5);
                bus_init_text(5, ok)
            }
            "SI" => {
                let p = self.settings.protocol;
                if !matches!(p, 3 | 4) {
                    return Some(self.question());
                }
                let ok = match (p, car.bus) {
                    (3, Bus::Iso9141) => true,
                    (4, bus) if bus.is_kwp() => self.kline_init(car, 4),
                    _ => false,
                };
                self.settings.connected = ok.then_some(p);
                bus_init_text(p, ok)
            }
            "KW" => {
                return Some(match self.settings.keywords {
                    Some((a, b)) => Outcome::Lines(vec![format!("1:{a:02X} 2:{b:02X}")]),
                    None => self.question(),
                });
            }
            _ => return None,
        };
        Some(Outcome::Lines(vec![line.to_string()]))
    }

    fn can_lines(&self, bus: Bus, payload: &[u8]) -> Vec<String> {
        let sep = if self.settings.spaces { " " } else { "" };
        let header = match bus {
            Bus::Can29 => {
                if self.settings.spaces {
                    "18 DA F1 10".to_string()
                } else {
                    "18DAF110".to_string()
                }
            }
            _ => "7E8".to_string(),
        };
        let drop_rest = self.profile.drops_consecutive_frames;
        let mut frames: Vec<Vec<u8>> = Vec::new();
        if payload.len() <= 7 {
            let mut f = vec![payload.len() as u8];
            f.extend_from_slice(payload);
            frames.push(f);
        } else {
            let len = payload.len();
            let mut f = vec![0x10 | ((len >> 8) as u8 & 0x0F), len as u8];
            f.extend_from_slice(&payload[..6]);
            frames.push(f);
            for (i, chunk) in payload[6..].chunks(7).enumerate() {
                let mut f = vec![0x20 | ((i as u8 + 1) & 0x0F)];
                f.extend_from_slice(chunk);
                frames.push(f);
            }
            if drop_rest {
                frames.truncate(1);
            }
        }
        if self.settings.headers {
            return frames
                .into_iter()
                .map(|mut f| {
                    f.resize(8, 0);
                    format!("{header}{sep}{}", self.hex(&f))
                })
                .collect();
        }
        if !self.settings.formatting {
            return frames
                .into_iter()
                .map(|mut f| {
                    f.resize(8, 0);
                    self.hex(&f)
                })
                .collect();
        }
        if frames.len() == 1 && payload.len() <= 7 {
            return vec![self.hex(payload)];
        }
        let mut lines = vec![format!("{:03X}", payload.len())];
        let mut rest: Vec<u8> = payload.to_vec();
        let first: Vec<u8> = rest.drain(..6).collect();
        lines.push(format!("0:{sep}{}", self.hex(&first)));
        let mut n = 1u8;
        while !rest.is_empty() && !drop_rest {
            let take = rest.len().min(7);
            let mut chunk: Vec<u8> = rest.drain(..take).collect();
            chunk.resize(7, 0);
            lines.push(format!("{:X}:{sep}{}", n & 0x0F, self.hex(&chunk)));
            n = n.wrapping_add(1);
        }
        lines
    }

    fn legacy_line(&self, payload: &[u8]) -> String {
        if !self.settings.headers {
            return self.hex(payload);
        }
        let mut f = vec![0x48, 0x6B, 0x10];
        f.extend_from_slice(payload);
        let sum = f.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        f.push(sum);
        self.hex(&f)
    }

    fn target_id(&self, bus: Bus) -> u32 {
        match self.settings.header {
            None => bus.functional_id(),
            Some((v, 8)) => v & 0x1FFF_FFFF,
            Some((v, 6)) if bus.is_29bit() => (u32::from(self.settings.priority) << 24) | v,
            Some((v, _)) => v & 0x7FF,
        }
    }

    fn id_text(&self, bus: Bus, id: u32) -> String {
        if !bus.is_29bit() {
            return format!("{id:03X}");
        }
        let b = id.to_be_bytes();
        if self.settings.spaces {
            format!("{:02X} {:02X} {:02X} {:02X}", b[0], b[1], b[2], b[3])
        } else {
            format!("{id:08X}")
        }
    }

    fn raw_line(&self, bus: Bus, id: u32, data: &[u8]) -> String {
        let mut f = data.to_vec();
        f.resize(8, 0);
        if self.settings.headers {
            let sep = if self.settings.spaces { " " } else { "" };
            format!("{}{sep}{}", self.id_text(bus, id), self.hex(&f))
        } else {
            self.hex(&f)
        }
    }

    fn ecu_flow_control(&self, car: &Car) -> Option<Vec<u8>> {
        let uds = car.uds.as_ref()?;
        if uds.drop_flow_control {
            return None;
        }
        Some(vec![0x30, uds.block_size, uds.st_min])
    }

    fn dispatch(&self, target: u32, request: &[u8], car: &mut Car) -> Option<Vec<Vec<u8>>> {
        let bus = car.bus;
        if target != bus.functional_id() && target != bus.request_id() {
            return None;
        }
        let service = *request.first()?;
        if let Some(uds) = car.uds.as_mut()
            && UdsEcu::handles(service)
        {
            return uds.handle(request, std::time::Instant::now());
        }
        car.answer(request)
    }

    fn answer_lines(&mut self, messages: Option<Vec<Vec<u8>>>, car: &mut Car) -> Vec<String> {
        let bus = car.bus;
        let filtered = self
            .settings
            .receive_address
            .is_some_and(|ra| ra != bus.response_id());
        let messages = match messages {
            Some(m) if !m.is_empty() && !filtered => m,
            _ => return vec!["NO DATA".into()],
        };
        let late = car
            .uds
            .as_ref()
            .is_some_and(|u| u.answer_after_adapter_gives_up);
        let is_pending = |m: &Vec<u8>| m.len() == 3 && m[0] == 0x7F && m[2] == 0x78;
        let messages: Vec<Vec<u8>> = if late && messages.iter().any(is_pending) {
            messages.into_iter().filter(is_pending).collect()
        } else {
            messages
        };
        if messages.is_empty() {
            return vec!["NO DATA".into()];
        }
        let mut lines = Vec::new();
        for m in messages {
            car.bus_log.push(format!("ecu {}", hex_plain(&m)));
            if m.len() > 7 {
                let fc_id = if self.settings.flow_mode == 1 {
                    self.settings.flow_header.unwrap_or(bus.request_id())
                } else {
                    bus.request_id()
                };
                let fc_data = if self.settings.flow_mode != 0 {
                    self.settings.flow_data.clone().unwrap_or(vec![0x30, 0, 0])
                } else {
                    vec![0x30, 0, 0]
                };
                car.bus_log
                    .push(format!("fc {:X} {}", fc_id, hex_plain(&fc_data)));
            }
            lines.extend(self.can_lines(bus, &m));
        }
        lines
    }

    fn can_request(&mut self, request: &[u8], car: &mut Car) -> Vec<String> {
        let bus = car.bus;
        let target = self.target_id(bus);
        car.bus_log
            .push(format!("tester {:X} {}", target, hex_plain(request)));
        if self.settings.formatting {
            if request.len() > 7 {
                return vec!["?".into()];
            }
            let messages = self.dispatch(target, request, car);
            return self.answer_lines(messages, car);
        }
        let Some(&pci) = request.first() else {
            return vec!["?".into()];
        };
        let respond = self.settings.responses;
        let listening = target == bus.functional_id() || target == bus.request_id();
        match pci >> 4 {
            0 => {
                let len = usize::from(pci & 0x0F);
                if len == 0 || len > 7 || request.len() < 1 + len {
                    return vec!["NO DATA".into()];
                }
                self.incoming = None;
                let messages = self.dispatch(target, &request[1..1 + len], car);
                if !respond {
                    return Vec::new();
                }
                self.answer_lines(messages, car)
            }
            1 if listening && request.len() >= 2 => {
                let length = (usize::from(pci & 0x0F) << 8) | usize::from(request[1]);
                self.incoming = Some(Incoming {
                    length,
                    data: request[2..].iter().copied().take(length).collect(),
                    next: 1,
                    in_block: 0,
                });
                let fc = self.ecu_flow_control(car);
                self.flow_reply(bus, fc.as_deref(), respond)
            }
            2 if listening => {
                let Some(mut inc) = self.incoming.take() else {
                    return if respond {
                        vec!["NO DATA".into()]
                    } else {
                        Vec::new()
                    };
                };
                if pci & 0x0F != inc.next {
                    return if respond {
                        vec!["NO DATA".into()]
                    } else {
                        Vec::new()
                    };
                }
                let want = inc.length - inc.data.len();
                inc.data
                    .extend(request[1..].iter().copied().take(want.min(7)));
                inc.next = (inc.next + 1) & 0x0F;
                if inc.data.len() >= inc.length {
                    let messages = self.dispatch(target, &inc.data, car);
                    if !respond {
                        return Vec::new();
                    }
                    return self.answer_lines(messages, car);
                }
                inc.in_block = inc.in_block.wrapping_add(1);
                let fc = self.ecu_flow_control(car);
                let block = fc.as_ref().map(|f| f[1]).unwrap_or(0);
                let boundary = block != 0 && inc.in_block == block;
                if boundary {
                    inc.in_block = 0;
                }
                self.incoming = Some(inc);
                if boundary {
                    return self.flow_reply(bus, fc.as_deref(), respond);
                }
                if respond {
                    vec!["NO DATA".into()]
                } else {
                    Vec::new()
                }
            }
            _ => {
                if respond {
                    vec!["NO DATA".into()]
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn flow_reply(&self, bus: Bus, fc: Option<&[u8]>, respond: bool) -> Vec<String> {
        let filtered = self
            .settings
            .receive_address
            .is_some_and(|ra| ra != bus.response_id());
        if !respond {
            return Vec::new();
        }
        match fc {
            Some(fc) if !filtered => vec![self.raw_line(bus, bus.response_id(), fc)],
            _ => vec!["NO DATA".into()],
        }
    }

    fn net_accepts(&self, bus: Bus, id: u32, monitor: bool) -> bool {
        let s = &self.settings;
        if let Some(ra) = s.receive_address {
            return id == ra;
        }
        if s.can_filter.is_some() || s.can_mask.is_some() {
            let full = if bus.is_29bit() { 0x1FFF_FFFF } else { 0x7FF };
            let mask = s.can_mask.unwrap_or(full);
            return id & mask == s.can_filter.unwrap_or(0) & mask;
        }
        if monitor {
            return true;
        }
        if bus.is_29bit() {
            id & 0x1FFF_FF00 == 0x18DA_F100
        } else {
            (0x7E8..=0x7EF).contains(&id)
        }
    }

    fn can_id(bus: Bus, raw: u32) -> CanId {
        if bus.is_29bit() {
            CanId::extended(raw)
        } else {
            CanId::standard(raw)
        }
    }

    fn net_flow_control(&self, port: &NetPort, bus: Bus, from: u32) {
        let s = &self.settings;
        let partner = if bus.is_29bit() {
            0x18DA_0000 | ((from & 0xFF) << 8) | ((from >> 8) & 0xFF)
        } else {
            from.wrapping_sub(8)
        };
        let id = match (s.flow_mode, s.flow_header) {
            (1, Some(h)) => h,
            _ => partner,
        };
        let mut data = match (&s.flow_data, s.flow_mode) {
            (Some(d), 1 | 2) => d.clone(),
            _ => vec![0x30, 0, 0],
        };
        data.resize(8, 0);
        port.send_frame(CanFrame::new(Self::can_id(bus, id), &data));
    }

    fn net_exchange(&self, port: &NetPort, bus: Bus, frame: &[u8]) -> Vec<(u32, Vec<u8>)> {
        let target = self.target_id(bus);
        port.drain();
        port.set_listening(true);
        port.send_frame(CanFrame::new(Self::can_id(bus, target), frame));
        if !self.settings.responses {
            port.set_listening(false);
            return Vec::new();
        }
        let gap = Duration::from_millis(40.min(self.settings.timeout_ms));
        let mut deadline = Instant::now() + Duration::from_millis(self.settings.timeout_ms);
        let mut out = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let Some((_, f)) = port.recv_frame(left) else {
                break;
            };
            let raw = f.id.raw();
            if !self.net_accepts(bus, raw, false) {
                continue;
            }
            let pci = f.data.first().copied().unwrap_or(0);
            if pci >> 4 == 1 {
                self.net_flow_control(port, bus, raw);
            }
            let pending =
                pci >> 4 == 0 && f.data.len() >= 4 && f.data[1] == 0x7F && f.data[3] == 0x78;
            deadline = Instant::now() + if pending { Duration::from_secs(5) } else { gap };
            out.push((raw, f.data));
        }
        port.set_listening(false);
        out
    }

    fn frame_text(&self, bus: Bus, id: u32, data: &[u8]) -> String {
        if self.settings.headers {
            let sep = if self.settings.spaces { " " } else { "" };
            format!("{}{sep}{}", self.id_text(bus, id), self.hex(data))
        } else {
            self.hex(data)
        }
    }

    fn net_request(&mut self, request: &[u8], port: &NetPort, bus: Bus) -> Vec<String> {
        if self.settings.formatting && request.len() > 7 {
            return vec!["?".into()];
        }
        if request.is_empty() {
            return vec!["?".into()];
        }
        let frame = if self.settings.formatting {
            let mut f = vec![request.len() as u8];
            f.extend_from_slice(request);
            f.resize(8, 0);
            f
        } else {
            request.to_vec()
        };
        let frames = self.net_exchange(port, bus, &frame);
        if !self.settings.responses {
            return Vec::new();
        }
        if frames.is_empty() {
            return vec!["NO DATA".into()];
        }
        let drop_rest = self.profile.drops_consecutive_frames;
        let mut lines = Vec::new();
        if !self.settings.formatting {
            for (id, data) in &frames {
                lines.push(self.frame_text(bus, *id, data));
            }
            return lines;
        }
        if self.settings.headers {
            for (id, data) in &frames {
                let kind = data.first().map_or(0, |p| p >> 4);
                if kind == 3 || (drop_rest && kind == 2) {
                    continue;
                }
                lines.push(self.frame_text(bus, *id, data));
            }
            return lines;
        }
        let sep = if self.settings.spaces { " " } else { "" };
        let mut parts: BTreeMap<u32, Reassembler> = BTreeMap::new();
        for (id, data) in &frames {
            let kind = data.first().map_or(0, |p| p >> 4);
            if kind == 1 {
                let length = (usize::from(data[0] & 0x0F) << 8) | usize::from(data[1]);
                lines.push(format!("{length:03X}"));
                lines.push(format!("0:{sep}{}", self.hex(&data[2..])));
            } else if kind == 2 && !drop_rest {
                lines.push(format!(
                    "{:X}:{sep}{}",
                    data[0] & 0x0F,
                    self.hex(&data[1..])
                ));
            }
            let r = parts.entry(*id).or_default();
            if let Ok(Fed::Message(payload)) = r.feed(Self::can_id(bus, *id), data)
                && kind == 0
            {
                lines.push(self.hex(&payload));
            }
        }
        lines
    }

    pub fn monitor_line(&self, bus: Bus, id: u32, data: &[u8]) -> Option<String> {
        self.net_accepts(bus, id, true)
            .then(|| self.frame_text(bus, id, data))
    }

    pub fn eol(&self) -> &'static str {
        if self.settings.linefeeds {
            "\r\n"
        } else {
            "\r"
        }
    }

    pub fn echo(&self, raw_line: &str) -> Vec<u8> {
        if self.settings.echo {
            format!("{raw_line}{}", self.eol()).into_bytes()
        } else {
            Vec::new()
        }
    }

    fn obd(&mut self, request: &[u8], car: &mut Car) -> Outcome {
        let connect = match self.connect(car) {
            Ok(c) => c,
            Err(lines) => {
                let searching = lines.first().is_some_and(|l| l.starts_with("SEARCHING"));
                let lines = if searching {
                    lines[1..].to_vec()
                } else {
                    lines
                };
                return Outcome::Obd { searching, lines };
            }
        };
        let searching = connect == Connect::Searched;
        let mut lines = Vec::new();
        if connect == Connect::BusInit {
            let p = self.settings.connected.unwrap_or(3);
            lines.push(bus_init_text(p, true).to_string());
        }
        if car.bus.is_can() {
            if let Some(port) = car.network.clone() {
                lines.extend(self.net_request(request, &port, car.bus));
                return Outcome::Obd { searching, lines };
            }
            lines.extend(self.can_request(request, car));
            return Outcome::Obd { searching, lines };
        }
        if car.bus.is_kwp() {
            if request.len() > 7 {
                return Outcome::Lines(vec!["?".into()]);
            }
            if request[0] <= 0x0A {
                match car.answer(request) {
                    Some(m) if !m.is_empty() => lines.extend(self.kwp_obd_lines(m)),
                    _ => lines.push("NO DATA".into()),
                }
            } else {
                lines.extend(self.kline_request(request, car));
            }
            return Outcome::Obd { searching, lines };
        }
        match car.answer(request) {
            None => lines.push("NO DATA".into()),
            Some(messages) => {
                for m in messages {
                    lines.push(self.legacy_line(&m));
                }
            }
        }
        Outcome::Obd { searching, lines }
    }

    fn frame(&self, lines: &[String]) -> Vec<u8> {
        let eol = if self.settings.linefeeds {
            "\r\n"
        } else {
            "\r"
        };
        let mut out = String::new();
        for l in lines {
            out.push_str(l);
            out.push_str(eol);
        }
        out.push_str(eol);
        out.into_bytes()
    }

    pub fn handle(&mut self, raw_line: &str, car: &mut Car) -> Vec<Chunk> {
        let mut chunks = Vec::new();
        let echo = if self.settings.echo {
            let eol = if self.settings.linefeeds {
                "\r\n"
            } else {
                "\r"
            };
            format!("{raw_line}{eol}").into_bytes()
        } else {
            Vec::new()
        };
        let cmd: String = raw_line
            .chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_uppercase)
            .collect();
        let is_reset = matches!(cmd.as_str(), "ATZ" | "ATWS" | "ATD");
        let outcome = if let Some(answer) = &self.profile.answers_everything_with {
            Outcome::Lines(vec![answer.clone()])
        } else if cmd.is_empty() {
            Outcome::Lines(Vec::new())
        } else if let Some(rest) = cmd.strip_prefix("AT") {
            match self.kline_at(rest, car) {
                Some(o) => o,
                None => self.at(rest),
            }
        } else if let Some(rest) = cmd.strip_prefix("ST") {
            self.st(rest)
        } else {
            match parse_hex(&cmd) {
                Some(req) => self.obd(&req, car),
                None => self.question(),
            }
        };
        let mut head = echo;
        match outcome {
            Outcome::Lines(lines) => {
                let delay = if is_reset {
                    self.profile.reset_delay
                } else {
                    Duration::ZERO
                };
                if is_reset {
                    head.extend_from_slice(b"\r\r");
                }
                chunks.push(Chunk {
                    delay: Duration::ZERO,
                    bytes: head,
                });
                let mut body = self.frame(&lines);
                body.push(b'>');
                chunks.push(Chunk { delay, bytes: body });
            }
            Outcome::Obd { searching, lines } => {
                if searching {
                    let eol: &[u8] = if self.settings.linefeeds {
                        b"\r\n"
                    } else {
                        b"\r"
                    };
                    head.extend_from_slice(b"SEARCHING...");
                    head.extend_from_slice(eol);
                }
                chunks.push(Chunk {
                    delay: Duration::ZERO,
                    bytes: head,
                });
                let delay = self.profile.reply_delay
                    + if searching {
                        self.profile.search_delay
                    } else {
                        Duration::ZERO
                    };
                let mut body = self.frame(&lines);
                body.push(b'>');
                chunks.push(Chunk { delay, bytes: body });
            }
        }
        chunks.retain(|c| !c.bytes.is_empty());
        chunks
    }
}
