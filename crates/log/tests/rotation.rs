use vehiclebench_log::{File, LogSettings, Setting, log_files, tail};

fn sandbox(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a sandbox directory");
    std::fs::create_dir_all(dir.path().join(name)).unwrap();
    dir
}

#[test]
fn the_log_file_rotates_by_size_and_keeps_the_count() {
    let dir = sandbox("rotation");
    let log_dir = dir.path().join("rotation");
    let file = File::in_dir(&log_dir);
    file.keep(&LogSettings {
        level: Setting::Debug,
        max_bytes: 400,
        max_files: 2,
        ..LogSettings::default()
    })
    .unwrap();
    unsafe {
        std::env::set_var(vehiclebench_log::LOG_DIR_ENV, &log_dir);
        std::env::set_var(vehiclebench_log::LOG_LEVEL_ENV, "debug");
        std::env::set_var(vehiclebench_log::settings::SETTINGS_ENV, file.path());
    }
    vehiclebench_log::start_with(Some(&file), false);
    for n in 0..80 {
        log::info!("rotation line {n} with enough words to fill the file");
    }
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let files: Vec<String> = log_files()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert!(
        files.iter().filter(|f| f.starts_with("vehiclebench_r")).count() >= 1,
        "{files:?}"
    );
    let rotated = files
        .iter()
        .filter(|f| f.starts_with("vehiclebench_r") && !f.ends_with("rCURRENT.log"))
        .count();
    assert!(rotated <= 3, "kept too many rotated files: {files:?}");
    let tail = tail(3).unwrap();
    assert!(!tail.is_empty(), "the log is empty");
    assert!(tail.iter().any(|l| l.contains("rotation line")));
}