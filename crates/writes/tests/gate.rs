use std::time::{Duration, Instant};

use isotp::CanId;
use writes::*;

const ECU: CanId = CanId::standard(0x7E0);
const OTHER: CanId = CanId::standard(0x7E1);

struct Fake {
    ecu: CanId,
    volts: Result<f32, String>,
    session: Result<u8, String>,
    reply: Option<Vec<u8>>,
    sent: Vec<Vec<u8>>,
    asked_battery: usize,
}

impl Fake {
    fn new() -> Self {
        Fake {
            ecu: ECU,
            volts: Ok(12.6),
            session: Ok(SESSION_EXTENDED),
            reply: None,
            sent: Vec::new(),
            asked_battery: 0,
        }
    }

    fn answering(reply: &[u8]) -> Self {
        Fake {
            reply: Some(reply.to_vec()),
            ..Fake::new()
        }
    }
}

impl WriteTarget for Fake {
    fn ecu(&self) -> CanId {
        self.ecu
    }

    fn battery_volts(&mut self) -> Result<f32, String> {
        self.asked_battery += 1;
        self.volts.clone()
    }

    fn active_session(&mut self) -> Result<u8, String> {
        self.session.clone()
    }

    fn send(&mut self, request: &[u8]) -> Result<Sent, String> {
        self.sent.push(request.to_vec());
        Ok(match &self.reply {
            Some(p) => Sent::Reply {
                from: "7E8".into(),
                payload: p.clone(),
            },
            None => Sent::Nothing,
        })
    }
}

fn every_path() -> Vec<(Function, Vec<u8>)> {
    vec![
        (Function::ObdClear, vec![0x44]),
        (Function::UdsClear { group: 0xFF_FFFF }, vec![0x54]),
        (
            Function::routine_start(0x0203, vec![0x01]),
            vec![0x71, 0x01, 0x02, 0x03, 0x00],
        ),
        (
            Function::write_did(0xF199, vec![0x26, 0x01, 0x02]),
            vec![0x6E, 0xF1, 0x99],
        ),
    ]
}

fn refused(r: &Report) -> &Refusal {
    match &r.outcome {
        Outcome::Refused(x) => x,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn every_write_path_is_refused_without_a_token_and_sends_nothing() {
    for (f, ok) in every_path() {
        let mut gate = Gate::on();
        let mut t = Fake::answering(&ok);
        let r = gate.run(&mut t, None, &f);
        assert_eq!(refused(&r), &Refusal::NoToken, "{f}");
        assert!(t.sent.is_empty(), "{f}");
        assert!(!r.done() && !r.sent());
        assert!(r.text().starts_with("not sent"), "{}", r.text());
    }
}

#[test]
fn every_write_path_is_refused_with_an_expired_token() {
    for (f, ok) in every_path() {
        let mut gate = Gate::on();
        let then = Instant::now();
        let allow = gate.allow_at(ECU, &f, "7E0", then).unwrap();
        let mut t = Fake::answering(&ok);
        let late = then + TOKEN_LIFETIME + Duration::from_millis(1);
        let r = gate.run_at(&mut t, Some(&allow), &f, late);
        assert_eq!(refused(&r), &Refusal::Expired { ecu: ECU }, "{f}");
        assert!(t.sent.is_empty(), "{f}");
        let r = gate.run_at(&mut t, Some(&allow), &f, then);
        assert_eq!(refused(&r), &Refusal::UnknownToken, "{f}");
        assert!(t.sent.is_empty());
    }
}

#[test]
fn every_write_path_is_refused_with_a_token_for_another_ecu() {
    for (f, ok) in every_path() {
        let mut gate = Gate::on();
        let allow = gate.allow(OTHER, &f, "7E1").unwrap();
        let mut t = Fake::answering(&ok);
        let r = gate.run(&mut t, Some(&allow), &f);
        assert_eq!(
            refused(&r),
            &Refusal::OtherEcu {
                allowed: OTHER,
                target: ECU
            },
            "{f}"
        );
        assert!(t.sent.is_empty(), "{f}");
        assert_eq!(t.asked_battery, 0);
    }
}

#[test]
fn every_write_path_with_a_fresh_token_is_done_only_on_the_positive_reply() {
    for (f, ok) in every_path() {
        let mut gate = Gate::on();
        let allow = gate.allow(ECU, &f, " 7e0 ").unwrap();
        assert_eq!(allow.ecu(), ECU);
        assert_eq!(allow.function(), f.id());
        let mut t = Fake::answering(&ok);
        let r = gate.run(&mut t, Some(&allow), &f);
        assert!(r.done(), "{f}: {}", r.text());
        assert_eq!(t.sent, vec![f.request()]);
        assert!(r.text().starts_with("done"), "{}", r.text());
        let again = gate.run(&mut t, Some(&allow), &f);
        assert_eq!(
            refused(&again),
            &Refusal::UnknownToken,
            "a token is used once"
        );
        assert_eq!(t.sent.len(), 1);
    }
}

#[test]
fn a_token_for_one_function_does_not_allow_another() {
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &Function::ObdClear, "7E0").unwrap();
    let mut t = Fake::answering(&[0x54]);
    let r = gate.run(
        &mut t,
        Some(&allow),
        &Function::UdsClear { group: 0xFF_FFFF },
    );
    assert!(matches!(refused(&r), Refusal::OtherFunction { .. }));
    assert!(t.sent.is_empty());
}

#[test]
fn nonces_are_fresh() {
    let mut gate = Gate::on();
    let a = gate.allow(ECU, &Function::ObdClear, "7E0").unwrap();
    let b = gate.allow(ECU, &Function::ObdClear, "7E0").unwrap();
    assert_ne!(a.nonce(), b.nonce());
    let mut other = Gate::on();
    let mut t = Fake::answering(&[0x44]);
    let r = other.run(&mut t, Some(&a), &Function::ObdClear);
    assert_eq!(refused(&r), &Refusal::UnknownToken);
    assert!(t.sent.is_empty());
}

#[test]
fn writes_off_refuses_the_token_and_the_write() {
    let mut gate = Gate::off();
    assert_eq!(
        gate.allow(ECU, &Function::ObdClear, "7E0").unwrap_err(),
        Refusal::WritesOff
    );
    let mut on = Gate::on();
    let allow = on.allow(ECU, &Function::ObdClear, "7E0").unwrap();
    on.set_enabled(false);
    let mut t = Fake::answering(&[0x44]);
    let r = on.run(&mut t, Some(&allow), &Function::ObdClear);
    assert_eq!(refused(&r), &Refusal::WritesOff);
    on.set_enabled(true);
    let r = on.run(&mut t, Some(&allow), &Function::ObdClear);
    assert_eq!(refused(&r), &Refusal::UnknownToken);
    assert!(t.sent.is_empty());
}

#[test]
fn the_typed_confirmation_must_name_the_ecu() {
    let mut gate = Gate::on();
    for typed in ["", "7E1", "yes", "7E", "000007E0"] {
        assert!(
            matches!(
                gate.allow(ECU, &Function::ObdClear, typed),
                Err(Refusal::NotConfirmed { .. })
            ),
            "{typed:?}"
        );
    }
    assert!(gate.allow(ECU, &Function::ObdClear, "7E0").is_ok());
    assert!(gate.allow(ECU, &Function::ObdClear, "0x7e0").is_ok());
}

#[test]
fn a_negative_response_is_reported_as_not_done_with_the_nrc_name() {
    for (f, _) in every_path() {
        let mut gate = Gate::on();
        let allow = gate.allow(ECU, &f, "7E0").unwrap();
        let mut t = Fake::answering(&[0x7F, f.service(), 0x22]);
        let r = gate.run(&mut t, Some(&allow), &f);
        assert!(!r.done(), "{f}");
        assert!(r.sent());
        assert_eq!(r.nrc(), Some(0x22));
        let text = r.text();
        assert!(text.starts_with("not done"), "{text}");
        assert!(text.contains("NRC 22 conditionsNotCorrect"), "{text}");
        assert!(!text.starts_with("done"), "{text}");
    }
}

#[test]
fn a_missing_or_wrong_reply_is_not_done() {
    for (f, _) in every_path() {
        let mut gate = Gate::on();
        let allow = gate.allow(ECU, &f, "7E0").unwrap();
        let mut t = Fake::new();
        let r = gate.run(&mut t, Some(&allow), &f);
        assert_eq!(r.outcome, Outcome::NotDone(NotDone::NoReply), "{f}");
        assert!(r.text().starts_with("not done"));
        let allow = gate.allow(ECU, &f, "7E0").unwrap();
        let mut t = Fake::answering(&[0x62, 0xF1, 0x90]);
        let r = gate.run(&mut t, Some(&allow), &f);
        assert!(matches!(
            r.outcome,
            Outcome::NotDone(NotDone::Unexpected(_))
        ));
    }
    let f = Function::write_did(0xF199, vec![1]);
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &f, "7E0").unwrap();
    let mut t = Fake::answering(&[0x6E, 0xF1, 0x90]);
    assert!(!gate.run(&mut t, Some(&allow), &f).done());
}

#[test]
fn low_battery_refuses_before_anything_is_sent() {
    for (f, ok) in every_path() {
        let mut gate = Gate::on();
        let allow = gate.allow(ECU, &f, "7E0").unwrap();
        let mut t = Fake::answering(&ok);
        t.volts = Ok(11.2);
        let r = gate.run(&mut t, Some(&allow), &f);
        assert_eq!(
            refused(&r),
            &Refusal::BatteryLow {
                volts: 11.2,
                min: 11.5
            }
        );
        assert!(t.sent.is_empty());
        assert!(r.text().contains("11.2 V, below 11.5 V"), "{}", r.text());
    }
}

#[test]
fn high_or_unreadable_battery_refuses() {
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &Function::ObdClear, "7E0").unwrap();
    let mut t = Fake::answering(&[0x44]);
    t.volts = Ok(16.4);
    let r = gate.run(&mut t, Some(&allow), &Function::ObdClear);
    assert!(matches!(refused(&r), Refusal::BatteryHigh { .. }));
    let allow = gate.allow(ECU, &Function::ObdClear, "7E0").unwrap();
    t.volts = Err("ATRV: ?".into());
    let r = gate.run(&mut t, Some(&allow), &Function::ObdClear);
    assert!(matches!(refused(&r), Refusal::BatteryUnknown(_)));
    assert!(t.sent.is_empty());
}

#[test]
fn the_session_must_be_the_one_the_function_needs() {
    let f = Function::routine_start(0x0203, Vec::new());
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &f, "7E0").unwrap();
    let mut t = Fake::answering(&[0x71, 0x01, 0x02, 0x03]);
    t.session = Ok(SESSION_DEFAULT);
    let r = gate.run(&mut t, Some(&allow), &f);
    assert_eq!(
        refused(&r),
        &Refusal::Session {
            have: SESSION_DEFAULT,
            need: vec![SESSION_EXTENDED]
        }
    );
    assert!(r.text().contains("session 01 (default)"), "{}", r.text());
    assert!(t.sent.is_empty());
    let allow = gate.allow(ECU, &f, "7E0").unwrap();
    t.session = Err("no answer".into());
    let r = gate.run(&mut t, Some(&allow), &f);
    assert!(matches!(refused(&r), Refusal::SessionUnknown(_)));
    assert!(t.sent.is_empty());
}

#[test]
fn obd_clear_needs_no_session_and_uds_clear_takes_default_or_extended() {
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &Function::ObdClear, "7E0").unwrap();
    let mut t = Fake::answering(&[0x44]);
    t.session = Err("not UDS".into());
    assert!(gate.run(&mut t, Some(&allow), &Function::ObdClear).done());
    let f = Function::UdsClear { group: 0xFF_FFFF };
    for s in [SESSION_DEFAULT, SESSION_EXTENDED] {
        let allow = gate.allow(ECU, &f, "7E0").unwrap();
        let mut t = Fake::answering(&[0x54]);
        t.session = Ok(s);
        assert!(gate.run(&mut t, Some(&allow), &f).done());
    }
    let allow = gate.allow(ECU, &f, "7E0").unwrap();
    let mut t = Fake::answering(&[0x54]);
    t.session = Ok(0x02);
    assert!(!gate.run(&mut t, Some(&allow), &f).done());
}

#[test]
fn requests_are_framed_from_the_standard_layout() {
    assert_eq!(Function::ObdClear.request(), vec![0x04]);
    assert_eq!(
        Function::UdsClear { group: 0xFF_FF33 }.request(),
        vec![0x14, 0xFF, 0xFF, 0x33]
    );
    assert_eq!(
        Function::routine_start(0x0203, vec![0xAA]).request(),
        vec![0x31, 0x01, 0x02, 0x03, 0xAA]
    );
    assert_eq!(
        Function::write_did(0xF199, vec![0x26, 0x01]).request(),
        vec![0x2E, 0xF1, 0x99, 0x26, 0x01]
    );
}
