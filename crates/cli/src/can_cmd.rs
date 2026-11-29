use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Args, Subcommand};

use elm::{CanObd, CanObdTiming, ElmError, ObdReads, Protocol};
use isotp::{CanBus, CanChannel, CanId, IsoTpConfig};
use writes::{Function, ObdCanTarget};

use crate::Out;

pub type Channel = CanChannel<Box<dyn CanBus>>;

#[derive(Args, Clone, Debug)]
pub struct CanArgs {
    #[command(subcommand)]
    pub command: CanCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum CanCommand {
    #[command(about = "list gs_usb and candleLight boards and the serial ports for slcan")]
    List,
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn gs_usb_lines() -> Vec<String> {
    canif::list_gs_usb()
        .iter()
        .map(|d| {
            let serial = if d.serial.is_empty() {
                String::new()
            } else {
                d.serial.clone()
            };
            format!("  gsusb:{serial}  {}", d.label())
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn gs_usb_lines() -> Vec<String> {
    Vec::new()
}

pub fn list() -> ExitCode {
    let boards = gs_usb_lines();
    if boards.is_empty() {
        println!("gs_usb boards: none found");
    } else {
        println!("gs_usb boards ({}):", boards.len());
        for b in &boards {
            println!("{b}");
        }
    }
    let ports = serialport::available_ports().unwrap_or_default();
    if ports.is_empty() {
        println!("serial ports for slcan: none found");
    } else {
        println!("serial ports for slcan ({}):", ports.len());
        for p in &ports {
            println!("  slcan:{}", p.port_name);
        }
    }
    println!(
        "a CANable with candleLight firmware shows as gs_usb, with slcan firmware as a serial port"
    );
    ExitCode::SUCCESS
}

fn protocol(extended: bool, bitrate: u32) -> Protocol {
    let number = match (extended, bitrate) {
        (false, 250_000) => 8,
        (true, 250_000) => 9,
        (false, _) => 6,
        (true, _) => 7,
    };
    let bits = if extended { 29 } else { 11 };
    Protocol {
        number,
        name: format!("ISO 15765-4 (CAN {bits}/{})", bitrate / 1000),
        auto: true,
    }
}

pub fn open_obd(
    bus: Box<dyn CanBus>,
    bitrate: u32,
    timeout: Duration,
) -> Result<CanObd<Channel>, ElmError> {
    let timing = CanObdTiming {
        first: timeout.min(Duration::from_millis(1500)),
        ..CanObdTiming::default()
    };
    let mut channel = CanChannel::new(bus, IsoTpConfig::obd_11bit(0));
    let mut last = None;
    for extended in [false, true] {
        channel.set_config(if extended {
            IsoTpConfig::obd_29bit(0x10)
        } else {
            IsoTpConfig::obd_11bit(0)
        });
        let mut obd = CanObd::new(channel, protocol(extended, bitrate)).with_timing(timing);
        match obd.obd_request(&[0x01, 0x00]) {
            Ok(_) => return Ok(obd),
            Err(e) => last = Some(e),
        }
        channel = obd.into_transport();
    }
    Err(match last {
        Some(ElmError::Adapter { fault, .. }) => ElmError::NoVehicle { fault },
        Some(e) => e,
        None => ElmError::Usage("no CAN id size to try".into()),
    })
}

pub fn clear(
    obd: &mut CanObd<Channel>,
    ecu: CanId,
    confirm: Option<CanId>,
    out: &mut Out,
) -> Result<writes::Report, ElmError> {
    let mut target = ObdCanTarget::new(obd, ecu).map_err(ElmError::Usage)?;
    crate::gated_write(&mut target, confirm, &Function::ObdClear, out).map_err(ElmError::Usage)
}

pub fn monitor(
    bus: &mut dyn CanBus,
    seconds: f64,
    limit: Option<u64>,
    out: &mut Out,
) -> Result<u64, String> {
    let start = Instant::now();
    let end = start + Duration::from_secs_f64(seconds.max(0.0));
    let mut count = 0u64;
    while Instant::now() < end && limit.is_none_or(|l| count < l) {
        let left = end.saturating_duration_since(Instant::now());
        let wait = left.min(Duration::from_millis(100));
        match bus.recv(wait).map_err(|e| e.to_string())? {
            Some(f) => {
                count += 1;
                let data: String = f.data.iter().map(|b| format!("{b:02X}")).collect();
                say!(
                    out,
                    "({:.6}) can {}#{}",
                    start.elapsed().as_secs_f64(),
                    f.id.hex(),
                    data
                );
            }
            None => continue,
        }
    }
    Ok(count)
}
