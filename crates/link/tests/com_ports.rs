use link::{is_com_name, parse_pnp_port_names, serial_device_path, short_com_name};

#[test]
fn com_names_are_recognised_in_both_forms() {
    assert!(is_com_name("COM3"));
    assert!(is_com_name("com12"));
    assert!(is_com_name(r"\\.\COM10"));
    assert!(!is_com_name("COM"));
    assert!(!is_com_name("COM0"));
    assert!(!is_com_name("COMX"));
    assert!(!is_com_name("/dev/ttyUSB0"));
    assert!(!is_com_name("COM3:"));
}

#[test]
fn ports_above_nine_get_the_device_namespace_form_on_windows() {
    let path = serial_device_path("com10");
    if cfg!(windows) {
        assert_eq!(path, r"\\.\COM10");
        assert_eq!(serial_device_path(r"\\.\COM10"), r"\\.\COM10");
        assert_eq!(serial_device_path("COM3"), r"\\.\COM3");
    } else {
        assert_eq!(path, "com10");
    }
    assert_eq!(serial_device_path("/dev/ttyUSB0"), "/dev/ttyUSB0");
    assert_eq!(short_com_name(r"\\.\com10"), "COM10");
}

#[test]
fn friendly_names_are_read_from_the_pnp_listing() {
    let listing = "USB Serial Port (COM4)\r\nStandard Serial over Bluetooth link (COM7)\r\nUSB-SERIAL CH340 (COM12)\r\nCommunications Port\r\n\r\n";
    let got = parse_pnp_port_names(listing);
    assert_eq!(
        got,
        vec![
            ("COM4".to_string(), "USB Serial Port".to_string()),
            (
                "COM7".to_string(),
                "Standard Serial over Bluetooth link".to_string()
            ),
            ("COM12".to_string(), "USB-SERIAL CH340".to_string()),
        ]
    );
}
