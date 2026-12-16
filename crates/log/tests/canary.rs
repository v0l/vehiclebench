use vehiclebench_log::{
    File, LogSettings, Setting, export_from, log_files_in, parse_level, tail_in,
};

fn sandbox(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a sandbox directory");
    std::fs::create_dir_all(dir.path().join(name)).unwrap();
    dir
}

#[test]
fn the_default_level_holds_no_vin_no_serial_and_no_customer_data() {
    let level = LogSettings::default().level;
    assert_eq!(level, Setting::Info, "the default level must not be debug");
    let vin = "1D4GP00R55B123456";
    let serial = "SIM_ECU_SERIAL_9F2A";
    let name = "Kieran Harkin";
    let text = format!("read VIN {vin} serial {serial} customer {name}");
    let scrubbed = link::scrub_log(&text);
    assert!(!scrubbed.contains(vin), "{scrubbed}");
    assert!(!scrubbed.contains(serial), "{scrubbed}");
    assert!(!scrubbed.contains(name), "{scrubbed}");
}

#[test]
fn the_level_is_read_from_the_file_and_a_bad_one_falls_back() {
    let dir = sandbox("level");
    let file = File::in_dir(&dir.path().join("level"));
    let mut settings = LogSettings {
        level: Setting::Debug,
        ..LogSettings::default()
    };
    file.keep(&settings).unwrap();
    assert_eq!(file.read().level, Setting::Debug);
    settings.level = Setting::Warn;
    file.keep(&settings).unwrap();
    assert_eq!(file.read().level, Setting::Warn);
    for (text, want) in [
        ("debug", Setting::Debug),
        ("INFO", Setting::Info),
        ("warning", Setting::Warn),
        ("0", Setting::Off),
    ] {
        assert_eq!(parse_level(text), Some(want), "{text}");
    }
    assert_eq!(parse_level("chatty"), None);
    std::fs::write(file.path(), "[log]\nlevel = \"shouting\"\nmax_bytes = 0\n").unwrap();
    let read = file.read();
    assert_eq!(read.level, Setting::Info);
    assert_eq!(read.max_bytes, LogSettings::default().max_bytes);
    std::fs::write(file.path(), "not toml at all").unwrap();
    assert_eq!(file.read(), LogSettings::default());
}

#[test]
fn the_level_and_the_rotation_come_from_the_one_file() {
    let dir = sandbox("one-file");
    let file = File::in_dir(&dir.path().join("one-file"));
    std::fs::write(
        file.path(),
        "[log]\nlevel = \"debug\"\nmax_bytes = 1048576\nmax_files = 2\n",
    )
    .unwrap();
    let read = file.read();
    assert_eq!(read.level, Setting::Debug);
    assert_eq!(read.max_bytes, 1_048_576);
    assert_eq!(read.max_files, 2);
}

#[test]
fn the_log_file_holds_every_line_and_the_tail_keeps_the_last() {
    let dir = sandbox("tail");
    let log = dir.path().join("tail").join("vehiclebench.log");
    let lines: Vec<String> = (0..40).map(|n| format!("line {n}")).collect();
    std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    let kept = tail_in(&log, 5).unwrap();
    assert_eq!(
        kept,
        vec!["line 35", "line 36", "line 37", "line 38", "line 39"]
    );
    let dest = dir.path().join("out").join("copy.log");
    let bytes = export_from(&log, &dest).unwrap();
    assert_eq!(bytes, std::fs::metadata(&log).unwrap().len());
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), lines.join("\n") + "\n");
}

#[test]
fn the_rotated_files_are_listed_oldest_first() {
    let dir = sandbox("rotated");
    let log = dir.path().join("rotated").join("vehiclebench.log");
    std::fs::write(&log, b"current").unwrap();
    std::fs::write(
        dir.path().join("rotated").join("vehiclebench_rCURRENT.log"),
        b"open now",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("rotated").join("vehiclebench_r2025-12-16_10-00-00.log"),
        b"rotated",
    )
    .unwrap();
    std::fs::write(dir.path().join("rotated").join("notes.txt"), b"not a log").unwrap();
    let files: Vec<String> = log_files_in(&log)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        files,
        vec![
            "vehiclebench.log",
            "vehiclebench_r2025-12-16_10-00-00.log",
            "vehiclebench_rCURRENT.log"
        ]
    );
}