mod common;

use can_net_sim::tester::Heard;
use can_net_sim::wire::MS;
use common::*;

#[test]
fn a_functional_obd_request_is_answered_by_every_module_that_supports_it() {
    let (mut net, t) = network(TWO);
    net.functional(t, &[0x01, 0x00]);
    net.run_for(100 * MS);
    let got: Vec<(u64, u32, Vec<u8>)> = net
        .tester(t)
        .messages()
        .into_iter()
        .map(|(at, id, p)| (at, id.raw(), p))
        .collect();
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0].1, 0x7E8);
    assert_eq!(got[1].1, 0x7E9);
    assert_eq!(got[0].2, vec![0x41, 0x00, 0x80, 0x18, 0x00, 0x00]);
    assert_eq!(got[1].2, vec![0x41, 0x00, 0x88, 0x00, 0x00, 0x00]);
    assert_eq!(got[0].0, 2_464_000);
    assert_eq!(got[1].0, 5_462_000);
}

#[test]
fn a_functional_request_only_reaches_modules_with_the_pid() {
    let (mut net, t) = network(TWO);
    net.functional(t, &[0x01, 0x0C]);
    net.run_for(100 * MS);
    let got = net.tester(t).messages();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].1, from(0x7E8));
    assert_eq!(got[0].2, vec![0x41, 0x0C, 0x17, 0x70]);
}

#[test]
fn answers_ready_at_the_same_instant_leave_in_id_order() {
    let text = TWO.replace("answer_delay_ms = 5", "answer_delay_ms = 2");
    let (mut net, t) = network(&text);
    net.functional(t, &[0x01, 0x00]);
    net.run_for(100 * MS);
    let frames: Vec<(u32, u64)> = net
        .sim
        .data_frames(0)
        .iter()
        .map(|e| (e.frame.id.raw(), e.start))
        .collect();
    assert_eq!(
        frames,
        vec![(0x7DF, 0), (0x7E8, 2_228_000), (0x7E9, 2_470_000)]
    );
}

#[test]
fn uds_reaches_each_module_on_its_own() {
    let (mut net, t) = network(TWO);
    let a = ask(&mut net, t, "engine", &[0x22, 0xF1, 0x87]);
    assert_eq!(&a[..3], &[0x62, 0xF1, 0x87]);
    assert_eq!(&a[3..], b"SIM-ENG-0001");
    let b = ask(&mut net, t, "gearbox", &[0x22, 0xF1, 0x87]);
    assert_eq!(&b[3..], b"SIM-TCU-0001");
    let v = ask(&mut net, t, "engine", &[0x22, 0xF1, 0x90]);
    assert_eq!(&v[3..], b"SIMNET00000000001");
    let r = ask(&mut net, t, "engine", &[0x22, 0xF4, 0x0C]);
    assert_eq!(r, vec![0x62, 0xF4, 0x0C, 0x17, 0x70]);
    assert_eq!(net.module("engine").unwrap().ecu.requests.len(), 3);
    assert_eq!(net.module("gearbox").unwrap().ecu.requests.len(), 1);
}

#[test]
fn a_follows_signal_tracks_its_source_after_a_set() {
    let (mut net, t) = network(TWO);
    net.set_signal("engine", "rpm", Some(3000.0)).unwrap();
    net.functional(t, &[0x01, 0x0D]);
    net.run_for(50 * MS);
    assert_eq!(net.tester(t).messages()[0].2, vec![0x41, 0x0D, 60]);
    assert!(net.set_signal("engine", "boost", Some(1.0)).is_err());
}

#[test]
fn response_pending_is_resent_at_its_interval_then_the_answer_comes() {
    let (mut net, t) = network(TWO);
    let before = net.now();
    let a = ask(&mut net, t, "gearbox", &[0x22, 0xF1, 0x87]);
    assert_eq!(&a[3..], b"SIM-TCU-0001");
    let notes: Vec<(u64, &'static str)> = net
        .tester(t)
        .notes
        .iter()
        .map(|n| {
            let what = match n.heard {
                Heard::Sent => "sent",
                Heard::Pending { .. } => "pending",
                Heard::Message { .. } => "answer",
                _ => "other",
            };
            (n.at - before, what)
        })
        .collect();
    assert_eq!(
        notes,
        vec![
            (220_000, "sent"),
            (5_442_000, "pending"),
            (1_505_442_000, "pending"),
            (3_006_140_000, "answer"),
        ]
    );
    assert!(!heard_timeout(net.tester(t)));
}

#[test]
fn pending_spaced_wider_than_p2_star_times_out_the_tester() {
    let text = TWO
        .replace("pending_interval_ms = 1500", "pending_interval_ms = 2000")
        .replace(
            "p2_star_ms = 2000",
            "p2_star_ms = 2000\nanswer_delay_ms_x = 0",
        );
    assert!(can_net_sim::parse(&text).is_err());
    let text = TWO.replace("pending_interval_ms = 1500", "pending_interval_ms = 2000");
    let (mut net, t) = network(&text);
    net.sim
        .node_mut::<can_net_sim::tester::Tester>(t)
        .unwrap()
        .p2_star = 1900 * MS;
    net.physical(t, "gearbox", &[0x22, 0xF1, 0x87]);
    net.run_for(6000 * MS);
    let timeout = net.tester(t).notes.iter().find_map(|n| match n.heard {
        Heard::Timeout { waited, pending } => Some((n.at, waited, pending)),
        _ => None,
    });
    assert_eq!(timeout, Some((1_905_442_000, 1_905_222_000, true)));
}

#[test]
fn the_session_ends_after_s3_without_tester_present() {
    let (mut net, t) = network(TWO);
    let a = ask(&mut net, t, "gearbox", &[0x10, 0x03]);
    assert_eq!(a, vec![0x50, 0x03, 0x00, 0x32, 0x00, 0xC8]);
    let started = net.module("gearbox").unwrap().ecu.requests.len();
    assert_eq!(started, 1);
    net.run_for(2000 * MS);
    ask(&mut net, t, "gearbox", &[0x3E, 0x00]);
    let last = net.now();
    net.run_for(3000 * MS);
    assert_eq!(net.module("gearbox").unwrap().ecu.session, 3);
    net.run_for(2000 * MS);
    let m = net.module("gearbox").unwrap();
    assert_eq!(m.ecu.session, 1);
    assert_eq!(m.session_ended.len(), 1);
    let arrived = m.answered.last().unwrap().0 - 5 * MS;
    assert_eq!(m.session_ended[0], arrived + 4000 * MS);
    assert!(m.session_ended[0] > last);
}

#[test]
fn dtcs_read_per_module_and_a_gated_clear_leaves_the_others() {
    let (mut net, t) = network(TWO);
    let e = ask(&mut net, t, "engine", &[0x19, 0x02, 0xFF]);
    assert_eq!(e, vec![0x59, 0x02, 0xFF, 0x03, 0x01, 0x00, 0x2F]);
    let g = ask(&mut net, t, "gearbox", &[0x19, 0x02, 0xFF]);
    assert_eq!(g.len(), 3 + 8);
    let refused = ask(&mut net, t, "gearbox", &[0x14, 0xFF, 0xFF, 0xFF]);
    assert_eq!(refused, vec![0x7F, 0x14, 0x7F]);
    ask(&mut net, t, "gearbox", &[0x10, 0x03]);
    let done = ask(&mut net, t, "gearbox", &[0x14, 0xFF, 0xFF, 0xFF]);
    assert_eq!(done, vec![0x54]);
    let g = ask(&mut net, t, "gearbox", &[0x19, 0x02, 0xFF]);
    assert_eq!(g, vec![0x59, 0x02, 0xFF]);
    let e2 = ask(&mut net, t, "engine", &[0x19, 0x02, 0xFF]);
    assert_eq!(e2, e);
    assert_eq!(net.module("engine").unwrap().ecu.clears, 0);
    assert_eq!(net.module("gearbox").unwrap().ecu.clears, 1);
}

#[test]
fn a_module_taken_offline_stops_answering_and_comes_back() {
    let (mut net, t) = network(TWO);
    net.set_online("gearbox", false).unwrap();
    net.functional(t, &[0x01, 0x00]);
    net.run_for(100 * MS);
    let ids: Vec<u32> = net.tester(t).messages().iter().map(|m| m.1.raw()).collect();
    assert_eq!(ids, vec![0x7E8]);
    assert!(!net.info()[1].online);
    net.set_online("gearbox", true).unwrap();
    net.functional(t, &[0x01, 0x00]);
    net.run_for(100 * MS);
    let ids: Vec<u32> = net.tester(t).messages().iter().map(|m| m.1.raw()).collect();
    assert_eq!(ids, vec![0x7E8, 0x7E8, 0x7E9]);
    assert!(net.set_online("radio", false).is_err());
}

#[test]
fn live_dtc_changes_show_in_mode_03() {
    let (mut net, t) = network(TWO);
    net.add_dtc("gearbox", "P0715", 0x08).unwrap();
    net.clear_dtc("engine", None).unwrap();
    net.functional(t, &[0x03]);
    net.run_for(100 * MS);
    let got = net.tester(t).messages();
    assert_eq!(got[0].2, vec![0x43, 0x00]);
    assert_eq!(
        got[1].2,
        vec![0x43, 0x03, 0x07, 0x00, 0xC1, 0x00, 0x07, 0x15]
    );
}
