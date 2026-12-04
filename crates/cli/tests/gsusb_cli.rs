use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .args(args)
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn gsusb_option_errors_are_usage_errors() {
    for (spec, needle) in [
        ("gsusb:?speed=1", "unknown gsusb option"),
        ("gsusb:?bitrate=abc", "bad CAN bit rate"),
        ("gsusb:?fd=x", "bad CAN FD data bit rate"),
    ] {
        let o = run(&["--link", spec, "monitor"]);
        assert_eq!(o.status.code(), Some(2), "{spec}");
        assert!(text(&o).contains(needle), "{spec}: {}", text(&o));
    }
}

#[test]
fn a_missing_board_says_what_to_plug_in() {
    let o = run(&["--link", "gsusb:NO-SUCH-SERIAL-0001", "monitor"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("NO-SUCH-SERIAL-0001"), "{}", text(&o));
}

#[test]
fn can_list_names_both_kinds_of_interface() {
    let o = run(&["can", "list"]);
    assert!(o.status.success(), "{}", text(&o));
    let t = text(&o);
    assert!(t.contains("gs_usb boards"), "{t}");
    assert!(t.contains("serial ports for slcan"), "{t}");
}
