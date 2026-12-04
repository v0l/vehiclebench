#![allow(dead_code)]

use calib::{DataType, Definition, Endian, Layout, Parameter, Scaling};

pub fn scalar(name: &str, address: u64, data_type: DataType, endian: Endian) -> Parameter {
    Parameter {
        name: name.to_string(),
        description: String::new(),
        categories: Vec::new(),
        units: String::new(),
        layout: Layout::new(address, data_type, endian),
        scaling: Scaling::default(),
        min: None,
        max: None,
        soft_min: None,
        soft_max: None,
        limits: None,
        axes: Vec::new(),
    }
}

pub fn definition(parameters: Vec<Parameter>) -> Definition {
    let def = Definition {
        parameters,
        ..Definition::default()
    };
    def.validate().expect("valid definition");
    def
}

pub fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect()
}

pub fn put(image: &mut [u8], address: usize, bytes: &[u8]) {
    image[address..address + bytes.len()].copy_from_slice(bytes);
}
