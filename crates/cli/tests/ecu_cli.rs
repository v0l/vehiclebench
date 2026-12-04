use std::path::Path;
use std::process::{Command, Output};

fn vehiclebench(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .env("VEHICLEBENCH_DIR", "")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(args)
        .output()
        .expect("run vehiclebench")
}

struct Run {
    ok: bool,
    out: String,
    err: String,
}

fn run(args: &[&str]) -> Run {
    let o = vehiclebench(args);
    Run {
        ok: o.status.success(),
        out: String::from_utf8_lossy(&o.stdout).into_owned(),
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn ecu(link: &str, backups: &Path, faults: &[&str], rest: &[&str]) -> Run {
    let b = s(backups);
    let mut args: Vec<&str> = vec!["--link", link];
    for f in faults {
        args.push("--sim-flash-fault");
        args.push(f);
    }
    args.extend(["ecu", "--backups", &b]);
    args.extend(rest);
    run(&args)
}

const LINK: &str = "sim-net-can:flash";

#[test]
fn ecu_read_writes_the_image_its_record_and_the_stock_backup() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("stock.bin");
    let r = ecu(
        LINK,
        &dir.path().join("b"),
        &[],
        &["read", "--out", &s(&out)],
    );
    assert!(r.ok, "{}\n{}", r.out, r.err);
    assert!(
        r.out
            .contains("read: 4096 bytes at 00080000 of a simflash control unit on 7E0"),
        "{}",
        r.out
    );
    assert!(r.out.contains("identity: hardware SIMFLASH-HW-0001 software SIMFLASH-SW-0100 VIN SIMFLASH000000001 (sha256 "), "{}", r.out);
    assert!(r.out.contains("stock backup: kept in"), "{}", r.out);
    let image = std::fs::read(&out).unwrap();
    assert_eq!(image.len(), 4096);
    assert_eq!(&image[..10], b"SIMFLASH01");
    let record = std::fs::read_to_string(dir.path().join("stock.bin.toml")).unwrap();
    assert!(record.contains("family = \"simflash\""), "{record}");
    assert!(
        record.contains(&format!("sha256 = \"{}\"", calib::sha256(&image))),
        "{record}"
    );
    let again = ecu(
        LINK,
        &dir.path().join("b"),
        &[],
        &["read", "--out", &s(&dir.path().join("again.bin"))],
    );
    assert!(
        again
            .out
            .contains("stock backup: the same image is already kept in"),
        "{}",
        again.out
    );
    assert_eq!(std::fs::read(dir.path().join("again.bin")).unwrap(), image);
}

#[test]
fn ecu_read_through_the_elm327_simulator_gives_the_same_image() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("can.bin");
    let b = dir.path().join("elm.bin");
    assert!(ecu(LINK, &dir.path().join("b"), &[], &["read", "--out", &s(&a)]).ok);
    let r = ecu(
        "sim-net:flash",
        &dir.path().join("b"),
        &[],
        &["read", "--out", &s(&b)],
    );
    assert!(r.ok, "{}\n{}", r.out, r.err);
    assert_eq!(std::fs::read(a).unwrap(), std::fs::read(b).unwrap());
}

fn tune(dir: &Path) -> String {
    let t = dir.join("tune.bin");
    let r = ecu(
        LINK,
        &dir.join("b"),
        &[],
        &["tune", "--out", &s(&t), "--set", "Idle target=900"],
    );
    assert!(r.ok, "{}\n{}", r.out, r.err);
    assert!(r.out.contains("Idle target cell 0: "), "{}", r.out);
    assert!(r.out.contains(" to 900"), "{}", r.out);
    s(&t)
}

#[test]
fn ecu_write_is_refused_without_a_confirmation_or_a_battery_setting() {
    let dir = tempfile::tempdir().unwrap();
    let b = dir.path().join("b");
    assert!(
        ecu(
            LINK,
            &b,
            &[],
            &["read", "--out", &s(&dir.path().join("s.bin"))]
        )
        .ok
    );
    let t = tune(dir.path());
    let r = ecu(LINK, &b, &[], &["write", "--tune", &t, "--min-volts", "12"]);
    assert!(!r.ok);
    assert!(r.err.contains("no confirmation for this write; each write needs a confirmation that names the control unit. Confirm it with --confirm 7E0"), "{}", r.err);
    assert!(
        r.out.contains("verified: never verified on a real car"),
        "{}",
        r.out
    );
    let r = ecu(
        LINK,
        &b,
        &[],
        &[
            "write",
            "--tune",
            &t,
            "--confirm",
            "7E1",
            "--min-volts",
            "12",
        ],
    );
    assert!(!r.ok);
    assert!(
        r.err
            .contains("the confirmation \"7E1\" does not name the control unit 7E0"),
        "{}",
        r.err
    );
    let r = ecu(LINK, &b, &[], &["write", "--tune", &t, "--confirm", "7E0"]);
    assert!(!r.ok);
    assert!(r.err.contains("no battery range is set for flashing; set the lowest battery voltage you accept for a flash in the settings first. Give it with --min-volts"), "{}", r.err);
    let r = ecu(
        LINK,
        &b,
        &[],
        &[
            "write",
            "--tune",
            &t,
            "--confirm",
            "7E0",
            "--min-volts",
            "13.5",
        ],
    );
    assert!(!r.ok);
    assert!(
        r.err.contains("the battery reads 12.6 V, below 13.5 V"),
        "{}",
        r.err
    );
}

#[test]
fn ecu_write_flashes_a_tune_and_reads_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let b = dir.path().join("b");
    assert!(
        ecu(
            LINK,
            &b,
            &[],
            &["read", "--out", &s(&dir.path().join("s.bin"))]
        )
        .ok
    );
    let t = tune(dir.path());
    let r = ecu(
        LINK,
        &b,
        &[],
        &[
            "write",
            "--tune",
            &t,
            "--confirm",
            "7E0",
            "--min-volts",
            "12",
        ],
    );
    assert!(r.ok, "{}\n{}", r.out, r.err);
    for want in [
        "  erase",
        "  transfer: 4096 of 4096 bytes",
        "  confirmed check routine: 71 01 02 02 00",
        "  confirmed read back: 4096 bytes match",
        "done: control unit 7E0 confirmed the erase, every block, the transfer exit and its check routine, and the read back matches the image byte for byte",
    ] {
        assert!(r.out.contains(want), "{want}\n{}", r.out);
    }
}

#[test]
fn ecu_write_refuses_a_tune_with_a_bad_checksum_or_no_backup() {
    let dir = tempfile::tempdir().unwrap();
    let b = dir.path().join("b");
    let r = ecu(
        LINK,
        &b,
        &[],
        &[
            "tune",
            "--out",
            &s(&dir.path().join("t.bin")),
            "--set",
            "Idle target=900",
        ],
    );
    assert!(!r.ok);
    assert!(r.err.contains("stock backup rule: no stock image of hardware SIMFLASH-HW-0001 software SIMFLASH-SW-0100 VIN SIMFLASH000000001 is on disk"), "{}", r.err);
    assert!(
        ecu(
            LINK,
            &b,
            &[],
            &["read", "--out", &s(&dir.path().join("s.bin"))]
        )
        .ok
    );
    let t = tune(dir.path());
    let mut image = std::fs::read(&t).unwrap();
    image[0x300] ^= 0xFF;
    std::fs::write(&t, &image).unwrap();
    let r = ecu(
        LINK,
        &b,
        &[],
        &[
            "write",
            "--tune",
            &t,
            "--confirm",
            "7E0",
            "--min-volts",
            "12",
        ],
    );
    assert!(!r.ok);
    assert!(
        r.err.contains(
            "image: ECU identity rule: the image is not the one recorded when the tune was saved"
        ),
        "{}",
        r.err
    );
    let rec = format!("{t}.toml");
    let text = std::fs::read_to_string(&rec).unwrap();
    let hash = calib::sha256(&image);
    let edited: String = text
        .lines()
        .map(|l| {
            if l.starts_with("image_sha256") {
                format!("image_sha256 = \"{hash}\"")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&rec, edited).unwrap();
    let r = ecu(
        LINK,
        &b,
        &[],
        &[
            "write",
            "--tune",
            &t,
            "--confirm",
            "7E0",
            "--min-volts",
            "12",
        ],
    );
    assert!(!r.ok);
    assert!(
        r.err
            .contains("flash CRC: checksum rule: crc32 over 0x0 to 0xffc is"),
        "{}",
        r.err
    );
}

#[test]
fn a_power_loss_mid_write_is_reported_with_the_way_back_and_restore_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let b = dir.path().join("b");
    assert!(
        ecu(
            LINK,
            &b,
            &[],
            &["read", "--out", &s(&dir.path().join("s.bin"))]
        )
        .ok
    );
    let t = tune(dir.path());
    let r = ecu(
        LINK,
        &b,
        &["power-loss-block=4"],
        &[
            "write",
            "--tune",
            &t,
            "--confirm",
            "7E0",
            "--min-volts",
            "12",
        ],
    );
    assert!(!r.ok);
    assert!(r.out.contains("not done: flash 4096 bytes at 00080000 of a simflash control unit (UDS 31, 34, 36, 37) on 7E0 stopped at transfer: block 4 at 00080300"), "{}", r.out);
    assert!(r.out.contains("Retry the same write, or restore the stock backup with vehiclebench ecu restore --confirm 7E0"), "{}", r.out);
    let r = ecu(
        LINK,
        &b,
        &[],
        &["restore", "--confirm", "7E0", "--min-volts", "12"],
    );
    assert!(r.ok, "{}\n{}", r.out, r.err);
    assert!(
        r.out
            .contains("restore: the stock image of hardware SIMFLASH-HW-0001"),
        "{}",
        r.out
    );
    assert!(
        r.out.contains("done: control unit 7E0 confirmed"),
        "{}",
        r.out
    );
}

#[test]
fn a_read_back_mismatch_is_not_done() {
    let dir = tempfile::tempdir().unwrap();
    let b = dir.path().join("b");
    assert!(
        ecu(
            LINK,
            &b,
            &[],
            &["read", "--out", &s(&dir.path().join("s.bin"))]
        )
        .ok
    );
    let t = tune(dir.path());
    let r = ecu(
        LINK,
        &b,
        &["stuck-byte=16"],
        &[
            "write",
            "--tune",
            &t,
            "--confirm",
            "7E0",
            "--min-volts",
            "12",
        ],
    );
    assert!(!r.ok);
    assert!(r.out.contains("not done:"), "{}", r.out);
    assert!(!r.out.contains("\ndone:"), "{}", r.out);
}

#[test]
fn an_unknown_flash_fault_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let r = ecu(
        LINK,
        dir.path(),
        &["melt"],
        &["read", "--out", &s(&dir.path().join("x.bin"))],
    );
    assert!(!r.ok);
    assert!(
        r.err
            .contains("\"melt\" is not a simulator flash fault; use drop-block=N"),
        "{}",
        r.err
    );
}
