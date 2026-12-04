use std::collections::VecDeque;
use std::time::Duration;

use link::{Link, LinkError};
use xtool::{Vci, VciOptions};

const PROBE: &str = include_str!("../../../tests/fixtures/xtool_a30m_probe.log");

fn bytes(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

struct Replay {
    script: VecDeque<(bool, Vec<u8>)>,
    pending: VecDeque<Vec<u8>>,
}

impl Replay {
    fn new(text: &str) -> Self {
        let script = text
            .lines()
            .filter_map(|l| {
                l.strip_prefix("> ")
                    .map(|h| (true, bytes(h)))
                    .or_else(|| l.strip_prefix("< ").map(|h| (false, bytes(h))))
            })
            .collect();
        Replay {
            script,
            pending: VecDeque::new(),
        }
    }
}

impl Link for Replay {
    fn send(&mut self, sent: &[u8]) -> Result<(), LinkError> {
        let (is_tx, want) = self.script.pop_front().expect("script ended");
        assert!(is_tx, "sent when an answer was due");
        assert_eq!(sent, want.as_slice());
        while matches!(self.script.front(), Some((false, _))) {
            self.pending.push_back(self.script.pop_front().unwrap().1);
        }
        Ok(())
    }
    fn read_until(&mut self, _: u8) -> Result<Vec<u8>, LinkError> {
        unimplemented!()
    }
    fn set_timeout(&mut self, _: Duration) {}
    fn timeout(&self) -> Duration {
        Duration::from_millis(100)
    }
    fn discard_input(&mut self) -> Result<Vec<u8>, LinkError> {
        Ok(Vec::new())
    }
    fn close(&mut self) -> Result<(), LinkError> {
        Ok(())
    }
    fn describe(&self) -> String {
        "a30m probe replay".into()
    }
    fn read_some(&mut self, _: Duration) -> Result<Vec<u8>, LinkError> {
        Ok(self.pending.pop_front().unwrap_or_default())
    }
}

#[test]
fn the_live_a30m_probe_replays_link_test_voltage_and_version() {
    let mut vci = Vci::new(Replay::new(PROBE), VciOptions::default());
    vci.link_test().unwrap();
    let volts = vci.voltage().unwrap();
    assert!((volts - 12.441).abs() < 0.001, "{volts}");
    assert_eq!(vci.firmware().unwrap(), "27.80");
}

#[test]
fn six_spaced_firmware_reads_all_give_the_same_four_bytes() {
    let mut vci = Vci::new(Replay::new(PROBE), VciOptions::default());
    vci.link_test().unwrap();
    vci.voltage().unwrap();
    for _ in 0..6 {
        let items = vci.run_each(&[xtool::Command::FirmwareVersion]).unwrap();
        assert_eq!(items[0], vec![0x77, 0x10, 0x27, 0x80]);
    }
}

#[test]
fn the_live_can_setup_batch_answered_by_two_acks_counts_as_done() {
    let mut vci = Vci::new(Replay::new(PROBE), VciOptions::default());
    vci.link_test().unwrap();
    vci.voltage().unwrap();
    for _ in 0..6 {
        vci.run_each(&[xtool::Command::FirmwareVersion]).unwrap();
    }
    let setup = xtool::CanSetup {
        extended: false,
        bitrate: 500_000,
    };
    let items = vci.run_each(&setup.commands()).unwrap();
    assert_eq!(items, vec![vec![0u8]; 3]);
}
