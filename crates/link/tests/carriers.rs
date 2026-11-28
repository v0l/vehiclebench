use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use link::{
    BulkIn, ChosenLayout, GattIo, GattService, Link, LinkError, Packet, PacketIo, UsbChip, UsbIo,
    gatt_link, parse_services, rfcomm_link, usb_serial_link, uuid16,
};

#[derive(Default)]
struct Wire {
    written: Vec<Vec<u8>>,
    incoming: VecDeque<Packet>,
    closed: bool,
    started: Option<ChosenLayout>,
}

#[derive(Clone, Default)]
struct FakePort(Arc<Mutex<Wire>>);

impl FakePort {
    fn push(&self, bytes: &[u8]) {
        self.0
            .lock()
            .unwrap()
            .incoming
            .push_back(Packet::Bytes(bytes.to_vec()));
    }
    fn push_raw(&self, p: Packet) {
        self.0.lock().unwrap().incoming.push_back(p);
    }
    fn written(&self) -> Vec<Vec<u8>> {
        self.0.lock().unwrap().written.clone()
    }
}

impl PacketIo for FakePort {
    fn write_packet(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.lock().unwrap().written.push(bytes.to_vec());
        Ok(())
    }
    fn read_packet(&mut self, wait: Duration) -> io::Result<Packet> {
        let next = self.0.lock().unwrap().incoming.pop_front();
        match next {
            Some(p) => Ok(p),
            None => {
                std::thread::sleep(wait.min(Duration::from_millis(5)));
                Ok(Packet::Nothing)
            }
        }
    }
    fn close(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().closed = true;
        Ok(())
    }
}

const FFF0_LISTING: &str = "S 00001800-0000-1000-8000-00805f9b34fb\nC 00002a00-0000-1000-8000-00805f9b34fb 2\nS 0000fff0-0000-1000-8000-00805f9b34fb\nC 0000fff1-0000-1000-8000-00805f9b34fb 16\nC 0000fff2-0000-1000-8000-00805f9b34fb 8\n";

struct FakeGatt {
    port: FakePort,
    listing: &'static str,
}

impl PacketIo for FakeGatt {
    fn write_packet(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.port.write_packet(bytes)
    }
    fn read_packet(&mut self, wait: Duration) -> io::Result<Packet> {
        self.port.read_packet(wait)
    }
    fn close(&mut self) -> io::Result<()> {
        self.port.close()
    }
}

impl GattIo for FakeGatt {
    fn services(&mut self) -> io::Result<Vec<GattService>> {
        parse_services(self.listing).map_err(io::Error::other)
    }
    fn start(&mut self, layout: &ChosenLayout) -> io::Result<()> {
        self.port.0.lock().unwrap().started = Some(layout.clone());
        Ok(())
    }
}

#[test]
fn rfcomm_joins_split_packets_into_one_answer() {
    let port = FakePort::default();
    let mut link = rfcomm_link(port.clone(), "AA:BB:CC:DD:EE:FF");
    link.send(b"ATZ\r").unwrap();
    assert_eq!(port.written(), vec![b"ATZ\r".to_vec()]);
    port.push(b"ELM3");
    port.push_raw(Packet::Bytes(Vec::new()));
    port.push(b"27 v2.1\r\r>OK");
    port.push(b"\r\r>");
    assert_eq!(link.read_until(b'>').unwrap(), b"ELM327 v2.1\r\r");
    assert_eq!(link.read_until(b'>').unwrap(), b"OK\r\r");
    assert!(
        link.describe()
            .contains("Bluetooth classic AA:BB:CC:DD:EE:FF")
    );
}

#[test]
fn rfcomm_reports_the_socket_closing_with_what_came_before() {
    let port = FakePort::default();
    let mut link = rfcomm_link(port.clone(), "AA:BB:CC:DD:EE:FF");
    port.push(b"SEARCH");
    port.push_raw(Packet::Closed);
    match link.read_until(b'>') {
        Err(LinkError::Closed { partial }) => assert_eq!(partial, b"SEARCH"),
        other => panic!("expected closed, got {other:?}"),
    }
}

#[test]
fn rfcomm_times_out_when_the_java_side_is_quiet() {
    let port = FakePort::default();
    let mut link = rfcomm_link(port.clone(), "AA:BB:CC:DD:EE:FF");
    link.set_timeout(Duration::from_millis(40));
    port.push(b"BUS INIT: ...");
    match link.read_until(b'>') {
        Err(LinkError::Timeout { partial, .. }) => assert_eq!(partial, b"BUS INIT: ..."),
        other => panic!("expected timeout, got {other:?}"),
    }
    link.close().unwrap();
    assert!(port.0.lock().unwrap().closed);
}

#[test]
fn gatt_picks_the_fff0_layout_and_writes_in_20_byte_pieces() {
    let port = FakePort::default();
    let mut link = gatt_link(
        FakeGatt {
            port: port.clone(),
            listing: FFF0_LISTING,
        },
        "AA:BB:CC:DD:EE:FF",
    )
    .unwrap();
    let started = port.0.lock().unwrap().started.clone().unwrap();
    assert_eq!(started.service, uuid16(0xFFF0));
    assert_eq!(started.notify, uuid16(0xFFF1));
    assert_eq!(started.write, uuid16(0xFFF2));
    assert!(started.write_with_response);
    let long = b"ATSH 7E0\rATCRA 7E8\rATFCSH 7E0\r";
    link.send(long).unwrap();
    let w = port.written();
    assert_eq!(w.len(), 2);
    assert_eq!(w[0].len(), 20);
    assert_eq!(w.concat(), long);
    port.push(b"7E8 06 41 00 BE 3F A8");
    port.push(b" 13\r\r>");
    assert_eq!(
        link.read_until(b'>').unwrap(),
        b"7E8 06 41 00 BE 3F A8 13\r\r"
    );
    assert!(link.describe().contains("FFF0"));
}

#[test]
fn gatt_with_no_serial_service_names_what_it_tried() {
    let port = FakePort::default();
    let err = gatt_link(
        FakeGatt {
            port,
            listing: "S 0000180f-0000-1000-8000-00805f9b34fb\nC 00002a19-0000-1000-8000-00805f9b34fb 18\n",
        },
        "AA:BB:CC:DD:EE:FF",
    )
    .err()
    .unwrap();
    let text = err.to_string();
    assert!(
        text.contains("vLinker") && text.contains("0000180f"),
        "{text}"
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Control {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    data: [u8; 8],
    len: usize,
}

#[derive(Default)]
struct UsbWire {
    controls: Vec<Control>,
    bulk_out: Vec<Vec<u8>>,
    bulk_in: VecDeque<Option<Vec<u8>>>,
    closed: bool,
}

#[derive(Clone)]
struct FakeUsb {
    wire: Arc<Mutex<UsbWire>>,
    iface: u16,
    max_packet: usize,
    ch340_version: u8,
}

impl FakeUsb {
    fn new(max_packet: usize) -> Self {
        FakeUsb {
            wire: Arc::default(),
            iface: 0,
            max_packet,
            ch340_version: 0x31,
        }
    }
    fn controls(&self) -> Vec<Control> {
        self.wire.lock().unwrap().controls.clone()
    }
    fn feed(&self, b: &[u8]) {
        self.wire
            .lock()
            .unwrap()
            .bulk_in
            .push_back(Some(b.to_vec()));
    }
}

fn control(request_type: u8, request: u8, value: u16, index: u16, data: &[u8]) -> Control {
    let mut d = [0u8; 8];
    d[..data.len()].copy_from_slice(data);
    Control {
        request_type,
        request,
        value,
        index,
        data: d,
        len: data.len(),
    }
}

impl UsbIo for FakeUsb {
    fn control_out(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
        _timeout: Duration,
    ) -> io::Result<()> {
        self.wire
            .lock()
            .unwrap()
            .controls
            .push(control(request_type, request, value, index, data));
        Ok(())
    }
    fn control_in(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        len: usize,
        _timeout: Duration,
    ) -> io::Result<Vec<u8>> {
        self.wire
            .lock()
            .unwrap()
            .controls
            .push(control(request_type, request, value, index, &[]));
        Ok(vec![self.ch340_version; len.min(2)])
    }
    fn bulk_out(&mut self, data: &[u8], _timeout: Duration) -> io::Result<()> {
        self.wire.lock().unwrap().bulk_out.push(data.to_vec());
        Ok(())
    }
    fn bulk_in(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<BulkIn> {
        let next = self.wire.lock().unwrap().bulk_in.pop_front();
        match next {
            Some(Some(b)) => {
                let n = b.len().min(buf.len());
                buf[..n].copy_from_slice(&b[..n]);
                Ok(BulkIn::Bytes(n))
            }
            Some(None) => Ok(BulkIn::Gone),
            None => {
                std::thread::sleep(timeout.min(Duration::from_millis(5)));
                Ok(BulkIn::Bytes(0))
            }
        }
    }
    fn interface(&self) -> u16 {
        self.iface
    }
    fn max_packet(&self) -> usize {
        self.max_packet
    }
    fn close(&mut self) -> io::Result<()> {
        self.wire.lock().unwrap().closed = true;
        Ok(())
    }
}

#[test]
fn cdc_acm_sets_line_coding_and_raises_dtr_and_rts() {
    let usb = FakeUsb::new(64);
    let _link = usb_serial_link(usb.clone(), UsbChip::CdcAcm, 38400, "dongle").unwrap();
    assert_eq!(
        usb.controls(),
        vec![
            control(0x21, 0x20, 0, 0, &[0x00, 0x96, 0x00, 0x00, 0, 0, 8]),
            control(0x21, 0x22, 3, 0, &[]),
        ]
    );
}

#[test]
fn ftdi_strips_the_two_status_bytes_from_every_packet() {
    let usb = FakeUsb::new(8);
    let mut link = usb_serial_link(usb.clone(), UsbChip::Ftdi, 38400, "FT232R").unwrap();
    let c = usb.controls();
    assert_eq!(c[0], control(0x40, 0x00, 0, 0, &[]));
    assert!(c.contains(&control(0x40, 0x03, 0xC04E, 0, &[])));
    assert!(c.contains(&control(0x40, 0x04, 0x0008, 0, &[])));
    usb.feed(&[0x01, 0x60]);
    usb.feed(&[
        0x01, 0x60, b'O', b'K', b'\r', b'\r', b'>', b'4', 0x01, 0x60, b'1', b'\r', b'>',
    ]);
    assert_eq!(link.read_until(b'>').unwrap(), b"OK\r\r");
    assert_eq!(link.read_until(b'>').unwrap(), b"41\r");
    assert!(link.describe().contains("FTDI"));
}

#[test]
fn ch340_sets_the_divisor_and_handshake() {
    let usb = FakeUsb::new(32);
    let mut link = usb_serial_link(usb.clone(), UsbChip::Ch340, 38400, "CH340").unwrap();
    let c = usb.controls();
    assert_eq!(c[0], control(0xC0, 0x5F, 0, 0, &[]));
    assert!(c.contains(&control(0x40, 0x9A, 0x1312, 0x6403 | 0x80, &[])));
    assert!(c.contains(&control(0x40, 0x9A, 0x2518, 0x00C3, &[])));
    assert!(c.contains(&control(0x40, 0xA4, !0x0060, 0, &[])));
    usb.feed(b"ELM327 v1.5\r\r>");
    assert_eq!(link.read_until(b'>').unwrap(), b"ELM327 v1.5\r\r");
}

#[test]
fn cp210x_enables_the_uart_sets_the_baud_and_disables_it_on_close() {
    let mut usb = FakeUsb::new(64);
    usb.iface = 1;
    let mut link = usb_serial_link(usb.clone(), UsbChip::Cp210x, 115200, "CP2102").unwrap();
    assert_eq!(
        usb.controls(),
        vec![
            control(0x41, 0x00, 1, 1, &[]),
            control(0x41, 0x1E, 0, 1, &115200u32.to_le_bytes()),
            control(0x41, 0x03, 0x0800, 1, &[]),
            control(0x41, 0x07, 0x0303, 1, &[]),
        ]
    );
    link.close().unwrap();
    assert_eq!(
        *usb.controls().last().unwrap(),
        control(0x41, 0x00, 0, 1, &[])
    );
    assert!(usb.wire.lock().unwrap().closed);
}

#[test]
fn usb_writes_go_out_in_max_packet_pieces_and_unplugging_closes() {
    let usb = FakeUsb::new(8);
    let mut link = usb_serial_link(usb.clone(), UsbChip::CdcAcm, 38400, "dongle").unwrap();
    link.send(b"ATSH 7DF\rATSP0\r").unwrap();
    let out = usb.wire.lock().unwrap().bulk_out.clone();
    assert_eq!(out.len(), 2);
    assert_eq!(out.concat(), b"ATSH 7DF\rATSP0\r");
    usb.feed(b"SEAR");
    usb.wire.lock().unwrap().bulk_in.push_back(None);
    match link.read_until(b'>') {
        Err(LinkError::Closed { partial }) => assert_eq!(partial, b"SEAR"),
        other => panic!("expected closed, got {other:?}"),
    }
}
