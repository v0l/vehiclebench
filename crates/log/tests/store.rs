use vehiclebench_log::{File, LogSettings, Setting, Store, Value};

fn sandbox(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a sandbox directory");
    std::fs::create_dir_all(dir.path().join(name)).unwrap();
    dir
}

#[test]
fn a_setting_is_set_read_back_and_listed() {
    let dir = sandbox("store");
    let mut store = Store::in_dir(&dir.path().join("store"));
    store.load();
    assert!(store.list().is_empty());
    store.set("target.kind", Value::Text("Bluetooth".into()));
    store.set("timing.answer_ms", Value::Number(5000));
    store.set("log.level", Value::Text("debug".into()));
    store.migrate();
    store.keep().unwrap();
    let mut again = Store::in_dir(&dir.path().join("store"));
    again.load();
    assert_eq!(again.get("target.kind"), Some(&Value::Text("Bluetooth".into())));
    assert_eq!(again.get("timing.answer_ms"), Some(&Value::Number(5000)));
    assert_eq!(again.get("timing.answer_ms").map(Value::text).as_deref(), Some("5000"));
    assert_eq!(again.version(), vehiclebench_log::settings::SCHEMA);
    let listed: Vec<String> = again.list().keys().cloned().collect();
    assert!(listed.contains(&"target.kind".to_string()), "{listed:?}");
}

#[test]
fn a_config_file_seeds_the_store_once_and_the_store_wins_after() {
    let dir = sandbox("seed");
    let seed = dir.path().join("seed").join("settings.toml");
    std::fs::create_dir_all(seed.parent().unwrap()).unwrap();
    std::fs::write(
        &seed,
        "[log]\nlevel = \"debug\"\nmax_bytes = 1048576\n\n[target]\nkind = \"Wifi\"\n",
    )
    .unwrap();
    let mut store = Store::at(dir.path().join("store").join("settings.toml"));
    store.load();
    assert!(store.list().is_empty());
    assert_eq!(store.seed_from(&seed).unwrap(), 3);
    store.set("target.kind", Value::Text("Bluetooth".into()));
    store.migrate();
    store.keep().unwrap();
    assert_eq!(store.seed_from(&seed).unwrap(), 0);
    assert_eq!(
        store.get("target.kind"),
        Some(&Value::Text("Bluetooth".into()))
    );
    assert_eq!(store.get("log.level").map(Value::text).as_deref(), Some("debug"));
}

#[test]
fn an_old_file_without_a_schema_is_migrated_and_a_broken_one_falls_back() {
    let dir = sandbox("migrate");
    let path = dir.path().join("migrate").join("settings.toml");
    std::fs::write(&path, "[log]\nlevel = \"warn\"\n").unwrap();
    let mut store = Store::at(path.clone());
    store.load();
    assert_eq!(store.get("log.level").map(Value::text).as_deref(), Some("warn"));
    assert_eq!(store.version(), 0);
    assert!(store.migrate());
    store.keep().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("schema"), "{text}");
    let mut again = Store::at(path.clone());
    again.load();
    assert_eq!(again.get("log.level").map(Value::text).as_deref(), Some("warn"));
    assert_eq!(again.version(), vehiclebench_log::settings::SCHEMA);

    std::fs::write(&path, "this is not toml [").unwrap();
    let mut broken = Store::at(path);
    broken.load();
    assert!(broken.list().is_empty());
    assert_eq!(broken.version(), 0);
}

#[test]
fn the_log_settings_come_from_one_file_and_an_export_holds_them() {
    let dir = sandbox("file");
    let file = File::in_dir(&dir.path().join("file"));
    let mut store = Store::at(file.path().to_path_buf());
    store.load();
    store.set(vehiclebench_log::settings::LEVEL_KEY, Value::Text("warn".into()));
    store.set(
        vehiclebench_log::settings::MAX_BYTES_KEY,
        Value::Number(2_097_152),
    );
    store.set(
        vehiclebench_log::settings::MAX_FILES_KEY,
        Value::Number(3),
    );
    store.migrate();
    store.keep().unwrap();
    let read = file.read();
    assert_eq!(read.level, Setting::Warn);
    assert_eq!(read.max_bytes, 2_097_152);
    assert_eq!(read.max_files, 3);
    let exported = dir.path().join("out").join("settings.toml");
    std::fs::create_dir_all(exported.parent().unwrap()).unwrap();
    std::fs::copy(file.path(), &exported).unwrap();
    let from_export = File::new(exported);
    assert_eq!(from_export.read().level, Setting::Warn);
    let _ = LogSettings::default();
}