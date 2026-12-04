use can_net_sim::config::{BusConfig, ErrorConfig};
use can_net_sim::net::{ErrorState, Kind, Sim};
use can_net_sim::tester::{Peer, Probe};
use can_net_sim::tp::{TpConfig, TpError, TpEvent};
use can_net_sim::wire::MS;
use isotp::{CanFrame, CanId};

fn bus() -> BusConfig {
    BusConfig::default()
}

fn std_frame(id: u32, data: &[u8]) -> CanFrame {
    CanFrame::new(CanId::standard(id), data)
}

const EIGHT: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

#[test]
fn simultaneous_frames_go_out_lowest_id_first_back_to_back() {
    let mut sim = Sim::new(&[bus()], 1);
    for id in [0x7E9, 0x100, 0x7E8] {
        let p = Probe::planned(&format!("{id:X}"), vec![(0, 0, std_frame(id, &EIGHT))]);
        sim.add_node(Box::new(p), &[0]);
    }
    sim.run_until(10 * MS);
    let got: Vec<(u32, u64, u64)> = sim
        .data_frames(0)
        .iter()
        .map(|e| (e.frame.id.raw(), e.start, e.at))
        .collect();
    assert_eq!(
        got,
        vec![
            (0x100, 0, 238_000),
            (0x7E8, 244_000, 484_000),
            (0x7E9, 490_000, 726_000),
        ]
    );
}

#[test]
fn a_frame_queued_while_the_bus_is_busy_waits_for_the_interframe_space() {
    let mut sim = Sim::new(&[bus()], 1);
    let a = Probe::planned("a", vec![(0, 0, std_frame(0x7E9, &EIGHT))]);
    let b = Probe::planned("b", vec![(100_000, 0, std_frame(0x100, &EIGHT))]);
    sim.add_node(Box::new(a), &[0]);
    sim.add_node(Box::new(b), &[0]);
    sim.run_until(10 * MS);
    let got: Vec<(u32, u64)> = sim
        .data_frames(0)
        .iter()
        .map(|e| (e.frame.id.raw(), e.start))
        .collect();
    assert_eq!(got, vec![(0x7E9, 0), (0x100, 242_000)]);
}

#[test]
fn bus_load_of_a_broadcast_table_is_exact() {
    let mut sim = Sim::new(&[bus()], 1);
    let plan = (0..100)
        .map(|i| (i * 10 * MS, 0, std_frame(0x123, &[0x11; 8])))
        .collect();
    sim.add_node(Box::new(Probe::planned("bc", plan)), &[0]);
    sim.add_node(Box::new(Probe::new("listener")), &[0]);
    sim.run_until(1000 * MS);
    assert_eq!(sim.buses[0].busy_ns, 100 * 224_000);
    assert!(
        (sim.bus_load(0) - 0.0224).abs() < 1e-12,
        "{}",
        sim.bus_load(0)
    );
}

fn peers(sender: TpConfig, receiver: TpConfig, payload: Vec<u8>) -> (Sim, usize, usize) {
    let mut sim = Sim::new(&[bus()], 1);
    let mut a = Peer::new(sender, 0);
    a.outbox.push(payload);
    let a = sim.add_node(Box::new(a), &[0]);
    let b = sim.add_node(Box::new(Peer::new(receiver, 0)), &[0]);
    (sim, a, b)
}

fn ecu_side() -> TpConfig {
    TpConfig::new(CanId::standard(0x7E8), CanId::standard(0x7E0))
}

fn tester_side() -> TpConfig {
    TpConfig::new(CanId::standard(0x7E0), CanId::standard(0x7E8))
}

#[test]
fn a_4095_byte_transfer_takes_its_exact_time_against_st_min_and_block_size() {
    let payload: Vec<u8> = (0..4095).map(|i| (i % 256) as u8).collect();
    let mut rx = tester_side();
    rx.block_size = 8;
    rx.st_min = 5;
    let (mut sim, a, b) = peers(ecu_side(), rx, payload.clone());
    sim.run_until(5000 * MS);
    let got = &sim.node::<Peer>(b).unwrap().events;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, 2_705_532_000);
    assert_eq!(
        got[0].1,
        TpEvent::Message {
            from: CanId::standard(0x7E8),
            payload
        }
    );
    let sent = &sim.node::<Peer>(a).unwrap().events;
    assert_eq!(sent, &vec![(2_705_532_000, TpEvent::Sent)]);
    let fcs = sim
        .data_frames(0)
        .iter()
        .filter(|e| e.frame.id.raw() == 0x7E0)
        .count();
    assert_eq!(fcs, 1 + 584 / 8);
}

#[test]
fn n_bs_fires_when_flow_control_is_dropped() {
    let mut tx = ecu_side();
    tx.n_bs = 75 * MS;
    let mut rx = tester_side();
    rx.drop_flow_control = true;
    let (mut sim, a, _) = peers(tx, rx, (0..20).collect());
    sim.run_until(500 * MS);
    let got = &sim.node::<Peer>(a).unwrap().events;
    assert_eq!(got, &vec![(75_238_000, TpEvent::Error(TpError::Bs))]);
}

#[test]
fn too_many_flow_control_waits_end_the_transfer() {
    let mut tx = ecu_side();
    tx.max_wait = 2;
    let mut rx = tester_side();
    rx.fc_waits = 3;
    let (mut sim, a, _) = peers(tx, rx, (0..20).collect());
    sim.run_until(500 * MS);
    let got = &sim.node::<Peer>(a).unwrap().events;
    assert_eq!(
        got,
        &vec![(40_466_000, TpEvent::Error(TpError::TooManyWaits(3)))]
    );
    let waits: Vec<u64> = sim
        .data_frames(0)
        .iter()
        .filter(|e| e.frame.data[0] == 0x31)
        .map(|e| e.at)
        .collect();
    assert_eq!(waits, vec![472_000, 20_466_000, 40_466_000]);
}

#[test]
fn wait_frames_within_the_limit_still_finish() {
    let mut rx = tester_side();
    rx.fc_waits = 2;
    let (mut sim, _, b) = peers(ecu_side(), rx, (0..20).collect());
    sim.run_until(500 * MS);
    let got = &sim.node::<Peer>(b).unwrap().events;
    assert!(matches!(got[..], [(_, TpEvent::Message { .. })]), "{got:?}");
    assert!(got[0].0 > 40 * MS);
}

#[test]
fn n_cr_fires_when_the_consecutive_frame_never_comes() {
    let mut sim = Sim::new(&[bus()], 1);
    let ff = std_frame(0x7E8, &[0x10, 20, 1, 2, 3, 4, 5, 6]);
    sim.add_node(Box::new(Probe::planned("half", vec![(0, 0, ff)])), &[0]);
    let mut rx = tester_side();
    rx.n_cr = 60 * MS;
    let b = sim.add_node(Box::new(Peer::new(rx, 0)), &[0]);
    sim.run_until(500 * MS);
    let got = &sim.node::<Peer>(b).unwrap().events;
    assert_eq!(got, &vec![(60_478_000, TpEvent::Error(TpError::Cr))]);
}

#[test]
fn n_as_fires_when_the_bus_never_frees() {
    let cfg = corrupting("7E8");
    let mut sim = Sim::new(&[cfg], 1);
    let mut tx = ecu_side();
    tx.n_as = MS;
    let mut a = Peer::new(tx, 0);
    a.outbox.push(vec![1, 2, 3]);
    let a = sim.add_node(Box::new(a), &[0]);
    sim.add_node(Box::new(Probe::new("rx")), &[0]);
    sim.run_until(50 * MS);
    let got = &sim.node::<Peer>(a).unwrap().events;
    assert_eq!(got, &vec![(MS, TpEvent::Error(TpError::As))]);
}

fn corrupting(id: &str) -> BusConfig {
    BusConfig {
        errors: ErrorConfig {
            corrupt_ids: vec![id.into()],
            ..ErrorConfig::default()
        },
        ..BusConfig::default()
    }
}

#[test]
fn a_corrupted_sender_goes_error_passive_then_bus_off_then_recovers_after_128_by_11_bits() {
    let cfg = corrupting("200");
    let mut sim = Sim::new(&[cfg], 1);
    let s = sim.add_node(
        Box::new(Probe::planned(
            "bad",
            vec![(0, 0, std_frame(0x200, &[0xAA; 8]))],
        )),
        &[0],
    );
    sim.add_node(Box::new(Probe::new("rx")), &[0]);
    sim.run_until(4_040_000);
    let c = sim.controller(0, s).unwrap();
    assert_eq!((c.tec, c.state), (128, ErrorState::Passive));
    sim.run_until(11_135_999);
    let c = sim.controller(0, s).unwrap();
    assert_eq!(c.state, ErrorState::BusOff);
    sim.run_until(11_136_000);
    let c = sim.controller(0, s).unwrap();
    assert_eq!((c.state, c.tec), (ErrorState::Active, 0));
    let marks: Vec<(Kind, u64)> = sim
        .log
        .iter()
        .filter(|e| matches!(e.kind, Kind::BusOff | Kind::Recovered))
        .map(|e| (e.kind, e.at))
        .collect();
    assert_eq!(
        marks,
        vec![(Kind::BusOff, 8_314_000), (Kind::Recovered, 11_136_000)]
    );
    sim.run_until(12 * MS);
    let errors: Vec<u64> = sim
        .log
        .iter()
        .filter(|e| e.kind == Kind::Error)
        .map(|e| e.start)
        .collect();
    assert_eq!(errors.len(), 35);
    assert_eq!(errors[1] - errors[0], 252_000);
    assert_eq!(errors[16] - errors[15], 268_000);
    assert_eq!(errors[31], 8_068_000);
    assert_eq!(errors[32], 11_136_000);
}

#[test]
fn the_log_reads_as_candump() {
    let mut sim = Sim::new(&[bus()], 1);
    let p = Probe::planned("p", vec![(MS, 0, std_frame(0x7DF, &[2, 1, 0x0C]))]);
    sim.add_node(Box::new(p), &[0]);
    sim.run_until(10 * MS);
    assert_eq!(sim.candump(), "(0000000000.001146) main 7DF#02010C\n");
}
