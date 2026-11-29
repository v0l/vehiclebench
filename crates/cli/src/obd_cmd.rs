use elm::{EcuReadiness, EcuTests, ElmError, FreezeFrame, ObdReads};
use obd::{LEGACY_TEST_NOTE, LimitKind, Monitor, Reading};

use crate::Out;

pub const MAX_FRAMES: u8 = 8;

fn shown(r: &Reading) -> String {
    let v = format!("{:.2}", r.value);
    let v = v.trim_end_matches('0').trim_end_matches('.');
    format!("{:02X} {}: {} {}", r.pid, r.name, v, r.unit)
}

pub fn number(v: f64) -> String {
    let t = format!("{v:.3}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0".into() } else { t.into() }
}

pub fn read_all_frames<O: ObdReads + ?Sized>(elm: &mut O) -> Result<Vec<FreezeFrame>, ElmError> {
    let mut out = Vec::new();
    for frame in 0..MAX_FRAMES {
        let got = elm.read_freeze_frames(frame)?;
        if got.is_empty() {
            break;
        }
        out.extend(got);
    }
    Ok(out)
}

fn print_frame(out: &mut Out, f: &FreezeFrame, indent: &str) {
    for r in &f.readings {
        say!(out, "{indent}{}", shown(r));
    }
    for pid in &f.unread {
        say!(out, "{indent}{pid:02X} (no formula in this build)");
    }
}

pub fn freeze<O: ObdReads + ?Sized>(elm: &mut O, out: &mut Out) -> Result<(), ElmError> {
    let stored = elm.read_dtcs()?.stored;
    let frames = read_all_frames(elm)?;
    say!(
        out,
        "stored codes with their freeze frames (mode 03 and mode 02):"
    );
    let mut any = false;
    for g in &stored {
        for code in &g.codes {
            any = true;
            let meaning = obd::dtc_meaning(*code).text();
            match frames
                .iter()
                .find(|f| f.ecu == g.ecu && f.dtc == Some(*code))
            {
                Some(f) => {
                    say!(out, "  ECU {} {code}: frame {}", g.ecu, f.frame);
                    say!(out, "    {meaning}");
                    print_frame(out, f, "    ");
                }
                None => {
                    say!(out, "  ECU {} {code}: no freeze frame", g.ecu);
                    say!(out, "    {meaning}");
                }
            }
        }
    }
    if !any {
        say!(out, "  none");
    }
    for f in &frames {
        let listed = stored
            .iter()
            .any(|g| g.ecu == f.ecu && f.dtc.is_some_and(|d| g.codes.contains(&d)));
        if listed {
            continue;
        }
        match f.dtc {
            Some(d) => say!(
                out,
                "  ECU {} frame {} was stored by {d}, which is not a stored code now",
                f.ecu,
                f.frame
            ),
            None => say!(out, "  ECU {} frame {} names no code", f.ecu, f.frame),
        }
        print_frame(out, f, "    ");
    }
    Ok(())
}

fn print_monitors(out: &mut Out, monitors: &[Monitor]) {
    let width = monitors
        .iter()
        .map(|m| m.id.name().len())
        .max()
        .unwrap_or(0);
    for m in monitors {
        let state = match (m.supported, m.complete) {
            (false, _) => "not supported",
            (true, true) => "complete",
            (true, false) => "not complete",
        };
        say!(out, "    {:<width$}  {state}", m.id.name());
    }
}

pub fn print_readiness(out: &mut Out, list: &[EcuReadiness]) {
    for r in list {
        let s = &r.status;
        let supported = s.monitors.iter().filter(|m| m.supported).count();
        say!(out, "ECU {} ({} ignition):", r.ecu, s.ignition.name());
        say!(out, "  MIL: {}", if s.mil { "on" } else { "off" });
        say!(out, "  stored codes: {}", s.dtc_count);
        say!(
            out,
            "  ready: {} of {supported} monitors complete",
            supported - s.not_complete()
        );
        say!(out, "  since codes were cleared (PID 01):");
        print_monitors(out, &s.monitors);
        if let Some(c) = &r.this_cycle {
            say!(out, "  this drive cycle (PID 41):");
            print_monitors(out, c);
        }
    }
}

pub fn readiness<O: ObdReads + ?Sized>(elm: &mut O, out: &mut Out) -> Result<(), ElmError> {
    let list = elm.read_readiness()?;
    say!(out, "readiness monitors (mode 01 PID 01 and 41):");
    print_readiness(out, &list);
    Ok(())
}

pub fn verdict(passed: bool) -> &'static str {
    if passed { "pass" } else { "FAIL" }
}

pub fn print_tests(out: &mut Out, list: &[EcuTests]) -> usize {
    let mut failed = 0;
    for t in list {
        say!(out, "ECU {}:", t.ecu);
        if t.results.is_empty() && t.legacy.is_empty() {
            say!(out, "  no results");
        }
        for r in &t.results {
            failed += usize::from(!r.passed());
            say!(
                out,
                "  MID {:02X} {}, TID {:02X} {}: {} {} (min {}, max {}) {}",
                r.mid,
                r.monitor(),
                r.tid,
                r.test(),
                number(r.value),
                r.unit,
                number(r.min),
                number(r.max),
                verdict(r.passed())
            );
        }
        for l in &t.legacy {
            failed += usize::from(!l.passed());
            let kind = match l.limit_kind {
                LimitKind::Min => "min",
                LimitKind::Max => "max",
            };
            say!(
                out,
                "  TID {:02X} CID {:02X}: {} ({kind} {}) {}, raw",
                l.tid,
                l.cid,
                l.value,
                l.limit,
                verdict(l.passed())
            );
        }
        if !t.legacy.is_empty() {
            say!(out, "  note: {LEGACY_TEST_NOTE}");
        }
    }
    failed
}

pub fn tests<O: ObdReads + ?Sized>(elm: &mut O, out: &mut Out) -> Result<(), ElmError> {
    let list = elm.read_tests()?;
    say!(out, "on-board monitor test results (mode 06):");
    if list.is_empty() {
        say!(out, "  no control unit reports mode 06 results");
        return Ok(());
    }
    let failed = print_tests(out, &list);
    let total: usize = list.iter().map(|t| t.results.len() + t.legacy.len()).sum();
    say!(out, "{} of {total} results outside their limits", failed);
    Ok(())
}
