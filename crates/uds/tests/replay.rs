use std::path::PathBuf;

use elm::{Elm, ElmTransport};
use elm_sim::{Replay, spawn_replay};
use isotp::IsoTpConfig;
use link::Link;
use uds::UdsClient;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

#[test]
fn every_fixture_log_parses() {
    let dir = fixture("");
    let mut n = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "log") {
            let r = Replay::load(&path).unwrap();
            assert!(r.entries.len() > 10, "{}", path.display());
            n += 1;
        }
    }
    assert!(n >= 3);
}

#[test]
fn replay_answers_in_order_and_says_what_it_missed() {
    let text = "> ATZ\n< ELM327 v2.1\n> 0100\n< 41 00 BE 3E B8 11\n> 0100\n< 41 00 00 00 00 00\n";
    let mut r = Replay::parse("inline", text).unwrap();
    assert_eq!(r.answer("atz").unwrap().answer, vec!["ELM327 v2.1"]);
    assert_eq!(r.answer("01 00").unwrap().answer, vec!["41 00 BE 3E B8 11"]);
    assert_eq!(r.answer("0100").unwrap().answer, vec!["41 00 00 00 00 00"]);
    assert!(r.played_all());
    assert!(r.answer("0902").is_none());
    assert_eq!(r.misses, vec!["0902"]);
}

#[test]
fn bad_logs_are_refused_with_the_line() {
    assert!(Replay::parse("x", "").is_err());
    let err = Replay::parse("x", "< OK\n").unwrap_err();
    assert!(err.contains("line 1"), "{err}");
    let err = Replay::parse("x", "> ATZ\nELM327\n").unwrap_err();
    assert!(err.contains("line 2"), "{err}");
}

#[test]
fn replay_link_speaks_like_an_adapter() {
    let r = Replay::parse("inline", "> ATI\n< ELM327 v2.1\n").unwrap();
    let (mut link, handle) = spawn_replay(r);
    link.send(b"ATI\r").unwrap();
    let got = String::from_utf8(link.read_until(b'>').unwrap()).unwrap();
    assert_eq!(got, "ELM327 v2.1\r\r");
    link.send(b"ATRV\r").unwrap();
    let got = String::from_utf8(link.read_until(b'>').unwrap()).unwrap();
    assert_eq!(got, "?\r\r");
    link.close().unwrap();
    let r = handle.join().unwrap();
    assert_eq!(r.misses, vec!["ATRV"]);
}

#[test]
fn recorded_uds_session_replays_through_the_uds_client() {
    let r = Replay::load(&fixture("uds_session_can11.log")).unwrap();
    let (link, handle) = spawn_replay(r);
    let mut elm = Elm::new(link);
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let t = ElmTransport::new(elm, IsoTpConfig::obd_11bit(0))
        .map_err(|e| e.error)
        .unwrap();
    let mut c = UdsClient::new(t);
    assert_eq!(c.read_did(0xF190).unwrap(), b"1D4GP00R55B123456");
    assert_eq!(c.read_did(0xF18C).unwrap(), b"SIM0000000042");
    assert_eq!(c.pending_seen(), 1);
    let mut elm = c.into_transport().into_elm();
    elm.close().unwrap();
    let r = handle.join().unwrap();
    assert!(r.misses.is_empty(), "{:?}", r.misses);
}
