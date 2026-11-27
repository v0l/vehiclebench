use std::time::Duration;

use crate::car::{Bus, Car};
use crate::profile::Profile;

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
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub delay: Duration,
    pub bytes: Vec<u8>,
}

pub struct Engine {
    pub profile: Profile,
    settings: Settings,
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
            "AT0" | "AT1" | "AT2" | "M0" | "M1" | "AL" | "NL" | "PC" | "CRA" => self.ok(),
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
                        return self.ok();
                    }
                    return self.question();
                }
                if let Some(rest) = cmd.strip_prefix("ST")
                    && rest.len() == 2
                    && u8::from_str_radix(rest, 16).is_ok()
                {
                    return self.ok();
                }
                if let Some(rest) = cmd.strip_prefix("SH")
                    && matches!(rest.len(), 3 | 6 | 8)
                    && u32::from_str_radix(rest, 16).is_ok()
                {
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

    fn connect(&mut self, car: &Car) -> Result<Connect, Vec<String>> {
        if self.settings.connected.is_some() {
            return Ok(Connect::Quiet);
        }
        let s = &mut self.settings;
        let want = s.protocol;
        let car_p = car.bus.protocol();
        if want == 0 || (s.auto && car_p != Some(want)) {
            return match car_p {
                Some(p) => {
                    s.connected = Some(p);
                    Ok(Connect::Searched)
                }
                None => Err(vec!["SEARCHING...".into(), "UNABLE TO CONNECT".into()]),
            };
        }
        if car_p == Some(want) {
            s.connected = Some(want);
            return Ok(if (3..=5).contains(&want) && !s.auto {
                Connect::BusInit
            } else {
                Connect::Quiet
            });
        }
        Err(vec![match want {
            3..=5 => "BUS INIT: ...ERROR".into(),
            6..=0xC if car.bus.is_can() => "NO DATA".into(),
            6..=0xC => "CAN ERROR".into(),
            _ => "NO DATA".into(),
        }])
    }

    fn can_lines(&self, bus: Bus, payload: &[u8]) -> Vec<String> {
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
        let sep = if self.settings.spaces { " " } else { "" };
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
        if frames.len() == 1 && payload.len() <= 7 {
            return vec![self.hex(payload)];
        }
        if !self.settings.formatting {
            return frames.into_iter().map(|f| self.hex(&f)).collect();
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
            lines.push("BUS INIT: ...OK".to_string());
        }
        match car.answer(request) {
            None => lines.push("NO DATA".into()),
            Some(messages) => {
                for m in messages {
                    if car.bus.is_can() {
                        lines.extend(self.can_lines(car.bus, &m));
                    } else {
                        lines.push(self.legacy_line(&m));
                    }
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
            self.at(rest)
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
