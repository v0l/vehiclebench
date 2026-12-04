mod common;

use can_net_sim::config::{ByteOrder, PackedSignal};
use can_net_sim::module::{pack_signal, unpack_signal};
use can_net_sim::wire::MS;
use can_net_sim::{Network, parse};
use common::*;

const BROADCASTS: &str = r#"
[network]
seed = 5

[[module]]
name = "engine"
kind = "engine"
request_id = "7E0"
response_id = "7E8"

[[module.signal]]
name = "rpm"
kind = "constant"
value = 2000

[[module.broadcast]]
id = "100"
period_ms = 10
[[module.broadcast.signal]]
signal = "rpm"
start_bit = 0
length = 16
scale = 0.25

[[module.broadcast]]
id = "200"
period_ms = 20
phase_ms = 5
dlc = 4
[[module.broadcast.signal]]
value = 90
start_bit = 7
length = 8
byte_order = "big"
offset = -40
"#;

#[test]
fn broadcast_frames_keep_their_period_against_the_bus_clock() {
    let (mut net, _) = network(BROADCASTS);
    net.run_for(1000 * MS);
    let m = net.module("engine").unwrap();
    let s = m.broadcast_stats();
    assert_eq!((s[0].sent, s[1].sent), (100, 50));
    for (k, start) in s[0].starts.iter().enumerate() {
        assert_eq!(*start, k as u64 * 10 * MS);
    }
    for (k, start) in s[1].starts.iter().enumerate() {
        assert_eq!(*start, 5 * MS + k as u64 * 20 * MS);
    }
    let first = &net.sim.data_frames(0)[0].frame;
    assert_eq!(first.data, vec![0x40, 0x1F, 0, 0, 0, 0, 0, 0]);
    let second = net
        .sim
        .data_frames(0)
        .into_iter()
        .find(|e| e.frame.id.raw() == 0x200)
        .unwrap();
    assert_eq!(second.frame.data, vec![130, 0, 0, 0]);
}

#[test]
fn bus_load_follows_the_broadcast_table() {
    let (mut net, _) = network(BROADCASTS);
    net.run_for(1000 * MS);
    let busy = net.sim.buses[0].busy_ns;
    let f100 = can_net_sim::wire::frame_nanos(
        isotp::CanId::standard(0x100),
        &[0x40, 0x1F, 0, 0, 0, 0, 0, 0],
        500_000,
    );
    let f200 =
        can_net_sim::wire::frame_nanos(isotp::CanId::standard(0x200), &[130, 0, 0, 0], 500_000);
    assert_eq!((f100, f200), (250_000, 174_000));
    assert_eq!(busy, 100 * f100 + 50 * f200);
    assert!((net.sim.bus_load(0) - 0.0337).abs() < 1e-12);
}

#[test]
fn jitter_moves_each_frame_within_its_bound_and_repeats_for_the_seed() {
    let text = BROADCASTS.replace("period_ms = 10", "period_ms = 10\njitter_ms = 1");
    let run = |seed: u64| {
        let mut net =
            Network::new(parse(&text.replace("seed = 5", &format!("seed = {seed}"))).unwrap());
        net.run_for(500 * MS);
        net.module("engine").unwrap().broadcast_stats()[0]
            .starts
            .clone()
    };
    let a = run(5);
    assert_eq!(a, run(5));
    assert_ne!(a, run(6));
    let mut moved = 0;
    for (k, s) in a.iter().enumerate() {
        let nominal = k as i64 * 10_000_000;
        let d = *s as i64 - nominal;
        assert!(d.abs() <= 1_000_000 + 252_000, "frame {k} at {s}");
        if d != 0 {
            moved += 1;
        }
    }
    assert!(moved > 40, "{moved}");
}

const SATURATED: &str = r#"
[[bus]]
name = "main"
bitrate = 125000

[[module]]
name = "flood"
kind = "body"
request_id = "7E2"
response_id = "7EA"
protocols = ["uds"]

[[module.broadcast]]
id = "050"
period_ms = 1

[[module]]
name = "engine"
kind = "engine"
request_id = "7E0"
response_id = "7E8"
protocols = ["uds"]

[[module.broadcast]]
id = "300"
period_ms = 5
"#;

#[test]
fn a_saturated_bus_starves_the_low_priority_broadcast_which_overruns() {
    let mut net = Network::new(parse(SATURATED).unwrap());
    net.run_for(100 * MS);
    let flood = net.module("flood").unwrap().broadcast_stats()[0].clone();
    let eng = net.module("engine").unwrap().broadcast_stats()[0].clone();
    let frame = can_net_sim::wire::frame_nanos(isotp::CanId::standard(0x300), &[0; 8], 125_000);
    let flood_frame =
        can_net_sim::wire::frame_nanos(isotp::CanId::standard(0x050), &[0; 8], 125_000);
    assert_eq!((frame, flood_frame), (1_008_000, 1_016_000));
    assert_eq!(flood.sent, 98);
    assert_eq!(flood.slips[1], 16_000);
    assert_eq!(eng.queued, 21);
    assert_eq!(eng.sent, 0);
    assert_eq!(eng.overruns, 20);
    assert!(net.sim.bus_load(0) > 0.995);
}

#[test]
fn a_slower_flood_leaves_gaps_and_the_low_priority_frame_slips_by_a_frame() {
    let text = SATURATED.replace("period_ms = 1\n", "period_ms = 2\n");
    let mut net = Network::new(parse(&text).unwrap());
    net.run_for(100 * MS);
    let eng = net.module("engine").unwrap().broadcast_stats()[0].clone();
    assert_eq!(eng.sent, 20);
    assert_eq!(eng.overruns, 0);
    assert_eq!(eng.slips[0], 1_016_000);
    assert_eq!(eng.slips[1], 16_000);
    assert!(eng.slips.iter().all(|s| *s <= 1_016_000), "{:?}", eng.slips);
}

#[test]
fn broadcast_traffic_delays_a_diagnostic_reply() {
    let quiet = TWO.to_string();
    let busy = TWO.replace(
        "[[module.dtc]]\ncode = \"P0301\"",
        "[[module.broadcast]]\nid = \"010\"\nperiod_ms = 2\nphase_ms = 2.1\n\n[[module.dtc]]\ncode = \"P0301\"",
    );
    let first_answer = |text: &str| {
        let (mut net, t) = network(text);
        net.functional(t, &[0x01, 0x00]);
        net.run_for(20 * MS);
        net.tester(t).messages()[0].0
    };
    let q = first_answer(&quiet);
    let b = first_answer(&busy);
    assert_eq!(q, 2_464_000);
    assert!(b > q, "{b} {q}");
    assert_eq!(b - q, 2_354_000 - 2_228_000);
}

const INJECT: &str = r#"
[network]
seed = 99

[[bus]]
name = "main"
[bus.errors]
drop_rate = 0.1
delay_rate = 0.1
delay_ms = 3
corrupt_rate = 0.05

[[module]]
name = "engine"
kind = "engine"
request_id = "7E0"
response_id = "7E8"
[[module.broadcast]]
id = "100"
period_ms = 5
"#;

#[test]
fn error_injection_repeats_for_the_same_seed() {
    let run = |text: &str| {
        let mut net = Network::new(parse(text).unwrap());
        net.run_for(2000 * MS);
        (
            net.sim.candump(),
            net.sim.buses[0].dropped,
            net.sim.buses[0].error_frames,
        )
    };
    let (a, dropped, errors) = run(INJECT);
    let (b, _, _) = run(INJECT);
    assert_eq!(a, b);
    assert!(dropped > 20 && errors > 5, "{dropped} {errors}");
    assert!(a.contains(" dropped"));
    assert!(a.contains(" 20000080#"));
    let (c, _, _) = run(&INJECT.replace("seed = 99", "seed = 100"));
    assert_ne!(a, c);
}

#[test]
fn a_corrupted_iso_tp_sequence_is_reported_by_the_tester() {
    let text = TWO.replace(
        "[[module]]\nname = \"engine\"",
        "[[bus]]\nname = \"main\"\n[bus.errors]\nsequence_rate = 1.0\n\n[[module]]\nname = \"engine\"",
    );
    let (mut net, t) = network(&text);
    net.physical(t, "engine", &[0x22, 0xF1, 0x90]);
    net.run_for(3000 * MS);
    let errors: Vec<String> = net
        .tester(t)
        .notes
        .iter()
        .filter_map(|n| match &n.heard {
            can_net_sim::tester::Heard::Tp { error, .. } => Some(error.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        errors,
        vec!["wrong sequence number: expected 1, got 2".to_string()]
    );
}

#[test]
fn packed_signals_round_trip_in_both_byte_orders() {
    let little = PackedSignal {
        start_bit: 4,
        length: 12,
        scale: 0.5,
        ..PackedSignal::default()
    };
    let big = PackedSignal {
        start_bit: 15,
        length: 16,
        byte_order: ByteOrder::Big,
        ..PackedSignal::default()
    };
    let mut d = vec![0u8; 8];
    pack_signal(&mut d, &little, 1000.0, 8);
    pack_signal(&mut d, &big, 0x1234 as f64, 8);
    assert_eq!(&d[..4], &[0x00, 0x12, 0x34, 0x00]);
    let mut d = vec![0u8; 8];
    pack_signal(&mut d, &little, 1000.0, 8);
    assert_eq!(&d[..2], &[0x00, 0x7D]);
    assert_eq!(unpack_signal(&d, &little, 8), Some(1000.0));
    let mut e = vec![0u8; 8];
    pack_signal(&mut e, &big, 4660.0, 8);
    assert_eq!(unpack_signal(&e, &big, 8), Some(4660.0));
}

const GATEWAY: &str = r#"
[network]
tester_bus = "diag"

[[bus]]
name = "diag"
[[bus]]
name = "powertrain"
bitrate = 250000

[[module]]
name = "gateway"
kind = "gateway"
[module.gateway]
buses = ["diag", "powertrain"]
forward = ["120"]
delay_ms = 0.5

[[module]]
name = "inverter"
kind = "other"
bus = "powertrain"
request_id = "7E3"
response_id = "7EB"
answer_delay_ms = 1
[[module.pid]]
pid = 0x05
value = 30
offset = -40
[[module.broadcast]]
id = "120"
period_ms = 50
phase_ms = 10
[[module.broadcast]]
id = "121"
period_ms = 50
phase_ms = 10
"#;

#[test]
fn the_gateway_forwards_diagnostics_and_listed_ids_between_buses() {
    let (mut net, t) = network(GATEWAY);
    net.functional(t, &[0x01, 0x05]);
    net.run_for(100 * MS);
    let got = net.tester(t).messages();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1.raw(), 0x7EB);
    assert_eq!(got[0].2, vec![0x41, 0x05, 70]);
    let diag = net.sim.counts_by_id(0);
    assert_eq!(diag.get(&isotp::CanId::standard(0x120)), Some(&2));
    assert_eq!(diag.get(&isotp::CanId::standard(0x121)), None);
    let pt = net.sim.data_frames(1);
    let req = pt.iter().find(|e| e.frame.id.raw() == 0x7DF).unwrap();
    let diag_req = net.sim.data_frames(0)[0].at;
    assert_eq!(req.start, diag_req + 500_000);
    net.set_online("gateway", false).unwrap();
    net.functional(t, &[0x01, 0x05]);
    net.run_for(100 * MS);
    assert_eq!(net.tester(t).messages().len(), 1);
}
