mod common;

use calib::{
    AxisValues, DataType, Endian, Error, Kind, SwitchState, read, read_switch, read_values,
    romraider, write, write_switch,
};
use common::{noise, put};

const ROMRAIDER: &[u8] = include_bytes!("defs/romraider.xml");
const ECUFLASH_BASE: &[u8] = include_bytes!("defs/ecuflash_base.xml");
const ECUFLASH: &[u8] = include_bytes!("defs/ecuflash.xml");
const DTD: &[u8] = include_bytes!("defs/romraider_dtd.xml");

fn image() -> Vec<u8> {
    let mut image = noise(0x50, 11);
    put(&mut image, 0x00, b"TEST0001");
    let throttle: Vec<u8> = [0u16, 500, 1000]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    put(&mut image, 0x10, &throttle);
    put(&mut image, 0x16, &[0x07, 0xD0, 0x17, 0x70]);
    put(&mut image, 0x20, &[20, 40, 60, 80, 100, 120]);
    put(&mut image, 0x30, &[0xF6, 0x00, 0x05]);
    put(&mut image, 0x34, &440.0f32.to_le_bytes());
    put(&mut image, 0x44, &[0x03, 0x52, 0x02, 0xBC]);
    put(&mut image, 0x3A, &[120, 180]);
    put(&mut image, 0x3C, &[0x29, 0x29]);
    put(&mut image, 0x3E, &[200]);
    image
}

fn boost_reads_the_same(def: &calib::Definition, image: &[u8]) {
    let t = read(def, image, "Boost target").unwrap();
    assert_eq!(t.kind, Kind::Map);
    assert_eq!(t.units, "kPa");
    assert_eq!(t.axes[0].name, "Throttle");
    assert_eq!(t.axes[0].units, "%");
    assert_eq!(t.axes[0].values, vec![0.0, 50.0, 100.0]);
    assert_eq!(t.axes[1].values, vec![2000.0, 6000.0]);
    assert_eq!(t.values, vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0]);
    let p = def.parameter("Boost target").unwrap();
    assert_eq!(p.categories, vec!["Boost"]);
    assert_eq!(p.description, "Target boost by throttle and speed");
}

#[test]
fn the_romraider_importer_merges_the_base_rom() {
    let import = romraider::import(&[ROMRAIDER], None).unwrap();
    let def = &import.definition;
    assert!(def.title.starts_with("TEST0001"), "{}", def.title);
    let ident = def.ident.as_ref().unwrap();
    assert_eq!((ident.address, ident.text.as_str()), (0, "TEST0001"));
    let names: Vec<&str> = def.parameters.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Boost target",
            "Coolant comp",
            "Injector size",
            "Idle by gear"
        ]
    );
    assert_eq!(import.skipped.len(), 1);
    assert_eq!(import.skipped[0].name, "Flipped");
    assert!(import.skipped[0].reason.contains("flipx"));

    let image = image();
    boost_reads_the_same(def, &image);

    let coolant = read(def, &image, "Coolant comp").unwrap();
    assert_eq!(coolant.kind, Kind::Curve);
    assert_eq!(coolant.axes[0].values, vec![-20.0, 20.0, 90.0]);
    assert_eq!(coolant.values, vec![-10.0, 0.0, 5.0]);

    let injector = def.parameter("Injector size").unwrap();
    assert_eq!(
        (injector.layout.data_type, injector.layout.endian),
        (DataType::F32, Endian::Little)
    );
    assert_eq!(
        read_values(def, &image, "Injector size").unwrap(),
        vec![440.0]
    );

    let idle = read(def, &image, "Idle by gear").unwrap();
    assert_eq!(idle.axes[0].labels, vec!["neutral", "drive"]);
    assert_eq!(idle.values, vec![850.0, 700.0]);

    assert_eq!(def.switches.len(), 2);
    assert_eq!(def.switches[0].description, "Disables the speed limiter");
    assert_eq!(
        read_switch(def, &image, "Limiter off").unwrap(),
        SwitchState::Off
    );
}

#[test]
fn a_leaf_rom_that_overrides_one_switch_state_keeps_the_other() {
    let def = romraider::import(&[ROMRAIDER], None).unwrap().definition;
    let fix = def.switches.iter().find(|s| s.name == "DTC fix").unwrap();
    assert_eq!(fix.on, vec![0x27, 0x4C]);
    assert_eq!(fix.off, vec![0xFA, 0x00]);
}

#[test]
fn the_ecuflash_importer_follows_include_and_named_scalings() {
    let import = romraider::import(&[ECUFLASH, ECUFLASH_BASE], None).unwrap();
    let def = &import.definition;
    assert!(import.skipped.is_empty(), "{:?}", import.skipped);
    assert_eq!(def.ident.as_ref().unwrap().text, "FLASH001");
    let image = image();
    boost_reads_the_same(def, &image);

    let boost = def.parameter("Boost target").unwrap();
    assert_eq!((boost.min, boost.max), (Some(0.0), Some(100.0)));
    let AxisValues::Stored { layout, count } = &def.axis(&boost.axes[0]).unwrap().values else {
        panic!("stored axis");
    };
    assert_eq!(
        (layout.address, layout.endian, *count),
        (0x10, Endian::Little, 3)
    );

    let speed = read(def, &image, "Speed limit").unwrap();
    assert_eq!(speed.axes[0].values, vec![1.0, 2.0]);
    assert_eq!(speed.values, vec![120.0, 180.0]);

    let fix = &def.switches[0];
    assert_eq!(
        (fix.on.clone(), fix.off.clone()),
        (vec![0x28, 0x28], vec![0x29, 0x29])
    );
}

#[test]
fn the_ecuflash_importer_asks_for_a_missing_base() {
    let err = romraider::import(&[ECUFLASH], None).unwrap_err();
    assert!(
        matches!(&err, Error::Invalid(m) if m.contains("FLASHBASE")),
        "{err:?}"
    );
}

#[test]
fn the_dtd_element_form_imports_the_same_tables() {
    let import = romraider::import(&[DTD], None).unwrap();
    let def = &import.definition;
    assert!(import.skipped.is_empty(), "{:?}", import.skipped);
    assert_eq!(def.ident.as_ref().unwrap().text, "DTD0001");
    let image = image();
    boost_reads_the_same(def, &image);
    assert_eq!(
        read(def, &image, "Speed limit").unwrap().values,
        vec![120.0, 180.0]
    );
    assert_eq!(read_values(def, &image, "Top speed").unwrap(), vec![200.0]);
    assert_eq!(
        def.parameter("Top speed").unwrap().categories,
        vec!["Limits"]
    );
    assert_eq!(def.switches[0].on, vec![0x28, 0x28]);
}

#[test]
fn ecuflash_limits_refuse_out_of_range_writes() {
    let def = romraider::import(&[ECUFLASH, ECUFLASH_BASE], None)
        .unwrap()
        .definition;
    let mut image = image();
    let before = image.clone();
    let mut boost = read_values(&def, &image, "Boost target").unwrap();
    boost[4] = 100.5;
    assert!(matches!(
        write(&def, &mut image, "Boost target", &boost),
        Err(Error::OutOfRange { index: 4, .. })
    ));
    assert_eq!(image, before);
    boost[4] = 100.0;
    write(&def, &mut image, "Boost target", &boost).unwrap();
    assert_eq!(image[0x24], 220);
}

#[test]
fn every_xml_parameter_round_trips_byte_identical() {
    for files in [vec![ROMRAIDER], vec![ECUFLASH, ECUFLASH_BASE], vec![DTD]] {
        let def = romraider::import(&files, None).unwrap().definition;
        for seed in 0..16 {
            let mut image = noise(0x50, seed);
            put(&mut image, 0x3C, &[0x29, 0x29]);
            let before = image.clone();
            for p in &def.parameters {
                let values = read_values(&def, &image, &p.name).unwrap();
                write(&def, &mut image, &p.name, &values).unwrap();
            }
            for s in &def.switches {
                match read_switch(&def, &image, &s.name).unwrap() {
                    SwitchState::On => write_switch(&def, &mut image, &s.name, true).unwrap(),
                    SwitchState::Off => write_switch(&def, &mut image, &s.name, false).unwrap(),
                    SwitchState::Unknown(_) => {}
                }
            }
            assert_eq!(image, before);
        }
    }
}

#[test]
fn several_leaf_roms_need_a_choice() {
    let two = String::from_utf8(ROMRAIDER.to_vec()).unwrap().replace(
        "</roms>",
        "<rom base=\"TESTBASE\"><romid><xmlid>TEST0002</xmlid></romid></rom></roms>",
    );
    assert!(romraider::import(&[two.as_bytes()], None).is_err());
    let def = romraider::import(&[two.as_bytes()], Some("TEST0002"))
        .unwrap()
        .definition;
    assert!(def.parameters.is_empty());
}

#[test]
fn import_detects_the_xml_format() {
    assert_eq!(
        calib::import(ROMRAIDER).unwrap().definition,
        romraider::import(&[ROMRAIDER], None).unwrap().definition
    );
}
