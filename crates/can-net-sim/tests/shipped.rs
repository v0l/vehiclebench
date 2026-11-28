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
