use std::time::Duration;

use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use elm::{Elm, ElmTransport, Timeouts};
use elm_sim::{Profile, spawn_network};
use isotp::{CanId, IsoTpConfig};
use uds::UdsClient;
use writes::coding::*;
use writes::{Gate, UdsTarget};

type Client = UdsClient<ElmTransport<link::PipeLink>>;

struct Bench {
    runner: Runner,
    client: Client,
    _sim: elm_sim::SimHandle,
}

fn bench_with(text: &str, tx: u32) -> Bench {
    let runner = Runner::start(Network::new(parse(text).unwrap()));
    let (link, sim) = spawn_network(Profile::genuine(), runner.port("tester"));
    let mut elm = Elm::with_timeouts(
        link,
        Timeouts {
            command: Duration::from_millis(1500),
            ..Timeouts::default()
        },
    );
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    let config = IsoTpConfig::physical(CanId::standard(tx), CanId::standard(tx + 8));
    let t = ElmTransport::new(elm, config).map_err(|e| e.error).unwrap();
    Bench {
        runner,
        client: UdsClient::new(t),
        _sim: sim,
    }
}

fn bench(tx: u32) -> Bench {
    bench_with(shipped("coding").unwrap().text, tx)
}

fn engine() -> Module {
    shipped_modules()
        .into_iter()
        .find(|m| m.name == "sim-engine")
        .unwrap()
}

fn body() -> Module {
    shipped_modules()
        .into_iter()
        .find(|m| m.name == "sim-body")
        .unwrap()
}

fn written(b: &Bench) -> Vec<u8> {
    b.client
        .log()
        .iter()
        .map(|x| x.request[0])
        .filter(|s| matches!(s, 0x2E | 0x31))
        .collect()
}

fn module_did(b: &Bench, module: &str, did: u16) -> Vec<u8> {
    b.runner.with(|n| {
        n.module(module)
            .unwrap()
            .ecu
            .written
            .iter()
            .rev()
            .find(|(d, _)| *d == did)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    })
}

fn change(
    b: &mut Bench,
    gate: &mut Gate,
    m: &Module,
    id: &str,
    wanted: Wanted,
    typed: &str,
) -> CodingReport {
    let ask = Ask {
        setting: id.to_string(),
        wanted,
        typed_ecu: m.ecu.to_string(),
        typed_value: typed.to_string(),
    };
    let mut t = UdsTarget::through_elm(&mut b.client);
    write(gate, &mut t, m, &ask)
}

#[test]
fn shipped_coding_files_parse_and_name_their_settings() {
    let mods = shipped_modules();
    assert_eq!(mods.len(), 2);
    let e = engine();
    assert_eq!(e.ecu, CanId::standard(0x7E0));
    let ids: Vec<&str> = e.settings.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "idle_speed",
            "rev_limit",
            "speed_limiter",
            "start_stop",
            "service_reset"
        ]
    );
    assert!(e.setting("rev_limit").unwrap().protection);
    assert_eq!(e.setting("idle_speed").unwrap().session, 3);
    assert_eq!(e.setting("start_stop").unwrap().session, 1);
    let on_disk: Vec<String> = std::fs::read_dir(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/sim/coding"),
    )
    .unwrap()
    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
    .collect();
    assert_eq!(on_disk.len(), SHIPPED_CODING.len());
}

#[test]
fn bad_coding_files_list_every_problem() {
    let text = r#"
[module]
name = "x"
title = "x"
request_id = "7G0"

[[setting]]
id = "a"
title = "a"
kind = "number"
did = "0110"
bytes = 2
min = 10
max = 5

[[setting]]
id = "a"
title = "b"
kind = "choice"
did = "0111"
bytes = 1

[[setting]]
id = "c"
title = "c"
kind = "bits"
did = "0112"
byte = 0
bit = 6
length = 4
"#;
    let errors = parse_module("x.toml", text).unwrap_err();
    let all = errors.join("\n");
    assert!(all.contains("request_id"), "{all}");
    assert!(all.contains("min 10 is above max 5"), "{all}");
    assert!(all.contains("listed twice"), "{all}");
    assert!(all.contains("no options"), "{all}");
    assert!(all.contains("bit 6 with length 4"), "{all}");
    assert!(all.contains("software"), "{all}");
}

#[test]
fn an_out_of_range_value_is_refused_before_anything_is_sent() {
    let mut b = bench(0x7E0);
    let m = engine();
    let mut gate = Gate::on();
    for (id, v) in [
        ("idle_speed", 600.0),
        ("idle_speed", 1200.0),
        ("idle_speed", 805.0),
        ("rev_limit", 7000.0),
    ] {
        let r = change(&mut b, &mut gate, &m, id, Wanted::Number(v), &v.to_string());
        assert!(matches!(r.outcome, CodingOutcome::NotSent(_)), "{id} {v}");
        assert!(r.text().contains("not sent"), "{}", r.text());
    }
    let r = change(&mut b, &mut gate, &m, "start_stop", Wanted::Choice(5), "");
    assert!(r.text().contains("not one of"), "{}", r.text());
    assert!(b.client.log().is_empty(), "nothing at all goes to the car");
    assert!(written(&b).is_empty());
}

#[test]
fn a_change_is_read_back_and_undo_restores_it() {
    let mut b = bench(0x7E0);
    let m = engine();
    let mut gate = Gate::on();
    let read = {
        let mut t = UdsTarget::through_elm(&mut b.client);
        read_module(&mut t, &m)
    };
    assert_eq!(read.software.as_deref(), Ok("SIMENG-SW-0101"));
    assert!(read.known);
    assert_eq!(read.text("idle_speed"), "800 rpm");
    let r = change(
        &mut b,
        &mut gate,
        &m,
        "idle_speed",
        Wanted::Number(850.0),
        "",
    );
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.before.as_deref(), Some(&[0x03, 0x20][..]));
    assert_eq!(r.after.as_deref(), Some(&[0x03, 0x52][..]));
    assert_eq!(r.before_text.as_deref(), Some("800 rpm"));
    assert_eq!(r.after_text.as_deref(), Some("850 rpm"));
    assert!(r.text().contains("read back 850 rpm"), "{}", r.text());
    assert_eq!(module_did(&b, "engine", 0x0110), vec![0x03, 0x52]);
    let undo = r.undo().unwrap();
    let back = {
        let mut t = UdsTarget::through_elm(&mut b.client);
        write(&mut gate, &mut t, &m, &undo)
    };
    assert!(back.done(), "{}", back.text());
    assert_eq!(back.after.as_deref(), Some(&[0x03, 0x20][..]));
    assert_eq!(module_did(&b, "engine", 0x0110), vec![0x03, 0x20]);
    let session = b.runner.with(|n| n.module("engine").unwrap().ecu.session);
    assert_eq!(session, 1, "the session goes back to default after a write");
}

#[test]
fn a_protected_limit_needs_the_new_value_typed() {
    let mut b = bench(0x7E0);
    let m = engine();
    let mut gate = Gate::on();
    let r = change(
        &mut b,
        &mut gate,
        &m,
        "rev_limit",
        Wanted::Number(6000.0),
        "6500",
    );
    assert!(matches!(r.outcome, CodingOutcome::NotSent(_)));
    assert!(r.text().contains("type 6000"), "{}", r.text());
    assert!(written(&b).is_empty());
    let r = change(
        &mut b,
        &mut gate,
        &m,
        "rev_limit",
        Wanted::Number(6000.0),
        "6000",
    );
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.after_text.as_deref(), Some("6000 rpm"));
}

#[test]
fn a_refused_write_is_not_done_with_the_nrc() {
    let mut b = bench(0x7E0);
    let m = engine();
    let mut gate = Gate::on();
    let r = change(
        &mut b,
        &mut gate,
        &m,
        "speed_limiter",
        Wanted::Number(160.0),
        "160",
    );
    assert!(!r.done());
    assert_eq!(r.nrc(), Some(0x22));
    let t = r.text();
    assert!(t.contains("not done"), "{t}");
    assert!(t.contains("NRC 22 conditionsNotCorrect"), "{t}");
    assert_eq!(r.undo(), None);
    assert_eq!(written(&b), vec![0x2E]);
}

#[test]
fn the_session_the_setting_needs_is_entered_and_enforced() {
    let mut b = bench(0x7E0);
    let m = engine();
    let mut gate = Gate::on();
    let r = change(&mut b, &mut gate, &m, "start_stop", Wanted::Choice(0), "");
    assert!(r.done(), "{}", r.text());
    assert!(
        !b.client.log().iter().any(|x| x.request == [0x10, 0x03]),
        "a default session setting does not switch session"
    );
    let mut wrong = engine();
    for s in &mut wrong.settings {
        s.session = 1;
    }
    let r = change(
        &mut b,
        &mut gate,
        &wrong,
        "idle_speed",
        Wanted::Number(900.0),
        "",
    );
    assert!(!r.done());
    assert_eq!(r.nrc(), Some(0x7F), "{}", r.text());
    let only_default = shipped("coding").unwrap().text.replace(
        "calibration_ids = [\"SIMENG0101\"]",
        "calibration_ids = [\"SIMENG0101\"]\nsessions = [1]",
    );
    let mut b = bench_with(&only_default, 0x7E0);
    let before = written(&b).len();
    let r = change(
        &mut b,
        &mut gate,
        &m,
        "idle_speed",
        Wanted::Number(900.0),
        "",
    );
    assert!(
        matches!(r.outcome, CodingOutcome::NotSent(_)),
        "{}",
        r.text()
    );
    assert!(r.text().contains("needs session 03"), "{}", r.text());
    assert_eq!(written(&b).len(), before, "the gate sent nothing");
}

#[test]
fn unknown_software_is_refused() {
    let other = shipped("coding")
        .unwrap()
        .text
        .replace("SIMENG-SW-0101", "SIMENG-SW-0999");
    let mut b = bench_with(&other, 0x7E0);
    let m = engine();
    let mut gate = Gate::on();
    let read = {
        let mut t = UdsTarget::through_elm(&mut b.client);
        read_module(&mut t, &m)
    };
    assert!(!read.known);
    let r = change(
        &mut b,
        &mut gate,
        &m,
        "idle_speed",
        Wanted::Number(850.0),
        "",
    );
    assert!(matches!(r.outcome, CodingOutcome::NotSent(_)));
    assert!(r.text().contains("SIMENG-SW-0999"), "{}", r.text());
    assert!(written(&b).is_empty());
}

#[test]
fn a_typed_confirmation_for_another_ecu_is_refused() {
    let mut b = bench(0x7E0);
    let m = engine();
    let mut gate = Gate::on();
    let ask = Ask {
        setting: "idle_speed".into(),
        wanted: Wanted::Number(850.0),
        typed_ecu: "7E2".into(),
        typed_value: String::new(),
    };
    let r = {
        let mut t = UdsTarget::through_elm(&mut b.client);
        write(&mut gate, &mut t, &m, &ask)
    };
    assert!(matches!(r.outcome, CodingOutcome::NotSent(_)));
    assert!(written(&b).is_empty());
    let mut off = Gate::off();
    let r = change(
        &mut b,
        &mut off,
        &m,
        "idle_speed",
        Wanted::Number(850.0),
        "",
    );
    assert!(
        r.text().contains("writes to the car are off"),
        "{}",
        r.text()
    );
    assert!(written(&b).is_empty());
}

#[test]
fn long_coding_bits_change_only_their_own_bits() {
    let mut b = bench(0x7E2);
    let m = body();
    let mut gate = Gate::on();
    let read = {
        let mut t = UdsTarget::through_elm(&mut b.client);
        read_module(&mut t, &m)
    };
    assert_eq!(read.text("drl"), "on");
    assert_eq!(read.text("cornering_fog"), "off");
    assert_eq!(read.text("coming_home"), "40 s");
    let r = change(
        &mut b,
        &mut gate,
        &m,
        "cornering_fog",
        Wanted::Choice(1),
        "",
    );
    assert!(r.done(), "{}", r.text());
    assert_eq!(module_did(&b, "body", 0x0600), vec![0x03, 0x04, 0x00, 0x00]);
    let r = change(&mut b, &mut gate, &m, "coming_home", Wanted::Choice(2), "");
    assert!(r.done(), "{}", r.text());
    assert_eq!(module_did(&b, "body", 0x0600), vec![0x03, 0x02, 0x00, 0x00]);
    let undo = r.undo().unwrap();
    let back = {
        let mut t = UdsTarget::through_elm(&mut b.client);
        write(&mut gate, &mut t, &m, &undo)
    };
    assert!(back.done(), "{}", back.text());
    assert_eq!(module_did(&b, "body", 0x0600), vec![0x03, 0x04, 0x00, 0x00]);
}

#[test]
fn a_positive_reply_with_a_different_read_back_is_not_done() {
    let mut b = bench(0x7E2);
    let m = body();
    let mut gate = Gate::on();
    let r = change(
        &mut b,
        &mut gate,
        &m,
        "drl_brightness",
        Wanted::Number(60.0),
        "",
    );
    assert!(
        r.gate.as_ref().is_some_and(|g| g.done()),
        "the control unit answered 6E: {}",
        r.text()
    );
    assert!(!r.done(), "{}", r.text());
    assert!(
        matches!(r.outcome, CodingOutcome::NotDone { nrc: None, .. }),
        "{:?}",
        r.outcome
    );
    let t = r.text();
    assert!(t.starts_with("not done"), "{t}");
    assert!(t.contains("0601"), "{t}");
    assert!(t.contains("reads back 50, not 3C"), "{t}");
    assert_eq!(r.before.as_deref(), Some(&[0x50][..]));
    assert_eq!(r.after.as_deref(), Some(&[0x50][..]));
    let undo = r
        .undo()
        .expect("the old value stays restorable after a mismatch");
    assert_eq!(undo.wanted, Wanted::Restore(vec![0x50]));
    assert_eq!(undo.typed_ecu, "7E2");
    assert_eq!(r.before_text.as_deref(), Some("80 %"));
}

#[test]
fn a_service_reset_runs_its_routine_and_reads_the_interval_back() {
    let mut b = bench(0x7E0);
    let m = engine();
    let mut gate = Gate::on();
    let r = change(&mut b, &mut gate, &m, "service_reset", Wanted::Run, "");
    assert!(r.done(), "{}", r.text());
    assert_eq!(r.before_text.as_deref(), Some("500 km"));
    assert_eq!(r.after_text.as_deref(), Some("15000 km"));
    assert_eq!(r.undo(), None, "a routine has no undo");
    assert_eq!(written(&b), vec![0x31]);
}

#[test]
fn a_backup_lists_every_value_read() {
    let mut b = bench(0x7E0);
    let m = engine();
    let read = {
        let mut t = UdsTarget::through_elm(&mut b.client);
        read_module(&mut t, &m)
    };
    let text = read.backup();
    assert!(text.contains("module = \"sim-engine\""), "{text}");
    assert!(text.contains("software = \"SIMENG-SW-0101\""), "{text}");
    assert!(text.contains("did = \"0110\""), "{text}");
    assert!(text.contains("hex = \"0320\""), "{text}");
    assert!(text.contains("hex = \"1964\""), "{text}");
}
