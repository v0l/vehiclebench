use std::path::{Path, PathBuf};
use std::time::SystemTime;

use calib::{
    BackupStore, Definition, EcuIdentity, Finding, Kind, LimitSet, Review, Scaling, Severity,
    Skipped, SwitchState, Table, TuneRecord, check_identity, check_values, checksum, read,
    read_switch, read_values, review, save_tune, write, write_axis, write_switch,
};

pub const PRACTICE: &str = include_str!("../../../data/tuning/practice.toml");
pub const PRACTICE_IMAGE: &str = "practice.bin";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Set,
    Add,
    Multiply,
    Interpolate,
    Smooth,
}

impl OpKind {
    pub const ALL: [OpKind; 5] = [
        OpKind::Set,
        OpKind::Add,
        OpKind::Multiply,
        OpKind::Interpolate,
        OpKind::Smooth,
    ];

    pub fn name(self) -> &'static str {
        match self {
            OpKind::Set => "set",
            OpKind::Add => "add",
            OpKind::Multiply => "multiply",
            OpKind::Interpolate => "interpolate",
            OpKind::Smooth => "smooth",
        }
    }

    pub fn needs_amount(self) -> bool {
        matches!(self, OpKind::Set | OpKind::Add | OpKind::Multiply)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Set(f64),
    Add(f64),
    Multiply(f64),
    Interpolate,
    Smooth,
}

pub fn number(text: &str) -> Option<f64> {
    let t = text.trim().replace(',', ".");
    let t = t.strip_prefix('+').unwrap_or(&t);
    let v: f64 = t.parse().ok()?;
    v.is_finite().then_some(v)
}

impl Op {
    pub fn parse(kind: OpKind, amount: &str) -> Result<Op, String> {
        let wanted = || {
            number(amount).ok_or_else(|| {
                if amount.trim().is_empty() {
                    format!("type a number to {}", kind.name())
                } else {
                    format!("{:?} is not a number", amount.trim())
                }
            })
        };
        Ok(match kind {
            OpKind::Set => Op::Set(wanted()?),
            OpKind::Add => Op::Add(wanted()?),
            OpKind::Multiply => Op::Multiply(wanted()?),
            OpKind::Interpolate => Op::Interpolate,
            OpKind::Smooth => Op::Smooth,
        })
    }

    pub fn words(self) -> String {
        match self {
            Op::Set(v) => format!("set to {v}"),
            Op::Add(v) => format!("add {v}"),
            Op::Multiply(v) => format!("multiply by {v}"),
            Op::Interpolate => "interpolate".into(),
            Op::Smooth => "smooth".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub x0: usize,
    pub x1: usize,
    pub y0: usize,
    pub y1: usize,
    pub z: usize,
}

impl Default for Selection {
    fn default() -> Self {
        Selection::cell(0, 0, 0)
    }
}

impl Selection {
    pub fn cell(x: usize, y: usize, z: usize) -> Selection {
        Selection {
            x0: x,
            x1: x,
            y0: y,
            y1: y,
            z,
        }
    }

    pub fn span(a: (usize, usize), b: (usize, usize), z: usize) -> Selection {
        Selection {
            x0: a.0.min(b.0),
            x1: a.0.max(b.0),
            y0: a.1.min(b.1),
            y1: a.1.max(b.1),
            z,
        }
    }

    pub fn row(y: usize, nx: usize, z: usize) -> Selection {
        Selection::span((0, y), (nx.saturating_sub(1), y), z)
    }

    pub fn column(x: usize, ny: usize, z: usize) -> Selection {
        Selection::span((x, 0), (x, ny.saturating_sub(1)), z)
    }

    pub fn all(dims: [usize; 3], z: usize) -> Selection {
        Selection::span(
            (0, 0),
            (dims[0].saturating_sub(1), dims[1].saturating_sub(1)),
            z,
        )
    }

    pub fn clamp(self, dims: [usize; 3]) -> Selection {
        let [nx, ny, nz] = dims.map(|d| d.max(1));
        Selection {
            x0: self.x0.min(nx - 1),
            x1: self.x1.min(nx - 1),
            y0: self.y0.min(ny - 1),
            y1: self.y1.min(ny - 1),
            z: self.z.min(nz - 1),
        }
    }

    pub fn contains(&self, x: usize, y: usize) -> bool {
        (self.x0..=self.x1).contains(&x) && (self.y0..=self.y1).contains(&y)
    }

    pub fn count(&self) -> usize {
        (self.x1 - self.x0 + 1) * (self.y1 - self.y0 + 1)
    }

    pub fn indices(&self, dims: [usize; 3]) -> Vec<usize> {
        let [nx, ny, _] = dims;
        let mut out = Vec::with_capacity(self.count());
        for y in self.y0..=self.y1 {
            for x in self.x0..=self.x1 {
                out.push((self.z * ny + y) * nx + x);
            }
        }
        out
    }
}

pub fn index_of(dims: [usize; 3], x: usize, y: usize, z: usize) -> usize {
    (z * dims[1] + y) * dims[0] + x
}

pub fn place(dims: [usize; 3], index: usize) -> (usize, usize, usize) {
    let [nx, ny, _] = dims;
    let page = nx * ny;
    (index % nx, index % page / nx, index / page)
}

pub fn apply_op(values: &[f64], dims: [usize; 3], sel: &Selection, op: Op) -> Vec<f64> {
    let sel = sel.clamp(dims);
    let mut out = values.to_vec();
    let at = |x: usize, y: usize| values[index_of(dims, x, y, sel.z)];
    let t = |v: usize, lo: usize, hi: usize| {
        if hi == lo {
            0.0
        } else {
            (v - lo) as f64 / (hi - lo) as f64
        }
    };
    for y in sel.y0..=sel.y1 {
        for x in sel.x0..=sel.x1 {
            let i = index_of(dims, x, y, sel.z);
            out[i] = match op {
                Op::Set(v) => v,
                Op::Add(v) => values[i] + v,
                Op::Multiply(v) => values[i] * v,
                Op::Interpolate => {
                    let (tx, ty) = (t(x, sel.x0, sel.x1), t(y, sel.y0, sel.y1));
                    let top = at(sel.x0, sel.y0) + (at(sel.x1, sel.y0) - at(sel.x0, sel.y0)) * tx;
                    let bottom =
                        at(sel.x0, sel.y1) + (at(sel.x1, sel.y1) - at(sel.x0, sel.y1)) * tx;
                    top + (bottom - top) * ty
                }
                Op::Smooth => {
                    let (mut sum, mut n) = (0.0, 0.0);
                    for ny in y.saturating_sub(1)..=(y + 1).min(dims[1] - 1) {
                        for nx in x.saturating_sub(1)..=(x + 1).min(dims[0] - 1) {
                            sum += at(nx, ny);
                            n += 1.0;
                        }
                    }
                    sum / n
                }
            };
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Parameter(String),
    Switch(String),
}

impl Item {
    pub fn name(&self) -> &str {
        match self {
            Item::Parameter(n) | Item::Switch(n) => n,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub values: Vec<f64>,
    pub changed: Vec<usize>,
    pub findings: Vec<Finding>,
}

impl Preview {
    pub fn refusal(&self) -> Option<&Finding> {
        self.findings
            .iter()
            .find(|f| f.severity == Severity::Refuse)
    }

    pub fn needs_confirm(&self) -> Vec<&Finding> {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Confirm)
            .filter(|f| f.index.is_none_or(|i| self.changed.contains(&i)))
            .collect()
    }
}

struct Patch {
    what: String,
    bytes: Vec<(usize, u8, u8)>,
}

fn patch(what: String, old: &[u8], new: &[u8]) -> Patch {
    Patch {
        what,
        bytes: old
            .iter()
            .zip(new)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, (&a, &b))| (i, a, b))
            .collect(),
    }
}

#[derive(Clone, Debug)]
pub struct SavedTune {
    pub image: PathBuf,
    pub record: PathBuf,
    pub tune: TuneRecord,
    pub checksums: usize,
}

pub struct Session {
    pub def: Definition,
    pub limits: LimitSet,
    pub definition_name: String,
    pub image_name: String,
    pub skipped: Vec<Skipped>,
    pub stock: Vec<u8>,
    pub image: Vec<u8>,
    undo: Vec<Patch>,
    redo: Vec<Patch>,
}

fn text(e: calib::Error) -> String {
    e.to_string()
}

pub fn decimals(scaling: &Scaling) -> usize {
    match scaling {
        Scaling::Linear { factor, offset } => {
            let step = factor.abs().min(if *offset == 0.0 {
                f64::INFINITY
            } else {
                offset.abs()
            });
            (0..4)
                .find(|&d| {
                    let scaled = step * 10f64.powi(d as i32);
                    (scaled - scaled.round()).abs() < 1e-6
                })
                .unwrap_or(3)
        }
        Scaling::Formula { .. } => 2,
    }
}

impl Session {
    pub fn open(
        definition: &[u8],
        definition_name: &str,
        image: Vec<u8>,
        image_name: &str,
        limits: LimitSet,
    ) -> Result<Session, String> {
        let import = calib::import(definition).map_err(|e| format!("the definition: {e}"))?;
        Session::from_parts(
            import.definition,
            import.skipped,
            definition_name,
            image,
            image_name,
            limits,
        )
    }

    fn from_parts(
        def: Definition,
        skipped: Vec<Skipped>,
        definition_name: &str,
        image: Vec<u8>,
        image_name: &str,
        limits: LimitSet,
    ) -> Result<Session, String> {
        if let Some(f) = check_identity(&def, &image) {
            return Err(format!(
                "this image does not fit the definition: {}",
                f.message
            ));
        }
        for p in &def.parameters {
            read_values(&def, &image, &p.name).map_err(text)?;
            limits.kind_for(p).map_err(text)?;
        }
        for s in &def.switches {
            read_switch(&def, &image, &s.name).map_err(text)?;
        }
        Ok(Session {
            def,
            limits,
            definition_name: definition_name.to_string(),
            image_name: image_name.to_string(),
            skipped,
            stock: image.clone(),
            image,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    pub fn practice() -> Session {
        let def = Definition::from_toml(PRACTICE).expect("the practice definition parses");
        let image = practice_image(&def);
        Session::from_parts(
            def,
            Vec::new(),
            "practice ECU",
            image,
            PRACTICE_IMAGE,
            LimitSet::builtin(),
        )
        .expect("the practice image fits its definition")
    }

    pub fn items(&self) -> Vec<(String, Vec<Item>)> {
        let mut out: Vec<(String, Vec<Item>)> = self
            .def
            .categories()
            .into_iter()
            .map(|c| (c.to_string(), Vec::new()))
            .collect();
        let mut other = Vec::new();
        let mut put = |categories: &[String], item: Item| {
            if categories.is_empty() {
                other.push(item.clone());
            }
            for c in categories {
                if let Some((_, list)) = out.iter_mut().find(|(name, _)| name == c) {
                    list.push(item.clone());
                }
            }
        };
        for p in &self.def.parameters {
            put(&p.categories, Item::Parameter(p.name.clone()));
        }
        for s in &self.def.switches {
            put(&s.categories, Item::Switch(s.name.clone()));
        }
        if !other.is_empty() {
            out.push(("other".into(), other));
        }
        out
    }

    pub fn first(&self) -> Option<Item> {
        self.items()
            .into_iter()
            .flat_map(|(_, list)| list)
            .find(|i| matches!(i, Item::Parameter(_)))
    }

    pub fn kind(&self, item: &Item) -> Option<Kind> {
        match item {
            Item::Parameter(n) => self.def.parameter(n).ok().map(|p| p.kind()),
            Item::Switch(_) => None,
        }
    }

    pub fn table(&self, name: &str) -> Result<Table, String> {
        read(&self.def, &self.image, name).map_err(text)
    }

    pub fn stock_values(&self, name: &str) -> Result<Vec<f64>, String> {
        read_values(&self.def, &self.stock, name).map_err(text)
    }

    pub fn values(&self, name: &str) -> Result<Vec<f64>, String> {
        read_values(&self.def, &self.image, name).map_err(text)
    }

    pub fn switch(&self, name: &str) -> (SwitchState, SwitchState) {
        let get = |image: &[u8]| {
            read_switch(&self.def, image, name).unwrap_or(SwitchState::Unknown(Vec::new()))
        };
        (get(&self.stock), get(&self.image))
    }

    pub fn changed(&self, item: &Item) -> bool {
        match item {
            Item::Parameter(n) => self.values(n).ok() != self.stock_values(n).ok(),
            Item::Switch(n) => {
                let (a, b) = self.switch(n);
                a != b
            }
        }
    }

    pub fn dims(&self, name: &str) -> [usize; 3] {
        let len = |i: usize, axes: &[&calib::Axis]| axes.get(i).map(|a| a.len()).unwrap_or(1);
        match self.def.parameter(name).and_then(|p| self.def.axes_of(p)) {
            Ok(axes) => [len(0, &axes), len(1, &axes), len(2, &axes)],
            Err(_) => [1, 1, 1],
        }
    }

    pub fn findings(&self, name: &str) -> Vec<Finding> {
        match (self.stock_values(name), self.values(name)) {
            (Ok(a), Ok(b)) => {
                check_values(&self.def, &self.limits, name, &a, &b).unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    pub fn preview(&self, name: &str, sel: &Selection, op: Op) -> Result<Preview, String> {
        let dims = self.dims(name);
        let current = self.values(name)?;
        let stock = self.stock_values(name)?;
        let values = apply_op(&current, dims, sel, op);
        let changed: Vec<usize> = sel
            .clamp(dims)
            .indices(dims)
            .into_iter()
            .filter(|&i| values[i].to_bits() != current[i].to_bits())
            .collect();
        let findings =
            check_values(&self.def, &self.limits, name, &stock, &values).map_err(text)?;
        Ok(Preview {
            values,
            changed,
            findings,
        })
    }

    pub fn apply(&mut self, name: &str, sel: &Selection, op: Op) -> Result<Preview, String> {
        let preview = self.preview(name, sel, op)?;
        if let Some(f) = preview.refusal() {
            return Err(f.message.clone());
        }
        if preview.changed.is_empty() {
            return Ok(preview);
        }
        let mut next = self.image.clone();
        write(&self.def, &mut next, name, &preview.values).map_err(text)?;
        self.commit(format!("{name}: {}", op.words()), next);
        Ok(preview)
    }

    pub fn set_switch(&mut self, name: &str, on: bool) -> Result<(), String> {
        let mut next = self.image.clone();
        write_switch(&self.def, &mut next, name, on).map_err(text)?;
        self.commit(format!("{name}: {}", if on { "on" } else { "off" }), next);
        Ok(())
    }

    fn commit(&mut self, what: String, next: Vec<u8>) {
        let p = patch(what, &self.image, &next);
        if p.bytes.is_empty() {
            return;
        }
        self.image = next;
        self.undo.push(p);
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Option<String> {
        let p = self.undo.pop()?;
        for &(i, old, _) in &p.bytes {
            self.image[i] = old;
        }
        let what = p.what.clone();
        self.redo.push(p);
        Some(what)
    }

    pub fn redo(&mut self) -> Option<String> {
        let p = self.redo.pop()?;
        for &(i, _, new) in &p.bytes {
            self.image[i] = new;
        }
        let what = p.what.clone();
        self.undo.push(p);
        Some(what)
    }

    pub fn review(&self) -> Result<Review, String> {
        review(&self.def, &self.limits, &self.stock, &self.image).map_err(text)
    }

    pub fn save(
        &mut self,
        dir: &Path,
        identity: &EcuIdentity,
        confirmations: &[String],
    ) -> Result<SavedTune, String> {
        let store = BackupStore::new(dir.join("backups"));
        let backup = store.save(identity, &self.stock).map_err(text)?;
        let mut new = self.image.clone();
        let tune = save_tune(
            &self.def,
            &self.limits,
            &backup,
            &self.stock,
            &mut new,
            confirmations,
        )
        .map_err(text)?;
        let checksums = self.def.checksums.len();
        if checksums > 0 {
            checksum::verify(&self.def, &new).map_err(text)?;
        }
        let folder = dir.join("tunes");
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let stem = format!(
            "{}-{}",
            file_stem(&self.image_name),
            crate::export::file_stamp(SystemTime::now())
        );
        let (image, record) = free_names(&folder, &stem);
        std::fs::write(&image, &new).map_err(|e| format!("{}: {e}", image.display()))?;
        let meta = tune.to_toml().map_err(text)?;
        std::fs::write(&record, meta).map_err(|e| format!("{}: {e}", record.display()))?;
        self.image = new;
        Ok(SavedTune {
            image,
            record,
            tune,
            checksums,
        })
    }
}

fn file_stem(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let clean: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if clean.is_empty() {
        "tune".into()
    } else {
        clean
    }
}

fn free_names(folder: &Path, stem: &str) -> (PathBuf, PathBuf) {
    let names = |s: &str| {
        (
            folder.join(format!("{s}.bin")),
            folder.join(format!("{s}.tune.toml")),
        )
    };
    let mut n = 1;
    let mut pair = names(stem);
    while pair.0.exists() || pair.1.exists() {
        n += 1;
        pair = names(&format!("{stem}-{n}"));
    }
    pair
}

fn grid(nx: usize, ny: usize, f: impl Fn(usize, usize) -> f64) -> Vec<f64> {
    (0..ny)
        .flat_map(|y| (0..nx).map(move |x| (x, y)))
        .map(|(x, y)| f(x, y))
        .collect()
}

fn snap(v: f64, step: f64) -> f64 {
    (v / step).round() * step
}

pub fn practice_image(def: &Definition) -> Vec<u8> {
    let mut image = vec![0xFFu8; 0x400];
    image[..8].copy_from_slice(b"PRACTICE");
    let rpm = [
        800.0, 1500.0, 2000.0, 3000.0, 4000.0, 5000.0, 6000.0, 7000.0,
    ];
    let load = [20.0, 40.0, 60.0, 80.0, 100.0, 120.0];
    write_axis(&mut image, def.shared_axis("rpm").expect("rpm"), &rpm).expect("rpm axis");
    let mut put = |name: &str, values: Vec<f64>| {
        write(def, &mut image, name, &values).unwrap_or_else(|e| panic!("{name}: {e}"));
    };
    put("Rev limit", vec![6800.0]);
    put("Idle target", vec![800.0]);
    put("Overtemp threshold", vec![110.0]);
    put(
        "Injector dead time",
        vec![1.6, 1.3, 1.1, 0.95, 0.85, 0.78, 0.72, 0.68],
    );
    put(
        "Warm up enrichment",
        vec![60.0, 50.0, 40.0, 30.0, 20.0, 10.0, 4.0, 0.0],
    );
    put(
        "Fuel map",
        grid(8, 6, |x, y| {
            snap(0.8 + 0.09 * load[y] * (0.9 + 0.1 * rpm[x] / 7000.0), 0.01)
        }),
    );
    put(
        "Ignition map",
        grid(8, 6, |x, y| {
            snap(
                (14.0 + rpm[x] / 1000.0 * 3.2 - load[y] * 0.12).clamp(4.0, 38.0),
                0.5,
            )
        }),
    );
    put(
        "Knock retard map",
        grid(8, 6, |x, y| {
            snap(
                ((load[y] - 60.0) / 20.0 * 0.75 + x as f64 * 0.25).max(0.0),
                0.25,
            )
        }),
    );
    let boost: Vec<f64> = (0..2)
        .flat_map(|mode| {
            grid(8, 4, move |x, gear| {
                let spool = (rpm[x] - 800.0).clamp(0.0, 3200.0) / 3200.0;
                (100.0 + spool * 70.0 * (0.7 + 0.1 * gear as f64) + mode as f64 * 15.0).round()
            })
        })
        .collect();
    put("Boost target", boost);
    put(
        "Wastegate duty",
        vec![20.0, 28.0, 36.0, 48.0, 60.0, 66.0, 70.0, 70.0],
    );
    write_switch(def, &mut image, "Lambda protection", true).expect("switch");
    checksum::fix(def, &mut image).expect("practice checksums");
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fuel() -> (Session, [usize; 3]) {
        let s = Session::practice();
        let dims = s.dims("Fuel map");
        (s, dims)
    }

    #[test]
    fn the_practice_image_verifies_and_reads_back() {
        let s = Session::practice();
        checksum::verify(&s.def, &s.image).unwrap();
        assert_eq!(s.values("Rev limit").unwrap(), vec![6800.0]);
        assert_eq!(s.dims("Boost target"), [8, 4, 2]);
        assert!(s.review().unwrap().findings.is_empty());
    }

    #[test]
    fn set_add_and_multiply_change_only_the_selection() {
        let (mut s, dims) = fuel();
        let before = s.values("Fuel map").unwrap();
        let sel = Selection::span((1, 1), (2, 2), 0);
        s.apply("Fuel map", &sel, Op::Set(5.0)).unwrap();
        let after = s.values("Fuel map").unwrap();
        for (i, (a, b)) in before.iter().zip(&after).enumerate() {
            let (x, y, _) = place(dims, i);
            if sel.contains(x, y) {
                assert_eq!(*b, 5.0);
            } else {
                assert_eq!(a, b);
            }
        }
        s.apply("Fuel map", &sel, Op::Add(0.5)).unwrap();
        s.apply("Fuel map", &sel, Op::Multiply(2.0)).unwrap();
        assert_eq!(s.values("Fuel map").unwrap()[index_of(dims, 1, 1, 0)], 11.0);
    }

    #[test]
    fn interpolate_fills_a_block_from_its_corners() {
        let values = vec![0.0, 9.0, 9.0, 4.0, 9.0, 9.0, 9.0, 9.0, 8.0, 8.0, 9.0, 12.0];
        let dims = [4, 3, 1];
        let out = apply_op(
            &values,
            dims,
            &Selection::span((0, 0), (3, 2), 0),
            Op::Interpolate,
        );
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(
            near(out[1], 4.0 / 3.0) && near(out[2], 8.0 / 3.0),
            "{out:?}"
        );
        assert_eq!((out[0], out[3]), (0.0, 4.0));
        assert_eq!(out[index_of(dims, 0, 1, 0)], 4.0);
        assert_eq!(out[index_of(dims, 3, 2, 0)], 12.0);
        assert_eq!(out[index_of(dims, 3, 1, 0)], 8.0);
    }

    #[test]
    fn smooth_averages_each_cell_with_its_neighbours() {
        let values = vec![0.0, 0.0, 0.0, 0.0, 9.0, 0.0, 0.0, 0.0, 0.0];
        let out = apply_op(&values, [3, 3, 1], &Selection::cell(1, 1, 0), Op::Smooth);
        assert_eq!(out[4], 1.0);
        assert_eq!(out.iter().filter(|v| **v == 0.0).count(), 8);
    }

    #[test]
    fn an_out_of_limit_edit_is_refused_and_leaves_the_image() {
        let (mut s, _) = fuel();
        let before = s.image.clone();
        let err = s
            .apply("Fuel map", &Selection::cell(0, 0, 0), Op::Set(30.0))
            .unwrap_err();
        assert!(err.contains("definition range"), "{err}");
        assert_eq!(s.image, before);
        assert!(!s.can_undo());
    }

    #[test]
    fn a_soft_limit_edit_is_kept_and_needs_a_typed_confirmation() {
        let (mut s, _) = fuel();
        let p = s
            .apply("Fuel map", &Selection::cell(0, 0, 0), Op::Set(19.0))
            .unwrap();
        assert_eq!(p.needs_confirm().len(), 1);
        assert_eq!(
            s.review().unwrap().needed_confirmations(),
            vec!["allow Fuel map".to_string()]
        );
    }

    #[test]
    fn zeroing_a_protection_map_needs_a_typed_confirmation() {
        let mut s = Session::practice();
        let dims = s.dims("Knock retard map");
        s.apply("Knock retard map", &Selection::all(dims, 0), Op::Set(0.0))
            .unwrap();
        assert_eq!(
            s.review().unwrap().needed_confirmations(),
            vec!["disable Knock retard map".to_string()]
        );
    }

    #[test]
    fn undo_and_redo_walk_the_edits() {
        let (mut s, _) = fuel();
        let stock = s.image.clone();
        s.apply("Fuel map", &Selection::cell(2, 3, 0), Op::Set(7.0))
            .unwrap();
        let edited = s.image.clone();
        s.set_switch("Lambda protection", false).unwrap();
        assert_eq!(s.undo().as_deref(), Some("Lambda protection: off"));
        assert_eq!(s.image, edited);
        assert!(s.undo().is_some());
        assert_eq!(s.image, stock);
        assert!(s.undo().is_none());
        assert!(s.redo().is_some());
        assert_eq!(s.image, edited);
    }

    #[test]
    fn a_new_edit_clears_redo() {
        let (mut s, _) = fuel();
        s.apply("Fuel map", &Selection::cell(0, 0, 0), Op::Set(7.0))
            .unwrap();
        s.undo();
        assert!(s.can_redo());
        s.apply("Fuel map", &Selection::cell(1, 0, 0), Op::Set(7.0))
            .unwrap();
        assert!(!s.can_redo());
    }

    #[test]
    fn save_writes_the_image_and_record_with_fixed_checksums() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::practice();
        s.apply("Fuel map", &Selection::cell(0, 0, 0), Op::Set(19.0))
            .unwrap();
        s.set_switch("Lambda protection", false).unwrap();
        let id = EcuIdentity {
            hardware: "PRACTICE".into(),
            software: "1".into(),
            vin: "PRACTICEVIN000001".into(),
        };
        let err = s.save(dir.path(), &id, &[]).unwrap_err();
        assert!(err.contains("allow Fuel map"), "{err}");
        let typed = vec![
            "allow Fuel map".to_string(),
            "disable Lambda protection".to_string(),
        ];
        let saved = s.save(dir.path(), &id, &typed).unwrap();
        let image = std::fs::read(&saved.image).unwrap();
        checksum::verify(&s.def, &image).unwrap();
        let record =
            TuneRecord::from_toml(&std::fs::read_to_string(&saved.record).unwrap()).unwrap();
        assert_eq!(record.base_sha256, calib::sha256(&s.stock));
        assert_eq!(record.image_sha256, calib::sha256(&image));
        assert_eq!(
            record.definition_sha256,
            calib::sha256(s.def.to_toml().unwrap().as_bytes())
        );
        assert_eq!(record.changes[0].parameter, "Fuel map");
        assert_eq!(record.switches[0].name, "Lambda protection");
        assert_eq!(record.confirmations, typed);
        assert!(
            dir.path()
                .join("backups/PRACTICE_1_PRACTICEVIN000001/stock.bin")
                .exists()
        );
    }

    #[test]
    fn an_image_for_another_ecu_is_refused_on_open() {
        let mut image = practice_image(&Definition::from_toml(PRACTICE).unwrap());
        image[..8].copy_from_slice(b"OTHERECU");
        let err = Session::open(
            PRACTICE.as_bytes(),
            "practice",
            image,
            "other.bin",
            LimitSet::builtin(),
        )
        .err()
        .unwrap();
        assert!(err.contains("OTHERECU"), "{err}");
    }

    #[test]
    fn decimals_follow_the_scaling_step() {
        let lin = |factor| Scaling::Linear {
            factor,
            offset: 0.0,
        };
        assert_eq!(decimals(&lin(0.01)), 2);
        assert_eq!(decimals(&lin(0.5)), 1);
        assert_eq!(decimals(&lin(0.25)), 2);
        assert_eq!(decimals(&lin(10.0)), 0);
        assert_eq!(decimals(&lin(0.001)), 3);
    }
}
