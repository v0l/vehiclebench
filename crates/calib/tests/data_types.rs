mod common;

use calib::{DataType, Endian, Error, read_values, write};
use common::{definition, put, scalar};

struct Case {
    data_type: DataType,
    endian: Endian,
    bytes: &'static [u8],
    value: f64,
}

const CASES: &[Case] = &[
    Case {
        data_type: DataType::U8,
        endian: Endian::Big,
        bytes: &[0xFE],
        value: 254.0,
    },
    Case {
        data_type: DataType::U8,
        endian: Endian::Little,
        bytes: &[0x7F],
        value: 127.0,
    },
    Case {
        data_type: DataType::I8,
        endian: Endian::Big,
        bytes: &[0x80],
        value: -128.0,
    },
    Case {
        data_type: DataType::I8,
        endian: Endian::Little,
        bytes: &[0xFF],
        value: -1.0,
    },
    Case {
        data_type: DataType::U16,
        endian: Endian::Big,
        bytes: &[0x12, 0x34],
        value: 4660.0,
    },
    Case {
        data_type: DataType::U16,
        endian: Endian::Little,
        bytes: &[0x34, 0x12],
        value: 4660.0,
    },
    Case {
        data_type: DataType::I16,
        endian: Endian::Big,
        bytes: &[0xFF, 0x38],
        value: -200.0,
    },
    Case {
        data_type: DataType::I16,
        endian: Endian::Little,
        bytes: &[0x38, 0xFF],
        value: -200.0,
    },
    Case {
        data_type: DataType::U32,
        endian: Endian::Big,
        bytes: &[0xDE, 0xAD, 0xBE, 0xEF],
        value: 3_735_928_559.0,
    },
    Case {
        data_type: DataType::U32,
        endian: Endian::Little,
        bytes: &[0xEF, 0xBE, 0xAD, 0xDE],
        value: 3_735_928_559.0,
    },
    Case {
        data_type: DataType::I32,
        endian: Endian::Big,
        bytes: &[0xFF, 0xFF, 0xFE, 0x0C],
        value: -500.0,
    },
    Case {
        data_type: DataType::I32,
        endian: Endian::Little,
        bytes: &[0x0C, 0xFE, 0xFF, 0xFF],
        value: -500.0,
    },
    Case {
        data_type: DataType::F32,
        endian: Endian::Big,
        bytes: &[0x40, 0x49, 0x0F, 0xDB],
        value: std::f32::consts::PI as f64,
    },
    Case {
        data_type: DataType::F32,
        endian: Endian::Little,
        bytes: &[0x00, 0x00, 0xC8, 0xC2],
        value: -100.0,
    },
];

#[test]
fn every_data_type_and_endianness_reads_its_bytes() {
    for (i, case) in CASES.iter().enumerate() {
        let address = 3 + i * 7;
        let def = definition(vec![scalar(
            "p",
            address as u64,
            case.data_type,
            case.endian,
        )]);
        let mut image = vec![0xAA; 128];
        put(&mut image, address, case.bytes);
        let got = read_values(&def, &image, "p").unwrap();
        assert_eq!(
            got,
            vec![case.value],
            "{:?} {:?}",
            case.data_type,
            case.endian
        );
    }
}

#[test]
fn every_data_type_and_endianness_writes_exact_bytes_and_nothing_else() {
    for (i, case) in CASES.iter().enumerate() {
        let address = 5 + i * 3;
        let def = definition(vec![scalar(
            "p",
            address as u64,
            case.data_type,
            case.endian,
        )]);
        let before = vec![0x55; 96];
        let mut image = before.clone();
        write(&def, &mut image, "p", &[case.value]).unwrap();
        let size = case.data_type.size();
        assert_eq!(
            &image[address..address + size],
            case.bytes,
            "{:?} {:?}",
            case.data_type,
            case.endian
        );
        assert_eq!(&image[..address], &before[..address]);
        assert_eq!(&image[address + size..], &before[address + size..]);
    }
}

#[test]
fn integer_values_outside_the_storage_type_are_refused() {
    let cases = [
        (DataType::U8, 256.0),
        (DataType::U8, -1.0),
        (DataType::I8, 128.0),
        (DataType::I8, -129.0),
        (DataType::U16, 65_536.0),
        (DataType::I16, -32_769.0),
        (DataType::U32, 4_294_967_296.0),
        (DataType::I32, 2_147_483_648.0),
    ];
    for (data_type, value) in cases {
        let def = definition(vec![scalar("p", 0, data_type, Endian::Big)]);
        let mut image = vec![0u8; 8];
        let err = write(&def, &mut image, "p", &[value]).unwrap_err();
        assert!(
            matches!(err, Error::NotStorable { .. }),
            "{data_type:?} {value}: {err:?}"
        );
        assert_eq!(image, vec![0u8; 8]);
    }
}

#[test]
fn non_integer_values_round_to_the_nearest_step() {
    let def = definition(vec![scalar("p", 0, DataType::U8, Endian::Big)]);
    let mut image = vec![0u8; 1];
    write(&def, &mut image, "p", &[41.6]).unwrap();
    assert_eq!(image, vec![42]);
}

#[test]
fn infinite_float_is_refused() {
    let def = definition(vec![scalar("p", 0, DataType::F32, Endian::Big)]);
    let mut image = vec![0u8; 4];
    assert!(write(&def, &mut image, "p", &[f64::INFINITY]).is_err());
    assert!(write(&def, &mut image, "p", &[1e300]).is_err());
    assert_eq!(image, vec![0u8; 4]);
}

#[test]
fn a_parameter_past_the_end_of_the_image_is_refused() {
    let def = definition(vec![scalar("p", 6, DataType::U32, Endian::Big)]);
    let image = vec![0u8; 8];
    assert!(matches!(
        read_values(&def, &image, "p"),
        Err(Error::OutOfImage { .. })
    ));
}
