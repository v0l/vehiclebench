use std::collections::HashMap;
use std::path::{Path, PathBuf};

use calib::{AxisData, EcuIdentity, Kind, Severity, SwitchState};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use egui_bench::prelude::*;

use crate::tuning::{Item, Op, OpKind, Preview, SavedTune, Selection, Session, decimals, index_of};

const WIDE: f32 = 760.0;
const TREE_W: f32 = 270.0;
const AXIS_W: f32 = 54.0;
const CELL_H: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Edit,
    Compare,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Definition,
    Image,
}

pub struct SaveDialog {
    pub hardware: String,
    pub software: String,
    pub vin: String,
    pub typed: Vec<(String, String)>,
    pub problem: Option<String>,
}

pub struct Tuning {
    pub session: Option<Session>,
    pub item: Option<Item>,
    pub search: String,
    pub sel: Selection,
    anchor: (usize, usize),
    pub op: OpKind,
    pub amount: String,
    pub view: View,
    pub show_stock: bool,
    pub compare_pick: Option<String>,
    pub note: Option<Result<String, String>>,
    pub save: Option<SaveDialog>,
    pub saved: Option<SavedTune>,
    pub tree_open: bool,
    identity: EcuIdentity,
    definition: Option<(Vec<u8>, String)>,
    image: Option<(Vec<u8>, String)>,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            session: None,
            item: None,
            search: String::new(),
            sel: Selection::default(),
            anchor: (0, 0),
            op: OpKind::Set,
            amount: String::new(),
            view: View::Edit,
            show_stock: false,
            compare_pick: None,
            note: None,
            save: None,
            saved: None,
            tree_open: true,
            identity: EcuIdentity {
                hardware: String::new(),
                software: String::new(),
                vin: String::new(),
            },
            definition: None,
            image: None,
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn trimmed(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

fn figure_text(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    if s == "-0" || s.starts_with("-0.") && s.trim_start_matches("-0.").chars().all(|c| c == '0') {
        s.trim_start_matches('-').to_string()
    } else {
        s
    }
}

fn signed(v: f64, digits: usize) -> String {
    let s = figure_text(v, digits);
    if v > 0.0 && !s.chars().all(|c| c == '0' || c == '.') {
        format!("+{s}")
    } else {
        s
    }
}

fn axis_texts(axis: Option<&AxisData>, n: usize) -> Vec<String> {
    match axis {
        Some(a) if !a.labels.is_empty() => a.labels.clone(),
        Some(a) => a.values.iter().map(|v| trimmed(*v, 2)).collect(),
        None => vec![String::new(); n],
    }
}

fn axis_caption(axis: Option<&AxisData>) -> String {
    match axis {
        Some(a) if a.units.is_empty() => a.name.clone(),
        Some(a) => format!("{} ({})", a.name, a.units),
        None => String::new(),
    }
}

fn heat(t: f32) -> Color32 {
    TRACE.lerp_to_gamma(WARN, t.clamp(0.0, 1.0))
}

fn kind_words(kind: Option<Kind>, dims: [usize; 3]) -> String {
    match kind {
        Some(Kind::Scalar) => "value".into(),
        Some(Kind::Curve) => format!("curve {}", dims[0]),
        Some(Kind::Map) => format!("map {}x{}", dims[0], dims[1]),
        Some(Kind::Map3d) => format!("map {}x{}x{}", dims[0], dims[1], dims[2]),
        None => "switch".into(),
    }
}

fn state_words(s: &SwitchState) -> String {
    match s {
        SwitchState::On => "on".into(),
        SwitchState::Off => "off".into(),
        SwitchState::Unknown(b) => b.iter().map(|b| format!("{b:02X}")).collect(),
    }
}

enum Hit {
    Cell(usize, usize, bool),
    Row(usize),
    Column(usize),
    All,
}

struct Grid<'a> {
    salt: &'a str,
    values: &'a [f64],
    stock: &'a [f64],
    dims: [usize; 3],
    z: usize,
    xs: &'a [String],
    ys: &'a [String],
    digits: usize,
    range: (f64, f64),
    sel: Option<Selection>,
    marks: &'a HashMap<usize, Color32>,
    delta: bool,
}

impl Grid<'_> {
    fn show(self, ui: &mut Ui) -> Option<Hit> {
        let [nx, ny, _] = self.dims;
        let avail = ui.available_width();
        let cw = ((avail - AXIS_W) / nx as f32).clamp(44.0, 68.0);
        let size = vec2(AXIS_W + cw * nx as f32, CELL_H * (ny as f32 + 1.0));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut hit = None;
        let p = ui.painter_at(rect.expand(2.0));
        let base = ui.scope_id().with(self.salt);
        let live = self.sel.is_some();
        let sense = if live { Sense::click() } else { Sense::hover() };
        let head = Rect::from_min_size(rect.min, vec2(size.x, CELL_H));
        p.rect_filled(head, 0.0, WELL);
        let side = Rect::from_min_size(rect.min, vec2(AXIS_W, size.y));
        p.rect_filled(side, 0.0, WELL);
        let corner = Rect::from_min_size(rect.min, vec2(AXIS_W, CELL_H));
        let r = ui.interact(corner, base.with("all"), sense);
        if live {
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "select the whole map")
            });
        }
        if r.clicked() {
            hit = Some(Hit::All);
        }
        p.text(
            corner.center(),
            Align2::CENTER_CENTER,
            "ALL",
            legend_font(10.0),
            if r.hovered() { READOUT } else { LEGEND },
        );
        let (lo, hi) = self.range;
        let span = (hi - lo).abs().max(1e-9);
        for x in 0..nx {
            let c = Rect::from_min_size(
                Pos2::new(rect.left() + AXIS_W + cw * x as f32, rect.top()),
                vec2(cw, CELL_H),
            );
            let r = ui.interact(c, base.with(("col", x)), sense);
            let label = format!("column {}", x + 1);
            if live {
                r.widget_info(move || {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                });
            }
            if r.clicked() {
                hit = Some(Hit::Column(x));
            }
            let on = self.sel.is_some_and(|s| (s.x0..=s.x1).contains(&x));
            p.text(
                c.center(),
                Align2::CENTER_CENTER,
                self.xs.get(x).map(String::as_str).unwrap_or(""),
                figure(10.5),
                if on || r.hovered() { VALUE } else { LEGEND },
            );
        }
        for y in 0..ny {
            let c = Rect::from_min_size(
                Pos2::new(rect.left(), rect.top() + CELL_H * (y as f32 + 1.0)),
                vec2(AXIS_W, CELL_H),
            );
            let r = ui.interact(c, base.with(("row", y)), sense);
            let label = format!("row {}", y + 1);
            if live {
                r.widget_info(move || {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                });
            }
            if r.clicked() {
                hit = Some(Hit::Row(y));
            }
            let on = self.sel.is_some_and(|s| (s.y0..=s.y1).contains(&y));
            p.text(
                Pos2::new(c.right() - 6.0, c.center().y),
                Align2::RIGHT_CENTER,
                self.ys.get(y).map(String::as_str).unwrap_or(""),
                figure(10.5),
                if on || r.hovered() { VALUE } else { LEGEND },
            );
        }
        for y in 0..ny {
            for x in 0..nx {
                let i = index_of(self.dims, x, y, self.z);
                let c = Rect::from_min_size(
                    Pos2::new(
                        rect.left() + AXIS_W + cw * x as f32,
                        rect.top() + CELL_H * (y as f32 + 1.0),
                    ),
                    vec2(cw, CELL_H),
                );
                let v = self.values[i];
                let stock = self.stock[i];
                let changed = v.to_bits() != stock.to_bits();
                let fill = if self.delta {
                    let t = (v.abs() / span).clamp(0.0, 1.0) as f32;
                    if v > 0.0 {
                        WARN.gamma_multiply(0.08 + 0.3 * t)
                    } else if v < 0.0 {
                        TRACE.gamma_multiply(0.08 + 0.3 * t)
                    } else {
                        PANEL
                    }
                } else {
                    heat(((v - lo) / span) as f32).gamma_multiply(0.30)
                };
                p.rect_filled(c.shrink(0.5), 0.0, fill);
                let r = ui.interact(c, base.with(("cell", x, y)), sense);
                let label = format!("cell {} {}", x + 1, y + 1);
                if live {
                    r.widget_info(move || {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                    });
                }
                if live && r.hovered() {
                    p.rect_stroke(
                        c.shrink(1.0),
                        0.0,
                        Stroke::new(1.0, BAND),
                        StrokeKind::Inside,
                    );
                }
                if r.clicked() {
                    hit = Some(Hit::Cell(x, y, ui.input(|i| i.modifiers.shift)));
                }
                let mut ink = if self.delta {
                    if v == 0.0 { LEGEND } else { VALUE }
                } else if changed {
                    READOUT
                } else {
                    VALUE
                };
                if let Some(&m) = self.marks.get(&i) {
                    p.rect_stroke(c.shrink(1.5), 0.0, Stroke::new(1.5, m), StrokeKind::Inside);
                    if m == FAULT {
                        ink = FAULT;
                    }
                }
                let text = if self.delta {
                    if v == 0.0 {
                        "0".to_string()
                    } else {
                        signed(v, self.digits)
                    }
                } else {
                    figure_text(v, self.digits)
                };
                p.with_clip_rect(c).text(
                    Pos2::new(c.right() - 5.0, c.center().y),
                    Align2::RIGHT_CENTER,
                    text,
                    figure(11.0),
                    ink,
                );
            }
        }
        if let Some(s) = self.sel
            && s.z == self.z
        {
            let a = Pos2::new(
                rect.left() + AXIS_W + cw * s.x0 as f32,
                rect.top() + CELL_H * (s.y0 as f32 + 1.0),
            );
            let b = Pos2::new(
                rect.left() + AXIS_W + cw * (s.x1 + 1) as f32,
                rect.top() + CELL_H * (s.y1 as f32 + 2.0),
            );
            p.rect_stroke(
                Rect::from_min_max(a, b),
                2.0,
                Stroke::new(2.0, READOUT),
                StrokeKind::Inside,
            );
        }
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, ETCH), StrokeKind::Inside);
        hit
    }
}

struct Plot<'a> {
    values: &'a [f64],
    stock: &'a [f64],
    preview: Option<&'a Preview>,
    xs: &'a [String],
    sel: Selection,
    digits: usize,
    height: f32,
}

impl Plot<'_> {
    fn show(self, ui: &mut Ui) -> Option<(usize, bool)> {
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, self.height), Sense::click());
        if !ui.is_rect_visible(rect) {
            return None;
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, WELL);
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, ETCH), StrokeKind::Inside);
        let inner = Rect::from_min_max(rect.min + vec2(48.0, 12.0), rect.max - vec2(14.0, 22.0));
        let all = self
            .values
            .iter()
            .chain(self.stock)
            .chain(self.preview.map(|p| p.values.as_slice()).unwrap_or(&[]))
            .copied()
            .filter(|v| v.is_finite());
        let (lo, hi) = all.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(v), b.max(v))
        });
        let pad = ((hi - lo).abs() * 0.08).max(1e-6);
        let (lo, hi) = (lo - pad, hi + pad);
        let n = self.values.len().max(1);
        let px = |i: usize| {
            if n == 1 {
                inner.center().x
            } else {
                inner.left() + inner.width() * i as f32 / (n - 1) as f32
            }
        };
        let py = |v: f64| inner.bottom() - inner.height() * ((v - lo) / (hi - lo)) as f32;
        for frac in [0.0, 0.5, 1.0] {
            let y = inner.bottom() - inner.height() * frac;
            p.line_segment(
                [Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)],
                Stroke::new(1.0, ETCH.gamma_multiply(0.6)),
            );
            p.text(
                Pos2::new(inner.left() - 6.0, y),
                Align2::RIGHT_CENTER,
                trimmed(lo + (hi - lo) * frac as f64, self.digits),
                figure(10.0),
                LEGEND,
            );
        }
        for (i, x) in self.xs.iter().enumerate() {
            p.text(
                Pos2::new(px(i), inner.bottom() + 11.0),
                Align2::CENTER_CENTER,
                x,
                figure(10.0),
                LEGEND,
            );
        }
        let line = |values: &[f64], stroke: Stroke| {
            let pts: Vec<Pos2> = values
                .iter()
                .enumerate()
                .map(|(i, v)| Pos2::new(px(i), py(*v)))
                .collect();
            p.add(egui::Shape::line(pts, stroke));
        };
        line(self.stock, Stroke::new(1.0, LEGEND));
        line(self.values, Stroke::new(2.0, READOUT));
        if let Some(pre) = self.preview {
            let tint = if pre.refusal().is_some() {
                FAULT
            } else {
                VALUE
            };
            line(&pre.values, Stroke::new(1.0, tint.gamma_multiply(0.8)));
        }
        for (i, v) in self.values.iter().enumerate() {
            let at = Pos2::new(px(i), py(*v));
            let on = (self.sel.x0..=self.sel.x1).contains(&i);
            p.circle_filled(at, if on { 4.0 } else { 2.5 }, READOUT);
            if on {
                p.circle_stroke(at, 7.0, Stroke::new(1.0, READOUT));
            }
        }
        if resp.clicked()
            && let Some(at) = resp.interact_pointer_pos()
        {
            let i = (0..n)
                .min_by(|a, b| (px(*a) - at.x).abs().total_cmp(&(px(*b) - at.x).abs()))
                .unwrap_or(0);
            return Some((i, ui.input(|i| i.modifiers.shift)));
        }
        None
    }
}

impl Tuning {
    pub fn practice(&mut self) {
        self.start(Session::practice());
        self.identity = EcuIdentity {
            hardware: "PRACTICE".into(),
            software: "1".into(),
            vin: "PRACTICE000000001".into(),
        };
        self.definition = None;
        self.image = None;
    }

    fn start(&mut self, s: Session) {
        let skipped = s.skipped.len();
        self.note = Some(Ok(if skipped == 0 {
            format!("opened {} with {}", s.image_name, s.definition_name)
        } else {
            format!(
                "opened {} with {}; {skipped} items of the definition could not be read and are left out",
                s.image_name, s.definition_name
            )
        }));
        self.item = s.first();
        self.tree_open = true;
        self.session = Some(s);
        self.sel = Selection::default();
        self.anchor = (0, 0);
        self.amount.clear();
        self.view = View::Edit;
        self.compare_pick = None;
        self.saved = None;
        self.identity = EcuIdentity {
            hardware: String::new(),
            software: String::new(),
            vin: String::new(),
        };
    }

    pub fn take(&mut self, want: Want, path: &Path) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.note = Some(Err(format!("could not read {}: {e}", path.display())));
                return;
            }
        };
        let name = file_name(path);
        match want {
            Want::Definition => self.definition = Some((bytes, name.clone())),
            Want::Image => self.image = Some((bytes, name.clone())),
        }
        let (Some((def, def_name)), Some((image, image_name))) = (&self.definition, &self.image)
        else {
            self.note = Some(Ok(match want {
                Want::Definition => format!("definition {name} read; now open the image"),
                Want::Image => format!("image {name} read; now open its definition"),
            }));
            return;
        };
        match Session::open(
            def,
            def_name,
            image.clone(),
            image_name,
            calib::LimitSet::builtin(),
        ) {
            Ok(s) => self.start(s),
            Err(e) => self.note = Some(Err(e)),
        }
    }

    fn name(&self) -> Option<String> {
        match &self.item {
            Some(Item::Parameter(n)) => Some(n.clone()),
            _ => None,
        }
    }

    pub fn pick(&mut self, item: Item) {
        if self.item.as_ref() != Some(&item) {
            self.item = Some(item);
            self.sel = Selection::default();
            self.anchor = (0, 0);
        }
        self.tree_open = false;
        self.view = View::Edit;
    }

    pub fn op_now(&self) -> Result<Op, String> {
        Op::parse(self.op, &self.amount)
    }

    pub fn preview(&self) -> Option<Result<Preview, String>> {
        let s = self.session.as_ref()?;
        let name = self.name()?;
        if self.op.needs_amount() && self.amount.trim().is_empty() {
            return None;
        }
        Some(self.op_now().and_then(|op| s.preview(&name, &self.sel, op)))
    }

    pub fn apply(&mut self) {
        let Some(name) = self.name() else {
            return;
        };
        let Ok(op) = self.op_now() else {
            return;
        };
        let sel = self.sel;
        let Some(s) = self.session.as_mut() else {
            return;
        };
        self.note = Some(match s.apply(&name, &sel, op) {
            Ok(p) if p.changed.is_empty() => Ok("nothing changed".into()),
            Ok(p) => Ok(format!(
                "{name}: {} on {} cells",
                op.words(),
                p.changed.len()
            )),
            Err(e) => Err(format!("refused: {e}")),
        });
    }

    pub fn undo(&mut self) {
        if let Some(s) = self.session.as_mut() {
            self.note = Some(match s.undo() {
                Some(what) => Ok(format!("undone: {what}")),
                None => Ok("nothing to undo".into()),
            });
        }
    }

    pub fn redo(&mut self) {
        if let Some(s) = self.session.as_mut() {
            self.note = Some(match s.redo() {
                Some(what) => Ok(format!("redone: {what}")),
                None => Ok("nothing to redo".into()),
            });
        }
    }

    pub fn open_save(&mut self) {
        let Some(s) = &self.session else {
            return;
        };
        let wanted = s
            .review()
            .map(|r| r.needed_confirmations())
            .unwrap_or_default();
        self.save = Some(SaveDialog {
            hardware: self.identity.hardware.clone(),
            software: self.identity.software.clone(),
            vin: self.identity.vin.clone(),
            typed: wanted.into_iter().map(|w| (w, String::new())).collect(),
            problem: None,
        });
    }

    pub fn view(&mut self, ui: &mut Ui) -> Option<Want> {
        let mut want = None;
        self.keys(ui);
        let wide = ui.available_width() >= WIDE;
        if wide {
            ui.horizontal_top(|ui| {
                let h = ui.available_height().max(200.0);
                ui.allocate_ui_with_layout(
                    vec2(TREE_W, h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(TREE_W);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        want = self.files(ui);
                        if self.session.is_some() {
                            self.tree(ui, None);
                        }
                    },
                );
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    self.main(ui, true);
                });
            });
        } else if self.session.is_none() {
            want = self.files(ui);
            self.main(ui, false);
        } else if self.tree_open {
            self.tree(ui, None);
            want = self.files(ui);
        } else {
            self.picked_bar(ui);
            self.main(ui, false);
            want = self.files(ui);
        }
        want
    }

    fn picked_bar(&mut self, ui: &mut Ui) {
        let name = self
            .item
            .as_ref()
            .map(|i| i.name().to_string())
            .unwrap_or_else(|| "none".into());
        ui.horizontal(|ui| {
            let w = ui.available_width();
            let key = Key::new("parameters").outline(VALUE);
            let kw = key.width(ui);
            ui.allocate_ui_with_layout(
                vec2((w - kw - 8.0).max(60.0), KEY_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    Line::new()
                        .legend("parameter")
                        .value(name.as_str())
                        .size(12.5)
                        .elided(ui);
                },
            );
            if ui.add(key).clicked() {
                self.tree_open = true;
            }
        });
    }

    fn keys(&mut self, ui: &mut Ui) {
        if self.session.is_none() || ui.ctx().egui_wants_keyboard_input() || self.save.is_some() {
            return;
        }
        let (undo, redo) = ui.input_mut(|i| {
            let redo = i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z,
            ) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y);
            let undo = i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z);
            (undo, redo)
        });
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        let Some(name) = self.name() else {
            return;
        };
        let dims = self
            .session
            .as_ref()
            .map(|s| s.dims(&name))
            .unwrap_or([1, 1, 1]);
        let (dx, dy, shift) = ui.input(|i| {
            let k = |key| i.key_pressed(key);
            let dx = k(egui::Key::ArrowRight) as i32 - k(egui::Key::ArrowLeft) as i32;
            let dy = k(egui::Key::ArrowDown) as i32 - k(egui::Key::ArrowUp) as i32;
            (dx, dy, i.modifiers.shift)
        });
        if dx == 0 && dy == 0 {
            return;
        }
        let mv = |v: usize, d: i32, n: usize| (v as i32 + d).clamp(0, n as i32 - 1) as usize;
        if shift {
            let far = if (self.sel.x0, self.sel.y0) == self.anchor {
                (self.sel.x1, self.sel.y1)
            } else {
                (self.sel.x0, self.sel.y0)
            };
            let to = (mv(far.0, dx, dims[0]), mv(far.1, dy, dims[1]));
            self.sel = Selection::span(self.anchor, to, self.sel.z);
        } else {
            let to = (
                mv(self.anchor.0, dx, dims[0]),
                mv(self.anchor.1, dy, dims[1]),
            );
            self.anchor = to;
            self.sel = Selection::cell(to.0, to.1, self.sel.z);
        }
    }

    fn files(&mut self, ui: &mut Ui) -> Option<Want> {
        let mut want = None;
        section(ui, "calibration", "an image and its definition", |ui| {
            let shown = |pending: &Option<(Vec<u8>, String)>, session: Option<&str>| {
                session
                    .map(str::to_string)
                    .or_else(|| pending.as_ref().map(|(_, n)| n.clone()))
                    .unwrap_or_else(|| "none".into())
            };
            let s = self.session.as_ref();
            Line::new()
                .legend("definition")
                .column(ui, 78.0)
                .value(shown(
                    &self.definition,
                    s.map(|s| s.definition_name.as_str()),
                ))
                .size(11.5)
                .elided(ui);
            Line::new()
                .legend("image")
                .column(ui, 78.0)
                .value(shown(&self.image, s.map(|s| s.image_name.as_str())))
                .size(11.5)
                .elided(ui);
            if let Some(s) = s {
                Line::new()
                    .legend("checksums")
                    .column(ui, 78.0)
                    .value(match s.def.checksums.len() {
                        0 => "none named".to_string(),
                        n => format!("{n} blocks"),
                    })
                    .size(11.5)
                    .elided(ui);
            }
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(Key::new("open definition").outline(VALUE)).clicked() {
                    want = Some(Want::Definition);
                }
                if ui.add(Key::new("open image").outline(VALUE)).clicked() {
                    want = Some(Want::Image);
                }
                if ui.add(Key::new("practice ECU").outline(VALUE)).clicked() {
                    self.practice();
                }
            });
            if self.session.is_none() {
                hint(
                    ui,
                    "A definition is TOML, TunerPro XDF or RomRaider XML. The practice ECU is made up, so nothing here comes from a car.",
                );
            }
        });
        want
    }

    fn tree(&mut self, ui: &mut Ui, height: Option<f32>) {
        let Some(s) = &self.session else {
            return;
        };
        let items = s.items();
        let needle = self.search.trim().to_lowercase();
        let mut picked = None;
        section(ui, "parameters", "by category", |ui| {
            field(ui, &mut self.search, "search parameters");
            ui.add_space(4.0);
            let mut body = |ui: &mut Ui| {
                let mut any = false;
                for (cat, list) in &items {
                    let shown: Vec<&Item> = list
                        .iter()
                        .filter(|i| {
                            needle.is_empty() || {
                                let desc = match i {
                                    Item::Parameter(n) => s
                                        .def
                                        .parameter(n)
                                        .map(|p| p.description.clone())
                                        .unwrap_or_default(),
                                    Item::Switch(n) => s
                                        .def
                                        .switches
                                        .iter()
                                        .find(|w| &w.name == n)
                                        .map(|w| w.description.clone())
                                        .unwrap_or_default(),
                                };
                                i.name().to_lowercase().contains(&needle)
                                    || desc.to_lowercase().contains(&needle)
                            }
                        })
                        .collect();
                    if shown.is_empty() {
                        continue;
                    }
                    any = true;
                    ui.add_space(4.0);
                    Line::new().note(cat.as_str()).size(10.5).show(ui);
                    for item in shown {
                        let dims = match item {
                            Item::Parameter(n) => s.dims(n),
                            Item::Switch(_) => [1, 1, 1],
                        };
                        let tag = kind_words(s.kind(item), dims);
                        let on = self.item.as_ref() == Some(item);
                        let changed = s.changed(item);
                        let w = ui.available_width();
                        let (rect, r) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                        let label = item.name().to_string();
                        r.widget_info(move || {
                            egui::WidgetInfo::selected(egui::Role::Button, true, on, label.clone())
                        });
                        if r.clicked() {
                            picked = Some(item.clone());
                        }
                        let p = ui.painter();
                        if on {
                            p.rect_filled(rect, 2.0, READOUT.gamma_multiply(0.14));
                            p.rect_filled(
                                Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
                                0.0,
                                READOUT,
                            );
                        } else if r.hovered() {
                            p.rect_filled(rect, 2.0, BAND);
                        }
                        let tag_w = 70.0;
                        p.with_clip_rect(Rect::from_min_max(
                            rect.min,
                            Pos2::new(rect.right() - tag_w, rect.bottom()),
                        ))
                        .text(
                            Pos2::new(rect.left() + 10.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            item.name(),
                            egui::FontId::new(13.0, egui::FontFamily::Proportional),
                            if on {
                                VALUE
                            } else {
                                VALUE.gamma_multiply(0.85)
                            },
                        );
                        p.text(
                            Pos2::new(rect.right() - 6.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            &tag,
                            figure(10.0),
                            LEGEND,
                        );
                        if changed {
                            p.circle_filled(
                                Pos2::new(rect.right() - tag_w + 4.0, rect.center().y),
                                3.0,
                                READOUT,
                            );
                        }
                    }
                }
                if !any {
                    hint(ui, "nothing matches the search");
                }
            };
            match height {
                Some(h) => {
                    egui::ScrollArea::vertical()
                        .id_salt("tuning tree")
                        .max_height(h)
                        .auto_shrink([false, true])
                        .show(ui, body);
                }
                None => body(ui),
            }
        });
        if let Some(item) = picked {
            self.pick(item);
        }
    }

    fn main(&mut self, ui: &mut Ui, wide: bool) {
        if self.session.is_none() {
            section(ui, "map editor", "", |ui| {
                note(
                    ui,
                    "Open a calibration image and its definition, or the practice ECU, to read and edit its maps. Nothing is written to a car from here.",
                    LEGEND,
                );
            });
            self.notice(ui);
            return;
        }
        self.toolbar(ui);
        self.notice(ui);
        match self.view {
            View::Edit => self.editor(ui, wide),
            View::Compare => self.compare(ui, wide),
        }
    }

    fn notice(&self, ui: &mut Ui) {
        match &self.note {
            Some(Ok(t)) => status(ui, true, t),
            Some(Err(t)) => status(ui, false, t),
            None => {}
        }
        if let Some(saved) = &self.saved {
            card(
                ui,
                Some(OK),
                |ui| {
                    Line::new().legend("tune saved").show(ui);
                },
                |ui| {
                    Line::new()
                        .note("image")
                        .column(ui, 70.0)
                        .value(saved.image.display().to_string())
                        .size(11.0)
                        .wrapped(ui);
                    Line::new()
                        .note("record")
                        .column(ui, 70.0)
                        .value(saved.record.display().to_string())
                        .size(11.0)
                        .wrapped(ui);
                    let checks = match saved.checksums {
                        0 => "no checksum named, so it cannot be flashed".to_string(),
                        n => format!("{n} checksum blocks corrected and verified"),
                    };
                    status(ui, saved.checksums > 0, &checks);
                    Line::new()
                        .note("changed")
                        .column(ui, 70.0)
                        .value(format!(
                            "{} parameters, {} switches",
                            saved.tune.changes.len(),
                            saved.tune.switches.len()
                        ))
                        .size(11.0)
                        .show(ui);
                },
            );
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else {
            return;
        };
        let review = s.review();
        let changes = review.as_ref().map(|r| r.changes.len()).unwrap_or(0);
        let switches = s
            .def
            .switches
            .iter()
            .filter(|w| s.changed(&Item::Switch(w.name.clone())))
            .count();
        let (can_undo, can_redo) = (s.can_undo(), s.can_redo());
        ui.horizontal_wrapped(|ui| {
            let edit = toggle(ui, "edit", self.view == View::Edit);
            edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "edit maps"));
            if edit.clicked() {
                self.view = View::Edit;
            }
            let label = format!("compare with stock {}", changes + switches);
            let cmp = toggle(ui, &label, self.view == View::Compare);
            cmp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "compare with stock")
            });
            if cmp.clicked() {
                self.view = View::Compare;
            }
            ui.add_space(8.0);
            if ui
                .add(Key::new("undo").outline(VALUE).enabled(can_undo))
                .clicked()
            {
                self.undo();
            }
            if ui
                .add(Key::new("redo").outline(VALUE).enabled(can_redo))
                .clicked()
            {
                self.redo();
            }
            if ui
                .add(Key::new("save tune").solid(READOUT).min_width(110.0))
                .clicked()
            {
                self.open_save();
            }
        });
    }

    fn editor(&mut self, ui: &mut Ui, wide: bool) {
        let Some(item) = self.item.clone() else {
            return;
        };
        match item {
            Item::Switch(name) => self.switch_card(ui, &name),
            Item::Parameter(name) => self.parameter(ui, &name, wide),
        }
    }

    fn switch_card(&mut self, ui: &mut Ui, name: &str) {
        let Some(s) = &self.session else {
            return;
        };
        let (stock, now) = s.switch(name);
        let desc = s
            .def
            .switches
            .iter()
            .find(|w| w.name == name)
            .map(|w| w.description.clone())
            .unwrap_or_default();
        let mut set = None;
        card(
            ui,
            Some(READOUT),
            |ui| {
                Line::new().legend(name).show(ui);
            },
            |ui| {
                if !desc.is_empty() {
                    hint(ui, &desc);
                }
                Line::new()
                    .legend("stock")
                    .column(ui, 80.0)
                    .value(state_words(&stock))
                    .show(ui);
                let l = Line::new().legend("now").column(ui, 80.0);
                if stock == now {
                    l.value(state_words(&now)).show(ui);
                } else {
                    l.set(state_words(&now)).show(ui);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            Key::new("turn on")
                                .outline(VALUE)
                                .enabled(now != SwitchState::On),
                        )
                        .clicked()
                    {
                        set = Some(true);
                    }
                    if ui
                        .add(
                            Key::new("turn off")
                                .outline(VALUE)
                                .enabled(now != SwitchState::Off),
                        )
                        .clicked()
                    {
                        set = Some(false);
                    }
                });
                let kind = s.limits.kind_of(name, None).ok().flatten();
                if kind.is_some_and(|k| k.protection) {
                    hint(
                        ui,
                        &format!(
                            "This switch guards the engine. Turning it off needs the typed confirmation \"disable {name}\" when the tune is saved."
                        ),
                    );
                }
            },
        );
        if let Some(on) = set
            && let Some(s) = self.session.as_mut()
        {
            self.note = Some(
                s.set_switch(name, on)
                    .map(|_| format!("{name}: {}", if on { "on" } else { "off" })),
            );
        }
    }

    fn parameter(&mut self, ui: &mut Ui, name: &str, wide: bool) {
        let Some(s) = &self.session else {
            return;
        };
        let Ok(p) = s.def.parameter(name) else {
            return;
        };
        let (Ok(table), Ok(stock)) = (s.table(name), s.stock_values(name)) else {
            return;
        };
        let kind = p.kind();
        let dims = s.dims(name);
        self.sel = self.sel.clamp(dims);
        let digits = decimals(&p.scaling);
        let description = p.description.clone();
        let units = p.units.clone();
        let range = (p.min, p.max, p.soft_min, p.soft_max);
        let preview = self.preview();
        let committed = s.findings(name);
        let ok_preview = preview.as_ref().and_then(|r| r.as_ref().ok());
        let mut marks: HashMap<usize, Color32> = HashMap::new();
        for f in &committed {
            if let (Some(i), Severity::Confirm) = (f.index, f.severity) {
                marks.insert(i, WARN);
            }
        }
        if let Some(pv) = ok_preview {
            for f in &pv.findings {
                if let Some(i) = f.index
                    && pv.changed.contains(&i)
                {
                    match f.severity {
                        Severity::Refuse => {
                            marks.insert(i, FAULT);
                        }
                        Severity::Confirm => {
                            marks.entry(i).or_insert(WARN);
                        }
                        Severity::Warn => {}
                    }
                }
            }
        }
        let shown: Vec<f64> = match ok_preview {
            Some(pv) => pv.values.clone(),
            None => table.values.clone(),
        };
        let mut hit = None;
        card(
            ui,
            Some(READOUT),
            |ui| {
                Line::new().legend(name).show(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    chip(ui, &kind_words(Some(kind), dims), LEGEND, false);
                    if !units.is_empty() {
                        Line::new().value(units.as_str()).size(11.0).show(ui);
                    }
                });
            },
            |ui| {
                if !description.is_empty() {
                    hint(ui, &description);
                }
                let limits = limits_words(range, &units);
                if !limits.is_empty() {
                    Line::new()
                        .note("limits")
                        .column(ui, 60.0)
                        .value(limits)
                        .size(11.0)
                        .wrapped(ui);
                }
                self.op_bar(ui, kind, preview.as_ref());
            },
        );
        let current = table.values.clone();
        match kind {
            Kind::Scalar => {
                section(ui, "value", "stock and modified", |ui| {
                    let now = current[0];
                    Line::new()
                        .legend("stock")
                        .column(ui, 80.0)
                        .value(format!("{} {units}", figure_text(stock[0], digits)))
                        .show(ui);
                    let l = Line::new().legend("modified").column(ui, 80.0);
                    let text = format!("{} {units}", figure_text(now, digits));
                    if now.to_bits() == stock[0].to_bits() {
                        l.value(text).show(ui);
                    } else {
                        l.set(text)
                            .gap(10.0)
                            .note(signed(now - stock[0], digits))
                            .show(ui);
                    }
                });
            }
            Kind::Curve => {
                let xs = axis_texts(table.axes.first(), dims[0]);
                section(
                    ui,
                    "curve",
                    &format!(
                        "across: {}, amber is modified, grey is stock",
                        axis_caption(table.axes.first())
                    ),
                    |ui| {
                        if let Some((i, shift)) = (Plot {
                            values: &current,
                            stock: &stock,
                            preview: ok_preview,
                            xs: &xs,
                            sel: self.sel,
                            digits,
                            height: if wide { 190.0 } else { 140.0 },
                        })
                        .show(ui)
                        {
                            hit = Some(Hit::Cell(i, 0, shift));
                        }
                        ui.add_space(6.0);
                        let ys = vec![units.clone()];
                        let h =
                            self.grids(ui, wide, &shown, &stock, dims, &xs, &ys, digits, &marks);
                        hit = hit.take().or(h);
                    },
                );
            }
            Kind::Map | Kind::Map3d => {
                let xs = axis_texts(table.axes.first(), dims[0]);
                let ys = axis_texts(table.axes.get(1), dims[1]);
                if kind == Kind::Map3d {
                    let zs = axis_texts(table.axes.get(2), dims[2]);
                    ui.horizontal_wrapped(|ui| {
                        Line::new()
                            .legend(&axis_caption(table.axes.get(2)))
                            .show(ui);
                        for (z, label) in zs.iter().enumerate() {
                            let r = toggle(ui, label, self.sel.z == z);
                            let name = format!("page {label}");
                            r.widget_info(move || {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone())
                            });
                            if r.clicked() {
                                self.sel = Selection::cell(self.anchor.0, self.anchor.1, z);
                            }
                        }
                    });
                }
                let note = format!(
                    "across: {}, down: {}",
                    axis_caption(table.axes.first()),
                    axis_caption(table.axes.get(1))
                );
                section(ui, "map", &note, |ui| {
                    hit = self.grids(ui, wide, &shown, &stock, dims, &xs, &ys, digits, &marks);
                });
            }
        }
        if let Some(h) = hit {
            self.hit(h, dims);
        }
        self.findings_card(ui, name, committed);
    }

    #[allow(clippy::too_many_arguments)]
    fn grids(
        &mut self,
        ui: &mut Ui,
        wide: bool,
        shown: &[f64],
        stock: &[f64],
        dims: [usize; 3],
        xs: &[String],
        ys: &[String],
        digits: usize,
        marks: &HashMap<usize, Color32>,
    ) -> Option<Hit> {
        let page = |values: &[f64]| {
            let n = dims[0] * dims[1];
            let start = self.sel.z * n;
            (start..start + n)
                .filter(|i| marks.get(i) != Some(&FAULT))
                .map(|i| values[i])
                .collect::<Vec<f64>>()
        };
        let both: Vec<f64> = page(shown)
            .into_iter()
            .chain(page(stock))
            .filter(|v| v.is_finite())
            .collect();
        let range = both
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(*v), b.max(*v))
            });
        let none = HashMap::new();
        let mut hit = None;
        let grid =
            |ui: &mut Ui, salt: &str, values: &[f64], marks: &HashMap<usize, Color32>, sel| {
                Grid {
                    salt,
                    values,
                    stock,
                    dims,
                    z: self.sel.z,
                    xs,
                    ys,
                    digits,
                    range,
                    sel,
                    marks,
                    delta: false,
                }
                .show(ui)
            };
        if wide && dims[0] <= 12 {
            ui.columns(2, |cols| {
                Line::new().note("modified").size(11.0).show(&mut cols[0]);
                hit = grid(&mut cols[0], "modified", shown, marks, Some(self.sel));
                Line::new().note("stock").size(11.0).show(&mut cols[1]);
                grid(&mut cols[1], "stock", stock, &none, None);
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                let m = toggle(ui, "modified", !self.show_stock);
                if m.clicked() {
                    self.show_stock = false;
                }
                let st = toggle(ui, "stock", self.show_stock);
                st.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, "show stock")
                });
                if st.clicked() {
                    self.show_stock = true;
                }
            });
            egui::ScrollArea::horizontal()
                .id_salt("tuning grid")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if self.show_stock {
                        grid(ui, "stock", stock, &none, None);
                    } else {
                        hit = grid(ui, "modified", shown, marks, Some(self.sel));
                    }
                });
        }
        scale_bar(ui, range, digits);
        hit
    }

    fn hit(&mut self, hit: Hit, dims: [usize; 3]) {
        let z = self.sel.z;
        self.sel = match hit {
            Hit::Cell(x, y, true) => Selection::span(self.anchor, (x, y), z),
            Hit::Cell(x, y, false) => {
                self.anchor = (x, y);
                Selection::cell(x, y, z)
            }
            Hit::Row(y) => {
                self.anchor = (0, y);
                Selection::row(y, dims[0], z)
            }
            Hit::Column(x) => {
                self.anchor = (x, 0);
                Selection::column(x, dims[1], z)
            }
            Hit::All => {
                self.anchor = (0, 0);
                Selection::all(dims, z)
            }
        };
    }

    fn op_bar(&mut self, ui: &mut Ui, kind: Kind, preview: Option<&Result<Preview, String>>) {
        let ops: Vec<(OpKind, &str, Option<usize>)> = OpKind::ALL
            .iter()
            .filter(|o| kind != Kind::Scalar || o.needs_amount())
            .map(|o| (*o, o.name(), None))
            .collect();
        if !ops.iter().any(|(o, _, _)| *o == self.op) {
            self.op = OpKind::Set;
        }
        ui.add_space(4.0);
        segments(ui, &mut self.op, &ops);
        ui.add_space(4.0);
        let ready = matches!(preview, Some(Ok(p)) if p.refusal().is_none() && !p.changed.is_empty())
            || (!self.op.needs_amount() && matches!(preview, Some(Ok(p)) if p.refusal().is_none()));
        let mut go = false;
        ui.horizontal_wrapped(|ui| {
            if self.op.needs_amount() {
                let hint = match self.op {
                    OpKind::Multiply => "factor",
                    _ => "amount",
                };
                ui.allocate_ui(vec2(130.0, KEY_H), |ui| {
                    let r = field(ui, &mut self.amount, hint);
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = true;
                    }
                });
            }
            let cells = self.sel.count();
            let target = match kind {
                Kind::Scalar => "apply".to_string(),
                _ if cells == 1 => "apply to 1 cell".to_string(),
                _ => format!("apply to {cells} cells"),
            };
            let r = ui.add(Key::new(target).solid(READOUT).enabled(ready));
            r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ready, "apply"));
            if r.clicked() {
                go = true;
            }
        });
        match preview {
            None if self.op.needs_amount() => hint(
                ui,
                &format!("Type a number to {} the selection.", self.op.name()),
            ),
            None => {}
            Some(Err(e)) => status(ui, false, e),
            Some(Ok(p)) => {
                if let Some(f) = p.refusal() {
                    status(ui, false, &format!("refused, {}: {}", f.rule, f.message));
                } else if p.changed.is_empty() {
                    hint(ui, "This leaves every selected cell as it is.");
                } else {
                    let confirm = p.needs_confirm();
                    if confirm.is_empty() {
                        status(
                            ui,
                            true,
                            &format!("within limits, {} cells change", p.changed.len()),
                        );
                    } else {
                        let phrase = confirm[0].confirm.clone().unwrap_or_default();
                        note(
                            ui,
                            format!(
                                "{}. Saving needs the typed confirmation \"{phrase}\".",
                                confirm[0].message
                            ),
                            WARN,
                        );
                    }
                }
            }
        }
        if go && ready {
            self.apply();
            if self.op.needs_amount() {
                self.amount.clear();
            }
        }
    }

    fn findings_card(&self, ui: &mut Ui, name: &str, findings: Vec<calib::Finding>) {
        if findings.is_empty() {
            return;
        }
        let confirm: Vec<_> = findings
            .iter()
            .filter(|f| f.severity == Severity::Confirm)
            .collect();
        let warn: Vec<_> = findings
            .iter()
            .filter(|f| f.severity == Severity::Warn)
            .collect();
        card(
            ui,
            Some(if confirm.is_empty() { ETCH } else { WARN }),
            |ui| {
                Line::new().legend("checks on this parameter").show(ui);
            },
            |ui| {
                let mut phrases: Vec<String> = Vec::new();
                for f in confirm.iter().take(4) {
                    note(ui, &f.message, WARN);
                    if let Some(p) = &f.confirm
                        && !phrases.contains(p)
                    {
                        phrases.push(p.clone());
                    }
                }
                if confirm.len() > 4 {
                    hint(
                        ui,
                        &format!("and {} more cells past the soft limit", confirm.len() - 4),
                    );
                }
                for p in phrases {
                    hint(ui, &format!("Saving needs the typed confirmation \"{p}\"."));
                }
                for f in warn.iter().take(3) {
                    hint(ui, &f.message);
                }
                if warn.len() > 3 {
                    hint(
                        ui,
                        &format!("and {} more steps between neighbours", warn.len() - 3),
                    );
                }
                let _ = name;
            },
        );
    }

    fn compare(&mut self, ui: &mut Ui, wide: bool) {
        let Some(s) = &self.session else {
            return;
        };
        let review = match s.review() {
            Ok(r) => r,
            Err(e) => {
                status(ui, false, &e);
                return;
            }
        };
        let switches: Vec<(String, SwitchState, SwitchState)> = s
            .def
            .switches
            .iter()
            .filter_map(|w| {
                let (a, b) = s.switch(&w.name);
                (a != b).then(|| (w.name.clone(), a, b))
            })
            .collect();
        let mut open = None;
        let cells: usize = review.changes.iter().map(|c| c.cells.len()).sum();
        section(
            ui,
            "changes against stock",
            &format!(
                "{} parameters, {cells} cells, {} switches",
                review.changes.len(),
                switches.len()
            ),
            |ui| {
                if review.changes.is_empty() && switches.is_empty() {
                    note(ui, "Nothing differs from the stock image.", LEGEND);
                    return;
                }
                let cols: &[(&str, f32)] = if wide {
                    &[
                        ("parameter", 0.34),
                        ("cells", 0.12),
                        ("smallest", 0.18),
                        ("largest", 0.18),
                        ("most", 0.18),
                    ]
                } else {
                    &[("parameter", 0.46), ("cells", 0.16), ("largest", 0.38)]
                };
                let w = ui.available_width();
                let head = |ui: &mut Ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                    ui.painter().rect_filled(r, 0.0, WELL);
                    let mut x = r.left() + 6.0;
                    for (name, f) in cols {
                        ui.painter().text(
                            Pos2::new(x, r.center().y),
                            Align2::LEFT_CENTER,
                            name.to_uppercase(),
                            legend_font(10.5),
                            LEGEND,
                        );
                        x += w * f;
                    }
                };
                head(ui);
                for c in &review.changes {
                    let label = match &c.axis {
                        Some(a) => format!("{} axis {a}", c.parameter),
                        None => c.parameter.clone(),
                    };
                    let digits = s
                        .def
                        .parameter(&c.parameter)
                        .map(|p| decimals(&p.scaling))
                        .unwrap_or(2);
                    let (lo, hi) = c
                        .cells
                        .iter()
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| {
                            (a.min(d.delta), b.max(d.delta))
                        });
                    let most = c
                        .cells
                        .iter()
                        .filter_map(|d| d.percent)
                        .max_by(|a, b| a.abs().total_cmp(&b.abs()));
                    let largest = if lo.abs() > hi.abs() { lo } else { hi };
                    let texts: Vec<String> = if wide {
                        vec![
                            label.clone(),
                            c.cells.len().to_string(),
                            signed(lo, digits),
                            signed(hi, digits),
                            most.map(|p| format!("{} %", signed(p, 1)))
                                .unwrap_or_default(),
                        ]
                    } else {
                        vec![
                            label.clone(),
                            c.cells.len().to_string(),
                            signed(largest, digits),
                        ]
                    };
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                    let row_label = format!("compare {label}");
                    resp.widget_info(move || {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, row_label.clone())
                    });
                    let picked = self.compare_pick.as_deref() == Some(c.parameter.as_str())
                        && c.axis.is_none();
                    if picked {
                        ui.painter()
                            .rect_filled(r, 0.0, READOUT.gamma_multiply(0.12));
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, BAND);
                    }
                    if resp.clicked() && c.axis.is_none() {
                        open = Some(c.parameter.clone());
                    }
                    let mut x = r.left() + 6.0;
                    for (i, (t, (_, f))) in texts.iter().zip(cols.iter()).enumerate() {
                        let cell = Rect::from_min_max(
                            Pos2::new(x, r.top()),
                            Pos2::new(x + w * f - 6.0, r.bottom()),
                        );
                        let (font, ink) = if i == 0 {
                            (
                                egui::FontId::new(12.5, egui::FontFamily::Proportional),
                                VALUE,
                            )
                        } else {
                            (figure(11.0), READOUT)
                        };
                        ui.painter().with_clip_rect(cell).text(
                            Pos2::new(x, r.center().y),
                            Align2::LEFT_CENTER,
                            t,
                            font,
                            if i == 1 { VALUE } else { ink },
                        );
                        x += w * f;
                    }
                }
                for (name, a, b) in &switches {
                    Line::new()
                        .value(name.as_str())
                        .size(12.0)
                        .gap(10.0)
                        .note(format!("switch {} to", state_words(a)))
                        .set(state_words(b))
                        .size(11.0)
                        .show(ui);
                }
                let confirm = review.needed_confirmations();
                if !confirm.is_empty() {
                    ui.add_space(4.0);
                    for c in confirm {
                        note(
                            ui,
                            format!("Saving needs the typed confirmation \"{c}\"."),
                            WARN,
                        );
                    }
                }
            },
        );
        if let Some(p) = open {
            self.compare_pick = Some(p);
        }
        let Some(name) = self.compare_pick.clone() else {
            if !review.changes.is_empty() {
                hint(ui, "Pick a parameter to see the change in every cell.");
            }
            return;
        };
        let (Ok(table), Ok(stock)) = (s.table(&name), s.stock_values(&name)) else {
            return;
        };
        let Ok(p) = s.def.parameter(&name) else {
            return;
        };
        let digits = decimals(&p.scaling);
        let dims = s.dims(&name);
        let delta: Vec<f64> = table
            .values
            .iter()
            .zip(&stock)
            .map(|(a, b)| a - b)
            .collect();
        let biggest = delta.iter().fold(0.0f64, |m, d| m.max(d.abs()));
        let xs = axis_texts(table.axes.first(), dims[0]);
        let ys = if dims[1] > 1 {
            axis_texts(table.axes.get(1), dims[1])
        } else {
            vec![p.units.clone()]
        };
        let none = HashMap::new();
        let mut edit = false;
        section(
            ui,
            &format!("{name}, change per cell"),
            "modified minus stock",
            |ui| {
                for z in 0..dims[2] {
                    if dims[2] > 1 {
                        let zs = axis_texts(table.axes.get(2), dims[2]);
                        Line::new().note(zs[z].as_str()).size(11.0).show(ui);
                    }
                    egui::ScrollArea::horizontal()
                        .id_salt(("tuning delta", z))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            Grid {
                                salt: "delta",
                                values: &delta,
                                stock: &delta,
                                dims,
                                z,
                                xs: &xs,
                                ys: &ys,
                                digits,
                                range: (0.0, biggest.max(1e-9)),
                                sel: None,
                                marks: &none,
                                delta: true,
                            }
                            .show(ui);
                        });
                }
                if ui
                    .add(Key::new("edit this parameter").outline(VALUE))
                    .clicked()
                {
                    edit = true;
                }
            },
        );
        if edit {
            self.pick(Item::Parameter(name));
        }
    }

    pub fn save_modal(&mut self, ctx: &egui::Context, dir: &Path) {
        let Some(d) = self.save.as_mut() else {
            return;
        };
        let Some(s) = self.session.as_ref() else {
            self.save = None;
            return;
        };
        let review = s.review();
        let folder = save_dir(dir);
        let (mut close, mut go) = (false, false);
        let width = (ctx.content_rect().width() - 32.0).clamp(280.0, 500.0);
        let checksums = s.def.checksums.len();
        let modal = egui::Modal::new(egui::Id::unique("save tune"))
            .backdrop_color(Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(width);
                modal_title(ui, "Save tune");
                let w = ui.available_width();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height((ctx.content_rect().height() * 0.62).clamp(240.0, 640.0))
                    .show(ui, |ui| {
                        ui.set_max_width(w);
                        section(ui, "ECU", "the stock image is kept for this ECU", |ui| {
                            row(ui, "hardware", |ui| {
                                field(ui, &mut d.hardware, "hardware number");
                            });
                            row(ui, "software", |ui| {
                                field(ui, &mut d.software, "software number");
                            });
                            row(ui, "VIN", |ui| {
                                field(ui, &mut d.vin, "VIN");
                            });
                        });
                        ui.add_space(8.0);
                        section(ui, "checks", "run again on the whole image", |ui| {
                            match &review {
                                Err(e) => status(ui, false, e),
                                Ok(r) => {
                                    for f in r.refusals().take(3) {
                                        status(ui, false, &format!("{}: {}", f.parameter, f.message));
                                    }
                                    if r.refusals().next().is_none() && d.typed.is_empty() {
                                        status(ui, true, "every change is inside its limits");
                                    }
                                    for (phrase, typed) in d.typed.iter_mut() {
                                        if let Some(f) = r
                                            .findings
                                            .iter()
                                            .find(|f| f.confirm.as_deref() == Some(phrase.as_str()))
                                        {
                                            note(ui, format!("{}: {}", f.parameter, f.message), WARN);
                                        }
                                        Line::new()
                                            .note(format!("Type \"{phrase}\" to confirm."))
                                            .size(11.5)
                                            .wrapped(ui);
                                        field(ui, typed, phrase);
                                        if !typed.trim().is_empty() && typed.trim() != phrase {
                                            status(ui, false, &format!("that is not \"{phrase}\""));
                                        }
                                        ui.add_space(4.0);
                                    }
                                    let warns = r
                                        .findings
                                        .iter()
                                        .filter(|f| f.severity == Severity::Warn)
                                        .count();
                                    if warns > 0 {
                                        hint(
                                            ui,
                                            &format!(
                                                "{warns} steps between neighbouring cells are larger than in the stock map. They are allowed."
                                            ),
                                        );
                                    }
                                }
                            }
                        });
                        ui.add_space(8.0);
                        section(ui, "tune file", "image and record", |ui| {
                            Line::new()
                                .note("folder")
                                .column(ui, 70.0)
                                .value(folder.join("tunes").display().to_string())
                                .size(11.0)
                                .wrapped(ui);
                            match checksums {
                                0 => note(
                                    ui,
                                    "The definition names no checksum. The tune is saved, but it cannot be flashed.",
                                    WARN,
                                ),
                                n => status(
                                    ui,
                                    true,
                                    &format!("{n} checksum blocks are corrected and verified on save"),
                                ),
                            }
                            hint(
                                ui,
                                "The record holds the stock image hash, the definition hash, the new image hash and every changed cell.",
                            );
                        });
                        if let Some(p) = &d.problem {
                            ui.add_space(6.0);
                            status(ui, false, p);
                        }
                    });
                let refused = review.as_ref().map(|r| r.refusals().next().is_some()).unwrap_or(true);
                let typed = d.typed.iter().all(|(p, t)| t.trim() == p);
                let named = [&d.hardware, &d.software, &d.vin]
                    .iter()
                    .all(|v| !v.trim().is_empty());
                let ready = !refused && typed && named;
                footer(ui, |ui| {
                    if ui
                        .add(
                            Key::new("write tune file")
                                .solid(READOUT)
                                .min_width(130.0)
                                .enabled(ready),
                        )
                        .clicked()
                    {
                        go = true;
                    }
                    if ui
                        .add(Key::new("cancel").outline(VALUE).min_width(100.0))
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        if modal.should_close() && !go {
            close = true;
        }
        if go {
            self.write(&folder);
        } else if close {
            self.save = None;
        }
    }

    fn write(&mut self, folder: &Path) {
        let (Some(d), Some(s)) = (self.save.as_mut(), self.session.as_mut()) else {
            return;
        };
        let identity = EcuIdentity {
            hardware: d.hardware.trim().to_string(),
            software: d.software.trim().to_string(),
            vin: d.vin.trim().to_string(),
        };
        let typed: Vec<String> = d.typed.iter().map(|(_, t)| t.trim().to_string()).collect();
        match s.save(folder, &identity, &typed) {
            Ok(saved) => {
                self.note = Some(Ok(format!("saved {}", file_name(&saved.image))));
                self.saved = Some(saved);
                self.identity = identity;
                self.save = None;
            }
            Err(e) => d.problem = Some(e),
        }
    }
}

pub fn save_dir(dir: &Path) -> PathBuf {
    dir.join("tuning")
}

fn limits_words(r: (Option<f64>, Option<f64>, Option<f64>, Option<f64>), units: &str) -> String {
    let (min, max, soft_min, soft_max) = r;
    let span = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => Some(format!("{} to {}", trimmed(a, 3), trimmed(b, 3))),
        (Some(a), None) => Some(format!("at least {}", trimmed(a, 3))),
        (None, Some(b)) => Some(format!("at most {}", trimmed(b, 3))),
        (None, None) => None,
    };
    let mut out = Vec::new();
    if let Some(h) = span(min, max) {
        out.push(format!("{h} {units}").trim().to_string());
    }
    if let Some(s) = span(soft_min, soft_max) {
        out.push(format!("soft {s}"));
    }
    out.join(", ")
}

fn scale_bar(ui: &mut Ui, range: (f64, f64), digits: usize) {
    if !range.0.is_finite() || !range.1.is_finite() {
        return;
    }
    ui.horizontal(|ui| {
        Line::new()
            .note(trimmed(range.0, digits))
            .size(10.5)
            .show(ui);
        let (r, _) = ui.allocate_exact_size(vec2(120.0, 8.0), Sense::hover());
        let steps = 24;
        for i in 0..steps {
            let a = r.left() + r.width() * i as f32 / steps as f32;
            let b = r.left() + r.width() * (i + 1) as f32 / steps as f32;
            ui.painter().rect_filled(
                Rect::from_min_max(Pos2::new(a, r.top()), Pos2::new(b, r.bottom())),
                0.0,
                heat(i as f32 / (steps - 1) as f32).gamma_multiply(0.6),
            );
        }
        Line::new()
            .note(trimmed(range.1, digits))
            .size(10.5)
            .show(ui);
        ui.add_space(8.0);
        Line::new()
            .note("amber figures are modified")
            .size(10.5)
            .show(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuning::number;

    #[test]
    fn numbers_are_shown_without_a_minus_zero() {
        assert_eq!(figure_text(-0.0001, 2), "0.00");
        assert_eq!(signed(0.5, 1), "+0.5");
        assert_eq!(signed(-0.5, 1), "-0.5");
        assert_eq!(trimmed(12.50, 2), "12.5");
        assert_eq!(number("+1,5"), Some(1.5));
    }
}
