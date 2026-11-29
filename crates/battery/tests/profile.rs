use battery::{Profile, ProfileError, by_id, by_vin, shipped};

#[test]
fn both_shipped_profiles_parse() {
    let all = shipped();
    let ids: Vec<&str> = all.iter().map(|p| p.vehicle.id.as_str()).collect();
    assert_eq!(ids, ["kia-egmp", "vw-meb"]);
}

#[test]
fn kia_profile_addresses_the_bms_on_7e4() {
    let p = by_id("kia-egmp").unwrap();
    let bms = &p.ecus[0];
    assert_eq!(bms.request_id().raw(), 0x7E4);
    assert_eq!(bms.response_id().raw(), 0x7EC);
    let dids: Vec<u16> = bms.dids.iter().map(|d| d.number()).collect();
    assert_eq!(
        dids,
        [
            0x0101, 0x0105, 0x0102, 0x0103, 0x0104, 0x010A, 0x010B, 0x010C
        ]
    );
}

#[test]
fn vin_prefix_picks_the_profile() {
    assert_eq!(by_vin("KNAC381AAAA000001").unwrap().vehicle.id, "kia-egmp");
    assert_eq!(by_vin("wauzzzf4xxx000001").unwrap().vehicle.id, "vw-meb");
    assert!(by_vin("1HGCM82633A004352").is_none());
}

#[test]
fn bad_profiles_are_refused() {
    let text = r#"
[vehicle]
id = "x"
name = "x"
source = "x"
[[ecu]]
name = "BMS"
request = "7E4"
response = "7XX"
"#;
    assert!(matches!(
        Profile::parse(text),
        Err(ProfileError::Invalid(m)) if m.contains("bad CAN id")
    ));
    assert!(matches!(
        Profile::parse("nope"),
        Err(ProfileError::Parse(_))
    ));
}
