use crate::Error;
use crate::model::{
    Axis, AxisValues, Compiled, DataType, Definition, Endian, Kind, Layout, Order, Parameter,
};

#[derive(Debug, Clone, PartialEq)]
pub struct AxisData {
    pub name: String,
    pub units: String,
    pub values: Vec<f64>,
    pub labels: Vec<String>,
}

impl AxisData {
    pub fn len(&self) -> usize {
        self.values.len().max(self.labels.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub name: String,
    pub kind: Kind,
    pub units: String,
    pub axes: Vec<AxisData>,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub x: usize,
    pub y: usize,
    pub z: usize,
}

impl Table {
    pub fn dims(&self) -> [usize; 3] {
        let len = |i: usize| self.axes.get(i).map(AxisData::len).unwrap_or(1);
        [len(0), len(1), len(2)]
    }

    pub fn index(&self, cell: Cell) -> Option<usize> {
        let [nx, ny, nz] = self.dims();
        (cell.x < nx && cell.y < ny && cell.z < nz).then_some((cell.z * ny + cell.y) * nx + cell.x)
    }

    pub fn get(&self, cell: Cell) -> Option<f64> {
        self.index(cell).map(|i| self.values[i])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchState {
    On,
    Off,
    Unknown(Vec<u8>),
}

struct Shape {
    nx: usize,
    ny: usize,
    nz: usize,
}

impl Shape {
    fn count(&self) -> usize {
        self.nx * self.ny * self.nz
    }

    fn position(&self, index: usize, order: Order) -> usize {
        match order {
            Order::Row => index,
            Order::Column => {
                let page = self.nx * self.ny;
                let (z, rest) = (index / page, index % page);
                let (y, x) = (rest / self.nx, rest % self.nx);
                z * page + x * self.ny + y
            }
        }
    }
}

fn shape(def: &Definition, p: &Parameter) -> Result<Shape, Error> {
    let axes = def.axes_of(p)?;
    let len = |i: usize| axes.get(i).map(|a| a.len()).unwrap_or(1);
    Ok(Shape {
        nx: len(0),
        ny: len(1),
        nz: len(2),
    })
}

fn span(name: &str, layout: &Layout, count: usize, image: usize) -> Result<usize, Error> {
    let size = layout.data_type.size();
    let len = if count == 0 {
        0
    } else {
        (count as u64 - 1)
            .checked_mul(layout.step())
            .and_then(|n| n.checked_add(size as u64))
            .ok_or_else(|| Error::Invalid(format!("{name}: data span overflows")))?
    };
    let end = layout.address.checked_add(len);
    match end {
        Some(end) if end <= image as u64 => Ok(layout.address as usize),
        _ => Err(Error::OutOfImage {
            name: name.to_string(),
            address: layout.address,
            len: len as usize,
            image,
        }),
    }
}

fn load_word(bytes: &[u8], endian: Endian) -> u32 {
    let mut word = 0u32;
    match endian {
        Endian::Big => {
            for b in bytes {
                word = (word << 8) | u32::from(*b);
            }
        }
        Endian::Little => {
            for b in bytes.iter().rev() {
                word = (word << 8) | u32::from(*b);
            }
        }
    }
    word
}

fn store_word(bytes: &mut [u8], endian: Endian, word: u32) {
    let n = bytes.len();
    for (i, b) in bytes.iter_mut().enumerate() {
        let shift = match endian {
            Endian::Big => 8 * (n - 1 - i),
            Endian::Little => 8 * i,
        };
        *b = (word >> shift) as u8;
    }
}

fn raw_from_word(word: u32, layout: &Layout) -> f64 {
    if let Some(mask) = layout.mask {
        return f64::from((word & mask) >> mask.trailing_zeros());
    }
    match layout.data_type {
        DataType::U8 | DataType::U16 | DataType::U32 => f64::from(word),
        DataType::I8 => f64::from(word as u8 as i8),
        DataType::I16 => f64::from(word as u16 as i16),
        DataType::I32 => f64::from(word as i32),
        DataType::F32 => f64::from(f32::from_bits(word)),
    }
}

pub(crate) fn raw_limits(layout: &Layout) -> (f64, f64) {
    match layout.mask {
        Some(mask) => (0.0, f64::from(mask >> mask.trailing_zeros())),
        None => layout.data_type.raw_range(),
    }
}

pub(crate) fn word_from_raw(raw: f64, old: u32, layout: &Layout) -> Option<u32> {
    if !raw.is_finite() {
        return None;
    }
    let (lo, hi) = raw_limits(layout);
    if layout.data_type == DataType::F32 && layout.mask.is_none() {
        let v = raw as f32;
        return v.is_finite().then(|| v.to_bits());
    }
    let r = raw.round();
    if r < lo || r > hi {
        return None;
    }
    let bits = r as i64 as u32;
    Some(match layout.mask {
        Some(mask) => (old & !mask) | ((bits << mask.trailing_zeros()) & mask),
        None => bits,
    })
}

fn cell_bytes(layout: &Layout, base: usize, position: usize) -> std::ops::Range<usize> {
    let start = base + position * layout.step() as usize;
    start..start + layout.data_type.size()
}

fn read_cells(
    name: &str,
    image: &[u8],
    layout: &Layout,
    scaling: &Compiled,
    shape: &Shape,
) -> Result<Vec<f64>, Error> {
    let count = shape.count();
    let base = span(name, layout, count, image.len())?;
    Ok((0..count)
        .map(|i| {
            let range = cell_bytes(layout, base, shape.position(i, layout.order));
            let word = load_word(&image[range], layout.endian);
            scaling.to_real(raw_from_word(word, layout))
        })
        .collect())
}

struct Limits<'a> {
    name: &'a str,
    min: Option<f64>,
    max: Option<f64>,
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn write_cells(
    image: &mut [u8],
    layout: &Layout,
    scaling: &Compiled,
    shape: &Shape,
    limits: Limits<'_>,
    values: &[f64],
) -> Result<(), Error> {
    let name = limits.name;
    let count = shape.count();
    if values.len() != count {
        return Err(Error::Count {
            name: name.to_string(),
            expected: count,
            got: values.len(),
        });
    }
    let current = read_cells(name, image, layout, scaling, shape)?;
    let base = span(name, layout, count, image.len())?;
    let mut words = Vec::with_capacity(count);
    for (index, (&value, &old)) in values.iter().zip(&current).enumerate() {
        let range = cell_bytes(layout, base, shape.position(index, layout.order));
        let old_word = load_word(&image[range.clone()], layout.endian);
        if same(value, old) {
            words.push((range, old_word));
            continue;
        }
        let min = limits.min.unwrap_or(f64::NEG_INFINITY);
        let max = limits.max.unwrap_or(f64::INFINITY);
        if !(value >= min && value <= max) {
            return Err(Error::OutOfRange {
                name: name.to_string(),
                index,
                value,
                min,
                max,
            });
        }
        let not_storable = || Error::NotStorable {
            name: name.to_string(),
            index,
            value,
            data_type: layout.data_type,
        };
        let raw = scaling.to_raw(value).ok_or_else(not_storable)?;
        let word = word_from_raw(raw, old_word, layout).ok_or_else(not_storable)?;
        words.push((range, word));
    }
    for (range, word) in words {
        store_word(&mut image[range], layout.endian, word);
    }
    Ok(())
}

pub fn read_axis(image: &[u8], axis: &Axis) -> Result<AxisData, Error> {
    let mut data = AxisData {
        name: axis.name.clone(),
        units: axis.units.clone(),
        values: Vec::new(),
        labels: Vec::new(),
    };
    match &axis.values {
        AxisValues::Fixed { values } => data.values = values.clone(),
        AxisValues::Labels { labels } => data.labels = labels.clone(),
        AxisValues::Stored { layout, count } => {
            let shape = Shape {
                nx: *count,
                ny: 1,
                nz: 1,
            };
            data.values = read_cells(&axis.name, image, layout, &axis.scaling.compile()?, &shape)?;
        }
    }
    Ok(data)
}

pub fn write_axis(image: &mut [u8], axis: &Axis, values: &[f64]) -> Result<(), Error> {
    match &axis.values {
        AxisValues::Stored { layout, count } => {
            let shape = Shape {
                nx: *count,
                ny: 1,
                nz: 1,
            };
            let limits = Limits {
                name: &axis.name,
                min: axis.min,
                max: axis.max,
            };
            write_cells(
                image,
                layout,
                &axis.scaling.compile()?,
                &shape,
                limits,
                values,
            )
        }
        _ => Err(Error::Invalid(format!(
            "axis {:?} is fixed in the definition, not stored in the image",
            axis.name
        ))),
    }
}

pub fn read_values(def: &Definition, image: &[u8], name: &str) -> Result<Vec<f64>, Error> {
    let p = def.parameter(name)?;
    read_cells(
        &p.name,
        image,
        &p.layout,
        &p.scaling.compile()?,
        &shape(def, p)?,
    )
}

pub fn read(def: &Definition, image: &[u8], name: &str) -> Result<Table, Error> {
    let p = def.parameter(name)?;
    let axes = def
        .axes_of(p)?
        .into_iter()
        .map(|a| read_axis(image, a))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Table {
        name: p.name.clone(),
        kind: p.kind(),
        units: p.units.clone(),
        axes,
        values: read_values(def, image, name)?,
    })
}

pub fn write(def: &Definition, image: &mut [u8], name: &str, values: &[f64]) -> Result<(), Error> {
    let p = def.parameter(name)?;
    let limits = Limits {
        name: &p.name,
        min: p.min,
        max: p.max,
    };
    write_cells(
        image,
        &p.layout,
        &p.scaling.compile()?,
        &shape(def, p)?,
        limits,
        values,
    )
}

fn switch_range(
    def: &Definition,
    image: usize,
    name: &str,
) -> Result<(std::ops::Range<usize>, usize), Error> {
    let s = def
        .switches
        .iter()
        .position(|s| s.name == name)
        .ok_or_else(|| Error::UnknownSwitch(name.to_string()))?;
    let sw = &def.switches[s];
    let len = sw.on.len();
    match sw.address.checked_add(len as u64) {
        Some(end) if end <= image as u64 => Ok((sw.address as usize..sw.address as usize + len, s)),
        _ => Err(Error::OutOfImage {
            name: name.to_string(),
            address: sw.address,
            len,
            image,
        }),
    }
}

pub fn read_switch(def: &Definition, image: &[u8], name: &str) -> Result<SwitchState, Error> {
    let (range, s) = switch_range(def, image.len(), name)?;
    let sw = &def.switches[s];
    let bytes = &image[range];
    Ok(if bytes == sw.on.as_slice() {
        SwitchState::On
    } else if bytes == sw.off.as_slice() {
        SwitchState::Off
    } else {
        SwitchState::Unknown(bytes.to_vec())
    })
}

pub fn write_switch(def: &Definition, image: &mut [u8], name: &str, on: bool) -> Result<(), Error> {
    let (range, s) = switch_range(def, image.len(), name)?;
    let sw = &def.switches[s];
    image[range].copy_from_slice(if on { &sw.on } else { &sw.off });
    Ok(())
}
