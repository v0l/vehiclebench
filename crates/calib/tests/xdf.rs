mod common;

use calib::{DataType, Endian, Kind, Order, read, read_values, write, xdf};
use common::{noise, put};

const XDF: &[u8] = include_bytes!("defs/synthetic.xdf");
const BASE: usize = 16;

fn image() -> Vec<u8> {
    let mut image = noise(0x60, 3);
    let at = |a: usize| a + BASE;
    put(&mut image, at(0x00), &[0x1F, 0x40]);
    put(&mut image, at(0x02), &(-300i16).to_le_bytes());
    put(&mut image, at(0x04), &0.95f32.to_le_bytes());
    put(&mut image, at(0x10), &[0x03, 0xE8, 0x07, 0xD0, 0x0F, 0xA0]);
    put(&mut image, at(0x16), &[40, 160]);
    put(&mut image, at(0x18), &[0, 10, 20, 30, 40, 0xF6]);
    let fuel: Vec<u8> = [100u16, 200, 300, 400, 500, 600]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    put(&mut image, at(0x20), &fuel);
    put(&mut image, at(0x30), &[28, 48, 88, 138]);
    let warm: Vec<u8> = [2048u16, 1536, 1024, 1024]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    put(&mut image, at(0x34), &warm);
    put(&mut image, at(0x3C), &[0b1111_1011]);
    image
}

#[test]
fn the_xdf_importer_reads_header_objects_and_categories() {
    let import = xdf::import(XDF).unwrap();
    let def = &import.definition;
    assert_eq!(def.title, "Synthetic XDF");
    let names: Vec<&str> = def.parameters.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Rev limit",
            "Trim",
            "Lambda target",
            "Spark",
            "Fuel by gear",
            "Warm up",
            "Second O2 sensor",
            "Rev limit #2"
        ]
    );
    let skipped: Vec<(&str, &str)> = import
        .skipped
        .iter()
        .map(|s| (s.name.as_str(), s.reason.as_str()))
        .collect();
    assert_eq!(skipped.len(), 2, "{skipped:?}");
    assert_eq!(skipped[0].0, "Some patch");
    assert_eq!(skipped[1].0, "Linked");

    let rev = def.parameter("Rev limit").unwrap();
    assert_eq!(rev.kind(), Kind::Scalar);
    assert_eq!(rev.description, "Fuel cut speed");
    assert_eq!(rev.categories, vec!["Limits"]);
    assert_eq!(rev.units, "RPM");
    assert_eq!((rev.min, rev.max), (Some(1000.0), Some(8000.0)));
    assert_eq!(rev.layout.address, 0x10);
    assert_eq!(
        (rev.layout.data_type, rev.layout.endian),
        (DataType::U16, Endian::Big)
    );

    let trim = def.parameter("Trim").unwrap();
    assert_eq!(
        (trim.layout.data_type, trim.layout.endian),
        (DataType::I16, Endian::Little)
    );
    let lambda = def.parameter("Lambda target").unwrap();
    assert_eq!(
        (lambda.layout.data_type, lambda.layout.endian),
        (DataType::F32, Endian::Little)
    );

    let spark = def.parameter("Spark").unwrap();
    assert_eq!(spark.kind(), Kind::Map);
    assert_eq!(spark.categories, vec!["Ignition", "Fuel"]);
    assert_eq!(spark.layout.order, Order::Column);
    assert_eq!(spark.layout.data_type, DataType::I8);
    assert_eq!((spark.min, spark.max), (Some(-20.0), Some(50.0)));

    assert_eq!(def.parameter("Warm up").unwrap().kind(), Kind::Curve);
    assert_eq!(def.parameter("Fuel by gear").unwrap().kind(), Kind::Map);
}

#[test]
fn xdf_values_read_through_base_offset_flags_and_math() {
    let def = xdf::import(XDF).unwrap().definition;
    let image = image();
    assert_eq!(
        read_values(&def, &image, "Rev limit").unwrap(),
        vec![2000.0]
    );
    assert_eq!(read_values(&def, &image, "Trim").unwrap(), vec![-300.0]);
    assert_eq!(
        read_values(&def, &image, "Lambda target").unwrap(),
        vec![0.95f32 as f64]
    );
    assert_eq!(
        read_values(&def, &image, "Second O2 sensor").unwrap(),
        vec![0.0]
    );

    let spark = read(&def, &image, "Spark").unwrap();
    assert_eq!(spark.axes[0].values, vec![1000.0, 2000.0, 4000.0]);
    assert_eq!(spark.axes[0].units, "RPM");
    assert_eq!(spark.axes[1].values, vec![20.0, 80.0]);
    assert_eq!(spark.values, vec![0.0, 10.0, 20.0, 5.0, 15.0, -5.0]);

    let fuel = read(&def, &image, "Fuel by gear").unwrap();
    assert_eq!(fuel.axes[0].labels, vec!["eco", "sport"]);
    assert_eq!(fuel.axes[1].values, vec![1.0, 2.0, 3.0]);
    assert_eq!(fuel.values, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);

    let warm = read(&def, &image, "Warm up").unwrap();
    assert_eq!(warm.axes[0].values, vec![-20.0, 0.0, 40.0, 90.0]);
    assert_eq!(warm.values, vec![2.0, 1.5, 1.0, 1.0]);
}

#[test]
fn xdf_limits_refuse_out_of_range_writes() {
    let def = xdf::import(XDF).unwrap().definition;
    let mut image = image();
    let before = image.clone();
    assert!(write(&def, &mut image, "Rev limit", &[8001.0]).is_err());
    assert!(write(&def, &mut image, "Warm up", &[2.0, 1.5, 1.0, 2.1]).is_err());
    let mut spark = read_values(&def, &image, "Spark").unwrap();
    spark[3] = -20.5;
    assert!(write(&def, &mut image, "Spark", &spark).is_err());
    assert!(write(&def, &mut image, "Second O2 sensor", &[2.0]).is_err());
    assert_eq!(image, before);
    write(&def, &mut image, "Second O2 sensor", &[1.0]).unwrap();
    assert_eq!(image[BASE + 0x3C], 0b1111_1111);
}

#[test]
fn every_xdf_parameter_round_trips_byte_identical() {
    let def = xdf::import(XDF).unwrap().definition;
    let mut image = image();
    let before = image.clone();
    for p in &def.parameters {
        let values = read_values(&def, &image, &p.name).unwrap();
        write(&def, &mut image, &p.name, &values).unwrap();
    }
    assert_eq!(image, before);
}

#[test]
fn an_xdf_column_major_write_lands_on_the_right_byte() {
    let def = xdf::import(XDF).unwrap().definition;
    let mut image = image();
    let mut spark = read_values(&def, &image, "Spark").unwrap();
    spark[1] = 12.5;
    write(&def, &mut image, "Spark", &spark).unwrap();
    assert_eq!(image[BASE + 0x18 + 2], 25);
}

#[test]
fn an_imported_xdf_saves_as_our_toml_form() {
    let def = xdf::import(XDF).unwrap().definition;
    let text = def.to_toml().unwrap();
    let back = calib::Definition::from_toml(&text).unwrap();
    assert_eq!(back, def);
    let image = image();
    for p in &def.parameters {
        assert_eq!(
            read_values(&back, &image, &p.name).unwrap(),
            read_values(&def, &image, &p.name).unwrap()
        );
    }
}

#[test]
fn import_detects_the_format() {
    assert_eq!(
        calib::import(XDF).unwrap().definition,
        xdf::import(XDF).unwrap().definition
    );
}

#[test]
fn unknown_type_flags_are_skipped_not_guessed() {
    let text = String::from_utf8(XDF.to_vec())
        .unwrap()
        .replace("mmedtypeflags=\"0x03\"", "mmedtypeflags=\"0x08\"");
    let import = xdf::import(text.as_bytes()).unwrap();
    assert!(import.definition.parameter("Trim").is_err());
    assert!(import.skipped.iter().any(|s| s.name == "Trim"));
}

#[test]
fn control_character_references_written_by_tunerpro_do_not_stop_the_import() {
    let text = String::from_utf8(XDF.to_vec()).unwrap().replace(
        "<description>Fuel cut speed</description>",
        "<description>Fuel cut&#013;&#010;speed&#001;&#x1F;</description>",
    );
    let def = xdf::import(text.as_bytes()).unwrap().definition;
    assert_eq!(
        def.parameter("Rev limit").unwrap().description,
        "Fuel cut\r\nspeed"
    );
}

#[test]
fn a_binary_xdf_is_refused() {
    assert!(xdf::import(&[0x00, 0x01, 0x02, 0xFF]).is_err());
    assert!(xdf::import(b"<roms></roms>").is_err());
}
