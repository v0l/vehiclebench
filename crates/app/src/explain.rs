use elm::{AdapterReport, Check, CheckResult, Chip, ElmError, Fault, Verdict};
use link::LinkError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub summary: String,
    pub detail: String,
}

impl Problem {
    pub fn new(summary: impl Into<String>, detail: impl Into<String>) -> Self {
        Problem {
            summary: summary.into(),
            detail: detail.into(),
        }
    }
}

fn link_hint(reason: &str) -> &'static str {
    let r = reason.to_ascii_lowercase();
    if r.contains("permission denied") {
        "Your user may not be allowed to use serial ports: add it to the dialout group, then log in again."
    } else if r.contains("no such file")
        || r.contains("not found")
        || r.contains("cannot find the file")
    {
        if cfg!(windows) {
            "The port is not there: check the cable, or pair the Bluetooth adapter and use the COM port Windows gives it (Settings, Bluetooth and devices, More Bluetooth settings, COM Ports)."
        } else {
            "The port is not there: check the cable, or bind the Bluetooth adapter to /dev/rfcomm0 first."
        }
    } else if r.contains("refused") {
        "Nothing listens at that address: join the adapter's own Wi-Fi network and check the address and port."
    } else if r.contains("timed out") || r.contains("unreachable") {
        "The address did not answer: join the adapter's own Wi-Fi network first."
    } else if r.contains("busy") {
        "Another program has the port open: close it and try again."
    } else {
        ""
    }
}

fn link_problem(source: &LinkError) -> Problem {
    match source {
        LinkError::Open { target, reason } => {
            let hint = link_hint(reason);
            let summary = if !hint.is_empty() {
                format!("Could not open {target}. {hint}")
            } else if reason.starts_with(|c: char| c.is_ascii_uppercase()) {
                format!("Could not open {target}. {reason}.")
            } else {
                format!("Could not open {target}.")
            };
            Problem::new(summary, reason.clone())
        }
        LinkError::Closed { .. } => Problem::new(
            "The adapter closed the connection. Check that it still has power, then connect again.",
            source.to_string(),
        ),
        LinkError::Timeout { waited, .. } => Problem::new(
            format!(
                "The adapter did not answer within {} ms.",
                waited.as_millis()
            ),
            source.to_string(),
        ),
        LinkError::Io(e) => Problem::new(
            "The connection to the adapter failed. Check the cable or the wireless link.",
            e.to_string(),
        ),
        LinkError::Ble(e) => Problem::new(
            "Bluetooth LE failed. Check that Bluetooth is on and the adapter is in range.",
            e.clone(),
        ),
    }
}

pub fn explain(e: &ElmError) -> Problem {
    match e {
        ElmError::Timeout {
            command, waited, ..
        } => Problem::new(
            format!(
                "No answer to {command} within {} ms. The adapter or the car is slow or asleep: raise the answer timeout in settings, or check that the ignition is on.",
                waited.as_millis()
            ),
            e.to_string(),
        ),
        ElmError::Link { source, .. } => link_problem(source),
        ElmError::Unrecognised { .. } => Problem::new(
            "This device does not answer like an ELM327 or STN adapter. Check that you picked the adapter's port and the right baud rate.",
            e.to_string(),
        ),
        ElmError::NoVehicle { .. } => Problem::new(
            "The adapter works but no car answered. Turn the ignition on and push the adapter fully into the OBD socket.",
            e.to_string(),
        ),
        ElmError::Adapter {
            command,
            fault: Fault::NoData,
        } => Problem::new(
            format!("No control unit answered {command}. The car may not support it."),
            e.to_string(),
        ),
        ElmError::Adapter { command, fault } => Problem::new(
            format!("The adapter reported a problem with {command}: {fault}."),
            e.to_string(),
        ),
        ElmError::Frame { command, .. } | ElmError::Decode { command, .. } => Problem::new(
            format!("The answer to {command} came back damaged or incomplete."),
            e.to_string(),
        ),
        ElmError::Usage(m) => Problem::new(m.clone(), String::new()),
        ElmError::Carrier { command, reason } => Problem::new(
            format!("The link failed on {command}. Check the cable and that the ignition is on."),
            reason.clone(),
        ),
    }
}

pub fn open_problem(e: &LinkError) -> Problem {
    link_problem(e)
}

fn check_words(c: &Check) -> String {
    match c.name {
        "version string" => "its version was never made by Elm Electronics".into(),
        "AT@1" => "it refuses AT@1, which every real ELM327 answers".into(),
        "v2.1 commands" => "it claims v2.1 but refuses ATCTM1, a v2.1 command".into(),
        "multi-frame read" => "it cut a long answer short".into(),
        "basic command" => format!("it refused a basic command ({})", c.detail),
        _ => c.detail.clone(),
    }
}

pub fn clone_warning(report: &AdapterReport) -> Option<String> {
    let Verdict::LikelyClone { .. } = report.verdict() else {
        return None;
    };
    let reasons: Vec<String> = report
        .checks
        .iter()
        .filter(|c| c.result == CheckResult::Fail)
        .map(check_words)
        .collect();
    Some(format!(
        "This adapter is probably a clone. It says it is {}, but {}. Reading still works: vehiclebench waits longer for answers, and long answers such as the VIN may come back cut short.",
        report.title(),
        reasons.join(", and ")
    ))
}

pub fn verdict_words(report: &AdapterReport) -> String {
    match report.verdict() {
        Verdict::Stn => {
            "An STN chip (OBDLink family). It speaks the ELM327 commands and more.".into()
        }
        Verdict::LooksGenuine => {
            "No sign of a clone was found. These checks cannot prove a chip genuine.".into()
        }
        Verdict::LikelyClone { .. } => clone_warning(report).unwrap_or_default(),
        Verdict::PassThru => {
            "A J2534 pass-thru device. It does the CAN and K-line work itself, so there are no ELM327 clone checks.".into()
        }
        Verdict::Vci => {
            "A vehicle interface that speaks its own frame protocol, not ELM327 commands, so there are no clone checks.".into()
        }
    }
}

pub fn chip_words(report: &AdapterReport) -> String {
    match &report.chip {
        Chip::Elm { version } => format!("ELM327 compatible, says v{version}"),
        Chip::Stn { firmware, .. } => format!("STN chip, {firmware}"),
        Chip::PassThru {
            device,
            firmware,
            api,
        } => format!("J2534 {device}, firmware {firmware}, API {api}"),
        Chip::Vci { device, firmware } if firmware.is_empty() => device.clone(),
        Chip::Vci { device, firmware } => format!("{device}, firmware {firmware}"),
    }
}
