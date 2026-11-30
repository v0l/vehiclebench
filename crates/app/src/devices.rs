use std::sync::Arc;
use std::time::Duration;

use link::{BluetoothState, BtDevice, Link, LinkError, UsbDeviceInfo};

use crate::target::Kind;

pub trait Devices: Send + Sync {
    fn kinds(&self) -> Vec<Kind>;
    fn bluetooth(&self) -> BluetoothState;
    fn ask_bluetooth(&self);
    fn paired(&self) -> Result<Vec<BtDevice>, String>;
    fn usb(&self) -> Vec<UsbDeviceInfo>;
    fn ask_usb(&self, name: &str);
    fn lists_ble(&self) -> bool;
    fn ble_missing(&self) -> Option<String> {
        None
    }
    fn ble_scan(&self, scan: Duration) -> Result<Vec<BtDevice>, String>;
    fn open_bluetooth(&self, address: &str) -> Result<Box<dyn Link>, LinkError>;
    fn open_usb(&self, name: &str, baud: u32) -> Result<Box<dyn Link>, LinkError>;
    fn open_ble(&self, name: &str, scan: Duration) -> Result<Box<dyn Link>, LinkError>;
    fn open_slcan(&self, port: &str, baud: u32) -> Result<Box<dyn Link>, LinkError> {
        Ok(Box::new(link::open_serial(port, baud)?))
    }
    fn open_gsusb(
        &self,
        serial: &str,
        _config: canif::GsUsbConfig,
    ) -> Result<Box<dyn isotp::CanBus>, LinkError> {
        Err(unsupported(
            format!("gs_usb {serial}"),
            "this build cannot open gs_usb boards",
        ))
    }
    fn gs_usb_boards(&self) -> Vec<GsBoard> {
        Vec::new()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GsBoard {
    pub id: String,
    pub label: String,
}

pub type SharedDevices = Arc<dyn Devices>;

fn unsupported(target: String, reason: &str) -> LinkError {
    LinkError::Open {
        target,
        reason: reason.into(),
    }
}

pub struct Desktop;

impl Devices for Desktop {
    fn kinds(&self) -> Vec<Kind> {
        vec![
            Kind::Sim,
            Kind::Xtool,
            Kind::Serial,
            Kind::Wifi,
            Kind::Ble,
            Kind::J2534,
            Kind::Slcan,
            Kind::GsUsb,
            Kind::Doip,
        ]
    }
    fn bluetooth(&self) -> BluetoothState {
        BluetoothState::NoAdapter
    }
    fn ask_bluetooth(&self) {}
    fn paired(&self) -> Result<Vec<BtDevice>, String> {
        Ok(Vec::new())
    }
    fn usb(&self) -> Vec<UsbDeviceInfo> {
        Vec::new()
    }
    fn ask_usb(&self, _name: &str) {}
    fn lists_ble(&self) -> bool {
        false
    }
    fn ble_missing(&self) -> Option<String> {
        (!link::BLE_SUPPORTED).then(|| {
            if cfg!(windows) {
                "this build has no Bluetooth LE. Pair the adapter as Bluetooth classic and use its COM port, or rebuild with the ble feature"
            } else {
                "this build has no Bluetooth LE. Pair the adapter as Bluetooth classic and bind it to /dev/rfcomm0, or rebuild with the ble feature"
            }
            .into()
        })
    }
    fn ble_scan(&self, _scan: Duration) -> Result<Vec<BtDevice>, String> {
        Ok(Vec::new())
    }
    fn open_bluetooth(&self, address: &str) -> Result<Box<dyn Link>, LinkError> {
        Err(unsupported(
            format!("Bluetooth classic {address}"),
            if cfg!(windows) {
                "on a computer, pair the adapter in Windows settings and pick its COM port as a serial port"
            } else {
                "on a computer, bind the adapter to /dev/rfcomm0 and pick it as a serial port"
            },
        ))
    }
    fn open_usb(&self, name: &str, _baud: u32) -> Result<Box<dyn Link>, LinkError> {
        Err(unsupported(
            format!("USB {name}"),
            if cfg!(windows) {
                "on a computer, USB adapters are serial ports such as COM3"
            } else {
                "on a computer, USB adapters are serial ports such as /dev/ttyUSB0"
            },
        ))
    }
    #[cfg(feature = "ble")]
    fn open_ble(&self, name: &str, scan: Duration) -> Result<Box<dyn Link>, LinkError> {
        Ok(Box::new(link::open_ble(name, scan)?))
    }
    #[cfg(not(feature = "ble"))]
    fn open_ble(&self, name: &str, _scan: Duration) -> Result<Box<dyn Link>, LinkError> {
        Err(unsupported(
            format!("Bluetooth LE {name}"),
            "this build has no Bluetooth LE",
        ))
    }
    #[cfg(not(target_os = "android"))]
    fn open_gsusb(
        &self,
        serial: &str,
        config: canif::GsUsbConfig,
    ) -> Result<Box<dyn isotp::CanBus>, LinkError> {
        let target = if serial.is_empty() {
            "gs_usb board".to_string()
        } else {
            format!("gs_usb {serial}")
        };
        let io = canif::NusbGs::open((!serial.is_empty()).then_some(serial)).map_err(|reason| {
            LinkError::Open {
                target: target.clone(),
                reason,
            }
        })?;
        let bus = canif::GsUsbBus::open(io, config).map_err(|e| LinkError::Open {
            target,
            reason: e.to_string(),
        })?;
        Ok(Box::new(bus))
    }
    #[cfg(not(target_os = "android"))]
    fn gs_usb_boards(&self) -> Vec<GsBoard> {
        canif::list_gs_usb()
            .into_iter()
            .map(|d| GsBoard {
                id: d.serial.clone(),
                label: d.label(),
            })
            .collect()
    }
}

#[cfg(target_os = "android")]
pub struct Android;

#[cfg(target_os = "android")]
impl Devices for Android {
    fn kinds(&self) -> Vec<Kind> {
        vec![
            Kind::Sim,
            Kind::Xtool,
            Kind::Bluetooth,
            Kind::Usb,
            Kind::Ble,
            Kind::Wifi,
            Kind::Slcan,
            Kind::GsUsb,
            Kind::Doip,
        ]
    }
    fn bluetooth(&self) -> BluetoothState {
        link::android::bluetooth_state()
    }
    fn ask_bluetooth(&self) {
        if let Err(e) = link::android::ask_bluetooth() {
            log::warn!("ask for Bluetooth: {e}");
        }
    }
    fn paired(&self) -> Result<Vec<BtDevice>, String> {
        link::android::bonded_devices()
    }
    fn usb(&self) -> Vec<UsbDeviceInfo> {
        link::android::usb_devices().unwrap_or_else(|e| {
            log::warn!("USB list: {e}");
            Vec::new()
        })
    }
    fn ask_usb(&self, name: &str) {
        if let Err(e) = link::android::ask_usb(name) {
            log::warn!("ask for USB: {e}");
        }
    }
    fn lists_ble(&self) -> bool {
        true
    }
    fn ble_scan(&self, scan: Duration) -> Result<Vec<BtDevice>, String> {
        link::android::ble_scan(scan)
    }
    fn open_bluetooth(&self, address: &str) -> Result<Box<dyn Link>, LinkError> {
        Ok(Box::new(link::android::open_rfcomm(address)?))
    }
    fn open_usb(&self, name: &str, baud: u32) -> Result<Box<dyn Link>, LinkError> {
        Ok(Box::new(link::android::open_usb(name, baud)?))
    }
    fn open_ble(&self, name: &str, scan: Duration) -> Result<Box<dyn Link>, LinkError> {
        Ok(Box::new(link::android::open_ble(name, scan)?))
    }
    fn open_slcan(&self, port: &str, baud: u32) -> Result<Box<dyn Link>, LinkError> {
        Ok(Box::new(link::android::open_usb(port, baud)?))
    }
    fn open_gsusb(
        &self,
        serial: &str,
        config: canif::GsUsbConfig,
    ) -> Result<Box<dyn isotp::CanBus>, LinkError> {
        let target = if serial.is_empty() {
            "gs_usb board".to_string()
        } else {
            format!("gs_usb {serial}")
        };
        let board = self
            .usb()
            .into_iter()
            .find(|d| {
                canif::known_device(d.vid, d.pid).is_some()
                    && (serial.is_empty() || d.name == serial)
            })
            .ok_or_else(|| LinkError::Open {
                target: target.clone(),
                reason: "no gs_usb or candleLight board is plugged in".into(),
            })?;
        let io = link::android::open_usb_io(&board.name)?;
        let bus = canif::GsUsbBus::open(canif::UsbIoGs::new(io, usb_label(&board)), config)
            .map_err(|e| LinkError::Open {
                target,
                reason: e.to_string(),
            })?;
        Ok(Box::new(bus))
    }
    fn gs_usb_boards(&self) -> Vec<GsBoard> {
        self.usb()
            .into_iter()
            .filter(|d| canif::known_device(d.vid, d.pid).is_some())
            .map(|d| GsBoard {
                label: usb_label(&d),
                id: d.name,
            })
            .collect()
    }
}

pub fn platform() -> SharedDevices {
    #[cfg(target_os = "android")]
    return Arc::new(Android);
    #[cfg(not(target_os = "android"))]
    Arc::new(Desktop)
}

pub fn usb_label(d: &UsbDeviceInfo) -> String {
    let chip = link::chip_for(d.vid, d.pid, d.cdc)
        .map(|c| c.name())
        .unwrap_or("unknown chip");
    let name = if d.product.is_empty() {
        "USB device"
    } else {
        d.product.as_str()
    };
    format!("{name} ({:04x}:{:04x}, {chip})", d.vid, d.pid)
}

pub fn bt_label(d: &BtDevice) -> String {
    if d.name.is_empty() {
        d.address.clone()
    } else {
        format!("{} {}", d.name, d.address)
    }
}
