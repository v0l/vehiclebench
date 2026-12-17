use std::path::PathBuf;
use std::process::{Command, Output};

fn vehiclebench(args: &[&str], log_dir: &str, settings: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .env("VEHICLEBENCH_LOG_DIR", log_dir)
        .env("VEHICLEBENCH_SETTINGS", settings)
        .args(args)
        .output()
        .expect("run vehiclebench")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
        .display()
        .to_string()
}

fn sandbox(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a sandbox directory");
    std::fs::create_dir_all(dir.path().join(name)).unwrap();
    dir
}

#[test]
fn check_walks_a_recorded_session_with_no_car() {
    let dir = sandbox("check");
    let log_dir = dir.path().join("check").display().to_string();
    let settings = dir.path().join("check").join("settings.toml").display().to_string();
    let session = fixture("uds_vin_can29.log");
    let o = vehiclebench(&["check", &session], &log_dir, &settings);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}\n{}", stderr(&o));
    assert!(out.contains("adapter: ELM327"), "{out}");
    assert!(out.contains("protocol: ISO 15765-4"), "{out}");
    assert!(out.contains("VIN: \"1D4GP00R55B123456\""), "{out}");
}

#[test]
fn the_default_log_of_a_check_run_holds_no_vin() {
    let dir = sandbox("canary");
    let log_dir = dir.path().join("canary").display().to_string();
    let settings = dir.path().join("canary").join("settings.toml").display().to_string();
    let o = vehiclebench(&["check", &fixture("uds_vin_can29.log")], &log_dir, &settings);
    assert!(stdout(&o).contains("1D4GP00R55B123456"));
    let o = vehiclebench(&["log", "tail", "--lines", "200"], &log_dir, &settings);
    let log = stdout(&o);
    assert!(log.contains("transport open"), "{log}");
    assert!(!log.contains("1D4GP00R55B123456"), "{log}");
    assert!(!log.contains("31 44 34 47 50 30"), "{log}");
}

#[test]
fn a_refused_write_is_logged_with_its_reason() {
    let dir = sandbox("refused");
    let log_dir = dir.path().join("refused").display().to_string();
    let settings = dir.path().join("refused").join("settings.toml").display().to_string();
    let o = vehiclebench(&["--link", "sim", "clear", "--ecu", "7E0"], &log_dir, &settings);
    assert!(!o.status.success());
    let o = vehiclebench(&["log", "tail", "--lines", "200"], &log_dir, &settings);
    let log = stdout(&o);
    assert!(log.contains("write to 7E0 refused before it was sent: obd_clear: no confirmation"), "{log}");
}

#[test]
fn check_on_a_session_that_holds_no_reads_says_what_it_held() {
    let dir = sandbox("check-none");
    let log_dir = dir.path().join("check-none").display().to_string();
    let settings = dir
        .path()
        .join("check-none")
        .join("settings.toml")
        .display()
        .to_string();
    let session = fixture("uds_session_can11.log");
    let o = vehiclebench(&["check", &session], &log_dir, &settings);
    let out = stdout(&o);
    assert!(out.contains("VIN: \"1D4GP00R55B123456\"") || out.contains("VIN: not read"), "{out}");
}

#[test]
fn log_path_tail_and_level_read_and_write_the_store() {
    let dir = sandbox("log");
    let log_dir = dir.path().join("log").display().to_string();
    let settings = dir.path().join("log").join("settings.toml").display().to_string();
    let o = vehiclebench(&["log", "path"], &log_dir, &settings);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("vehiclebench.log"), "{}", stdout(&o));

    let o = vehiclebench(&["log", "level"], &log_dir, &settings);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(stdout(&o).trim(), "info");

    let o = vehiclebench(&["log", "level", "--set", "debug"], &log_dir, &settings);
    assert!(o.status.success(), "{}", stderr(&o));
    let o = vehiclebench(&["log", "level"], &log_dir, &settings);
    assert_eq!(stdout(&o).trim(), "debug");

    let o = vehiclebench(&["log", "level", "--set", "chatty"], &log_dir, &settings);
    assert!(!o.status.success());
    assert!(stderr(&o).contains("not a level"), "{}", stderr(&o));
}

#[test]
fn log_tail_shows_the_startup_line_of_a_run() {
    let dir = sandbox("tail");
    let log_dir = dir.path().join("tail").display().to_string();
    let settings = dir.path().join("tail").join("settings.toml").display().to_string();
    let o = vehiclebench(&["--link", "sim", "scan"], &log_dir, &settings);
    assert!(o.status.success(), "{}", stderr(&o));
    let o = vehiclebench(&["log", "tail", "--lines", "5"], &log_dir, &settings);
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(out.contains("vehiclebench"), "{out}");
    assert!(out.contains("rotation"), "{out}");
}

#[test]
fn config_get_set_export_and_import_round_trip() {
    let dir = sandbox("config");
    let log_dir = dir.path().join("config").display().to_string();
    let settings = dir
        .path()
        .join("config")
        .join("settings.toml")
        .display()
        .to_string();

    let o = vehiclebench(&["config", "set", "target.kind", "Wifi"], &log_dir, &settings);
    assert!(o.status.success(), "{}", stderr(&o));
    let o = vehiclebench(&["config", "get", "target.kind"], &log_dir, &settings);
    assert_eq!(stdout(&o).trim(), "Wifi");

    let o = vehiclebench(&["config", "get"], &log_dir, &settings);
    let out = stdout(&o);
    assert!(out.contains("target.kind = Wifi"), "{out}");
    assert!(out.contains("schema"), "{out}");

    let exported = dir.path().join("exported.toml");
    let o = vehiclebench(
        &[
            "config",
            "export",
            "--to",
            &exported.display().to_string(),
        ],
        &log_dir,
        &settings,
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let text = std::fs::read_to_string(&exported).unwrap();
    assert!(text.contains("Wifi"), "{text}");

    let other = dir.path().join("other").join("settings.toml");
    let o = vehiclebench(
        &["config", "import", &exported.display().to_string()],
        &log_dir,
        &other.display().to_string(),
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let o = vehiclebench(&["config", "get", "target.kind"], &log_dir, &other.display().to_string());
    assert_eq!(stdout(&o).trim(), "Wifi");
}

#[test]
fn config_import_keeps_what_the_store_already_holds() {
    let dir = sandbox("seed");
    let log_dir = dir.path().join("seed").display().to_string();
    let settings = dir.path().join("seed").join("settings.toml").display().to_string();
    let o = vehiclebench(&["config", "set", "target.kind", "Bluetooth"], &log_dir, &settings);
    assert!(o.status.success(), "{}", stderr(&o));
    let seed = dir.path().join("seed.toml");
    std::fs::write(
        &seed,
        "[target]\nkind = \"Wifi\"\nsim_profile = \"genuine\"\n",
    )
    .unwrap();
    let o = vehiclebench(
        &["config", "import", &seed.display().to_string()],
        &log_dir,
        &settings,
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let o = vehiclebench(&["config", "get", "target.kind"], &log_dir, &settings);
    assert_eq!(stdout(&o).trim(), "Bluetooth");
    let o = vehiclebench(&["config", "get", "target.sim_profile"], &log_dir, &settings);
    assert_eq!(stdout(&o).trim(), "genuine");
}

#[test]
fn config_get_on_a_missing_key_says_so() {
    let dir = sandbox("missing");
    let log_dir = dir.path().join("missing").display().to_string();
    let settings = dir
        .path()
        .join("missing")
        .join("settings.toml")
        .display()
        .to_string();
    let o = vehiclebench(&["config", "get", "no.such.key"], &log_dir, &settings);
    assert!(!o.status.success());
    assert!(stderr(&o).contains("not in the store"), "{}", stderr(&o));
}