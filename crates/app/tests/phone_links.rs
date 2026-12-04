mod common;

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use elm_sim::{Car, Profile};
use link::{
    BluetoothState, BtDevice, BulkIn, ByteStream, ChosenLayout, GattIo, GattService, LinkError,
    Packet, PacketIo, PipeEnd, Received, UsbChip, UsbDeviceInfo, UsbIo, gatt_link, parse_services,
    pipe, rfcomm_link, usb_serial_link,
};
use vehiclebench_app::devices::Devices;
use vehiclebench_app::target::{Kind, Target};
use vehiclebench_app::ui::{App, Link, Saved, Tab};
use vehiclebench_app::worker::Timing;

const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);
const WIDE_PHONE: egui::Vec2 = egui::vec2(412.0, 900.0);
const DESKTOP: egui::Vec2 = egui::vec2(1280.0, 800.0);

struct SimSide(PipeEnd);

fn sim_side() -> SimSide {
    let (ours, theirs) = pipe();
    let device = link::StreamLink::new(theirs, "fake phone adapter");
    let car = Arc::new(Mutex::new(Car::default()));
    std::thread::spawn(move || elm_sim::serve(device, Profile::genuine(), car));
    SimSide(ours)
}

fn xtool_side() -> SimSide {
    let (ours, theirs) = pipe();
    let device = link::StreamLink::new(theirs, "fake phone A30M");
    let vci = xtool_sim::Vci::new(xtool_sim::SimConfig {
        network: Some("ev".into()),
        ..xtool_sim::SimConfig::default()
    })
    .unwrap();
    std::mem::forget(xtool_sim::spawn_on(device, vci));
    SimSide(ours)
}

const A30M_ADDRESS: &str = "AA:BB:CC:DD:EE:30";

impl PacketIo for SimSide {
    fn write_packet(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }
    fn read_packet(&mut self, wait: Duration) -> io::Result<Packet> {
        let mut buf = [0u8; 7];
        Ok(match self.0.read_within(&mut buf, wait)? {
            Received::Bytes(n) => Packet::Bytes(buf[..n].to_vec()),
            Received::Nothing => Packet::Nothing,
            Received::Closed => Packet::Closed,
        })
    }
    fn close(&mut self) -> io::Result<()> {
        self.0.shutdown()
    }
}

struct SimGatt(SimSide, Arc<Mutex<Vec<usize>>>);

impl PacketIo for SimGatt {
    fn write_packet(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.1.lock().unwrap().push(bytes.len());
        self.0.write_packet(bytes)
    }
    fn read_packet(&mut self, wait: Duration) -> io::Result<Packet> {
        self.0.read_packet(wait)
    }
    fn close(&mut self) -> io::Result<()> {
        self.0.close()
    }
}

impl GattIo for SimGatt {
    fn services(&mut self) -> io::Result<Vec<GattService>> {
        parse_services("S 000018f0-0000-1000-8000-00805f9b34fb\nC 00002af0-0000-1000-8000-00805f9b34fb 16\nC 00002af1-0000-1000-8000-00805f9b34fb 4\n")
            .map_err(io::Error::other)
    }
    fn start(&mut self, _layout: &ChosenLayout) -> io::Result<()> {
        Ok(())
    }
}

struct SimUsb(SimSide);

impl UsbIo for SimUsb {
    fn control_out(
        &mut self,
        _: u8,
        _: u8,
        _: u16,
        _: u16,
        _: &[u8],
        _: Duration,
    ) -> io::Result<()> {
        Ok(())
    }
    fn control_in(
        &mut self,
        _: u8,
        _: u8,
        _: u16,
        _: u16,
        len: usize,
        _: Duration,
    ) -> io::Result<Vec<u8>> {
        Ok(vec![0x31; len])
    }
    fn bulk_out(&mut self, data: &[u8], _: Duration) -> io::Result<()> {
        self.0.write_packet(data)
    }
    fn bulk_in(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<BulkIn> {
        let room = buf.len().min(62);
        let mut tmp = vec![0u8; room];
        match self.0.0.read_within(&mut tmp, timeout)? {
            Received::Bytes(n) => {
                buf[0] = 0x01;
                buf[1] = 0x60;
                buf[2..n + 2].copy_from_slice(&tmp[..n]);
                Ok(BulkIn::Bytes(n + 2))
            }
            Received::Nothing => Ok(BulkIn::Bytes(0)),
            Received::Closed => Ok(BulkIn::Gone),
        }
    }
    fn interface(&self) -> u16 {
        0
    }
    fn max_packet(&self) -> usize {
        64
    }
    fn close(&mut self) -> io::Result<()> {
        self.0.close()
    }
}

#[derive(Default)]
struct PhoneState {
    bluetooth: Option<BluetoothState>,
    paired: Vec<BtDevice>,
    usb: Vec<UsbDeviceInfo>,
    asked_bluetooth: usize,
    asked_usb: Vec<String>,
    ble_writes: Arc<Mutex<Vec<usize>>>,
}

#[derive(Clone, Default)]
struct FakePhone(Arc<Mutex<PhoneState>>);

impl FakePhone {
    fn ready() -> Self {
        let p = FakePhone::default();
        {
            let mut s = p.0.lock().unwrap();
            s.bluetooth = Some(BluetoothState::Ready);
            s.paired = vec![
                BtDevice {
                    address: "AA:BB:CC:DD:EE:01".into(),
                    name: "OBDII".into(),
                },
                BtDevice {
                    address: "AA:BB:CC:DD:EE:02".into(),
                    name: "Android-Vlink".into(),
                },
            ];
            s.usb = vec![UsbDeviceInfo {
                name: "/dev/bus/usb/001/002".into(),
                vid: 0x0403,
                pid: 0x6001,
                cdc: false,
                product: "FT232R USB UART".into(),
                allowed: true,
            }];
        }
        p
    }
    fn state(&self) -> std::sync::MutexGuard<'_, PhoneState> {
        self.0.lock().unwrap()
    }
}

impl Devices for FakePhone {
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
        self.state().bluetooth.unwrap_or(BluetoothState::NoAdapter)
    }
    fn ask_bluetooth(&self) {
        let mut s = self.state();
        s.asked_bluetooth += 1;
    }
    fn paired(&self) -> Result<Vec<BtDevice>, String> {
        Ok(self.state().paired.clone())
    }
    fn usb(&self) -> Vec<UsbDeviceInfo> {
        self.state().usb.clone()
    }
    fn ask_usb(&self, name: &str) {
        self.state().asked_usb.push(name.to_string());
    }
    fn lists_usb(&self) -> bool {
        true
    }
    fn opens_classic(&self) -> bool {
        true
    }
    fn can_interfaces(&self) -> Vec<vehiclebench_app::cansys::CanIface> {
        Vec::new()
    }
    fn ble_scan(&self, _scan: Duration) -> Result<Vec<BtDevice>, String> {
        Ok(vec![BtDevice {
            address: "AA:BB:CC:DD:EE:03".into(),
            name: "vLinker MC-Android".into(),
        }])
    }
    fn open_bluetooth(&self, address: &str) -> Result<Box<dyn link::Link>, LinkError> {
        if address == A30M_ADDRESS {
            return Ok(Box::new(rfcomm_link(xtool_side(), address)));
        }
        Ok(Box::new(rfcomm_link(sim_side(), address)))
    }
    fn open_usb(&self, name: &str, baud: u32) -> Result<Box<dyn link::Link>, LinkError> {
        Ok(Box::new(
            usb_serial_link(SimUsb(sim_side()), UsbChip::Ftdi, baud, name)
                .map_err(LinkError::Io)?,
        ))
    }
    fn open_serial(&self, path: &str, baud: u32) -> Result<Box<dyn link::Link>, LinkError> {
        self.open_usb(path, baud)
    }
    fn open_ble(&self, name: &str, _scan: Duration) -> Result<Box<dyn link::Link>, LinkError> {
        let writes = self.state().ble_writes.clone();
        Ok(Box::new(gatt_link(SimGatt(sim_side(), writes), name)?))
    }
}

fn fast() -> Timing {
    Timing {
        answer_ms: 1000,
        search_ms: 3000,
        live_ms: 30,
        ble_scan_s: 1,
    }
}

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
}

impl Rig {
    fn new(phone: &FakePhone, kind: Kind, size: egui::Vec2) -> Rig {
        let saved = Saved {
            target: Target {
                kind,
                ..Target::default()
            },
            timing: fast(),
            live: Vec::new(),
            scrub: true,
            alert_sounds: true,
        };
        let h = common::with_shared_device(Harness::builder())
            .with_size(size)
            .with_pixels_per_point(1.0)
            .build_ui_state(
                |ui, app: &mut App| app.show(ui),
                App::with_devices(saved, Arc::new(phone.clone())),
            );
        let mut rig = Rig { h, size };
        rig.frames(3);
        rig
    }
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
        }
    }
    fn until(&mut self, what: &str, mut done: impl FnMut(&App) -> bool) {
        let start = std::time::Instant::now();
        while !done(self.h.state()) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "timed out waiting for {what}; screen:\n{}",
                self.text()
            );
            self.h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frames(2);
    }
    fn texts(&self) -> Vec<(String, f32)> {
        self.h
            .output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()).right(),
                )),
                _ => None,
            })
            .collect()
    }
    fn text(&self) -> String {
        self.texts()
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn sees(&self, needle: &str) -> bool {
        self.text().contains(needle)
    }
    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.frames(2);
    }
    fn overflow(&self) -> Option<(String, f32)> {
        self.texts()
            .into_iter()
            .filter(|(_, r)| *r > self.size.x + 1.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }
    fn connect(&mut self) {
        self.click("connect");
        self.until("the connect to finish", |a| {
            matches!(a.link, Link::Connected(_) | Link::Failed(_))
        });
        assert!(
            self.h.state().connected().is_some(),
            "connect failed:\n{}",
            self.text()
        );
    }
    fn shot(&mut self, name: &str) {
        self.frames(2);
        let img = self.h.render().expect("render");
        let dir = std::env::var_os("SCREENS_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screens")
            });
        std::fs::create_dir_all(&dir).unwrap();
        img.save(dir.join(format!("{name}.png"))).unwrap();
    }
}

fn scanned(rig: &mut Rig) {
    rig.until("the scan", |a| !a.scanning() && a.phone.seen.is_some());
}

#[test]
fn the_a30m_is_found_by_its_bluetooth_name_and_connects_over_rfcomm() {
    let phone = FakePhone::ready();
    phone.state().paired.push(BtDevice {
        address: A30M_ADDRESS.into(),
        name: "A30M-0042".into(),
    });
    let mut rig = Rig::new(&phone, Kind::Bluetooth, PHONE);
    scanned(&mut rig);
    assert!(rig.sees("pick one of 4 found"), "{}", rig.text());
    assert!(!rig.sees("XTOOL"), "no separate XTOOL row:\n{}", rig.text());
    rig.click("bluetooth adapter");
    let t = rig.text();
    let a30m = t.find("A30M-0042").expect("the A30M is listed");
    let other = t.find("OBDII AA:BB").expect("the other adapters too");
    assert!(a30m < other, "the A30M comes first:\n{t}");
    assert_eq!(rig.overflow(), None, "the list overflows the phone");
    rig.shot("bluetooth-list-phone");
    rig.click(&format!("A30M-0042 {A30M_ADDRESS} (paired)"));
    assert!(rig.sees("XTOOL A30M"), "{}", rig.text());
    rig.connect();
    let t = rig.text();
    assert!(t.contains("XTOOL A30M, firmware 02.15"), "{t}");
    assert!(t.contains("Bluetooth classic AA:BB:CC:DD:EE:30"), "{t}");
    assert_eq!(rig.overflow(), None, "the adapter card overflows the phone");
    rig.shot("xtool-rfcomm-connected-phone");
}

#[test]
fn a_paired_device_and_its_le_advert_are_one_row_with_one_badge() {
    let phone = FakePhone::ready();
    phone.state().paired.push(BtDevice {
        address: "AA:BB:CC:DD:EE:03".into(),
        name: "vLinker MC-Android".into(),
    });
    let mut rig = Rig::new(&phone, Kind::Bluetooth, PHONE);
    scanned(&mut rig);
    let rows = rig.h.state().bluetooth_entries();
    assert_eq!(rows.len(), 3, "{rows:?}");
    let v = rows.iter().find(|r| r.name.starts_with("vLinker")).unwrap();
    assert!(v.paired && v.advertising);
    assert_eq!(v.badge(), "paired, LE");
}

#[test]
fn an_unpaired_le_adapter_connects_over_ble_through_the_vlinker_layout() {
    let phone = FakePhone::ready();
    let mut rig = Rig::new(&phone, Kind::Bluetooth, PHONE);
    scanned(&mut rig);
    rig.click("bluetooth adapter");
    assert!(rig.sees("vLinker MC-Android"), "{}", rig.text());
    assert!(rig.sees("(LE)"), "{}", rig.text());
    rig.click("vLinker MC-Android AA:BB:CC:DD:EE:03 (LE)");
    assert_eq!(rig.h.state().target.bluetooth, "AA:BB:CC:DD:EE:03");
    assert_eq!(rig.overflow(), None);
    rig.shot("ble-phone");
    rig.connect();
    let c = rig.h.state().connected().unwrap();
    assert!(c.link.contains("vLinker"), "{}", c.link);
    assert!(
        phone
            .state()
            .ble_writes
            .lock()
            .unwrap()
            .iter()
            .all(|&n| n <= 20)
    );
}

#[test]
fn paired_bluetooth_adapters_are_listed_and_one_connects_over_rfcomm() {
    let phone = FakePhone::ready();
    let mut rig = Rig::new(&phone, Kind::Bluetooth, PHONE);
    scanned(&mut rig);
    rig.click("bluetooth adapter");
    assert!(
        rig.sees("Android-Vlink AA:BB:CC:DD:EE:02 (paired)"),
        "{}",
        rig.text()
    );
    rig.click("OBDII AA:BB:CC:DD:EE:01 (paired)");
    rig.frames(2);
    assert_eq!(rig.h.state().target.bluetooth, "AA:BB:CC:DD:EE:01");
    assert_eq!(rig.h.state().target.bluetooth_name, "OBDII");
    assert!(rig.sees("ELM327 or clone"), "{}", rig.text());
    assert_eq!(rig.overflow(), None);
    rig.shot("bluetooth-phone");
    rig.connect();
    let c = rig.h.state().connected().unwrap();
    assert!(
        c.link.contains("Bluetooth classic AA:BB:CC:DD:EE:01"),
        "{}",
        c.link
    );
    assert_eq!(phone.state().asked_bluetooth, 0);
    rig.h.state_mut().tab = Tab::Codes;
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    assert!(rig.sees("P0"), "{}", rig.text());
}

#[test]
fn bluetooth_without_permission_asks_once_and_says_so() {
    let phone = FakePhone::default();
    phone.state().bluetooth = Some(BluetoothState::Denied);
    let mut rig = Rig::new(&phone, Kind::Bluetooth, PHONE);
    rig.frames(3);
    assert!(rig.sees("may not use Bluetooth yet"), "{}", rig.text());
    assert!(rig.sees("no adapters found"), "{}", rig.text());
    assert_eq!(phone.state().asked_bluetooth, 1);
    rig.frames(5);
    assert_eq!(phone.state().asked_bluetooth, 1);
    rig.click("allow Bluetooth");
    assert_eq!(phone.state().asked_bluetooth, 2);
    assert_eq!(rig.overflow(), None);
    rig.shot("bluetooth-denied-phone");
    phone.state().bluetooth = Some(BluetoothState::Ready);
    phone.state().paired = FakePhone::ready().state().paired.clone();
    std::thread::sleep(Duration::from_millis(1100));
    rig.frames(3);
    assert!(!rig.sees("may not use Bluetooth yet"), "{}", rig.text());
    scanned(&mut rig);
    assert!(rig.sees("pick one of 3 found"), "{}", rig.text());
}

#[test]
fn a_phone_with_no_bluetooth_degrades_to_a_plain_message() {
    let phone = FakePhone::default();
    let mut rig = Rig::new(&phone, Kind::Bluetooth, WIDE_PHONE);
    rig.frames(3);
    assert!(rig.sees("this phone has no Bluetooth"), "{}", rig.text());
    assert!(rig.sees("no adapters found"), "{}", rig.text());
    assert!(rig.sees("use USB or Wi-Fi"), "{}", rig.text());
    assert!(!rig.sees("allow Bluetooth"), "{}", rig.text());
    assert_eq!(phone.state().asked_bluetooth, 0);
    rig.click("connect");
    assert!(matches!(rig.h.state().link, Link::Idle));
    assert_eq!(rig.overflow(), None);
    rig.shot("no-bluetooth-phone");
}

#[test]
fn saved_ble_and_xtool_targets_map_to_the_one_bluetooth_entry() {
    let phone = FakePhone::ready();
    let mut rig = Rig::new(&phone, Kind::Ble, PHONE);
    rig.h.state_mut().target.ble = "vLinker".into();
    rig.h.state_mut().target.kind = Kind::Ble;
    rig.frames(3);
    let t = &rig.h.state().target;
    assert_eq!(t.kind, Kind::Bluetooth);
    assert_eq!(t.bluetooth, "vLinker");
    assert_eq!(t.bt_carrier, vehiclebench_app::target::BtCarrier::Ble);
    assert!(rig.sees("Bluetooth vLinker"), "{}", rig.text());
}

#[test]
fn usb_adapters_are_listed_with_their_chip_and_ftdi_connects() {
    let phone = FakePhone::ready();
    let mut rig = Rig::new(&phone, Kind::Serial, PHONE);
    assert!(rig.sees("pick one of"), "{}", rig.text());
    rig.click("serial port");
    rig.click("FT232R USB UART (0403:6001, FTDI)");
    assert_eq!(rig.h.state().target.serial_path, "/dev/bus/usb/001/002");
    assert_eq!(rig.overflow(), None);
    rig.shot("serial-usb-phone");
    rig.connect();
    let c = rig.h.state().connected().unwrap();
    assert!(c.link.contains("FTDI"), "{}", c.link);
}

#[test]
fn a_usb_device_without_permission_shows_the_prompt_key() {
    let phone = FakePhone::ready();
    phone.state().usb[0].allowed = false;
    phone.state().usb.push(UsbDeviceInfo {
        name: "/dev/bus/usb/001/003".into(),
        vid: 0x046D,
        pid: 0xC52B,
        cdc: false,
        product: "Receiver".into(),
        allowed: true,
    });
    let mut rig = Rig::new(&phone, Kind::Serial, PHONE);
    rig.h.state_mut().target.serial_path = "/dev/bus/usb/001/002".into();
    rig.frames(2);
    assert!(
        rig.sees("may not use this USB device yet"),
        "{}",
        rig.text()
    );
    rig.click("allow USB");
    assert_eq!(
        phone.state().asked_usb,
        vec!["/dev/bus/usb/001/002".to_string()]
    );
    rig.h.state_mut().target.serial_path = "/dev/bus/usb/001/003".into();
    rig.frames(2);
    assert!(
        rig.sees("not a serial chip vehiclebench knows"),
        "{}",
        rig.text()
    );
    assert!(rig.sees("pick a USB serial adapter"), "{}", rig.text());
    rig.click("connect");
    assert!(matches!(rig.h.state().link, Link::Idle));
    assert_eq!(rig.overflow(), None);
    rig.shot("usb-unknown-phone");
}

#[test]
fn a_saved_usb_adapter_that_is_unplugged_is_named_and_connect_waits() {
    let phone = FakePhone::default();
    let saved = Saved {
        target: Target {
            kind: Kind::Usb,
            usb: "/dev/bus/usb/001/009".into(),
            usb_name: "FT232R USB UART".into(),
            ..Target::default()
        },
        timing: fast(),
        live: Vec::new(),
        scrub: true,
        alert_sounds: true,
    };
    let mut h = common::with_shared_device(Harness::builder())
        .with_size(PHONE)
        .with_pixels_per_point(1.0)
        .build_ui_state(
            |ui, app: &mut App| app.show(ui),
            App::with_devices(saved, Arc::new(phone.clone())),
        );
    for _ in 0..3 {
        h.step();
    }
    let mut rig = Rig { h, size: PHONE };
    assert_eq!(rig.h.state().target.kind, Kind::Serial);
    assert!(rig.sees("FT232R USB UART (not found)"), "{}", rig.text());
    assert!(
        rig.sees("the picked USB adapter is not plugged in"),
        "{}",
        rig.text()
    );
    rig.click("connect");
    assert!(matches!(rig.h.state().link, Link::Idle));
    phone.state().usb = FakePhone::ready().state().usb.clone();
    phone.state().usb[0].name = "/dev/bus/usb/001/009".into();
    std::thread::sleep(Duration::from_millis(1100));
    rig.frames(3);
    assert!(!rig.sees("not plugged in"), "{}", rig.text());
    rig.connect();
}

#[test]
fn the_desktop_build_has_one_bluetooth_one_serial_and_one_can_choice() {
    let desktop = vehiclebench_app::devices::Desktop;
    assert_eq!(
        desktop.kinds(),
        vec![
            Kind::Sim,
            Kind::Bluetooth,
            Kind::Serial,
            Kind::Wifi,
            Kind::Can,
            Kind::J2534,
            Kind::Doip
        ]
    );
    let old: Saved =
        toml::from_str("[target]\nkind = \"Serial\"\nserial_path = \"/dev/rfcomm0\"\n").unwrap();
    assert_eq!(old.target.kind, Kind::Serial);
    assert!(desktop.open_bluetooth("AA:BB:CC:DD:EE:01").is_err());
    let mut rig = Rig::new(&FakePhone::ready(), Kind::Serial, DESKTOP);
    rig.h.state_mut().target.serial_path = "/dev/bus/usb/001/002".into();
    rig.frames(2);
    assert_eq!(rig.h.state().target.serial_name, "FT232R USB UART");
    let saved = rig.h.state().saved();
    let back: Saved = toml::from_str(&toml::to_string(&saved).unwrap()).unwrap();
    assert_eq!(back, saved);
    rig.shot("serial-desktop");
}
