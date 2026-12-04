use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Args, Subcommand};

use elm::{CanObd, ElmError};
use isotp::{CanBus, CanId};
use writes::{Function, ObdCanTarget};

use crate::Out;

pub type Channel = canif::BoxedChannel;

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

pub fn open_obd(
    bus: Box<dyn CanBus>,
    bitrate: u32,
    timeout: Duration,
) -> Result<CanObd<Channel>, ElmError> {
    canif::open_obd(bus, bitrate, "a CAN interface", timeout)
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
