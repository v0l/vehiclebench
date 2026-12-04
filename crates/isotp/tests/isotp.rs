use std::thread;
use std::time::{Duration, Instant};

use isotp::{
    CanBus, CanChannel, CanFrame, CanId, Fed, IsoTpConfig, Pci, Reassembler, Transport,
    TransportError, VirtualBus, parse_pci, segment,
};

fn payload(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

fn ecu_config() -> IsoTpConfig {
    IsoTpConfig::obd_11bit(0)
}

fn quick(mut c: IsoTpConfig) -> IsoTpConfig {
    c.n_bs = Duration::from_millis(150);
    c.n_cr = Duration::from_millis(150);
    c
}

fn echo_peer(bus: &VirtualBus, config: IsoTpConfig) -> thread::JoinHandle<Vec<u8>> {
    let mut ecu = CanChannel::new(bus.port("ecu"), config);
    thread::spawn(move || {
        let got = ecu
            .recv(Duration::from_secs(10))
            .expect("ecu recv")
            .expect("a message");
        ecu.send(&got.payload).expect("ecu send");
        got.payload
    })
}

fn round_trip(len: usize, tester: IsoTpConfig, ecu: IsoTpConfig) -> (Vec<u8>, VirtualBus) {
    let bus = VirtualBus::new();
    let peer = echo_peer(&bus, ecu);
    let mut t = CanChannel::new(bus.port("tester"), tester);
    let sent = payload(len);
    t.send(&sent).unwrap();
    let back = t.recv(Duration::from_secs(10)).unwrap().expect("echo");
    assert_eq!(peer.join().unwrap(), sent);
    assert_eq!(back.from, CanId::standard(0x7E8));
    (back.payload, bus)
}

#[test]
fn seven_bytes_is_one_single_frame() {
    let frames = segment(&payload(7), Some(0xAA)).unwrap();
    assert_eq!(frames, vec![vec![0x07, 0, 1, 2, 3, 4, 5, 6]]);
    let (back, bus) = round_trip(7, ecu_config(), ecu_config().reversed());
    assert_eq!(back, payload(7));
    assert_eq!(bus.log().len(), 2);
}

#[test]
fn eight_bytes_is_a_first_and_one_consecutive_frame() {
    let frames = segment(&payload(8), Some(0xAA)).unwrap();
    assert_eq!(
        frames,
        vec![
            vec![0x10, 0x08, 0, 1, 2, 3, 4, 5],
            vec![0x21, 6, 7, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA],
        ]
    );
    let (back, bus) = round_trip(8, ecu_config(), ecu_config().reversed());
    assert_eq!(back, payload(8));
    let log = bus.log();
    assert_eq!(log.len(), 6, "{log:?}");
    assert_eq!(log[1].1.id, CanId::standard(0x7E8));
    assert_eq!(
        log[1].1.data,
        vec![0x30, 0, 0, 0x55, 0x55, 0x55, 0x55, 0x55]
    );
}

#[test]
fn largest_message_4095_bytes_round_trips() {
    let frames = segment(&payload(4095), None).unwrap();
    assert_eq!(frames.len(), 1 + 585);
    assert_eq!(frames[0][..2], [0x1F, 0xFF]);
    assert_eq!(frames[16][0], 0x20);
    assert_eq!(frames.last().unwrap().len(), 2);
    let (back, _) = round_trip(4095, ecu_config(), ecu_config().reversed());
    assert_eq!(back, payload(4095));
}

#[test]
fn more_than_4095_bytes_is_refused() {
    assert!(matches!(
        segment(&payload(4096), None),
        Err(TransportError::TooLong { length: 4096 })
    ));
    assert!(matches!(segment(&[], None), Err(TransportError::Empty)));
}

#[test]
fn sender_waits_st_min_between_consecutive_frames() {
    let mut ecu = ecu_config().reversed();
    ecu.st_min = 20;
    let start = Instant::now();
    let (back, _) = round_trip(6 + 7 * 8, ecu_config(), ecu);
    assert_eq!(back.len(), 62);
    assert!(
        start.elapsed() >= Duration::from_millis(7 * 20),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn st_min_codes() {
    assert_eq!(isotp::st_min_duration(0x00), Duration::ZERO);
    assert_eq!(isotp::st_min_duration(0x7F), Duration::from_millis(127));
    assert_eq!(isotp::st_min_duration(0xF1), Duration::from_micros(100));
    assert_eq!(isotp::st_min_duration(0xF9), Duration::from_micros(900));
    assert_eq!(isotp::st_min_duration(0x80), Duration::from_millis(127));
}

#[test]
fn block_size_asks_for_a_flow_control_every_n_frames() {
    let mut ecu = ecu_config().reversed();
    ecu.block_size = 2;
    let (back, bus) = round_trip(6 + 7 * 8, ecu_config(), ecu);
    assert_eq!(back.len(), 62);
    let from_ecu_fc = bus
        .log()
        .iter()
        .filter(|(who, f)| who == "ecu" && f.data[0] >> 4 == 3)
        .count();
    assert_eq!(from_ecu_fc, 4);
}

#[test]
fn lost_flow_control_times_out() {
    let bus = VirtualBus::new();
    let mut t = CanChannel::new(bus.port("tester"), quick(ecu_config()));
    let start = Instant::now();
    let err = t.send(&payload(20)).unwrap_err();
    assert!(
        matches!(err, TransportError::FlowControlTimeout { id, .. } if id == CanId::standard(0x7E8)),
        "{err}"
    );
    assert!(start.elapsed() >= Duration::from_millis(150));
    assert!(err.to_string().contains("no flow control frame from 7E8"));
}

#[test]
fn missing_consecutive_frame_times_out() {
    let bus = VirtualBus::new();
    let mut ecu = bus.port("ecu");
    let mut t = CanChannel::new(bus.port("tester"), quick(ecu_config()));
    ecu.send(&CanFrame::new(
        CanId::standard(0x7E8),
        &[0x10, 0x14, 1, 2, 3, 4, 5, 6],
    ))
    .unwrap();
    let err = t.recv(Duration::from_secs(5)).unwrap_err();
    assert!(
        matches!(
            err,
            TransportError::ConsecutiveTimeout {
                got: 6,
                length: 20,
                ..
            }
        ),
        "{err}"
    );
    let fc = ecu.recv(Duration::from_secs(1)).unwrap().unwrap();
    assert_eq!(fc.id, CanId::standard(0x7E0));
    assert_eq!(fc.data[0], 0x30);
}

#[test]
fn wrong_sequence_number_is_an_error() {
    let mut r = Reassembler::new(0);
    let id = CanId::standard(0x7E8);
    assert_eq!(
        r.feed(id, &[0x10, 0x14, 1, 2, 3, 4, 5, 6]).unwrap(),
        Fed::SendFlowControl
    );
    assert_eq!(
        r.feed(id, &[0x21, 7, 8, 9, 10, 11, 12, 13]).unwrap(),
        Fed::More
    );
    let err = r.feed(id, &[0x23, 0, 0, 0, 0, 0, 0, 0]).unwrap_err();
    assert!(matches!(
        err,
        TransportError::WrongSequence {
            expected: 2,
            got: 3,
            ..
        }
    ));
}

#[test]
fn sequence_wraps_after_fifteen() {
    let frames = segment(&payload(6 + 7 * 17), None).unwrap();
    let seq: Vec<u8> = frames[1..].iter().map(|f| f[0]).collect();
    assert_eq!(seq[14], 0x2F);
    assert_eq!(seq[15], 0x20);
    assert_eq!(seq[16], 0x21);
    let mut r = Reassembler::new(0);
    let id = CanId::standard(0x7E8);
    let mut out = None;
    for f in &frames {
        if let Fed::Message(m) = r.feed(id, f).unwrap() {
            out = Some(m);
        }
    }
    assert_eq!(out.unwrap(), payload(6 + 7 * 17));
}

#[test]
fn padding_off_sends_short_frames() {
    let frames = segment(&payload(3), None).unwrap();
    assert_eq!(frames, vec![vec![3, 0, 1, 2]]);
    let frames = segment(&payload(3), Some(0xCC)).unwrap();
    assert_eq!(frames, vec![vec![3, 0, 1, 2, 0xCC, 0xCC, 0xCC, 0xCC]]);
}

#[test]
fn pci_parser_rejects_bad_frames() {
    assert!(parse_pci(&[]).is_err());
    assert!(parse_pci(&[0x00]).is_err());
    assert!(parse_pci(&[0x08, 1, 2, 3, 4, 5, 6, 7]).is_err());
    assert!(parse_pci(&[0x10, 0x05, 1, 2, 3, 4, 5, 6]).is_err());
    assert!(parse_pci(&[0x33, 0, 0]).is_err());
    assert!(parse_pci(&[0x40, 0, 0]).is_err());
    assert!(matches!(
        parse_pci(&[0x30, 8, 0xF2]),
        Ok(Pci::Flow(fc)) if fc.block_size == 8 && fc.st_min == 0xF2
    ));
}

#[test]
fn twenty_nine_bit_ids_round_trip() {
    let tester = IsoTpConfig::obd_29bit(0x10);
    assert_eq!(tester.tx_id, CanId::extended(0x18DA10F1));
    assert_eq!(tester.rx_id, CanId::extended(0x18DAF110));
    let bus = VirtualBus::new();
    let peer = echo_peer(&bus, tester.reversed());
    let mut t = CanChannel::new(bus.port("tester"), tester);
    t.send(&payload(30)).unwrap();
    let back = t.recv(Duration::from_secs(5)).unwrap().unwrap();
    assert_eq!(back.from, CanId::extended(0x18DAF110));
    assert_eq!(back.payload, payload(30));
    peer.join().unwrap();
    assert!(bus.log().iter().all(|(_, f)| f.id.is_extended()));
}

#[test]
fn functional_request_hears_every_ecu() {
    let bus = VirtualBus::new();
    let mut a = bus.port("engine");
    let mut b = bus.port("gearbox");
    let mut t = CanChannel::new(bus.port("tester"), quick(ecu_config()));
    t.send_functional(&[0x3E, 0x00]).unwrap();
    let req = a.recv(Duration::from_secs(1)).unwrap().unwrap();
    assert_eq!(req.id, CanId::standard(0x7DF));
    b.recv(Duration::from_secs(1)).unwrap().unwrap();
    a.send(&CanFrame::new(CanId::standard(0x7E8), &[0x02, 0x7E, 0x00]))
        .unwrap();
    b.send(&CanFrame::new(
        CanId::standard(0x7E9),
        &[0x10, 0x09, 0x62, 0xF1, 0x90, 1, 2, 3],
    ))
    .unwrap();
    let gearbox = thread::spawn(move || {
        let fc = loop {
            let f = b.recv(Duration::from_secs(1)).unwrap().unwrap();
            if f.id != CanId::standard(0x7E8) {
                break f;
            }
        };
        assert_eq!(fc.id, CanId::standard(0x7E1));
        b.send(&CanFrame::new(CanId::standard(0x7E9), &[0x21, 4, 5, 6]))
            .unwrap();
    });
    let first = t.recv(Duration::from_secs(1)).unwrap().unwrap();
    assert_eq!(first.from, CanId::standard(0x7E8));
    let second = t.recv(Duration::from_secs(1)).unwrap().unwrap();
    gearbox.join().unwrap();
    assert_eq!(second.from, CanId::standard(0x7E9));
    assert_eq!(second.payload, vec![0x62, 0xF1, 0x90, 1, 2, 3, 4, 5, 6]);
}

#[test]
fn functional_request_must_fit_a_single_frame() {
    let bus = VirtualBus::new();
    let mut t = CanChannel::new(bus.port("tester"), ecu_config());
    assert!(matches!(
        t.send_functional(&payload(8)),
        Err(TransportError::FunctionalTooLong { length: 8 })
    ));
}

#[test]
fn physical_channel_ignores_other_ids() {
    let bus = VirtualBus::new();
    let mut other = bus.port("other");
    let mut t = CanChannel::new(bus.port("tester"), ecu_config());
    other
        .send(&CanFrame::new(CanId::standard(0x7E9), &[0x02, 0x50, 0x01]))
        .unwrap();
    other
        .send(&CanFrame::new(CanId::standard(0x7E8), &[0x02, 0x50, 0x03]))
        .unwrap();
    let got = t.recv(Duration::from_secs(1)).unwrap().unwrap();
    assert_eq!(got.payload, vec![0x50, 0x03]);
    assert!(t.recv(Duration::from_millis(20)).unwrap().is_none());
}

#[test]
fn flow_control_wait_then_overflow() {
    let bus = VirtualBus::new();
    let mut ecu = bus.port("ecu");
    let handle = thread::spawn(move || {
        ecu.recv(Duration::from_secs(1)).unwrap().unwrap();
        ecu.send(&CanFrame::new(CanId::standard(0x7E8), &[0x31, 0, 0]))
            .unwrap();
        ecu.send(&CanFrame::new(CanId::standard(0x7E8), &[0x32, 0, 0]))
            .unwrap();
    });
    let mut t = CanChannel::new(bus.port("tester"), quick(ecu_config()));
    let err = t.send(&payload(100)).unwrap_err();
    handle.join().unwrap();
    assert!(matches!(err, TransportError::Overflow { .. }), "{err}");
}

#[test]
fn can_id_parsing() {
    assert_eq!(CanId::parse("7E0"), Some(CanId::standard(0x7E0)));
    assert_eq!(CanId::parse("18DA10F1"), Some(CanId::extended(0x18DA10F1)));
    assert_eq!(
        CanId::parse("18 DA 10 F1"),
        Some(CanId::extended(0x18DA10F1))
    );
    assert_eq!(CanId::parse("800"), None);
    assert_eq!(CanId::parse("zz"), None);
    assert_eq!(CanId::extended(0x18DA10F1).to_string(), "18DA10F1");
}
