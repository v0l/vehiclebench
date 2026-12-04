#![cfg(unix)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use link::{BluetoothState, BtDevice, Link as LinkTrait, LinkError, UsbDeviceInfo};
use vehiclebench_app::cansys::CanIface;
use vehiclebench_app::devices::Devices;
use vehiclebench_app::target::{CanVia, Kind, Target};
use vehiclebench_app::ui::{App, Link, Saved};
use vehiclebench_app::worker::Timing;

const TABLET: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

struct Fake {
    runner: Runner,
    interfaces: Vec<CanIface>,
    settable: bool,
}

impl Devices for Fake {
    fn kinds(&self) -> Vec<Kind> {
        vec![
            Kind::Sim,
            Kind::Bluetooth,
            Kind::Serial,
            Kind::Wifi,
            Kind::Can,
        ]
    }
    fn bluetooth(&self) -> BluetoothState {
        BluetoothState::Ready
    }
    fn ask_bluetooth(&self) {}
    fn paired(&self) -> Result<Vec<BtDevice>, String> {
        Ok(vec![
            BtDevice {
                address: "AA:BB:CC:DD:EE:30".into(),
                name: "A30M-0042".into(),
            },
            BtDevice {
                address: "AA:BB:CC:DD:EE:01".into(),
                name: "OBDII".into(),
            },
        ])
    }
    fn usb(&self) -> Vec<UsbDeviceInfo> {
        Vec::new()
    }
    fn ask_usb(&self, _name: &str) {}
    fn opens_classic(&self) -> bool {
        true
    }
    fn ble_scan(&self, _scan: Duration) -> Result<Vec<BtDevice>, String> {
        Ok(vec![
            BtDevice {
                address: "AA:BB:CC:DD:EE:01".into(),
                name: "OBDII".into(),
            },
            BtDevice {
                address: "AA:BB:CC:DD:EE:03".into(),
                name: "Allstric".into(),
            },
        ])
    }
    fn open_bluetooth(&self, address: &str) -> Result<Box<dyn LinkTrait>, LinkError> {
        Err(LinkError::Open {
            target: address.into(),
            reason: "fake".into(),
        })
    }
    fn open_usb(&self, name: &str, _baud: u32) -> Result<Box<dyn LinkTrait>, LinkError> {
        Err(LinkError::Open {
            target: name.into(),
            reason: "fake".into(),
        })
    }
    fn open_ble(&self, name: &str, _scan: Duration) -> Result<Box<dyn LinkTrait>, LinkError> {
        Err(LinkError::Open {
            target: name.into(),
            reason: "fake".into(),
        })
    }
    fn can_interfaces(&self) -> Vec<CanIface> {
        self.interfaces.clone()
    }
    fn can_bitrate_settable(&self) -> bool {
        self.settable
    }
    fn can_bitrate(&self, _interface: &str) -> Option<u32> {
        Some(500_000)
    }
    fn set_can_bitrate(&self, _interface: &str, _bitrate: u32) -> Result<(), String> {
        Ok(())
    }
    fn open_socketcan(&self, _interface: &str) -> Result<Box<dyn isotp::CanBus>, LinkError> {
        Ok(Box::new(self.runner.port("socketcan test")))
    }
}

fn petrol() -> Runner {
    Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ))
}

fn rig(fake: Fake, kind: Kind, size: egui::Vec2) -> Harness<'static, App> {
    let saved = Saved {
        target: Target {
            kind,
            ..Target::default()
        },
        timing: Timing {
            answer_ms: 1000,
            search_ms: 3000,
            live_ms: 30,
            ble_scan_s: 1,
        },
        live: Vec::new(),
        scrub: true,
        alert_sounds: true,
    };
    let mut h = common::with_shared_device(Harness::builder())
        .with_size(size)
        .with_pixels_per_point(1.0)
        .build_ui_state(
            |ui, app: &mut App| app.show(ui),
            App::with_devices(saved, Arc::new(fake)),
        );
    for _ in 0..4 {
        h.step();
    }
    h
}

fn text(h: &Harness<'static, App>) -> String {
    h.output()
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn overflow(h: &Harness<'static, App>, size: egui::Vec2) -> bool {
    h.output().shapes.iter().any(|c| match &c.shape {
        egui::Shape::Text(t) => t.galley.rect.translate(t.pos.to_vec2()).right() > size.x + 1.0,
        _ => false,
    })
}

fn shot(h: &mut Harness<'static, App>, name: &str) {
    h.step();
    let img = h.render().expect("render");
    let dir = std::env::var_os("SCREENS_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screens")
        });
    std::fs::create_dir_all(&dir).unwrap();
    img.save(dir.join(format!("{name}.png"))).unwrap();
}

fn until(h: &mut Harness<'static, App>, what: &str, mut done: impl FnMut(&App) -> bool) {
    let start = Instant::now();
    while !done(h.state()) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timed out: {what}"
        );
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.step();
}

fn iface(name: &str) -> CanIface {
    CanIface {
        name: name.into(),
        up: true,
    }
}

#[test]
fn one_bluetooth_list_merges_kinds_and_fits_both_sizes() {
    for (size, name) in [(TABLET, "tablet"), (PHONE, "phone")] {
        let mut h = rig(
            Fake {
                runner: petrol(),
                interfaces: Vec::new(),
                settable: false,
            },
            Kind::Bluetooth,
            size,
        );
        until(&mut h, "scan", |a| a.phone.seen.is_some());
        let rows = h.state().bluetooth_entries();
        assert_eq!(rows.len(), 3, "{rows:?}");
        h.get_by_label("bluetooth adapter").click();
        h.step();
        h.step();
        let t = text(&h);
        assert!(t.contains("A30M-0042 AA:BB:CC:DD:EE:30 (paired)"), "{t}");
        assert!(t.contains("OBDII AA:BB:CC:DD:EE:01 (paired, LE)"), "{t}");
        assert!(t.contains("Allstric AA:BB:CC:DD:EE:03 (LE)"), "{t}");
        assert!(!overflow(&h, size), "bluetooth list overflows {name}");
        shot(&mut h, &format!("connect-bluetooth-list-{name}"));
    }
}

#[test]
fn the_can_group_lists_socketcan_interfaces_and_connects() {
    for (size, name) in [(TABLET, "tablet"), (PHONE, "phone")] {
        let mut h = rig(
            Fake {
                runner: petrol(),
                interfaces: vec![iface("can0"), iface("vcan0")],
                settable: false,
            },
            Kind::Can,
            size,
        );
        let t = text(&h);
        assert!(t.contains("SocketCAN interface"), "{t}");
        assert!(t.contains("as configured"), "{t}");
        assert!(t.contains("may not set the bit rate"), "{t}");
        assert!(!overflow(&h, size), "the CAN form overflows {name}");
        h.state_mut().target.can_iface = "vcan0".into();
        h.step();
        h.step();
        shot(&mut h, &format!("connect-can-{name}"));
        h.get_by_label("connect").click();
        h.step();
        until(&mut h, "connect", |a| {
            matches!(a.link, Link::Connected(_) | Link::Failed(_))
        });
        assert!(h.state().connected().is_some(), "{}", text(&h));
        assert!(text(&h).contains("SocketCAN"), "{}", text(&h));
    }
}

#[test]
fn the_bitrate_picker_shows_only_where_it_can_be_set() {
    let mut h = rig(
        Fake {
            runner: petrol(),
            interfaces: vec![iface("can0")],
            settable: true,
        },
        Kind::Can,
        TABLET,
    );
    let t = text(&h);
    assert!(t.contains("500 kbit/s"), "{t}");
    assert!(!t.contains("may not set the bit rate"), "{t}");
    h.state_mut().target.can_via = CanVia::Interface;
}

#[test]
fn without_socketcan_interfaces_the_choice_hides_its_interface_source_and_explains() {
    let h = rig(
        Fake {
            runner: petrol(),
            interfaces: Vec::new(),
            settable: false,
        },
        Kind::Can,
        TABLET,
    );
    let t = text(&h);
    assert!(!t.contains("SocketCAN interface\n"), "{t}");
    assert!(t.contains("kernel CAN support"), "{t}");
    assert!(
        h.state()
            .can_sources()
            .iter()
            .all(|(v, _)| *v != CanVia::Interface)
    );
}
