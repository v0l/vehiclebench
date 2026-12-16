use link::{scrub_lines, scrub_log, scrub_text};

#[test]
fn a_vin_a_serial_and_a_token_are_replaced_by_x() {
    assert_eq!(scrub_text("1D4GP00R55B123456"), "XXXXXXXXXXXXXXXXX");
    assert_eq!(scrub_text("SIM_ECU_SERIAL_9F2A"), "XXX_XXX_XXXXXX_XXXX");
    assert_eq!(
        scrub_text("sk-live-4f7c-a25c-3bec85edf039"),
        "XX-XXXX-XXXX-XXXX-XXXXXXXXXXXX"
    );
    assert_eq!(scrub_text(""), "");
    assert_eq!(scrub_text("   "), "   ");
}

#[test]
fn the_vin_frames_of_a_read_keep_their_shape() {
    let got = scrub_lines(&[
        "> 0902".to_string(),
        "< 7E82147503030523535".to_string(),
    ]);
    assert_eq!(got[1], "< 7E82158585858585858");
    assert!(!got[1].contains("523535"));
}

#[test]
fn a_log_line_holds_no_vin_no_serial_and_no_token() {
    let vin = "1D4GP00R55B123456";
    let serial = "SIM_ECU_SERIAL_9F2A";
    let token = "sk-live-4f7c-a25c-3bec85edf039";
    let text = format!("read VIN {vin} serial {serial} token {token}");
    let scrubbed = scrub_log(&text);
    assert!(!scrubbed.contains(vin), "{scrubbed}");
    assert!(!scrubbed.contains(serial), "{scrubbed}");
    assert!(!scrubbed.contains(token), "{scrubbed}");
    assert_eq!(scrubbed, scrub_text(&text));
}