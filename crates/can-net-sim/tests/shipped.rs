mod common;

use can_net_sim::shipped::SHIPPED;
use can_net_sim::tester::Tester;
use can_net_sim::wire::MS;
use can_net_sim::{Network, parse};
use common::ask;

#[test]
fn every_shipped_network_validates_and_matches_its_file() {
    for s in SHIPPED {
        let net = parse(s.text).unwrap_or_else(|e| panic!("{}: {e:?}", s.name));
        assert_eq!(net.network.name, s.name);
        let on_disk = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(s.file),
        )
        .unwrap();
        assert_eq!(on_disk, s.text);
    }
}

#[test]
fn the_ev_has_five_modules_behind_a_gateway() {
    let file = parse(can_net_sim::shipped::shipped("ev").unwrap().text).unwrap();
    let mut net = Network::new(file);
    assert_eq!(net.modules.len(), 5);
    assert_eq!(net.gateways.len(), 1);
    let t = net.add_tester();
    net.functional(t, &[0x01, 0x00]);
    net.run_for(200 * MS);
    let mut ids: Vec<u32> = net
        .sim
        .node::<Tester>(t)
        .unwrap()
        .messages()
        .iter()
        .map(|m| m.1.raw())
        .collect();
    ids.sort();
    assert_eq!(ids, vec![0x7E8, 0x7EC, 0x7ED]);
    for m in ["vcu", "bms", "inverter", "abs"] {
        let a = ask(&mut net, t, m, &[0x22, 0xF1, 0x87]);
        assert_eq!(&a[..3], &[0x62, 0xF1, 0x87], "{m}");
    }
}

#[test]
fn the_petrol_engine_has_two_freeze_frames_readiness_and_tests() {
    let file = parse(can_net_sim::shipped::shipped("petrol").unwrap().text).unwrap();
    let mut net = Network::new(file);
    let t = net.add_tester();
    assert_eq!(
        ask(&mut net, t, "engine", &[0x02, 0x02, 0x00]),
        vec![0x42, 0x02, 0x00, 0x03, 0x01]
    );
    assert_eq!(
        ask(&mut net, t, "engine", &[0x02, 0x02, 0x01]),
        vec![0x42, 0x02, 0x01, 0x04, 0x20]
    );
    assert_eq!(
        ask(&mut net, t, "engine", &[0x02, 0x0C, 0x01]),
        vec![0x42, 0x0C, 0x01, 0x23, 0x28]
    );
    assert_eq!(
        ask(&mut net, t, "engine", &[0x01, 0x01]),
        vec![0x41, 0x01, 0x82, 0x07, 0xE5, 0x04]
    );
    assert_eq!(
        ask(&mut net, t, "engine", &[0x01, 0x41]),
        vec![0x41, 0x41, 0x00, 0x07, 0xE5, 0x25]
    );
    let a = ask(&mut net, t, "engine", &[0x06, 0x21]);
    let r = obd::decode_tests(&a).unwrap();
    assert_eq!(r.len(), 2);
    assert!(!r[0].passed());
    assert_eq!(r[1].value, -12.5);
}

#[test]
fn the_29_bit_car_answers_on_29_bit_ids() {
    let file = parse(can_net_sim::shipped::shipped("car29").unwrap().text).unwrap();
    assert!(file.is_29bit());
    let mut net = Network::new(file);
    let t = net.add_tester();
    net.sim.node_mut::<Tester>(t).unwrap().tp.tx = isotp::CanId::extended(0x18DA_10F1);
    net.functional(t, &[0x01, 0x00]);
    net.run_for(100 * MS);
    let ids: Vec<u32> = net.tester(t).messages().iter().map(|m| m.1.raw()).collect();
    assert_eq!(ids, vec![0x18DA_F110, 0x18DA_F118]);
    let a = ask(&mut net, t, "body", &[0x22, 0xF1, 0x87]);
    assert_eq!(&a[3..], b"SIM29-BCM-PART");
}

#[test]
fn the_coding_car_writes_refuses_and_resets() {
    let file = parse(can_net_sim::shipped::shipped("coding").unwrap().text).unwrap();
    let mut net = Network::new(file);
    let t = net.add_tester();
    let steps: &[(&[u8], &[u8])] = &[
        (&[0x2E, 0x01, 0x10, 0x03, 0x52], &[0x7F, 0x2E, 0x7F]),
        (&[0x2E, 0x01, 0x13, 0x00], &[0x6E, 0x01, 0x13]),
        (&[0x31, 0x01, 0x02, 0x01], &[0x7F, 0x31, 0x7F]),
        (&[0x2E, 0x01, 0x10, 0x03], &[0x7F, 0x2E, 0x7F]),
    ];
    for (ask_for, want) in steps {
        assert_eq!(ask(&mut net, t, "engine", ask_for), *want, "{ask_for:02X?}");
    }
    assert_eq!(ask(&mut net, t, "engine", &[0x10, 0x03])[..2], [0x50, 0x03]);
    let steps: &[(&[u8], &[u8])] = &[
        (&[0x2E, 0x01, 0x10, 0x03], &[0x7F, 0x2E, 0x13]),
        (&[0x2E, 0x01, 0x10, 0x03, 0x52], &[0x6E, 0x01, 0x10]),
        (&[0x22, 0x01, 0x10], &[0x62, 0x01, 0x10, 0x03, 0x52]),
        (&[0x2E, 0x01, 0x12, 0xA0], &[0x7F, 0x2E, 0x22]),
        (&[0x31, 0x01, 0x02, 0x01], &[0x71, 0x01, 0x02, 0x01]),
        (&[0x22, 0x01, 0x20], &[0x62, 0x01, 0x20, 0x05, 0xDC]),
        (&[0x31, 0x01, 0x09, 0x99], &[0x7F, 0x31, 0x31]),
    ];
    for (ask_for, want) in steps {
        assert_eq!(ask(&mut net, t, "engine", ask_for), *want, "{ask_for:02X?}");
    }
    assert_eq!(ask(&mut net, t, "body", &[0x10, 0x03])[..2], [0x50, 0x03]);
    assert_eq!(
        ask(&mut net, t, "body", &[0x2E, 0x06, 0x01, 0x3C]),
        [0x6E, 0x06, 0x01]
    );
    assert_eq!(
        ask(&mut net, t, "body", &[0x22, 0x06, 0x01]),
        [0x62, 0x06, 0x01, 0x50]
    );
}
