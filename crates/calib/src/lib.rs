mod access;
mod diff;
mod formula;
mod model;
pub mod romraider;
pub mod xdf;
mod xml;

pub use access::{
    AxisData, Cell, SwitchState, Table, read, read_axis, read_switch, read_values, write,
    write_axis, write_switch,
};
pub use diff::{AxisChange, CellChange, Diff, ParameterDiff, SwitchChange, diff};
pub use formula::Expr;
pub use model::{
    Axis, AxisRef, AxisValues, Compiled, DataType, Definition, Endian, Ident, Kind, Layout, Order,
    Parameter, Scaling, Switch,
};
pub use xml::{Import, Skipped};

pub fn import(bytes: &[u8]) -> Result<Import, Error> {
    let text = xml::decode(bytes);
    let start = text.trim_start();
    if !start.starts_with('<') {
        return Ok(Import {
            definition: Definition::from_toml(&text)?,
            skipped: Vec::new(),
        });
    }
    let doc = xml::parse(&text)?;
    match doc.root_element().tag_name().name() {
        "XDFFORMAT" => xdf::import(bytes),
        "rom" | "roms" => romraider::import(&[bytes], None),
        other => Err(Error::Unsupported {
            format: "definition",
            what: format!("XML root element {other:?}"),
        }),
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("formula: {0}")]
    Formula(String),
    #[error("definition: {0}")]
    Invalid(String),
    #[error("toml: {0}")]
    Toml(String),
    #[error("xml: {0}")]
    Xml(String),
    #[error("unsupported in {format}: {what}")]
    Unsupported { format: &'static str, what: String },
    #[error("no parameter named {0:?}")]
    UnknownParameter(String),
    #[error("no axis named {0:?}")]
    UnknownAxis(String),
    #[error("no switch named {0:?}")]
    UnknownSwitch(String),
    #[error("{name}: {len} bytes at {address:#x} lie outside the image of {image} bytes")]
    OutOfImage {
        name: String,
        address: u64,
        len: usize,
        image: usize,
    },
    #[error("{name}: expected {expected} values, got {got}")]
    Count {
        name: String,
        expected: usize,
        got: usize,
    },
    #[error("{name}[{index}]: {value} is outside the allowed range {min} to {max}")]
    OutOfRange {
        name: String,
        index: usize,
        value: f64,
        min: f64,
        max: f64,
    },
    #[error("{name}[{index}]: {value} cannot be stored as {data_type:?}")]
    NotStorable {
        name: String,
        index: usize,
        value: f64,
        data_type: DataType,
    },
    #[error("{name}: the axis holds labels, not values")]
    LabelAxis { name: String },
}
