#[test]
fn the_test_run_is_muted_by_the_cargo_config() {
    assert_eq!(std::env::var(datalog::MUTE_VAR).as_deref(), Ok("1"));
    assert!(datalog::muted());
}

#[test]
fn a_muted_beep_never_reaches_a_real_player() {
    assert!(datalog::muted());
    assert_eq!(
        datalog::beep(),
        datalog::Tone::NoDevice(datalog::NO_SOUND_NOTICE.into())
    );
}
