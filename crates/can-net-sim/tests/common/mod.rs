#![allow(dead_code)]

use can_net_sim::net::NodeId;
use can_net_sim::tester::{Heard, Tester};
use can_net_sim::wire::{MS, Nanos};
use can_net_sim::{Network, parse};
use isotp::CanId;

pub const TWO: &str = r#"
[network]
name = "two"
seed = 11

[[module]]
name = "engine"
kind = "engine"
request_id = "7E0"
response_id = "7E8"
vin = "SIMNET00000000001"
answer_delay_ms = 2
calibration_ids = ["SIMENG01"]

[[module.signal]]
name = "rpm"
kind = "constant"
value = 1500

[[module.signal]]
name = "speed"
kind = "follows"
source = "rpm"
factor = 0.02

[[module.pid]]
pid = 0x0C
signal = "rpm"
bytes = 2
scale = 0.25

[[module.pid]]
pid = 0x0D
signal = "speed"

[[module.did]]
id = "F187"
text = "SIM-ENG-0001"

[[module.did]]
id = "F40C"
signal = "rpm"
bytes = 2
scale = 0.25

[[module.dtc]]
code = "P0301"
status = 0x2F

[[module]]
name = "gearbox"
kind = "transmission"
request_id = "7E1"
response_id = "7E9"
answer_delay_ms = 5
p2_ms = 50
p2_star_ms = 2000
pending_count = 2
pending_interval_ms = 1500
s3_ms = 4000
sessions = [1, 3]
clear_needs_extended = true

[[module.pid]]
pid = 0x05
value = 70
offset = -40

[[module.did]]
id = "F187"
text = "SIM-TCU-0001"

[[module.dtc]]
code = "P0700"
status = 0x09

[[module.dtc]]
code = "U0100"
status = 0x08
"#;

pub fn network(text: &str) -> (Network, NodeId) {
    let mut net = Network::new(parse(text).unwrap());
    let t = net.add_tester();
    (net, t)
}

pub fn wait(net: &mut Network, t: NodeId, limit: Nanos, n: usize) {
    let end = net.now() + limit;
    net.sim
        .run_while(end, |s| s.node::<Tester>(t).unwrap().messages().len() < n);
}

pub fn ask(net: &mut Network, t: NodeId, module: &str, payload: &[u8]) -> Vec<u8> {
    let before = net.tester(t).messages().len();
    net.physical(t, module, payload);
    wait(net, t, 6000 * MS, before + 1);
    let msgs = net.tester(t).messages();
    assert!(
        msgs.len() > before,
        "{module} did not answer {payload:02X?}: {:?}",
        net.tester(t).notes
    );
    msgs[before].2.clone()
}

pub fn from(id: u32) -> CanId {
    CanId::standard(id)
}

pub fn heard_timeout(t: &Tester) -> bool {
    t.notes
        .iter()
        .any(|n| matches!(n.heard, Heard::Timeout { .. }))
}
