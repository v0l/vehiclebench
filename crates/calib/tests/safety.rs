mod common;

use calib::{
    BackupStore, Definition, EcuIdentity, Error, LimitKind, LimitSet, Rule, Severity, check_flash,
    checksum, read_values, review, save_tune, sha256, write, write_switch,
};
use common::{noise, put};

const DEF: &str = include_str!("defs/safety.toml");

fn def() -> Definition {
    Definition::from_toml(DEF).unwrap()
}

fn stock() -> Vec<u8> {
    let mut image = noise(0x100, 11);
    put(&mut image, 0x00, b"SAFEECU1");
    put(&mut image, 0x08, &6500u16.to_be_bytes());
    put(&mut image, 0x0A, &[80]);
    put(&mut image, 0x0B, &[40]);
    put(&mut image, 0x0C, &110i16.to_be_bytes());
    let rpm: Vec<u8> = [1000u16, 2000, 4000, 6000]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    put(&mut image, 0x10, &rpm);
    put(&mut image, 0x20, &[4, 6, 8, 10, 4, 6, 8, 10]);
    put(&mut image, 0x30, &[20, 22, 24, 26, 30, 32, 34, 36]);
    put(&mut image, 0x38, &[150]);
    put(&mut image, 0x40, &[1]);
    checksum::fix(&def(), &mut image).unwrap();
    image
}

fn limits() -> LimitSet {
    LimitSet::builtin()
}

fn edited(edit: impl FnOnce(&Definition, &mut Vec<u8>)) -> (Vec<u8>, Vec<u8>) {
    let def = def();
    let stock = stock();
    let mut new = stock.clone();
    edit(&def, &mut new);
    (stock, new)
}

fn refusal(stock: &[u8], new: &[u8], limits: &LimitSet, confirmations: &[&str]) -> Error {
    let typed: Vec<String> = confirmations.iter().map(|c| c.to_string()).collect();
    review(&def(), limits, stock, new)
        .unwrap()
        .check(&typed)
        .expect_err("the edit must be refused")
}

fn assert_names(err: &Error, parameter: &str, rule: Rule) {
    match err {
        Error::Refused {
            parameter: p,
            rule: r,
            ..
        } => {
            assert_eq!(p, parameter, "{err}");
            assert_eq!(*r, rule, "{err}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let text = err.to_string();
    assert!(text.contains(parameter), "{text}");
    assert!(text.contains(&rule.to_string()), "{text}");
}

fn set_raw(image: &mut [u8], address: usize, bytes: &[u8]) {
    put(image, address, bytes);
}

#[test]
fn the_shipped_limit_files_load_and_name_the_protection_kinds() {
    let set = limits();
    for kind in ["rev_limit", "overtemperature", "knock", "lambda_protection"] {
        assert!(set.get(kind).unwrap().protection, "{kind}");
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/limits");
    let mut from_disk = LimitSet::default();
    from_disk.load_dir(&dir).unwrap();
    assert_eq!(from_disk.kinds.len(), set.kinds.len());
}

#[test]
fn the_definition_range_refuses_an_out_of_range_edit() {
    let (stock, mut new) = edited(|_, _| {});
    set_raw(&mut new, 0x08, &9500u16.to_be_bytes());
    let err = refusal(&stock, &new, &limits(), &["allow Rev limit"]);
    assert_names(&err, "Rev limit", Rule::DefinitionRange);
    assert!(err.to_string().contains("1000 to 9000"), "{err}");
}

#[test]
fn the_data_type_refuses_a_value_it_cannot_hold() {
    let def = def();
    let f = calib::check_values(&def, &limits(), "Idle target", &[80.0], &[300.0]).unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].severity, Severity::Refuse);
    let err = f[0].to_error();
    assert_names(&err, "Idle target", Rule::DataType);
    assert!(err.to_string().contains("U8"), "{err}");
}

#[test]
fn the_physical_quantity_refuses_an_impossible_value() {
    let (stock, mut new) = edited(|_, _| {});
    set_raw(&mut new, 0x0B, &[120]);
    let err = refusal(&stock, &new, &limits(), &[]);
    assert_names(&err, "Wastegate duty", Rule::Physical);
    let (stock, mut new) = edited(|_, _| {});
    set_raw(&mut new, 0x0C, &(-300i16).to_be_bytes());
    let err = refusal(&stock, &new, &limits(), &[]);
    assert_names(&err, "Overtemp threshold", Rule::Physical);
}

#[test]
fn a_soft_limit_needs_the_typed_confirmation() {
    let (stock, new) = edited(|def, image| write(def, image, "Rev limit", &[8000.0]).unwrap());
    let err = refusal(&stock, &new, &limits(), &[]);
    assert_names(&err, "Rev limit", Rule::SoftLimit);
    assert!(err.to_string().contains("allow Rev limit"), "{err}");
    let err = refusal(&stock, &new, &limits(), &["allow Fuel map"]);
    assert_names(&err, "Rev limit", Rule::SoftLimit);
    let r = review(&def(), &limits(), &stock, &new).unwrap();
    r.check(&["allow Rev limit".to_string()]).unwrap();
}

#[test]
fn a_user_limit_file_sets_soft_limits_and_is_never_second_guessed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("boost.toml"),
        "kind = \"boost\"\nsoft_max = 200.0\n\n[[physical]]\nunits = [\"kPa\"]\nmin = 0.0\nmax = 240.0\n",
    )
    .unwrap();
    let mut set = limits();
    set.load_dir(dir.path()).unwrap();
    let (stock, mut new) = edited(|_, _| {});
    set_raw(&mut new, 0x38, &[210]);
    let err = refusal(&stock, &new, &set, &[]);
    assert_names(&err, "Boost target", Rule::SoftLimit);
    review(&def(), &set, &stock, &new)
        .unwrap()
        .check(&["allow Boost target".to_string()])
        .unwrap();
    set_raw(&mut new, 0x38, &[250]);
    let err = refusal(&stock, &new, &set, &["allow Boost target"]);
    assert_names(&err, "Boost target", Rule::Physical);
    set_raw(&mut new, 0x38, &[250]);
    let open = LimitKind::from_toml("kind = \"boost\"\n").unwrap();
    set.insert(open);
    review(&def(), &set, &stock, &new)
        .unwrap()
        .check(&[])
        .unwrap();
}

#[test]
fn a_named_limit_kind_without_a_file_is_refused() {
    let (stock, mut new) = edited(|_, _| {});
    set_raw(&mut new, 0x38, &[160]);
    let err = review(&def(), &limits(), &stock, &new).unwrap_err();
    assert!(err.to_string().contains("Boost target"), "{err}");
    assert!(err.to_string().contains("boost"), "{err}");
}

#[test]
fn zeroing_a_protection_map_without_the_typed_confirmation_is_refused() {
    let (stock, new) =
        edited(|def, image| write(def, image, "Knock retard map", &[0.0; 8]).unwrap());
    let err = refusal(&stock, &new, &limits(), &[]);
    assert_names(&err, "Knock retard map", Rule::Protection);
    assert!(
        err.to_string().contains("disable Knock retard map"),
        "{err}"
    );
    review(&def(), &limits(), &stock, &new)
        .unwrap()
        .check(&["disable Knock retard map".to_string()])
        .unwrap();
}

#[test]
fn lowering_a_protection_map_without_zeroing_it_needs_no_confirmation() {
    let (stock, new) = edited(|def, image| {
        write(
            def,
            image,
            "Knock retard map",
            &[2.0, 3.0, 4.0, 5.0, 2.0, 3.0, 4.0, 5.0],
        )
        .unwrap()
    });
    review(&def(), &limits(), &stock, &new)
        .unwrap()
        .check(&[])
        .unwrap();
}

#[test]
fn zeroing_a_protection_value_or_switching_one_off_needs_confirmation() {
    let (stock, new) =
        edited(|def, image| write(def, image, "Overtemp threshold", &[0.0]).unwrap());
    let err = refusal(&stock, &new, &limits(), &[]);
    assert_names(&err, "Overtemp threshold", Rule::Protection);
    let (stock, new) =
        edited(|def, image| write_switch(def, image, "Lambda protection", false).unwrap());
    let err = refusal(&stock, &new, &limits(), &[]);
    assert_names(&err, "Lambda protection", Rule::Protection);
    review(&def(), &limits(), &stock, &new)
        .unwrap()
        .check(&["disable Lambda protection".to_string()])
        .unwrap();
}

#[test]
fn a_non_monotonic_axis_is_refused() {
    let (stock, mut new) = edited(|_, _| {});
    set_raw(&mut new, 0x14, &1500u16.to_be_bytes());
    let err = refusal(&stock, &new, &limits(), &[]);
    assert_names(&err, "Knock retard map axis rpm", Rule::Monotonic);
    assert!(err.to_string().contains("rise"), "{err}");
    let (stock, mut new) = edited(|_, _| {});
    set_raw(&mut new, 0x14, &2000u16.to_be_bytes());
    let err = refusal(&stock, &new, &limits(), &[]);
    assert_names(&err, "Knock retard map axis rpm", Rule::Monotonic);
    let (stock, mut new) = edited(|_, _| {});
    set_raw(&mut new, 0x14, &3000u16.to_be_bytes());
    review(&def(), &limits(), &stock, &new)
        .unwrap()
        .check(&[])
        .unwrap();
}

#[test]
fn the_change_against_stock_is_shown_per_cell() {
    let (stock, new) = edited(|def, image| {
        write(
            def,
            image,
            "Fuel map",
            &[2.0, 2.2, 2.6, 2.6, 3.0, 3.2, 3.4, 3.6],
        )
        .unwrap()
    });
    let r = review(&def(), &limits(), &stock, &new).unwrap();
    assert_eq!(r.changes.len(), 1);
    let change = &r.changes[0];
    assert_eq!(change.parameter, "Fuel map");
    assert_eq!(change.cells.len(), 1);
    let cell = &change.cells[0];
    assert_eq!(cell.index, 2);
    assert!((cell.stock - 2.4).abs() < 1e-9 && (cell.new - 2.6).abs() < 1e-9);
    assert!((cell.delta - 0.2).abs() < 1e-9);
    assert!((cell.percent.unwrap() - 8.333).abs() < 0.01);
}

#[test]
fn a_large_jump_between_neighbours_is_flagged_but_not_refused() {
    let (stock, new) = edited(|def, image| {
        write(
            def,
            image,
            "Fuel map",
            &[2.0, 2.2, 9.0, 2.6, 3.0, 3.2, 3.4, 3.6],
        )
        .unwrap()
    });
    let r = review(&def(), &limits(), &stock, &new).unwrap();
    let jumps: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.rule == Rule::NeighbourJump)
        .collect();
    assert!(!jumps.is_empty());
    assert!(
        jumps
            .iter()
            .all(|f| f.severity == Severity::Warn && f.parameter == "Fuel map")
    );
    assert!(
        jumps.iter().any(|f| f.message.contains("along x")),
        "{jumps:?}"
    );
    assert!(
        jumps.iter().any(|f| f.message.contains("along y")),
        "{jumps:?}"
    );
    assert!(
        jumps
            .iter()
            .all(|f| !f.message.contains("0000000") && !f.message.contains("9999999")),
        "float noise in {jumps:?}"
    );
    r.check(&[]).unwrap();
}

#[test]
fn a_checksum_is_fixed_after_an_edit_and_verified() {
    let def = def();
    let mut image = stock();
    checksum::verify(&def, &image).unwrap();
    write(
        &def,
        &mut image,
        "Fuel map",
        &[2.0, 2.2, 2.6, 2.6, 3.0, 3.2, 3.4, 3.6],
    )
    .unwrap();
    let err = checksum::verify(&def, &image).unwrap_err();
    assert_names(&err, "Main sum", Rule::Checksum);
    checksum::fix(&def, &mut image).unwrap();
    checksum::verify(&def, &image).unwrap();
    let sum: u32 = image[..0xF0]
        .chunks(2)
        .map(|w| u32::from(u16::from_be_bytes([w[0], w[1]])))
        .sum();
    assert_eq!(&image[0xF0..0xF2], &(sum as u16).to_be_bytes());
    assert_eq!(&image[0xF2..0xF4], &(!(sum as u16)).to_be_bytes());
    assert_eq!(
        &image[0xF4..0xF8],
        &checksum::crc32(&image[..0xF0]).to_be_bytes()
    );
    image[0xF4] ^= 1;
    let err = checksum::verify(&def, &image).unwrap_err();
    assert_names(&err, "Main CRC", Rule::Checksum);
}

#[test]
fn crc32_matches_the_standard_check_value() {
    assert_eq!(checksum::crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(checksum::crc32(b""), 0);
}

#[test]
fn sums_wrap_to_their_width_and_follow_endianness() {
    let text = "[[parameters]]\nname = \"x\"\nlayout = { address = 0, data_type = \"u8\", endian = \"big\" }\n\n[[checksums]]\nfamily = \"sum8\"\nstart = 0\nend = 4\naddress = 4\nwidth = 1\n\n[[checksums]]\nfamily = \"sum32\"\nstart = 0\nend = 4\naddress = 8\nendian = \"little\"\n";
    let def = Definition::from_toml(text).unwrap();
    let mut image = vec![0xFF, 0xFF, 0x01, 0x02, 0, 0, 0, 0, 0, 0, 0, 0];
    checksum::fix(&def, &mut image).unwrap();
    assert_eq!(image[4], 0x01);
    assert_eq!(&image[8..12], &0x0201_FFFFu32.to_le_bytes());
    checksum::verify(&def, &image).unwrap();
}

#[test]
fn an_unknown_checksum_family_is_refused() {
    let text = DEF.replace("family = \"crc32\"", "family = \"edc17\"");
    let def = Definition::from_toml(&text).unwrap();
    let mut image = stock();
    let err = checksum::fix(&def, &mut image).unwrap_err();
    assert_names(&err, "Main CRC", Rule::Checksum);
    assert!(err.to_string().contains("refused for flashing"), "{err}");
    assert!(err.to_string().contains("edc17"), "{err}");
    let err = checksum::verify(&def, &image).unwrap_err();
    assert_names(&err, "Main CRC", Rule::Checksum);
}

#[test]
fn a_definition_without_checksums_is_refused_for_flashing() {
    let text: String = DEF.split("[[checksums]]").next().unwrap().to_string();
    let def = Definition::from_toml(&text).unwrap();
    let err = checksum::verify(&def, &stock()).unwrap_err();
    assert_names(&err, "Safety test ECU", Rule::Checksum);
    assert!(err.to_string().contains("refused for flashing"), "{err}");
}

#[test]
fn a_checksum_that_covers_its_own_slot_is_rejected_on_load() {
    let text = DEF.replace("address = 0xF4", "address = 0x20");
    let err = Definition::from_toml(&text).unwrap_err();
    assert!(err.to_string().contains("Main CRC"), "{err}");
}

fn ecu() -> EcuIdentity {
    EcuIdentity {
        hardware: "HW 0261.S01".into(),
        software: "SW 1037-1".into(),
        vin: "TESTVIN0000000001".into(),
    }
}

#[test]
fn a_saved_tune_records_its_base_definition_and_diff_and_flashes() {
    let dir = tempfile::tempdir().unwrap();
    let store = BackupStore::new(dir.path());
    let def = def();
    let stock = stock();
    let backup = store.save(&ecu(), &stock).unwrap();
    assert_eq!(backup.sha256, sha256(&stock));
    let mut new = stock.clone();
    write(&def, &mut new, "Rev limit", &[7800.0]).unwrap();
    write_switch(&def, &mut new, "Lambda protection", false).unwrap();
    let confirmations = vec![
        "allow Rev limit".to_string(),
        "disable Lambda protection".to_string(),
        "allow Fuel map".to_string(),
    ];
    let tune = save_tune(&def, &limits(), &backup, &stock, &mut new, &confirmations).unwrap();
    checksum::verify(&def, &new).unwrap();
    assert_eq!(tune.base_sha256, sha256(&stock));
    assert_eq!(
        tune.definition_sha256,
        sha256(def.to_toml().unwrap().as_bytes())
    );
    assert_eq!(tune.image_sha256, sha256(&new));
    assert_eq!(
        tune.confirmations,
        vec![
            "allow Rev limit".to_string(),
            "disable Lambda protection".to_string()
        ]
    );
    assert_eq!(tune.changes.len(), 1);
    assert_eq!(tune.changes[0].parameter, "Rev limit");
    assert_eq!(tune.switches[0].name, "Lambda protection");
    assert_eq!(tune.switches[0].state, "off");
    let again = calib::TuneRecord::from_toml(&tune.to_toml().unwrap()).unwrap();
    assert_eq!(again, tune);
    check_flash(&def, &limits(), &store, &ecu(), &tune, &new).unwrap();
    assert_eq!(read_values(&def, &new, "Rev limit").unwrap(), vec![7800.0]);
}

#[test]
fn a_write_without_the_stock_backup_of_that_exact_ecu_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let store = BackupStore::new(dir.path());
    let err = store.load(&ecu()).unwrap_err();
    assert_names(&err, "ECU", Rule::Backup);
    store.save(&ecu(), &stock()).unwrap();
    let other_car = EcuIdentity {
        vin: "TESTVIN0000000002".into(),
        ..ecu()
    };
    let err = store.load(&other_car).unwrap_err();
    assert_names(&err, "ECU", Rule::Backup);
    let mut other = stock();
    other[0x50] ^= 1;
    let err = store.save(&ecu(), &other).unwrap_err();
    assert_names(&err, "ECU", Rule::Backup);
    let dir_name = std::fs::read_dir(dir.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(dir_name.join("stock.bin"), &other).unwrap();
    let err = store.load(&ecu()).unwrap_err();
    assert_names(&err, "ECU", Rule::Backup);
    assert!(err.to_string().contains("damaged"), "{err}");
}

#[test]
fn an_image_for_the_wrong_ecu_identity_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let store = BackupStore::new(dir.path());
    let def = def();
    let stock = stock();
    let backup = store.save(&ecu(), &stock).unwrap();
    let mut new = stock.clone();
    write(&def, &mut new, "Idle target", &[90.0]).unwrap();
    let tune = save_tune(&def, &limits(), &backup, &stock, &mut new, &[]).unwrap();
    for wrong in [
        EcuIdentity {
            hardware: "HW 0261.S02".into(),
            ..ecu()
        },
        EcuIdentity {
            software: "SW 1037-2".into(),
            ..ecu()
        },
    ] {
        store.save(&wrong, &stock).unwrap();
        let err = check_flash(&def, &limits(), &store, &wrong, &tune, &new).unwrap_err();
        assert_names(&err, "ECU", Rule::Identity);
        assert!(err.to_string().contains("ECU reports"), "{err}");
    }
    let mut foreign = new.clone();
    put(&mut foreign, 0x00, b"OTHERECU");
    let err = refusal(&stock, &foreign, &limits(), &[]);
    assert_names(&err, "Safety test ECU", Rule::Identity);
    let err = save_tune(&def, &limits(), &backup, &stock, &mut foreign.clone(), &[]).unwrap_err();
    assert_names(&err, "Safety test ECU", Rule::Identity);
    let err = save_tune(&def, &limits(), &backup, &foreign, &mut new.clone(), &[]).unwrap_err();
    assert_names(&err, "ECU", Rule::Backup);
}

#[test]
fn flashing_refuses_an_image_that_changed_after_the_tune_was_saved() {
    let dir = tempfile::tempdir().unwrap();
    let store = BackupStore::new(dir.path());
    let def = def();
    let stock = stock();
    let backup = store.save(&ecu(), &stock).unwrap();
    let mut new = stock.clone();
    write(&def, &mut new, "Idle target", &[90.0]).unwrap();
    let tune = save_tune(&def, &limits(), &backup, &stock, &mut new, &[]).unwrap();
    let mut late = new.clone();
    write(&def, &mut late, "Idle target", &[95.0]).unwrap();
    let err = check_flash(&def, &limits(), &store, &ecu(), &tune, &late).unwrap_err();
    assert_names(&err, "image", Rule::Identity);
    let mut changed_def = def.clone();
    changed_def.parameters[1].description = "edited".into();
    let err = check_flash(&changed_def, &limits(), &store, &ecu(), &tune, &new).unwrap_err();
    assert_names(&err, "definition", Rule::Identity);
}

#[test]
fn a_tune_whose_new_image_skips_the_review_is_refused_at_save() {
    let dir = tempfile::tempdir().unwrap();
    let store = BackupStore::new(dir.path());
    let def = def();
    let stock = stock();
    let backup = store.save(&ecu(), &stock).unwrap();
    let mut new = stock.clone();
    write(&def, &mut new, "Knock retard map", &[0.0; 8]).unwrap();
    let err = save_tune(&def, &limits(), &backup, &stock, &mut new, &[]).unwrap_err();
    assert_names(&err, "Knock retard map", Rule::Protection);
}
