use std::collections::HashSet;
use std::path::PathBuf;

use obd::{Dtc, Range, TableError, dtc_meaning, generic_codes, parse_generic_table};

const TABLE: &str = include_str!("../../../data/dtc/generic.toml");

fn code(s: &str) -> Dtc {
    Dtc::parse(s).unwrap()
}

#[test]
fn the_table_parses_and_every_entry_renders() {
    let count = parse_generic_table(TABLE).unwrap();
    assert_eq!(count, generic_codes().len());
    assert!(count >= 1545, "{count} codes");
    for dtc in generic_codes() {
        let m = dtc_meaning(dtc);
        let d = m
            .description
            .unwrap_or_else(|| panic!("{dtc} not described"));
        let text = m.text();
        assert_eq!(text, d.sentence());
        assert!(!text.contains('{'), "{dtc}: {text}");
        assert!(!text.contains("  "), "{dtc}: {text}");
        assert!(text.chars().all(|c| c.is_ascii()), "{dtc}: {text}");
        assert!(!text.contains('-'), "{dtc}: {text}");
        let (component, fault) = text.split_once(": ").unwrap();
        assert!(!component.is_empty() && !fault.is_empty(), "{dtc}: {text}");
    }
}

#[test]
fn every_code_in_the_table_is_a_generic_one() {
    for dtc in generic_codes() {
        assert_eq!(dtc_meaning(dtc).range, Range::Standard, "{dtc}");
    }
}

#[test]
fn codes_decode_from_their_bytes_whatever_the_table_says() {
    for (bytes, text) in [
        ([0x01, 0x33], "P0133"),
        ([0x43, 0x00], "C0300"),
        ([0x80, 0x01], "B0001"),
        ([0xC1, 0x00], "U0100"),
    ] {
        assert_eq!(Dtc::from_bytes(bytes[0], bytes[1]).to_string(), text);
    }
}

#[test]
fn sentences_are_built_from_the_fields() {
    let cases = [
        ("P0133", "Bank 1 sensor 1 oxygen sensor: answers too slowly"),
        (
            "P0137",
            "Bank 1 sensor 2 oxygen sensor: circuit voltage low",
        ),
        ("P0301", "Cylinder 1 combustion: misfire found"),
        (
            "P0420",
            "Bank 1 catalytic converter system: cleaning less than it should",
        ),
        ("P0122", "Throttle or pedal sensor A: signal voltage low"),
        ("U0100", "Engine control unit A: no messages received"),
        ("P0700", "Gearbox control: asked to light the warning lamp"),
    ];
    for (c, want) in cases {
        assert_eq!(dtc_meaning(code(c)).text(), want, "{c}");
    }
    let d = dtc_meaning(code("P0201")).description.unwrap();
    assert_eq!(d.part, "injector");
    assert_eq!(d.fault, "circuit");
    assert_eq!(d.location.cylinder, Some(1));
    assert_eq!(d.location.letter.as_deref(), Some("A"));
}

#[test]
fn codes_outside_the_table_fall_back_to_the_summary() {
    for c in [
        "P0A80", "P0AFA", "P0C00", "C0035", "B0001", "U3000", "P1131", "B1000", "P3000",
    ] {
        let m = dtc_meaning(code(c));
        assert_eq!(m.description, None, "{c}");
        assert_eq!(m.text(), m.summary(), "{c}");
    }
    assert_eq!(
        dtc_meaning(code("P0AFA")).text(),
        "powertrain, standard code: hybrid propulsion"
    );
    assert_eq!(
        dtc_meaning(code("P1131")).text(),
        "powertrain, maker defined code"
    );
}

#[test]
fn a_broken_table_is_refused_with_the_code_named() {
    let base = "[parts]\nfan = \"cooling fan {number}\"\n[faults]\nhigh = \"signal voltage high\"\n[modules]\n";
    assert_eq!(
        parse_generic_table(&format!(
            "{base}[codes]\nP0480 = {{ part = \"fan\", fault = \"high\", number = \"1\" }}\n"
        )),
        Ok(1)
    );
    assert_eq!(
        parse_generic_table(&format!(
            "{base}[codes]\nP0480 = {{ part = \"pump\", fault = \"high\" }}\n"
        )),
        Err(TableError::UnknownPart("P0480".into(), "pump".into()))
    );
    assert_eq!(
        parse_generic_table(&format!(
            "{base}[codes]\nP0480 = {{ part = \"fan\", fault = \"low\" }}\n"
        )),
        Err(TableError::UnknownFault("P0480".into(), "low".into()))
    );
    assert_eq!(
        parse_generic_table(&format!(
            "{base}[codes]\nP0480 = {{ part = \"fan\", fault = \"high\", letter = \"A\" }}\n"
        )),
        Err(TableError::UnusedField("P0480".into(), "letter"))
    );
    assert_eq!(
        parse_generic_table(&format!(
            "{base}[codes]\nX0480 = {{ part = \"fan\", fault = \"high\" }}\n"
        )),
        Err(TableError::BadCode("X0480".into()))
    );
}

#[test]
fn the_table_holds_no_maker_codes() {
    let codes: HashSet<String> = generic_codes().iter().map(ToString::to_string).collect();
    for c in &codes {
        let second = &c[1..2];
        assert!(
            second == "0" || (c.starts_with('P') && (second == "2" || c.starts_with("P34"))),
            "{c}"
        );
    }
}

fn wal33d_dir() -> PathBuf {
    std::env::var_os("WAL33D_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/mnt/data/tmp/dtc1598"))
}

fn normal(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn without_location(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        let next_is_number = words
            .get(i + 1)
            .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
        if matches!(w, "bank" | "sensor" | "cylinder" | "unit") && next_is_number {
            i += 2;
            continue;
        }
        if w.len() == 1 || w.chars().all(|c| c.is_ascii_digit()) {
            i += 1;
            continue;
        }
        out.push(w);
        i += 1;
    }
    out.join(" ")
}

#[test]
fn no_description_equals_the_wal33d_text_for_its_code() {
    let dir = wal33d_dir();
    let mut theirs = std::collections::HashMap::new();
    for letter in ["p", "b", "c", "u"] {
        let Ok(text) = std::fs::read_to_string(dir.join(format!("{letter}_codes.txt"))) else {
            eprintln!("skipped: no Wal33D files in {}", dir.display());
            return;
        };
        for line in text.lines() {
            if let Some((c, t)) = line.split_once(" - ") {
                theirs
                    .entry(c.trim().to_string())
                    .or_insert_with(|| normal(t));
            }
        }
    }
    let mut compared = 0;
    let mut same = Vec::new();
    for dtc in generic_codes() {
        let name = dtc.to_string();
        let Some(t) = theirs.get(&name) else { continue };
        compared += 1;
        let sentence = dtc_meaning(dtc).text();
        let mine = normal(&sentence);
        if &mine == t || without_location(&mine) == without_location(t) {
            same.push(format!("{name}: {sentence}"));
        }
    }
    assert!(
        same.is_empty(),
        "repeat the Wal33D text:\n{}",
        same.join("\n")
    );
    assert!(compared >= 1545, "compared {compared}");
}
