use datalog::{Limit, Log, Profile, ProfileError, Role, Source, shipped};

const SMALL: &str = r#"
[profile]
name = "small"
rate_ms = 100
link = "can"
request = "7E0"
response = "7E8"

[[channel]]
name = "rpm"
role = "rpm"
pid = 0x0C

[[channel]]
name = "knock retard"
role = "knock"
did = "F4A0"
scale = 0.1
unit = "degrees"

[[threshold]]
channel = "knock retard"
above = 2.0

[[threshold]]
channel = "rpm"
drop = 500
window_ms = 400
"#;

#[test]
fn the_audible_alert_returns_on_a_host_without_a_sound_device() {
    let _played = datalog::beep();
}

#[test]
fn a_profile_parses_with_pids_dids_and_thresholds() {
    let p = Profile::parse(SMALL).unwrap();
    assert_eq!(p.rate_ms, 100);
    assert_eq!(p.channels.len(), 2);
    assert_eq!(p.channels[0].source, Source::Pid(0x0C));
    assert_eq!(p.channels[0].unit, "rpm");
    assert_eq!(p.channels[1].role, Role::Knock);
    assert!(matches!(
        p.channels[1].source,
        Source::Did { id: 0xF4A0, .. }
    ));
    assert_eq!(p.thresholds.len(), 2);
    assert_eq!(p.thresholds[0].limit, Limit::Above);
    assert_eq!(p.thresholds[1].limit, Limit::Drop);
    assert_eq!(p.thresholds[1].window_ms, 400);
}

#[test]
fn shipped_profiles_parse_and_ship_no_thresholds() {
    for s in datalog::SHIPPED {
        let p = Profile::parse(s.text).unwrap_or_else(|e| panic!("{}: {e}", s.name));
        assert!(p.thresholds.is_empty(), "{} invents thresholds", s.name);
        let on_disk = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(s.file),
        )
        .unwrap();
        assert_eq!(on_disk, s.text);
    }
    assert!(shipped("sim-pull").unwrap().channels.len() >= 10);
}

#[test]
fn bad_profiles_are_refused_with_a_reason() {
    let cases = [
        (
            "pid = 0x0C",
            "pid = 0x0C\ndid = \"F40C\"",
            "exactly one of pid or did",
        ),
        ("pid = 0x0C", "pid = 0x99", "no decoder"),
        ("rate_ms = 100", "rate_ms = 5", "at least 20"),
        ("channel = \"rpm\"", "channel = \"nope\"", "does not log"),
        ("above = 2.0", "above = 2.0\nbelow = 1.0", "exactly one of"),
        ("request = \"7E0\"", "", "need request and response"),
    ];
    for (from, to, want) in cases {
        let text = SMALL.replacen(from, to, 1);
        let e = Profile::parse(&text).unwrap_err();
        assert!(e.to_string().contains(want), "{want}: {e}");
    }
    assert!(matches!(
        Profile::parse("not toml ["),
        Err(ProfileError::Parse(_))
    ));
}

#[test]
fn threshold_crossings_land_on_the_right_samples() {
    let p = Profile::parse(SMALL).unwrap();
    let mut log = Log::new(&p);
    let rpm = [
        3000.0, 3200.0, 3400.0, 3500.0, 2800.0, 2700.0, 2700.0, 3000.0,
    ];
    let knock = [0.0, 0.0, 2.0, 2.5, 3.0, 0.0, 2.5, f64::NAN];
    for i in 0..rpm.len() {
        let k = (!knock[i].is_nan()).then_some(knock[i]);
        log.push(i as u64 * 100, vec![Some(rpm[i]), k]);
    }
    let knock_hits: Vec<usize> = log
        .crossings
        .iter()
        .filter(|c| c.name == "knock retard")
        .map(|c| c.sample)
        .collect();
    assert_eq!(knock_hits, vec![3, 6]);
    let drops: Vec<usize> = log
        .crossings
        .iter()
        .filter(|c| c.name == "rpm")
        .map(|c| c.sample)
        .collect();
    assert_eq!(drops, vec![4]);
    assert_eq!(log.crossings[0].value, 2.5);
    assert_eq!(log.crossings_at(3).len(), 1);
}

#[test]
fn a_profile_with_no_thresholds_never_alerts() {
    let p = shipped("generic-obd").unwrap();
    let mut log = Log::new(&p);
    for i in 0..10 {
        let row = vec![Some(9000.0); p.channels.len()];
        assert!(log.push(i * 100, row).is_empty());
    }
    assert!(log.crossings.is_empty());
}

#[test]
fn csv_has_units_gaps_and_alert_marks() {
    let p = Profile::parse(SMALL).unwrap();
    let mut log = Log::new(&p);
    log.push(0, vec![Some(3000.0), Some(0.0)]);
    log.push(100, vec![Some(3100.5), Some(2.5)]);
    log.push(200, vec![None, None]);
    let csv = log.csv();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "time_ms,rpm (rpm),knock retard (degrees),alerts");
    assert_eq!(lines[1], "0,3000,0,");
    assert_eq!(lines[2], "100,3100.5,2.5,knock retard 2.5 above 2");
    assert_eq!(lines[3], "200,,,");
}
