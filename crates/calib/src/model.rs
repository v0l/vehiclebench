use serde::{Deserialize, Serialize};

use crate::Error;
use crate::formula::Expr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DataType {
    U8,
    U16,
    U32,
    I8,
    I16,
    I32,
    F32,
}

impl DataType {
    pub fn size(self) -> usize {
        match self {
            DataType::U8 | DataType::I8 => 1,
            DataType::U16 | DataType::I16 => 2,
            DataType::U32 | DataType::I32 | DataType::F32 => 4,
        }
    }

    pub fn from_bits(bits: u32, signed: bool, float: bool) -> Option<DataType> {
        Some(match (bits, signed, float) {
            (32, _, true) => DataType::F32,
            (8, false, false) => DataType::U8,
            (16, false, false) => DataType::U16,
            (32, false, false) => DataType::U32,
            (8, true, false) => DataType::I8,
            (16, true, false) => DataType::I16,
            (32, true, false) => DataType::I32,
            _ => return None,
        })
    }

    pub fn raw_range(self) -> (f64, f64) {
        match self {
            DataType::U8 => (0.0, u8::MAX as f64),
            DataType::U16 => (0.0, u16::MAX as f64),
            DataType::U32 => (0.0, u32::MAX as f64),
            DataType::I8 => (i8::MIN as f64, i8::MAX as f64),
            DataType::I16 => (i16::MIN as f64, i16::MAX as f64),
            DataType::I32 => (i32::MIN as f64, i32::MAX as f64),
            DataType::F32 => (f32::MIN as f64, f32::MAX as f64),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Endian {
    Big,
    Little,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Row,
    Column,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub address: u64,
    pub data_type: DataType,
    pub endian: Endian,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stride: Option<u32>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub order: Order,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<u32>,
}

impl Layout {
    pub fn new(address: u64, data_type: DataType, endian: Endian) -> Layout {
        Layout {
            address,
            data_type,
            endian,
            stride: None,
            order: Order::Row,
            mask: None,
        }
    }

    pub fn step(&self) -> u64 {
        self.stride
            .map(u64::from)
            .unwrap_or(self.data_type.size() as u64)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scaling {
    Formula {
        to_real: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_raw: Option<String>,
    },
    Linear {
        #[serde(default = "one")]
        factor: f64,
        #[serde(default)]
        offset: f64,
    },
}

impl Default for Scaling {
    fn default() -> Self {
        Scaling::Linear {
            factor: 1.0,
            offset: 0.0,
        }
    }
}

impl Scaling {
    pub fn formula(to_real: &str, to_raw: Option<&str>) -> Scaling {
        if to_raw.is_none() && to_real.trim().eq_ignore_ascii_case("x") {
            return Scaling::default();
        }
        Scaling::Formula {
            to_real: to_real.trim().to_string(),
            to_raw: to_raw.map(|t| t.trim().to_string()),
        }
    }

    pub fn compile(&self) -> Result<Compiled, Error> {
        match self {
            Scaling::Linear { factor, offset } => {
                if *factor == 0.0 || !factor.is_finite() || !offset.is_finite() {
                    return Err(Error::Formula(format!(
                        "linear scaling needs a finite non zero factor, got {factor}"
                    )));
                }
                Ok(Compiled::Linear(*factor, *offset))
            }
            Scaling::Formula { to_real, to_raw } => {
                let real = Expr::parse(to_real)?;
                let raw = match to_raw {
                    Some(text) => Some(Expr::parse(text)?),
                    None => None,
                };
                if raw.is_none() && !real.invertible() {
                    return Err(Error::Formula(format!(
                        "{to_real:?} has no to_raw formula and cannot be inverted"
                    )));
                }
                Ok(Compiled::Formula { real, raw })
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum Compiled {
    Linear(f64, f64),
    Formula { real: Expr, raw: Option<Expr> },
}

impl Compiled {
    pub fn to_real(&self, raw: f64) -> f64 {
        match self {
            Compiled::Linear(factor, offset) => raw * factor + offset,
            Compiled::Formula { real, .. } => real.eval(raw),
        }
    }

    pub fn to_raw(&self, real: f64) -> Option<f64> {
        match self {
            Compiled::Linear(factor, offset) => Some((real - offset) / factor),
            Compiled::Formula {
                raw: Some(expr), ..
            } => Some(expr.eval(real)),
            Compiled::Formula {
                real: expr,
                raw: None,
            } => expr.invert(real),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AxisValues {
    Fixed { values: Vec<f64> },
    Labels { labels: Vec<String> },
    Stored { layout: Layout, count: usize },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Axis {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub units: String,
    #[serde(flatten)]
    pub values: AxisValues,
    #[serde(default, skip_serializing_if = "is_default")]
    pub scaling: Scaling,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

impl Axis {
    pub fn len(&self) -> usize {
        match &self.values {
            AxisValues::Fixed { values } => values.len(),
            AxisValues::Labels { labels } => labels.len(),
            AxisValues::Stored { count, .. } => *count,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AxisRef {
    Shared(String),
    Own(Axis),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Scalar,
    Curve,
    Map,
    Map3d,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub units: String,
    pub layout: Layout,
    #[serde(default, skip_serializing_if = "is_default")]
    pub scaling: Scaling,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<AxisRef>,
}

impl Parameter {
    pub fn kind(&self) -> Kind {
        match self.axes.len() {
            0 => Kind::Scalar,
            1 => Kind::Curve,
            2 => Kind::Map,
            _ => Kind::Map3d,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Switch {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    pub address: u64,
    pub on: Vec<u8>,
    pub off: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checksum {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub family: String,
    #[serde(default)]
    pub start: u64,
    #[serde(default)]
    pub end: u64,
    #[serde(default)]
    pub address: u64,
    #[serde(default = "big")]
    pub endian: Endian,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complement: Option<u64>,
    #[serde(default = "four")]
    pub width: u8,
}

impl Checksum {
    pub fn label(&self, index: usize) -> String {
        if self.name.is_empty() {
            format!("checksum {}", index + 1)
        } else {
            self.name.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ident {
    pub address: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Definition {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ident: Option<Ident>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<Axis>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub switches: Vec<Switch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checksums: Vec<Checksum>,
}

impl Definition {
    pub fn from_toml(text: &str) -> Result<Definition, Error> {
        let def: Definition = toml::from_str(text).map_err(|e| Error::Toml(e.to_string()))?;
        def.validate()?;
        Ok(def)
    }

    pub fn to_toml(&self) -> Result<String, Error> {
        toml::to_string(self).map_err(|e| Error::Toml(e.to_string()))
    }

    pub fn parameter(&self, name: &str) -> Result<&Parameter, Error> {
        self.parameters
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| Error::UnknownParameter(name.to_string()))
    }

    pub fn shared_axis(&self, name: &str) -> Result<&Axis, Error> {
        self.axes
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| Error::UnknownAxis(name.to_string()))
    }

    pub fn axis<'a>(&'a self, axis: &'a AxisRef) -> Result<&'a Axis, Error> {
        match axis {
            AxisRef::Shared(name) => self.shared_axis(name),
            AxisRef::Own(axis) => Ok(axis),
        }
    }

    pub fn axes_of<'a>(&'a self, parameter: &'a Parameter) -> Result<Vec<&'a Axis>, Error> {
        parameter.axes.iter().map(|a| self.axis(a)).collect()
    }

    pub fn categories(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let names = self
            .parameters
            .iter()
            .flat_map(|p| p.categories.iter())
            .chain(self.switches.iter().flat_map(|s| s.categories.iter()));
        for name in names {
            if !out.contains(&name.as_str()) {
                out.push(name);
            }
        }
        out
    }

    pub fn validate(&self) -> Result<(), Error> {
        let mut seen: Vec<&str> = Vec::new();
        for axis in &self.axes {
            if seen.contains(&axis.name.as_str()) {
                return Err(Error::Invalid(format!(
                    "axis {:?} is defined twice",
                    axis.name
                )));
            }
            seen.push(&axis.name);
            check_axis(axis)?;
        }
        let mut seen: Vec<&str> = Vec::new();
        for p in &self.parameters {
            if seen.contains(&p.name.as_str()) {
                return Err(Error::Invalid(format!(
                    "parameter {:?} is defined twice",
                    p.name
                )));
            }
            seen.push(&p.name);
            if p.axes.len() > 3 {
                return Err(Error::Invalid(format!(
                    "parameter {:?} has {} axes, at most 3 are allowed",
                    p.name,
                    p.axes.len()
                )));
            }
            p.scaling.compile()?;
            check_mask(&p.name, &p.layout)?;
            if p.layout.mask.is_some() && !p.axes.is_empty() {
                return Err(Error::Invalid(format!(
                    "parameter {:?}: a bit mask is only allowed on a scalar",
                    p.name
                )));
            }
            if let (Some(min), Some(max)) = (p.min, p.max)
                && min > max
            {
                return Err(Error::Invalid(format!(
                    "parameter {:?}: min {min} is above max {max}",
                    p.name
                )));
            }
            if let (Some(min), Some(max)) = (p.soft_min, p.soft_max)
                && min > max
            {
                return Err(Error::Invalid(format!(
                    "parameter {:?}: soft_min {min} is above soft_max {max}",
                    p.name
                )));
            }
            for axis in &p.axes {
                if let AxisRef::Own(own) = axis {
                    check_axis(own)?;
                }
                let axis = self.axis(axis)?;
                if axis.is_empty() {
                    return Err(Error::Invalid(format!(
                        "parameter {:?}: axis {:?} has no points",
                        p.name, axis.name
                    )));
                }
            }
        }
        for s in &self.switches {
            if s.on.len() != s.off.len() || s.on.is_empty() {
                return Err(Error::Invalid(format!(
                    "switch {:?}: on and off data must have the same non zero length",
                    s.name
                )));
            }
        }
        for (i, c) in self.checksums.iter().enumerate() {
            crate::checksum::check_block(c, &c.label(i))?;
        }
        Ok(())
    }
}

fn big() -> Endian {
    Endian::Big
}

fn four() -> u8 {
    4
}

fn check_axis(axis: &Axis) -> Result<(), Error> {
    axis.scaling.compile()?;
    if let AxisValues::Stored { layout, .. } = &axis.values {
        check_mask(&axis.name, layout)?;
        if layout.mask.is_some() {
            return Err(Error::Invalid(format!(
                "axis {:?}: a bit mask is not allowed on an axis",
                axis.name
            )));
        }
    }
    Ok(())
}

fn check_mask(name: &str, layout: &Layout) -> Result<(), Error> {
    if let Some(mask) = layout.mask {
        let bits = layout.data_type.size() * 8;
        let fits = bits >= 32 || u64::from(mask) < (1u64 << bits);
        if mask == 0 || !fits || layout.data_type == DataType::F32 {
            return Err(Error::Invalid(format!(
                "{name:?}: mask {mask:#x} does not fit an integer of {bits} bits"
            )));
        }
    }
    Ok(())
}

fn one() -> f64 {
    1.0
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
