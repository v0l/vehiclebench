use egui::Ui;
use egui_bench::prelude::*;
use link::BluetoothState;

use super::{App, BAUDS, CAN_BITRATES};
use crate::adapter::{self, BtEntry};
use crate::cansys;
use crate::devices::usb_label;
use crate::target::{BtCarrier, CanVia, Protocol, XTOOL_SIM_PREFIX, list_ports};

const PROTOCOLS: [(Protocol, &str); 3] = [
    (Protocol::Auto, "detect it"),
    (Protocol::Elm, "ELM327 or STN"),
    (Protocol::Xtool, "XTOOL A30M"),
];

const CARRIERS: [(BtCarrier, &str); 3] = [
    (BtCarrier::Auto, "let the app pick"),
    (BtCarrier::Classic, "classic serial (SPP)"),
    (BtCarrier::Ble, "Bluetooth LE"),
];

impl App {
    pub(super) fn migrate_target(&mut self) {
        if self.target.kind.is_legacy() {
            self.target = self.target.migrated();
        }
    }

    fn advanced_toggle(&mut self, ui: &mut Ui) {
        if toggle(ui, "advanced", self.advanced).clicked() {
            self.advanced = !self.advanced;
        }
    }

    fn protocol_rows(&mut self, ui: &mut Ui, name: &str) {
        reading(
            ui,
            "detected",
            adapter::shown_protocol(self.target.protocol, name),
        );
        if self.advanced {
            row(ui, "protocol", |ui| {
                choice(
                    ui,
                    "adapter protocol",
                    &mut self.target.protocol,
                    PROTOCOLS.iter().map(|(p, l)| (*p, l.to_string())),
                );
            });
        }
    }

    fn bluetooth_state_rows(&mut self, ui: &mut Ui) -> bool {
        let missing = self.devices.ble_missing();
        let (text, key) = match self.phone.bluetooth {
            BluetoothState::Ready => return true,
            BluetoothState::NoAdapter => (
                missing.unwrap_or_else(|| "this phone has no Bluetooth".into()),
                None,
            ),
            BluetoothState::Denied => (
                "Vehiclebench may not use Bluetooth yet. Allow Nearby devices to list and connect adapters.".into(),
                Some("allow Bluetooth"),
            ),
            BluetoothState::Off => ("Bluetooth is off".into(), Some("turn Bluetooth on")),
        };
        status(ui, false, &text);
        if let Some(label) = key
            && ui
                .add(Key::new(label).outline(VALUE).min_width(160.0))
                .clicked()
        {
            self.devices.ask_bluetooth();
            self.phone.checked = None;
        }
        false
    }

    pub fn bluetooth_entries(&self) -> Vec<BtEntry> {
        let paired = self.phone.paired.clone().unwrap_or_default();
        let seen = match &self.phone.seen {
            Some(Ok(s)) => s.clone(),
            _ => Vec::new(),
        };
        adapter::merge(&paired, &seen)
    }

    pub(super) fn bluetooth_rows(&mut self, ui: &mut Ui) {
        let ready = self.bluetooth_state_rows(ui);
        let scanning = self.scanning();
        ui.horizontal_wrapped(|ui| {
            let label = if scanning { "scanning" } else { "scan" };
            if ui
                .add(
                    Key::new(label)
                        .outline(VALUE)
                        .min_width(100.0)
                        .enabled(!scanning && ready),
                )
                .clicked()
            {
                self.start_ble_scan();
            }
        });
        if let Some(Err(e)) = &self.phone.seen {
            status(ui, false, &format!("the scan failed: {e}"));
        }
        if let Err(e) = &self.phone.paired {
            status(ui, false, &format!("could not list paired adapters: {e}"));
        }
        let entries = self.bluetooth_entries();
        let current = self.target.bluetooth.trim().to_string();
        row(ui, "adapter", |ui| {
            let mut options: Vec<(String, String)> = entries
                .iter()
                .map(|e| (e.address.clone(), format!("{} ({})", e.label(), e.badge())))
                .collect();
            if !current.is_empty() && !entries.iter().any(|e| e.address == current) {
                options.push((current.clone(), self.target.describe()));
            }
            if options.is_empty() {
                options.push((String::new(), "no adapters found".into()));
            } else if current.is_empty() {
                options.insert(
                    0,
                    (
                        String::new(),
                        format!("pick one of {} found", entries.len()),
                    ),
                );
            }
            let mut picked = current.clone();
            choice(ui, "bluetooth adapter", &mut picked, options);
            if !picked.is_empty() && picked != current {
                self.target.bluetooth = picked;
            }
        });
        if let Some(e) = entries.iter().find(|e| e.address == self.target.bluetooth) {
            self.target.bluetooth_name = e.name.clone();
            self.target.bluetooth_le = e.advert_address.clone();
        }
        if ready && entries.is_empty() && !scanning {
            note(
                ui,
                "Nothing found. Pair the adapter in Bluetooth settings, or press scan with it powered on.",
                LEGEND,
            );
        }
        let name = self.target.bluetooth_name.clone();
        self.protocol_rows(ui, &name);
        self.advanced_toggle(ui);
        if self.advanced {
            row(ui, "carrier", |ui| {
                choice(
                    ui,
                    "bluetooth carrier",
                    &mut self.target.bt_carrier,
                    CARRIERS.iter().map(|(c, l)| (*c, l.to_string())),
                );
            });
            row(ui, "address", |ui| {
                field(
                    ui,
                    &mut self.target.bluetooth,
                    "address or part of the name",
                );
            });
        }
        hint(
            ui,
            "One list for every Bluetooth adapter. A paired adapter uses the serial port profile, anything else is reached over Bluetooth LE. The adapter type is found from its name and checked when you connect.",
        );
    }

    pub(super) fn serial_rows(&mut self, ui: &mut Ui) {
        let usb = self.devices.lists_usb();
        let list = self.phone.usb.clone();
        let mut options: Vec<(String, String)> = if usb {
            list.iter()
                .map(|d| (d.name.clone(), usb_label(d)))
                .collect()
        } else {
            self.ports
                .iter()
                .map(|p| (p.path.clone(), p.label.clone()))
                .collect()
        };
        for network in ["ev", "petrol", "car29"] {
            options.push((
                format!("{XTOOL_SIM_PREFIX}{network}"),
                format!("simulated A30M on the {network} car"),
            ));
        }
        let current = self.target.serial_path.trim().to_string();
        if !current.is_empty() && !options.iter().any(|(v, _)| *v == current) {
            let name = if self.target.serial_name.is_empty() {
                current.clone()
            } else {
                self.target.serial_name.clone()
            };
            options.insert(0, (current.clone(), format!("{name} (not found)")));
        } else if current.is_empty() {
            options.insert(0, (String::new(), format!("pick one of {}", options.len())));
        }
        row(ui, "port", |ui| {
            let mut picked = current.clone();
            ui.allocate_ui(
                egui::vec2((ui.available_width() - 90.0).max(120.0), KEY_H),
                |ui| {
                    choice(ui, "serial port", &mut picked, options.clone());
                },
            );
            if picked != current && !picked.is_empty() {
                self.target.serial_path = picked;
            }
            if ui
                .add(Key::new("refresh").outline(VALUE).min_width(80.0))
                .clicked()
            {
                self.ports = list_ports();
                self.phone.checked = None;
            }
        });
        let path = self.target.serial_path.clone();
        self.target.serial_name = if let Some(d) = list.iter().find(|d| d.name == path) {
            if d.product.is_empty() {
                usb_label(d)
            } else {
                d.product.clone()
            }
        } else if let Some(p) = self.ports.iter().find(|p| p.path == path) {
            p.label.clone()
        } else if crate::target::xtool_sim_network(&path).is_some() {
            "A30M-sim".into()
        } else {
            self.target.serial_name.clone()
        };
        if usb && let Some(d) = list.iter().find(|d| d.name == path) {
            if link::chip_for(d.vid, d.pid, d.cdc).is_none() {
                note(ui, link::unknown_chip_reason(d.vid, d.pid), LEGEND);
            } else if !d.allowed {
                status(ui, false, "Vehiclebench may not use this USB device yet");
                if ui
                    .add(Key::new("allow USB").outline(VALUE).min_width(160.0))
                    .clicked()
                {
                    self.devices.ask_usb(&path);
                    self.phone.checked = None;
                }
            }
        }
        let name = self.target.serial_name.clone();
        self.protocol_rows(ui, &name);
        self.advanced_toggle(ui);
        if self.advanced {
            row(ui, "path", |ui| {
                field(
                    ui,
                    &mut self.target.serial_path,
                    if cfg!(windows) {
                        "COM3 or \\\\.\\COM10"
                    } else {
                        "/dev/ttyUSB0 or /dev/rfcomm0"
                    },
                );
            });
            row(ui, "baud", |ui| {
                choice(
                    ui,
                    "baud",
                    &mut self.target.baud,
                    BAUDS.iter().map(|b| (*b, b.to_string())),
                );
            });
        }
        hint(
            ui,
            if usb {
                "Plug the adapter in through a USB OTG cable. CDC ACM, FTDI, CH340 and CP210x chips work. Cheap adapters run at 38400 baud."
            } else if cfg!(windows) {
                "USB adapters, KKL cables and paired Bluetooth adapters all show up here as COM ports, named by Windows. Cheap adapters run at 38400 baud."
            } else {
                "USB adapters and Bluetooth adapters bound to /dev/rfcomm0 show up here. Cheap adapters run at 38400 baud."
            },
        );
    }

    fn can_bitrate_row(&mut self, ui: &mut Ui) {
        row(ui, "bit rate", |ui| {
            choice(
                ui,
                "can bit rate",
                &mut self.target.can_bitrate,
                CAN_BITRATES
                    .iter()
                    .map(|b| (*b, format!("{} kbit/s", b / 1000))),
            );
        });
    }

    pub fn can_sources(&self) -> Vec<(CanVia, &'static str)> {
        let mut out = Vec::new();
        if !self.phone.can.is_empty() {
            out.push((CanVia::Interface, "SocketCAN interface"));
        }
        out.push((CanVia::Slcan, "slcan serial adapter"));
        out.push((CanVia::GsUsb, "gs_usb adapter"));
        out
    }

    pub(super) fn can_rows(&mut self, ui: &mut Ui) {
        let sources = self.can_sources();
        if !sources.iter().any(|(v, _)| *v == self.target.can_via) {
            self.target.can_via = sources[0].0;
        }
        row(ui, "adapter", |ui| {
            choice(
                ui,
                "can source",
                &mut self.target.can_via,
                sources.iter().map(|(v, l)| (*v, l.to_string())),
            );
        });
        match self.target.can_via {
            CanVia::Interface => self.socketcan_rows(ui),
            CanVia::Slcan => self.slcan_rows(ui),
            CanVia::GsUsb => self.gsusb_rows(ui),
        }
        if self.phone.can.is_empty() {
            hint(ui, cansys::HINT);
        }
    }

    fn socketcan_rows(&mut self, ui: &mut Ui) {
        let list = self.phone.can.clone();
        let current = self.target.can_iface.trim().to_string();
        row(ui, "interface", |ui| {
            let mut options: Vec<(String, String)> = list
                .iter()
                .map(|(i, rate)| {
                    let state = if i.up { "up" } else { "down" };
                    match rate {
                        Some(r) => format!("{} ({state}, {} kbit/s)", i.name, r / 1000),
                        None => format!("{} ({state})", i.name),
                    }
                })
                .zip(list.iter())
                .map(|(label, (i, _))| (i.name.clone(), label))
                .collect();
            if current.is_empty() {
                options.insert(0, (String::new(), format!("pick one of {}", list.len())));
            } else if !options.iter().any(|(v, _)| *v == current) {
                options.push((current.clone(), current.clone()));
            }
            let mut picked = current.clone();
            choice(ui, "can interface", &mut picked, options);
            if !picked.is_empty() && picked != current {
                self.target.can_iface = picked;
            }
        });
        row(ui, "name", |ui| {
            field(ui, &mut self.target.can_iface, "can0, vcan0 or slcan0");
        });
        if self.phone.can_settable {
            self.can_bitrate_row(ui);
        } else {
            let rate = list
                .iter()
                .find(|(i, _)| i.name == self.target.can_iface)
                .and_then(|(_, r)| *r);
            reading(
                ui,
                "bit rate",
                rate.map(|r| format!("{} kbit/s as configured", r / 1000))
                    .unwrap_or_else(|| "as configured".into()),
            );
            note(ui, cansys::NO_BITRATE, LEGEND);
        }
    }

    fn slcan_rows(&mut self, ui: &mut Ui) {
        if self.devices.lists_usb() {
            let list = self.phone.usb.clone();
            row(ui, "adapter", |ui| {
                let mut options: Vec<(String, String)> = list
                    .iter()
                    .map(|d| (d.name.clone(), usb_label(d)))
                    .collect();
                if options.is_empty() {
                    options.push((String::new(), "no USB adapter plugged in".into()));
                }
                let mut picked = self.target.can_port.clone();
                choice(ui, "can usb adapter", &mut picked, options);
                if !picked.is_empty() {
                    self.target.can_port = picked;
                }
            });
            if let Some(d) = list.iter().find(|d| d.name == self.target.can_port)
                && !d.allowed
            {
                status(ui, false, "Vehiclebench may not use this USB device yet");
                let name = d.name.clone();
                if ui
                    .add(Key::new("allow USB").outline(VALUE).min_width(160.0))
                    .clicked()
                {
                    self.devices.ask_usb(&name);
                    self.phone.checked = None;
                }
            }
        } else {
            row(ui, "port", |ui| {
                let mut options: Vec<(String, String)> = self
                    .ports
                    .iter()
                    .map(|p| (p.path.clone(), p.label.clone()))
                    .collect();
                if options.is_empty() {
                    options.push((String::new(), "no ports found".into()));
                }
                let mut picked = self.target.can_port.clone();
                ui.allocate_ui(
                    egui::vec2((ui.available_width() - 110.0).max(120.0), KEY_H),
                    |ui| {
                        choice(ui, "can serial port", &mut picked, options);
                    },
                );
                if picked != self.target.can_port && !picked.is_empty() {
                    self.target.can_port = picked;
                }
                if ui
                    .add(Key::new("refresh").outline(VALUE).min_width(100.0))
                    .clicked()
                {
                    self.ports = list_ports();
                }
            });
            row(ui, "path", |ui| {
                field(
                    ui,
                    &mut self.target.can_port,
                    if cfg!(windows) {
                        "COM5 or \\\\.\\COM10"
                    } else {
                        "/dev/ttyACM0"
                    },
                );
            });
        }
        self.can_bitrate_row(ui);
        hint(
            ui,
            "A CANable or WiCAN with slcan firmware shows up as a serial port. A CANable with candleLight firmware is a gs_usb board instead.",
        );
    }

    fn gsusb_rows(&mut self, ui: &mut Ui) {
        row(ui, "board", |ui| {
            let boards = self.devices.gs_usb_boards();
            let mut options: Vec<(String, String)> = vec![(
                String::new(),
                if boards.is_empty() {
                    "no board found".into()
                } else {
                    "first board".into()
                },
            )];
            options.extend(boards.into_iter().map(|b| (b.id, b.label)));
            let mut picked = self.target.gsusb.clone();
            choice(ui, "gs_usb board", &mut picked, options);
            self.target.gsusb = picked;
        });
        self.can_bitrate_row(ui);
        hint(
            ui,
            if cfg!(windows) {
                "A CANable or candleLight board with gs_usb firmware. On Windows it needs the WinUSB driver: run Zadig once and install WinUSB for the board."
            } else if cfg!(target_os = "android") {
                "A CANable or candleLight board with gs_usb firmware, plugged in through a USB OTG cable. Accept the USB prompt."
            } else {
                "A CANable or candleLight board with gs_usb firmware. If the kernel gs_usb driver holds it, pick it as a SocketCAN interface instead, or add a udev rule for the board."
            },
        );
    }
}
