use std::time::Duration;

use nusb::MaybeFuture;
use nusb::transfer::{Buffer, Bulk, ControlIn, ControlOut, ControlType, In, Out, Recipient};
use nusb::{DeviceInfo, Endpoint, Interface};

use crate::gsusb::known_device;
use crate::gsusb_bus::GsIo;

const CONTROL_TIMEOUT: Duration = Duration::from_millis(1000);
const GS_CLASS: u8 = 0xFF;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GsUsbInfo {
    pub vid: u16,
    pub pid: u16,
    pub serial: String,
    pub product: String,
    pub name: &'static str,
}

impl GsUsbInfo {
    pub fn label(&self) -> String {
        let product = if self.product.is_empty() {
            self.name
        } else {
            self.product.as_str()
        };
        if self.serial.is_empty() {
            format!("{product} ({:04x}:{:04x})", self.vid, self.pid)
        } else {
            format!(
                "{product} ({:04x}:{:04x}, serial {})",
                self.vid, self.pid, self.serial
            )
        }
    }
}

fn info_of(d: &DeviceInfo) -> Option<GsUsbInfo> {
    let name = known_device(d.vendor_id(), d.product_id())?;
    Some(GsUsbInfo {
        vid: d.vendor_id(),
        pid: d.product_id(),
        serial: d.serial_number().unwrap_or_default().to_string(),
        product: d.product_string().unwrap_or_default().to_string(),
        name,
    })
}

pub fn list_gs_usb() -> Vec<GsUsbInfo> {
    match nusb::list_devices().wait() {
        Ok(devices) => devices.filter_map(|d| info_of(&d)).collect(),
        Err(_) => Vec::new(),
    }
}

pub struct NusbGs {
    interface: Interface,
    number: u8,
    bulk_in: Endpoint<Bulk, In>,
    bulk_out: Endpoint<Bulk, Out>,
    label: String,
}

fn open_hint(e: &nusb::Error) -> String {
    let base = e.to_string();
    if cfg!(windows) {
        format!(
            "{base}. On Windows the board needs the WinUSB driver: run Zadig, pick the gs_usb or candleLight device and install WinUSB"
        )
    } else if cfg!(target_os = "linux") {
        format!(
            "{base}. On Linux add a udev rule for the board (SUBSYSTEM==\"usb\", ATTRS{{idVendor}}==\"1d50\", ATTRS{{idProduct}}==\"606f\", MODE=\"0666\") or run as root. If the kernel gs_usb driver holds it, use socketcan instead"
        )
    } else {
        base
    }
}

impl NusbGs {
    pub fn open(serial: Option<&str>) -> Result<Self, String> {
        let devices = nusb::list_devices()
            .wait()
            .map_err(|e| format!("could not list USB devices: {e}"))?;
        let found = devices
            .filter(|d| info_of(d).is_some())
            .find(|d| serial.is_none_or(|s| d.serial_number() == Some(s)))
            .ok_or_else(|| match serial {
                Some(s) => format!("no gs_usb or candleLight device with serial {s} is plugged in"),
                None => "no gs_usb or candleLight device is plugged in. A CANable flashed with slcan firmware is a serial port, use slcan:PORT".into(),
            })?;
        let label = info_of(&found).map(|i| i.label()).unwrap_or_default();
        let device = found.open().wait().map_err(|e| open_hint(&e))?;
        let interface = device
            .detach_and_claim_interface(0)
            .wait()
            .map_err(|e| open_hint(&e))?;
        let number = interface.interface_number();
        let descriptor = interface
            .descriptor()
            .ok_or("the device has no interface descriptor")?;
        if descriptor.class() != GS_CLASS {
            return Err(format!(
                "interface 0 is class {:#04x}, not a gs_usb vendor interface",
                descriptor.class()
            ));
        }
        let (mut ep_in, mut ep_out) = (None, None);
        for ep in descriptor.endpoints() {
            if ep.transfer_type() != nusb::descriptors::TransferType::Bulk {
                continue;
            }
            if ep.address() & 0x80 != 0 {
                ep_in = ep_in.or(Some(ep.address()));
            } else {
                ep_out = ep_out.or(Some(ep.address()));
            }
        }
        let (Some(i), Some(o)) = (ep_in, ep_out) else {
            return Err("the device has no pair of bulk endpoints".into());
        };
        let bulk_in = interface
            .endpoint::<Bulk, In>(i)
            .map_err(|e| e.to_string())?;
        let bulk_out = interface
            .endpoint::<Bulk, Out>(o)
            .map_err(|e| e.to_string())?;
        Ok(NusbGs {
            interface,
            number,
            bulk_in,
            bulk_out,
            label,
        })
    }
}

impl GsIo for NusbGs {
    fn control_out(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), String> {
        self.interface
            .control_out(
                ControlOut {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Interface,
                    request,
                    value,
                    index: u16::from(self.number),
                    data,
                },
                CONTROL_TIMEOUT,
            )
            .wait()
            .map_err(|e| e.to_string())
    }

    fn control_in(&mut self, request: u8, value: u16, len: usize) -> Result<Vec<u8>, String> {
        self.interface
            .control_in(
                ControlIn {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Interface,
                    request,
                    value,
                    index: u16::from(self.number),
                    length: len as u16,
                },
                CONTROL_TIMEOUT,
            )
            .wait()
            .map_err(|e| e.to_string())
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<(), String> {
        let mut buf = Buffer::new(data.len());
        buf.extend_from_slice(data);
        let done = self.bulk_out.transfer_blocking(buf, CONTROL_TIMEOUT);
        done.status.map_err(|e| e.to_string())
    }

    fn bulk_in(&mut self, max: usize, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let packet = self.bulk_in.max_packet_size().max(1);
        let size = max.div_ceil(packet).max(1) * packet;
        let done = self.bulk_in.transfer_blocking(Buffer::new(size), timeout);
        match done.status {
            Ok(()) => Ok(Some(done.buffer[..done.actual_len].to_vec()))
                .map(|v| v.filter(|b: &Vec<u8>| !b.is_empty())),
            Err(nusb::transfer::TransferError::Cancelled) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn describe(&self) -> String {
        self.label.clone()
    }
}
