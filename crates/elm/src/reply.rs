use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Searching,
    BusInitOk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    NotUnderstood,
    NoData,
    CanError,
    BusBusy,
    BusError,
    BusInitError,
    BufferFull,
    DataError,
    RxError,
    FeedbackError,
    LowVoltageReset,
    Stopped,
    UnableToConnect,
    Internal(String),
}

impl Fault {
    pub fn is_bus_fault(&self) -> bool {
        !matches!(self, Fault::NotUnderstood | Fault::Stopped)
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Fault::NotUnderstood => "the adapter did not understand the command (?)",
            Fault::NoData => "NO DATA: no ECU answered within the timeout",
            Fault::CanError => "CAN ERROR: the CAN bus could not be initialised or read",
            Fault::BusBusy => "BUS BUSY: too much traffic to send",
            Fault::BusError => "BUS ERROR: invalid signal on the bus, often wiring",
            Fault::BusInitError => "BUS INIT: ...ERROR: the K-line or KWP wake up failed",
            Fault::BufferFull => "BUFFER FULL: the adapter dropped data",
            Fault::DataError => "DATA ERROR: an answer arrived but could not be decoded",
            Fault::RxError => "<RX ERROR: a received CAN frame was damaged",
            Fault::FeedbackError => "FB ERROR: the adapter output feedback check failed",
            Fault::LowVoltageReset => "LV RESET: the adapter reset on low voltage",
            Fault::Stopped => "STOPPED: the request was interrupted",
            Fault::UnableToConnect => "UNABLE TO CONNECT: no OBD protocol answered",
            Fault::Internal(code) => return write!(f, "{code}: internal adapter error"),
        };
        f.write_str(text)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub notices: Vec<Notice>,
    pub lines: Vec<String>,
    pub fault: Option<Fault>,
}

impl Reply {
    pub fn text(&self) -> String {
        self.lines.join(" | ")
    }

    pub fn is_ok(&self) -> bool {
        self.fault.is_none() && self.lines.iter().any(|l| l == "OK")
    }

    pub fn first_line(&self) -> Option<&str> {
        self.lines.first().map(String::as_str)
    }
}

fn normalise(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

fn printable(raw: &[u8]) -> String {
    raw.iter()
        .map(|&b| match b {
            b'\r' | b'\n' => b as char,
            0x20..=0x7E => b as char,
            _ => ' ',
        })
        .collect()
}

fn line_fault(line: &str) -> Option<Fault> {
    let upper = line.to_ascii_uppercase();
    let fault = match upper.as_str() {
        "?" => Fault::NotUnderstood,
        "NO DATA" | "NODATA" => Fault::NoData,
        "CAN ERROR" => Fault::CanError,
        "BUS BUSY" => Fault::BusBusy,
        "BUS ERROR" => Fault::BusError,
        "BUFFER FULL" => Fault::BufferFull,
        "DATA ERROR" | "<DATA ERROR" => Fault::DataError,
        "FB ERROR" => Fault::FeedbackError,
        "LV RESET" => Fault::LowVoltageReset,
        "STOPPED" => Fault::Stopped,
        "UNABLE TO CONNECT" => Fault::UnableToConnect,
        _ if upper.starts_with("ERR")
            && upper.len() == 5
            && upper[3..].chars().all(|c| c.is_ascii_digit()) =>
        {
            Fault::Internal(upper)
        }
        _ if upper.ends_with("<RX ERROR") => Fault::RxError,
        _ if upper.ends_with("<DATA ERROR") => Fault::DataError,
        _ => return None,
    };
    Some(fault)
}

pub fn parse_reply(raw: &[u8], command: &str) -> Reply {
    let text = printable(raw);
    let wanted = normalise(command);
    let mut reply = Reply::default();
    let mut first = true;
    for piece in text.split(['\r', '\n']) {
        let line = piece.trim();
        if line.is_empty() {
            continue;
        }
        if first && !wanted.is_empty() && normalise(line) == wanted {
            first = false;
            continue;
        }
        first = false;
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("SEARCHING") {
            reply.notices.push(Notice::Searching);
            continue;
        }
        if let Some(rest) = upper.strip_prefix("BUS INIT:") {
            let rest = rest.trim().trim_start_matches('.').trim();
            if rest.starts_with("ERROR") {
                reply.fault = Some(Fault::BusInitError);
            } else {
                reply.notices.push(Notice::BusInitOk);
                if !rest.is_empty() && rest != "OK" {
                    reply.lines.push(rest.to_string());
                }
            }
            continue;
        }
        if let Some(fault) = line_fault(line.trim_start_matches('.').trim_start()) {
            if fault == Fault::RxError || fault == Fault::DataError {
                let kept = line.split('<').next().unwrap_or("").trim();
                if !kept.is_empty() {
                    reply.lines.push(kept.to_string());
                }
            }
            reply.fault.get_or_insert(fault);
            continue;
        }
        reply.lines.push(line.to_string());
    }
    reply
}
