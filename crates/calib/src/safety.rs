use std::fmt;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::access::{SwitchState, read_axis, read_switch, read_values, word_from_raw};
use crate::limits::{LimitKind, LimitSet};
use crate::model::{Axis, AxisValues, Definition, Layout, Parameter, Scaling};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    DefinitionRange,
    DataType,
    Physical,
    SoftLimit,
    Monotonic,
    Protection,
    NeighbourJump,
    Checksum,
    Identity,
    Backup,
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Rule::DefinitionRange => "definition range",
            Rule::DataType => "data type",
            Rule::Physical => "physical range",
            Rule::SoftLimit => "soft limit",
            Rule::Monotonic => "monotonic axis",
            Rule::Protection => "protection map",
            Rule::NeighbourJump => "neighbour jump",
            Rule::Checksum => "checksum",
            Rule::Identity => "ECU identity",
            Rule::Backup => "stock backup",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Refuse,
    Confirm,
    Warn,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub parameter: String,
    pub rule: Rule,
    pub severity: Severity,
    pub index: Option<usize>,
    pub message: String,
    pub confirm: Option<String>,
}

impl Finding {
    fn new(
        parameter: &str,
        rule: Rule,
        severity: Severity,
        index: Option<usize>,
        message: String,
    ) -> Finding {
        let confirm = match (severity, rule) {
            (Severity::Confirm, Rule::Protection) => Some(format!("disable {parameter}")),
            (Severity::Confirm, _) => Some(format!("allow {parameter}")),
            _ => None,
        };
        Finding {
            parameter: parameter.to_string(),
            rule,
            severity,
            index,
            message,
            confirm,
        }
    }

    pub fn to_error(&self) -> Error {
        let mut detail = self.message.clone();
        if let Some(phrase) = &self.confirm {
            detail.push_str(&format!("; type {phrase:?} to confirm"));
        }
        Error::refused(&self.parameter, self.rule, detail)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellDelta {
    pub index: usize,
    pub stock: f64,
    pub new: f64,
    pub delta: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapChange {
    pub parameter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    pub cells: Vec<CellDelta>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Review {
    pub findings: Vec<Finding>,
    pub changes: Vec<MapChange>,
}

impl Review {
    pub fn refusals(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Refuse)
    }

    pub fn needed_confirmations(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for phrase in self.findings.iter().filter_map(|f| f.confirm.clone()) {
            if !out.contains(&phrase) {
                out.push(phrase);
            }
        }
        out
    }

    pub fn check(&self, confirmations: &[String]) -> Result<(), Error> {
        if let Some(f) = self.refusals().next() {
            return Err(f.to_error());
        }
        let typed = |phrase: &str| confirmations.iter().any(|c| c.trim() == phrase);
        for f in &self.findings {
            if let Some(phrase) = &f.confirm
                && !typed(phrase)
            {
                return Err(f.to_error());
            }
        }
        Ok(())
    }
}

fn cell(index: usize, len: usize) -> String {
    if len > 1 {
        format!("cell {index}")
    } else {
        "the value".to_string()
    }
}

struct Target<'a> {
    name: &'a str,
    units: &'a str,
    layout: &'a Layout,
    scaling: &'a Scaling,
    range: (Option<f64>, Option<f64>),
    kind: Option<&'a LimitKind>,
}

fn hard_limits(
    t: &Target<'_>,
    index: usize,
    len: usize,
    value: f64,
) -> Result<Option<Finding>, Error> {
    let Target {
        name,
        units,
        layout,
        scaling,
        range,
        kind,
    } = *t;
    let at = cell(index, len);
    let refuse = |rule, message| {
        Some(Finding::new(
            name,
            rule,
            Severity::Refuse,
            Some(index),
            message,
        ))
    };
    if !value.is_finite() {
        return Ok(refuse(
            Rule::DataType,
            format!("{at}: {value} is not a finite number"),
        ));
    }
    let (min, max) = range;
    if min.is_some_and(|m| value < m) || max.is_some_and(|m| value > m) {
        return Ok(refuse(
            Rule::DefinitionRange,
            format!(
                "{at}: {} is outside the definition range {}",
                shown(value),
                span(min, max)
            ),
        ));
    }
    let stored = scaling
        .compile()?
        .to_raw(value)
        .and_then(|raw| word_from_raw(raw, 0, layout));
    if stored.is_none() {
        return Ok(refuse(
            Rule::DataType,
            format!("{at}: {value} cannot be stored as {:?}", layout.data_type),
        ));
    }
    if let Some(p) = kind.and_then(|k| k.physical_for(units))
        && (p.min.is_some_and(|m| value < m) || p.max.is_some_and(|m| value > m))
    {
        return Ok(refuse(
            Rule::Physical,
            format!(
                "{at}: {value} {units} is outside what the quantity allows, {}",
                span(p.min, p.max)
            ),
        ));
    }
    Ok(None)
}

fn span(min: Option<f64>, max: Option<f64>) -> String {
    match (min, max) {
        (Some(a), Some(b)) => format!("{a} to {b}"),
        (Some(a), None) => format!("at least {a}"),
        (None, Some(b)) => format!("at most {b}"),
        (None, None) => "any".to_string(),
    }
}

fn soft_range(p: &Parameter, kind: Option<&LimitKind>) -> (Option<f64>, Option<f64>) {
    (
        p.soft_min.or(kind.and_then(|k| k.soft_min)),
        p.soft_max.or(kind.and_then(|k| k.soft_max)),
    )
}

fn changed(a: f64, b: f64) -> bool {
    a.to_bits() != b.to_bits() && !(a.is_nan() && b.is_nan())
}

pub fn check_values(
    def: &Definition,
    limits: &LimitSet,
    name: &str,
    stock: &[f64],
    new: &[f64],
) -> Result<Vec<Finding>, Error> {
    let p = def.parameter(name)?;
    let kind = limits.kind_for(p)?;
    if stock.len() != new.len() {
        return Err(Error::Count {
            name: p.name.clone(),
            expected: stock.len(),
            got: new.len(),
        });
    }
    let mut out = Vec::new();
    let (soft_min, soft_max) = soft_range(p, kind);
    let target = Target {
        name: &p.name,
        units: &p.units,
        layout: &p.layout,
        scaling: &p.scaling,
        range: (p.min, p.max),
        kind,
    };
    for (index, (&old, &value)) in stock.iter().zip(new).enumerate() {
        if !changed(old, value) {
            continue;
        }
        if let Some(f) = hard_limits(&target, index, new.len(), value)? {
            out.push(f);
            continue;
        }
        if soft_min.is_some_and(|m| value < m) || soft_max.is_some_and(|m| value > m) {
            out.push(Finding::new(
                &p.name,
                Rule::SoftLimit,
                Severity::Confirm,
                Some(index),
                format!(
                    "{}: {} is outside the soft limit {}",
                    cell(index, new.len()),
                    shown(value),
                    span(soft_min, soft_max)
                ),
            ));
        }
    }
    if let Some(k) = kind
        && k.protection
        && new.iter().all(|&v| v == 0.0)
        && stock.iter().any(|&v| v != 0.0)
    {
        out.push(Finding::new(
            &p.name,
            Rule::Protection,
            Severity::Confirm,
            None,
            format!(
                "every value of this {} is set to zero, which turns the protection off",
                if k.title.is_empty() {
                    &k.kind
                } else {
                    &k.title
                }
            ),
        ));
    }
    out.extend(jumps(def, p, kind, stock, new)?);
    Ok(out)
}

fn shown(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

fn largest_step(values: &[f64], pairs: &[(usize, usize)]) -> f64 {
    pairs
        .iter()
        .map(|&(a, b)| (values[a] - values[b]).abs())
        .filter(|d| d.is_finite())
        .fold(0.0, f64::max)
}

fn jumps(
    def: &Definition,
    p: &Parameter,
    kind: Option<&LimitKind>,
    stock: &[f64],
    new: &[f64],
) -> Result<Vec<Finding>, Error> {
    let axes = def.axes_of(p)?;
    let len = |i: usize| axes.get(i).map(|a| a.len()).unwrap_or(1);
    let (nx, ny, nz) = (len(0), len(1), len(2));
    let mut out = Vec::new();
    for (stride, extent, label) in [(1, nx, "x"), (nx, ny, "y"), (nx * ny, nz, "z")] {
        if extent < 2 {
            continue;
        }
        let pairs: Vec<(usize, usize)> = (0..new.len())
            .filter(|&i| (i / stride) % extent + 1 < extent)
            .map(|i| (i, i + stride))
            .collect();
        let stock_step = largest_step(stock, &pairs);
        let max_step = kind.and_then(|k| k.max_step);
        for &(a, b) in &pairs {
            if !changed(stock[a], new[a]) && !changed(stock[b], new[b]) {
                continue;
            }
            let step = (new[a] - new[b]).abs();
            let over_kind = max_step.is_some_and(|m| step > m);
            let over_stock = step > stock_step;
            if over_kind || over_stock {
                let reference = match max_step {
                    Some(m) if over_kind => format!("the limit file allows {m}"),
                    _ => format!(
                        "the largest step along {label} in the stock map is {}",
                        shown(stock_step)
                    ),
                };
                out.push(Finding::new(
                    &p.name,
                    Rule::NeighbourJump,
                    Severity::Warn,
                    Some(a),
                    format!(
                        "cells {a} and {b} differ by {} along {label}; {reference}",
                        shown(step)
                    ),
                ));
            }
        }
    }
    Ok(out)
}

pub fn check_axis_values(
    limits: &LimitSet,
    owner: &str,
    axis: &Axis,
    stock: &[f64],
    new: &[f64],
) -> Result<Vec<Finding>, Error> {
    let AxisValues::Stored { layout, .. } = &axis.values else {
        return Ok(Vec::new());
    };
    let name = format!("{owner} axis {}", axis.name);
    let kind = limits.kind_of(&axis.name, None)?;
    let mut out = Vec::new();
    let target = Target {
        name: &name,
        units: &axis.units,
        layout,
        scaling: &axis.scaling,
        range: (axis.min, axis.max),
        kind,
    };
    for (index, (&old, &value)) in stock.iter().zip(new).enumerate() {
        if !changed(old, value) {
            continue;
        }
        if let Some(f) = hard_limits(&target, index, new.len(), value)? {
            out.push(f);
        }
    }
    if stock.iter().zip(new).any(|(&a, &b)| changed(a, b)) {
        let rising = stock.windows(2).all(|w| w[0] <= w[1]);
        let falling = stock.windows(2).all(|w| w[0] >= w[1]);
        let broken = new.windows(2).position(|w| {
            if rising {
                w[0].partial_cmp(&w[1]) != Some(std::cmp::Ordering::Less)
            } else if falling {
                w[0].partial_cmp(&w[1]) != Some(std::cmp::Ordering::Greater)
            } else {
                false
            }
        });
        if let Some(i) = broken {
            let direction = if rising { "rise" } else { "fall" };
            out.push(Finding::new(
                &name,
                Rule::Monotonic,
                Severity::Refuse,
                Some(i + 1),
                format!(
                    "the axis must {direction} strictly, but point {} is {} after {}",
                    i + 1,
                    new[i + 1],
                    new[i]
                ),
            ));
        }
    }
    Ok(out)
}

fn deltas(stock: &[f64], new: &[f64]) -> Vec<CellDelta> {
    stock
        .iter()
        .zip(new)
        .enumerate()
        .filter(|(_, (a, b))| changed(**a, **b))
        .map(|(index, (&stock, &new))| CellDelta {
            index,
            stock,
            new,
            delta: new - stock,
            percent: (stock != 0.0).then(|| (new - stock) / stock.abs() * 100.0),
        })
        .collect()
}

pub fn check_identity(def: &Definition, image: &[u8]) -> Option<Finding> {
    let ident = def.ident.as_ref()?;
    let start = ident.address as usize;
    let want = ident.text.as_bytes();
    let found = image.get(start..start.saturating_add(want.len()));
    if found == Some(want) {
        return None;
    }
    let shown = found
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_else(|| "nothing, the image is too short".into());
    Some(Finding::new(
        if def.title.is_empty() {
            "image"
        } else {
            &def.title
        },
        Rule::Identity,
        Severity::Refuse,
        None,
        format!(
            "the definition is for {:?} at {:#x}, the image holds {shown:?}",
            ident.text, ident.address
        ),
    ))
}

pub fn review(
    def: &Definition,
    limits: &LimitSet,
    stock: &[u8],
    new: &[u8],
) -> Result<Review, Error> {
    let mut r = Review::default();
    for image in [stock, new] {
        if let Some(f) = check_identity(def, image) {
            r.findings.push(f);
            return Ok(r);
        }
    }
    if stock.len() != new.len() {
        r.findings.push(Finding::new(
            "image",
            Rule::Identity,
            Severity::Refuse,
            None,
            format!(
                "the stock image has {} bytes, the edit {}",
                stock.len(),
                new.len()
            ),
        ));
        return Ok(r);
    }
    for p in &def.parameters {
        let (a, b) = (
            read_values(def, stock, &p.name)?,
            read_values(def, new, &p.name)?,
        );
        let cells = deltas(&a, &b);
        if !cells.is_empty() {
            r.findings
                .extend(check_values(def, limits, &p.name, &a, &b)?);
            r.changes.push(MapChange {
                parameter: p.name.clone(),
                axis: None,
                cells,
            });
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for p in &def.parameters {
        for axis in def.axes_of(p)? {
            if !matches!(axis.values, AxisValues::Stored { .. }) || seen.contains(&axis.name) {
                continue;
            }
            seen.push(axis.name.clone());
            let (a, b) = (read_axis(stock, axis)?.values, read_axis(new, axis)?.values);
            let cells = deltas(&a, &b);
            if !cells.is_empty() {
                r.findings
                    .extend(check_axis_values(limits, &p.name, axis, &a, &b)?);
                r.changes.push(MapChange {
                    parameter: p.name.clone(),
                    axis: Some(axis.name.clone()),
                    cells,
                });
            }
        }
    }
    for s in &def.switches {
        let (a, b) = (
            read_switch(def, stock, &s.name)?,
            read_switch(def, new, &s.name)?,
        );
        if a == b {
            continue;
        }
        let kind = limits.kind_of(&s.name, s.limits.as_deref())?;
        if kind.is_some_and(|k| k.protection) && b == SwitchState::Off {
            r.findings.push(Finding::new(
                &s.name,
                Rule::Protection,
                Severity::Confirm,
                None,
                "the switch is turned off, which disables the protection".into(),
            ));
        }
    }
    Ok(r)
}
