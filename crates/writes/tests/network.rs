use std::time::Duration;

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use elm::{Elm, ObdReads, Timeouts};
use elm_sim::{Profile, spawn_network};
use isotp::CanId;
use writes::{Function, Gate, ObdTarget};

#[test]
fn a_gated_obd_clear_on_one_module_leaves_the_other_untouched() {
    let runner = Runner::start(Network::new(
        parse(shipped("petrol").unwrap().text).unwrap(),
    ));
    let (link, _sim) = spawn_network(Profile::genuine(), runner.port("elm"));
    let mut elm = Elm::with_timeouts(
        link,
        Timeouts {
            command: Duration::from_millis(1500),
            ..Timeouts::default()
        },
    );
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let before = elm.read_dtcs().unwrap();
    assert_eq!(before.stored.len(), 2);
    let ecu = CanId::standard(0x7E0);
    let mut gate = Gate::on();
    let allow = gate.allow(ecu, &Function::ObdClear, "7E0").unwrap();
    let report = {
        let mut t = ObdTarget::new(&mut elm, ecu).unwrap();
        gate.run(&mut t, Some(&allow), &Function::ObdClear)
    };
    assert!(report.done(), "{}", report.text());
    let after = elm.read_dtcs().unwrap();
    let stored: Vec<(String, usize)> = after
        .stored
        .iter()
        .map(|g| (g.ecu.to_string(), g.codes.len()))
        .collect();
    assert_eq!(stored, vec![("7E8".into(), 0), ("7E9".into(), 1)]);
    let (engine, gearbox) = runner.with(|n| {
        (
            n.module("engine").unwrap().ecu.clears,
            n.module("gearbox").unwrap().ecu.clears,
        )
    });
    assert_eq!((engine, gearbox), (1, 0));
    runner.stop();
}
