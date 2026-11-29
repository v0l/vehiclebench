use crate::Error;
use crate::access::{SwitchState, read_axis, read_switch, read_values};
use crate::model::{AxisRef, Definition};

#[derive(Debug, Clone, PartialEq)]
pub struct CellChange {
    pub index: usize,
    pub old: f64,
    pub new: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AxisChange {
    pub axis: String,
    pub cells: Vec<CellChange>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParameterDiff {
    pub name: String,
    pub cells: Vec<CellChange>,
    pub axes: Vec<AxisChange>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SwitchChange {
    pub name: String,
    pub old: SwitchState,
    pub new: SwitchState,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Diff {
    pub parameters: Vec<ParameterDiff>,
    pub switches: Vec<SwitchChange>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.parameters.is_empty() && self.switches.is_empty()
    }
}

fn changed(old: &[f64], new: &[f64]) -> Vec<CellChange> {
    old.iter()
        .zip(new)
        .enumerate()
        .filter(|(_, (a, b))| a.to_bits() != b.to_bits() && !(a.is_nan() && b.is_nan()))
        .map(|(index, (&old, &new))| CellChange { index, old, new })
        .collect()
}

pub fn diff(def: &Definition, old: &[u8], new: &[u8]) -> Result<Diff, Error> {
    let mut params = Vec::new();
    for p in &def.parameters {
        let cells = changed(
            &read_values(def, old, &p.name)?,
            &read_values(def, new, &p.name)?,
        );
        let mut axes = Vec::new();
        for axis in &p.axes {
            let a = def.axis(axis)?;
            let label = match axis {
                AxisRef::Shared(name) => name.clone(),
                AxisRef::Own(own) => own.name.clone(),
            };
            let cells = changed(&read_axis(old, a)?.values, &read_axis(new, a)?.values);
            if !cells.is_empty() {
                axes.push(AxisChange { axis: label, cells });
            }
        }
        if !cells.is_empty() || !axes.is_empty() {
            params.push(ParameterDiff {
                name: p.name.clone(),
                cells,
                axes,
            });
        }
    }
    let mut switches = Vec::new();
    for s in &def.switches {
        let (a, b) = (
            read_switch(def, old, &s.name)?,
            read_switch(def, new, &s.name)?,
        );
        if a != b {
            switches.push(SwitchChange {
                name: s.name.clone(),
                old: a,
                new: b,
            });
        }
    }
    Ok(Diff {
        parameters: params,
        switches,
    })
}
