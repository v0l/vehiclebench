mod common;

use calib::{
    Definition, Error, Kind, SwitchState, diff, read, read_axis, read_switch, read_values, write,
    write_axis, write_switch,
};
use common::{noise, put};

const DEF: &str = include_str!("defs/synthetic.toml");

fn def() -> Definition {
    Definition::from_toml(DEF).unwrap()
}

fn image() -> Vec<u8> {
    let mut image = noise(0xA0, 7);
    put(&mut image, 0x00, b"TESTECU1");
    put(&mut image, 0x08, &[0x40, 0x1F]);
    put(&mut image, 0x0A, &[130]);
    put(&mut image, 0x0B, &[0b1001_0110]);
    put(&mut image, 0x0C, &[0x29]);
    put(
        &mut image,
        0x10,
        &[0x0C, 0x80, 0x1F, 0x40, 0x3E, 0x80, 0x5D, 0xC0],
    );
    put(&mut image, 0x18, &[0, 51, 255]);
    put(&mut image, 0x20, &[40, 60, 80, 0xD8]);
    let fuel: Vec<u8> = (0..12u16)
        .flat_map(|i| (100 + i * 50).to_be_bytes())
        .collect();
    put(&mut image, 0x30, &fuel);
    put(
        &mut image,
        0x50,
        &(0..12u8).map(|i| 20 + i).collect::<Vec<_>>(),
    );
    put(&mut image, 0x5E, &[95, 100]);
    let cube: Vec<u8> = (0..8)
        .flat_map(|i| (100.0f32 + i as f32 * 10.0).to_le_bytes())
        .collect();
    put(&mut image, 0x60, &cube);
    put(&mut image, 0x80, &[1, 0xEE, 2, 0xEE, 3]);
    image
}

#[test]
fn the_toml_definition_loads_every_kind_and_category() {
    let def = def();
    let kinds: Vec<(String, Kind)> = def
        .parameters
        .iter()
        .map(|p| (p.name.clone(), p.kind()))
        .collect();
    assert!(kinds.contains(&("Rev limit".into(), Kind::Scalar)));
    assert!(kinds.contains(&("Warm up".into(), Kind::Curve)));
    assert!(kinds.contains(&("Fuel map".into(), Kind::Map)));
    assert!(kinds.contains(&("Boost cube".into(), Kind::Map3d)));
    assert_eq!(
        def.categories(),
        vec![
            "Limits",
            "Temperatures",
            "Idle",
            "Fuel",
            "Ignition",
            "Boost"
        ]
    );
    let rev = def.parameter("Rev limit").unwrap();
    assert_eq!(rev.description, "Fuel cut speed");
    assert_eq!(rev.units, "1/min");
    assert_eq!((rev.min, rev.max), (Some(1000.0), Some(8000.0)));
}

#[test]
fn the_toml_form_survives_a_save_and_load() {
    let def = def();
    let text = def.to_toml().unwrap();
    assert_eq!(Definition::from_toml(&text).unwrap(), def);
}

#[test]
fn scalars_read_with_factor_formula_and_mask() {
    let (def, image) = (def(), image());
    assert_eq!(
        read_values(&def, &image, "Rev limit").unwrap(),
        vec![2000.0]
    );
    assert_eq!(
        read_values(&def, &image, "Coolant offset").unwrap(),
        vec![90.0]
    );
    assert_eq!(read_values(&def, &image, "Idle flag").unwrap(), vec![1.0]);
}

#[test]
fn shared_axes_read_through_their_own_scaling() {
    let (def, image) = (def(), image());
    let rpm = read_axis(&image, def.shared_axis("rpm").unwrap()).unwrap();
    assert_eq!(rpm.values, vec![800.0, 2000.0, 4000.0, 6000.0]);
    assert_eq!(rpm.units, "1/min");
    let load = read_axis(&image, def.shared_axis("load").unwrap()).unwrap();
    assert_eq!(load.values, vec![0.0, 20.0, 100.0]);
}

#[test]
fn a_curve_reads_its_own_fixed_axis() {
    let (def, image) = (def(), image());
    let t = read(&def, &image, "Warm up").unwrap();
    assert_eq!(t.kind, Kind::Curve);
    assert_eq!(t.axes[0].values, vec![-20.0, 0.0, 40.0, 90.0]);
    assert_eq!(t.values, vec![0.0, 10.0, 20.0, -40.0]);
}

#[test]
fn a_map_reads_row_major_with_x_fastest() {
    let (def, image) = (def(), image());
    let t = read(&def, &image, "Fuel map").unwrap();
    assert_eq!(t.dims(), [4, 3, 1]);
    assert_eq!(t.get(calib::Cell { x: 0, y: 0, z: 0 }), Some(1.0));
    assert_eq!(t.get(calib::Cell { x: 1, y: 0, z: 0 }), Some(1.5));
    assert_eq!(t.get(calib::Cell { x: 0, y: 1, z: 0 }), Some(3.0));
    assert_eq!(t.get(calib::Cell { x: 3, y: 2, z: 0 }), Some(6.5));
    assert_eq!(t.get(calib::Cell { x: 4, y: 0, z: 0 }), None);
}

#[test]
fn a_column_major_map_reads_y_fastest() {
    let (def, image) = (def(), image());
    let t = read(&def, &image, "Spark map").unwrap();
    assert_eq!(t.get(calib::Cell { x: 0, y: 0, z: 0 }), Some(0.0));
    assert_eq!(t.get(calib::Cell { x: 0, y: 1, z: 0 }), Some(0.5));
    assert_eq!(t.get(calib::Cell { x: 0, y: 2, z: 0 }), Some(1.0));
    assert_eq!(t.get(calib::Cell { x: 1, y: 0, z: 0 }), Some(1.5));
}

#[test]
fn a_3d_map_reads_fixed_label_and_stored_axes() {
    let (def, image) = (def(), image());
    let t = read(&def, &image, "Boost cube").unwrap();
    assert_eq!(t.kind, Kind::Map3d);
    assert_eq!(t.dims(), [2, 2, 2]);
    assert_eq!(t.axes[1].labels, vec!["eco", "sport"]);
    assert_eq!(t.axes[2].values, vec![95.0, 100.0]);
    assert_eq!(t.get(calib::Cell { x: 1, y: 1, z: 1 }), Some(170.0));
}

#[test]
fn a_strided_curve_skips_the_gap_bytes() {
    let (def, mut image) = (def(), image());
    assert_eq!(
        read_values(&def, &image, "Strided curve").unwrap(),
        vec![1.0, 2.0, 3.0]
    );
    write(&def, &mut image, "Strided curve", &[9.0, 8.0, 7.0]).unwrap();
    assert_eq!(&image[0x80..0x85], &[9, 0xEE, 8, 0xEE, 7]);
}

#[test]
fn a_masked_write_keeps_the_other_bits() {
    let (def, mut image) = (def(), image());
    write(&def, &mut image, "Idle flag", &[2.0]).unwrap();
    assert_eq!(image[0x0B], 0b1010_0110);
    assert!(matches!(
        write(&def, &mut image, "Idle flag", &[4.0]),
        Err(Error::NotStorable { .. })
    ));
}

#[test]
fn writing_a_map_cell_changes_only_its_bytes() {
    let (def, mut image) = (def(), image());
    let before = image.clone();
    let mut values = read_values(&def, &image, "Fuel map").unwrap();
    values[5] = 12.34;
    write(&def, &mut image, "Fuel map", &values).unwrap();
    let changed: Vec<usize> = (0..image.len())
        .filter(|&i| image[i] != before[i])
        .collect();
    assert_eq!(changed, vec![0x30 + 10, 0x30 + 11]);
    assert_eq!(&image[0x3A..0x3C], &1234u16.to_be_bytes());
}

#[test]
fn writing_a_column_major_cell_hits_the_right_byte() {
    let (def, mut image) = (def(), image());
    let mut values = read_values(&def, &image, "Spark map").unwrap();
    values[1] = 40.0;
    write(&def, &mut image, "Spark map", &values).unwrap();
    assert_eq!(image[0x50 + 3], 100);
}

#[test]
fn an_axis_write_goes_through_the_inverse_formula() {
    let (def, mut image) = (def(), image());
    let load = def.shared_axis("load").unwrap();
    write_axis(&mut image, load, &[0.0, 40.0, 100.0]).unwrap();
    assert_eq!(&image[0x18..0x1B], &[0, 102, 255]);
}

#[test]
fn every_parameter_round_trips_byte_identical() {
    let def = def();
    for seed in 0..64 {
        let mut image = noise(0xA0, seed);
        put(&mut image, 0x0C, &[0x28]);
        let before = image.clone();
        for p in &def.parameters {
            let values = read_values(&def, &image, &p.name).unwrap();
            write(&def, &mut image, &p.name, &values).unwrap_or_else(|e| {
                panic!("{} seed {seed}: {e}", p.name);
            });
        }
        for axis in &def.axes {
            let values = read_axis(&image, axis).unwrap().values;
            write_axis(&mut image, axis, &values).unwrap();
        }
        let state = read_switch(&def, &image, "Speed limiter").unwrap();
        write_switch(&def, &mut image, "Speed limiter", state == SwitchState::On).unwrap();
        assert_eq!(image, before, "seed {seed}");
    }
}

#[test]
fn a_rewrite_of_an_unchanged_value_outside_the_limits_is_byte_identical() {
    let (def, mut image) = (def(), image());
    put(&mut image, 0x08, &[0xFF, 0xFF]);
    let before = image.clone();
    let values = read_values(&def, &image, "Rev limit").unwrap();
    assert_eq!(values, vec![16383.75]);
    write(&def, &mut image, "Rev limit", &values).unwrap();
    assert_eq!(image, before);
}

#[test]
fn values_outside_the_definition_limits_are_refused() {
    let (def, mut image) = (def(), image());
    let before = image.clone();
    for value in [999.75, 8000.25, f64::NAN] {
        let err = write(&def, &mut image, "Rev limit", &[value]).unwrap_err();
        assert!(matches!(err, Error::OutOfRange { .. }), "{value}: {err:?}");
    }
    write(&def, &mut image, "Rev limit", &[1000.0]).unwrap();
    write(&def, &mut image, "Rev limit", &[8000.0]).unwrap();
    assert_eq!(&image[0x08..0x0A], &[0x00, 0x7D]);
    image.copy_from_slice(&before);

    let mut fuel = read_values(&def, &image, "Fuel map").unwrap();
    fuel[0] = 50.01;
    fuel[1] = 2.0;
    let err = write(&def, &mut image, "Fuel map", &fuel).unwrap_err();
    assert_eq!(
        err,
        Error::OutOfRange {
            name: "Fuel map".into(),
            index: 0,
            value: 50.01,
            min: 0.0,
            max: 50.0
        }
    );
    assert_eq!(image, before, "a refused write leaves the image untouched");

    let rpm = def.shared_axis("rpm").unwrap();
    assert!(matches!(
        write_axis(&mut image, rpm, &[800.0, 2000.0, 4000.0, 16000.25]),
        Err(Error::OutOfRange { .. })
    ));
    assert_eq!(image, before);
}

#[test]
fn a_write_with_the_wrong_number_of_values_is_refused() {
    let (def, mut image) = (def(), image());
    assert!(matches!(
        write(&def, &mut image, "Fuel map", &[1.0; 11]),
        Err(Error::Count {
            expected: 12,
            got: 11,
            ..
        })
    ));
}

#[test]
fn switches_read_and_write_their_states() {
    let (def, mut image) = (def(), image());
    assert_eq!(
        read_switch(&def, &image, "Speed limiter").unwrap(),
        SwitchState::Off
    );
    write_switch(&def, &mut image, "Speed limiter", true).unwrap();
    assert_eq!(image[0x0C], 0x28);
    image[0x0C] = 0x00;
    assert_eq!(
        read_switch(&def, &image, "Speed limiter").unwrap(),
        SwitchState::Unknown(vec![0])
    );
}

#[test]
fn the_diff_lists_changed_parameters_with_old_and_new_values() {
    let def = def();
    let old = image();
    let mut new = old.clone();
    assert!(diff(&def, &old, &new).unwrap().is_empty());

    write(&def, &mut new, "Rev limit", &[6500.0]).unwrap();
    let mut fuel = read_values(&def, &new, "Fuel map").unwrap();
    fuel[2] = 9.99;
    fuel[7] = 0.5;
    write(&def, &mut new, "Fuel map", &fuel).unwrap();
    write_axis(
        &mut new,
        def.shared_axis("rpm").unwrap(),
        &[800.0, 2000.0, 4500.0, 6000.0],
    )
    .unwrap();
    write_switch(&def, &mut new, "Speed limiter", true).unwrap();

    let d = diff(&def, &old, &new).unwrap();
    let names: Vec<&str> = d.parameters.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["Rev limit", "Fuel map", "Spark map"]);

    let rev = &d.parameters[0];
    assert_eq!(rev.cells.len(), 1);
    assert_eq!((rev.cells[0].old, rev.cells[0].new), (2000.0, 6500.0));

    let fuel = &d.parameters[1];
    let cells: Vec<(usize, f64, f64)> =
        fuel.cells.iter().map(|c| (c.index, c.old, c.new)).collect();
    assert_eq!(cells, vec![(2, 2.0, 9.99), (7, 4.5, 0.5)]);
    assert_eq!(fuel.axes.len(), 1);
    assert_eq!(fuel.axes[0].axis, "rpm");
    assert_eq!(
        (
            fuel.axes[0].cells[0].index,
            fuel.axes[0].cells[0].old,
            fuel.axes[0].cells[0].new
        ),
        (2, 4000.0, 4500.0)
    );

    let spark = &d.parameters[2];
    assert!(spark.cells.is_empty());
    assert_eq!(spark.axes[0].axis, "rpm");

    assert_eq!(d.switches.len(), 1);
    assert_eq!(d.switches[0].old, SwitchState::Off);
    assert_eq!(d.switches[0].new, SwitchState::On);
}

#[test]
fn an_unknown_parameter_is_an_error() {
    let (def, image) = (def(), image());
    assert_eq!(
        read(&def, &image, "Nope").unwrap_err(),
        Error::UnknownParameter("Nope".into())
    );
}

#[test]
fn a_definition_with_a_missing_shared_axis_is_refused() {
    let text = DEF.replace("axes = [\"rpm\", \"load\"]", "axes = [\"rpm\", \"boost\"]");
    assert_eq!(
        Definition::from_toml(&text).unwrap_err(),
        Error::UnknownAxis("boost".into())
    );
}

#[test]
fn a_definition_with_min_above_max_is_refused() {
    let text = DEF.replace("min = 1000.0", "min = 9000.0");
    assert!(matches!(
        Definition::from_toml(&text),
        Err(Error::Invalid(_))
    ));
}
