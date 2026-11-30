use can_net_sim::shipped::shipped as network;
use can_net_sim::tester::Tester;
use can_net_sim::wire::MS;
use can_net_sim::{Network, parse};
use datalog::{Log, Profile, Reader, Role, find_pulls, sample, shipped};

struct Engine<'a> {
    net: &'a mut Network,
    tester: can_net_sim::net::NodeId,
}

impl Engine<'_> {
    fn ask(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        let before = self.net.tester(self.tester).messages().len();
        self.net.physical(self.tester, "engine", payload);
        let end = self.net.now() + 2000 * MS;
        let t = self.tester;
        self.net.sim.run_while(end, |s| {
            s.node::<Tester>(t).unwrap().messages().len() < before + 1
        });
        self.net
            .tester(self.tester)
            .messages()
            .get(before)
            .map(|m| m.2.clone())
    }
}

impl Reader for Engine<'_> {
    fn read_pid(&mut self, pid: u8) -> Option<f64> {
        let r = self.ask(&[0x01, pid])?;
        obd::decode_pid(pid, &r).ok().map(|r| r.value)
    }

    fn read_did(&mut self, did: u16) -> Option<Vec<u8>> {
        let r = self.ask(&[0x22, (did >> 8) as u8, did as u8])?;
        r.strip_prefix(&[0x62, (did >> 8) as u8, did as u8])
            .map(|d| d.to_vec())
    }
}

pub fn run(profile: &Profile, seconds: u64) -> Log {
    let file = parse(network("pull").unwrap().text).unwrap();
    let mut net = Network::new(file);
    let tester = net.add_tester();
    let mut log = Log::new(profile);
    let mut engine = Engine {
        net: &mut net,
        tester,
    };
    let end = seconds * 1000;
    loop {
        let now = engine.net.now() / MS;
        if now >= end {
            break;
        }
        let values = sample(profile, &mut engine);
        log.push(now, values);
    }
    log
}

#[test]
fn the_synthetic_log_has_two_pulls_with_the_planted_events() {
    let mut profile = shipped("sim-pull").unwrap();
    profile.thresholds = Profile::parse(&format!(
        "{}\n[[threshold]]\nchannel = \"knock retard\"\nabove = 1.0\n\n[[threshold]]\nchannel = \"lambda\"\nabove = 1.05\n\n[[threshold]]\nchannel = \"fuel pressure\"\ndrop = 50\nwindow_ms = 2000\n",
        datalog::SHIPPED[1].text
    ))
    .unwrap()
    .thresholds;
    let log = run(&profile, 20);
    assert!(log.len() > 60, "{} samples", log.len());

    let pulls = find_pulls(&log, &profile.pulls);
    assert_eq!(pulls.len(), 2, "{pulls:#?}");
    let (a, b) = (&pulls[0], &pulls[1]);
    assert!(a.start_ms >= 1800 && a.start_ms <= 2600, "{}", a.start_ms);
    assert!(b.start_ms >= 11800 && b.start_ms <= 12600, "{}", b.start_ms);

    let rpm = a.stat("rpm").unwrap();
    assert!(rpm.min < 3200.0 && rpm.max > 6000.0, "{rpm:?}");
    assert!(a.stat("boost").unwrap().max > 200.0);

    assert_eq!(a.knock.len(), 1, "{:?}", a.knock);
    assert!((a.knock[0].peak - 3.0).abs() < 0.11);
    assert!(a.knock[0].rpm.unwrap() > 3000.0);
    assert!(b.knock.len() == 1 && (b.knock[0].peak - 1.5).abs() < 0.11);

    let la = a.lambda.as_ref().unwrap();
    assert!(la.leanest_over < 0.05, "{la:?}");
    let lb = b.lambda.as_ref().unwrap();
    assert!(lb.leanest_over > 0.2, "{lb:?}");
    let t = log.times_ms[lb.worst_sample];
    assert!((14000..=16500).contains(&t), "{t}");

    let names: Vec<(&str, u64)> = log
        .crossings
        .iter()
        .map(|c| (c.name.as_str(), c.t_ms))
        .collect();
    let knock: Vec<u64> = names
        .iter()
        .filter(|n| n.0 == "knock retard")
        .map(|n| n.1)
        .collect();
    assert_eq!(knock.len(), 2, "{names:?}");
    assert!((5000..5800).contains(&knock[0]) && (13000..13800).contains(&knock[1]));
    assert!(
        names
            .iter()
            .any(|n| n.0 == "lambda" && (13500..15000).contains(&n.1))
    );
    assert!(
        names
            .iter()
            .any(|n| n.0 == "fuel pressure" && (14000..15500).contains(&n.1))
    );
    assert!(log.role_index(Role::Knock).is_some());
}

#[test]
fn an_idle_log_has_no_pulls() {
    let profile = shipped("sim-pull").unwrap();
    let mut log = Log::new(&profile);
    for i in 0..50 {
        let mut row = vec![Some(0.0); profile.channels.len()];
        row[0] = Some(900.0);
        row[1] = Some(8.0);
        log.push(i * 100, row);
    }
    assert!(find_pulls(&log, &profile.pulls).is_empty());
}
