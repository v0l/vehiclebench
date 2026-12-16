use std::time::{Duration, Instant};

use isotp::CanId;
use link::{Link, LinkError};

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

pub fn hex_plain(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

pub fn frames(frames: &[isotp::CanFrame]) -> String {
    frames
        .iter()
        .map(|f| format!("{:>8}# {}", f.id, hex(&f.data)))
        .collect::<Vec<_>>()
        .join(" ")
}

pub trait LoggedLink: Link {
    fn link_name(&self) -> String;

    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkError> {
        let started = Instant::now();
        let out = Link::send(self, bytes);
        let name = self.link_name();
        match &out {
            Ok(()) => log::debug!(
                "transport {name} sent {} bytes in {} ms: {}",
                bytes.len(),
                started.elapsed().as_millis(),
                hex(bytes)
            ),
            Err(e) => log::warn!(
                "transport {name} send of {} bytes failed after {} ms: {e}",
                bytes.len(),
                started.elapsed().as_millis()
            ),
        }
        out
    }

    fn read_until(&mut self, delimiter: u8) -> Result<Vec<u8>, LinkError> {
        let started = Instant::now();
        let out = Link::read_until(self, delimiter);
        let name = self.link_name();
        match &out {
            Ok(bytes) => log::debug!(
                "transport {name} read {} bytes in {} ms: {}",
                bytes.len(),
                started.elapsed().as_millis(),
                hex(bytes)
            ),
            Err(LinkError::Timeout { partial, waited }) => log::debug!(
                "transport {name} no prompt within {} ms, {} bytes so far: {}",
                waited.as_millis(),
                partial.len(),
                hex(partial)
            ),
            Err(e) => log::warn!(
                "transport {name} read failed after {} ms: {e}",
                started.elapsed().as_millis()
            ),
        }
        out
    }

    fn read_some(&mut self, wait: Duration) -> Result<Vec<u8>, LinkError> {
        let out = Link::read_some(self, wait);
        if let Ok(bytes) = &out
            && !bytes.is_empty()
        {
            log::debug!(
                "transport {} read {} bytes: {}",
                self.link_name(),
                bytes.len(),
                hex(bytes)
            );
        }
        out
    }
}

pub fn opened(spec: &str, describe: &str) {
    log::info!("transport open {spec}: {describe}");
}

pub fn refused(spec: &str, reason: &str) {
    log::warn!("transport open {spec} refused: {reason}");
}

pub fn adapter(describe: &str, title: &str, verdict: &str) {
    log::info!("adapter {describe}: {title}, verdict: {verdict}");
}

pub fn adapter_check(name: &str, result: &str, detail: &str) {
    log::debug!("adapter check {name} {result}: {detail}");
}

pub fn protocol(describe: &str, protocol: &str) {
    log::info!("protocol {describe}: {protocol}");
}

pub fn protocol_refused(describe: &str, fault: &str) {
    log::warn!("protocol {describe} not found: {fault}");
}

pub fn request(describe: &str, bytes: &[u8]) {
    log::debug!("request {describe}: {}", hex_plain(bytes));
}

pub fn response(describe: &str, bytes: &[u8]) {
    log::debug!("response {describe}: {}", hex_plain(bytes));
}

pub fn refused_request(describe: &str, bytes: &[u8], reason: &str) {
    log::warn!(
        "refused {} {} before it was sent: {reason}",
        describe,
        hex_plain(bytes)
    );
}

pub fn write_confirmed(ecu: CanId, function: &str, reply: &[u8]) {
    log::info!("write confirmed by {ecu}: {function} {}", hex(reply));
}