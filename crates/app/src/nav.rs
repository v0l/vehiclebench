use egui::{
    Align2, Color32, Context, Frame, Id, Margin, Modal, Rect, Role, Sense, Stroke, Ui, Vec2,
    WidgetInfo, vec2,
};
use egui_bench::prelude::*;

pub const WIDE_MIN: f32 = 700.0;
pub const TAP_H: f32 = 44.0;
pub const BAR_H: f32 = 56.0;
pub const BAR_MAX: usize = 5;
const TRAIL_MAX: usize = 8;
const SHEET_PAD: i8 = 12;

pub type Item<T> = (T, &'static str);

pub struct Group<T: 'static> {
    pub label: &'static str,
    pub items: &'static [Item<T>],
}

pub struct Map<T: 'static> {
    pub bar: &'static [Item<T>],
    pub groups: &'static [Group<T>],
}

impl<T: Copy + PartialEq + 'static> Map<T> {
    pub fn bar_items(&self) -> &'static [Item<T>] {
        &self.bar[..self.bar.len().min(BAR_MAX - 1)]
    }

    pub fn on_bar(&self, id: T) -> bool {
        self.bar_items().iter().any(|(b, _)| *b == id)
    }

    pub fn title(&self, id: T) -> &'static str {
        self.groups
            .iter()
            .flat_map(|g| g.items.iter())
            .find(|(t, _)| *t == id)
            .map(|(_, l)| *l)
            .unwrap_or("")
    }

    pub fn sheet_groups(&self) -> Vec<(&'static str, Vec<Item<T>>)> {
        self.groups
            .iter()
            .map(|g| {
                let rest: Vec<Item<T>> = g
                    .items
                    .iter()
                    .copied()
                    .filter(|(t, _)| !self.on_bar(*t))
                    .collect();
                (g.label, rest)
            })
            .filter(|(_, rest)| !rest.is_empty())
            .collect()
    }
}

pub fn narrow(width: f32) -> bool {
    width < WIDE_MIN
}

pub struct Nav<T> {
    sheet: bool,
    trail: Vec<T>,
}

impl<T> Default for Nav<T> {
    fn default() -> Self {
        Nav {
            sheet: false,
            trail: Vec::new(),
        }
    }
}

fn tap(ui: &mut Ui, rect: Rect, name: &str, on: bool) -> bool {
    let id = ui.scope_id().with(("nav tap", name));
    let response = ui.interact(rect, id, Sense::click());
    let name = format!("open {name}");
    response.widget_info(move || WidgetInfo::selected(Role::Button, true, on, name.clone()));
    response.clicked()
}

fn centred(ui: &Ui, rect: Rect, text: &str, colour: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_uppercase(), legend_font(12.0), colour);
    let at = rect.center() - galley.size() * 0.5;
    ui.painter().galley(at, galley, colour);
}

fn sheet_row(ui: &mut Ui, label: &str, on: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TAP_H), Sense::hover());
    let clicked = tap(ui, rect, label, on);
    let fill = if ui.rect_contains_pointer(rect) {
        BAND
    } else {
        WELL
    };
    ui.painter().rect_filled(rect, 2.0, fill);
    ui.painter()
        .rect_stroke(rect, 2.0, Stroke::new(1.0, ETCH), egui::StrokeKind::Inside);
    if on {
        let rail = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
        ui.painter().rect_filled(rail, 0.0, READOUT);
    }
    let colour = if on { VALUE } else { LEGEND };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_uppercase(), legend_font(13.0), colour);
    let at = egui::pos2(rect.left() + 14.0, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(at, galley, colour);
    clicked
}

impl<T: Copy + PartialEq + 'static> Nav<T> {
    pub fn sheet_open(&self) -> bool {
        self.sheet
    }

    pub fn go(&mut self, current: &mut T, to: T) {
        if *current != to {
            if self.trail.len() == TRAIL_MAX {
                self.trail.remove(0);
            }
            self.trail.push(*current);
            *current = to;
        }
        self.sheet = false;
    }

    pub fn can_back(&self, map: &Map<T>, current: T) -> bool {
        self.sheet || (!map.on_bar(current) && !self.trail.is_empty())
    }

    pub fn back(&mut self, current: &mut T) -> bool {
        if self.sheet {
            self.sheet = false;
            return true;
        }
        match self.trail.pop() {
            Some(previous) => {
                *current = previous;
                true
            }
            None => false,
        }
    }

    pub fn bar(&mut self, ui: &mut Ui, map: &Map<T>, current: &mut T) {
        let items = map.bar_items();
        let slots = items.len() + 1;
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, BAR_H), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, PANEL);
        ui.painter()
            .line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, ETCH));
        let slot_w = width / slots as f32;
        let mut chosen = None;
        for i in 0..slots {
            let slot =
                Rect::from_min_size(rect.min + vec2(i as f32 * slot_w, 0.0), vec2(slot_w, BAR_H));
            let (label, on) = match items.get(i) {
                Some((t, l)) => (*l, *t == *current && !self.sheet),
                None => ("more", self.sheet || !map.on_bar(*current)),
            };
            if tap(ui, slot, label, on) {
                chosen = Some(items.get(i).map(|(t, _)| *t));
            }
            if on {
                let mark = Rect::from_min_size(slot.min, vec2(slot_w, 2.0));
                ui.painter().rect_filled(mark, 0.0, READOUT);
            }
            centred(ui, slot, label, if on { VALUE } else { LEGEND });
        }
        match chosen {
            Some(Some(to)) => self.go(current, to),
            Some(None) => self.sheet = !self.sheet,
            None => {}
        }
    }

    pub fn sheet(&mut self, ctx: &Context, map: &Map<T>, current: &mut T, notes: &[(&str, &str)]) {
        if !self.sheet {
            return;
        }
        let id = Id::unique("nav sheet");
        let screen = ctx.content_rect();
        let area = Modal::default_area(id).anchor(Align2::CENTER_BOTTOM, Vec2::ZERO);
        let frame = Frame::NONE
            .fill(PANEL)
            .stroke(Stroke::new(1.0, ETCH))
            .inner_margin(Margin::same(SHEET_PAD));
        let mut chosen = None;
        let mut close = false;
        let modal = Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(screen.width() - 2.0 * SHEET_PAD as f32 - 2.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(legend("more"));
                egui::ScrollArea::vertical()
                    .max_height(screen.height() * 0.88)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for (group, items) in map.sheet_groups() {
                            ui.add_space(4.0);
                            ui.label(legend(group));
                            if let Some((_, note)) = notes.iter().find(|(g, _)| *g == group) {
                                hint(ui, note);
                            }
                            for (t, label) in items {
                                if sheet_row(ui, label, t == *current) {
                                    chosen = Some(t);
                                }
                            }
                        }
                    });
                ui.add_space(4.0);
                if sheet_row(ui, "close", false) {
                    close = true;
                }
            });
        if let Some(to) = chosen {
            self.go(current, to);
        } else if close || modal.should_close() {
            self.sheet = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum T {
        A,
        B,
        C,
        D,
        E,
        F,
        G,
    }

    const MAP: Map<T> = Map {
        bar: &[
            (T::A, "a"),
            (T::B, "b"),
            (T::C, "c"),
            (T::D, "d"),
            (T::E, "e"),
        ],
        groups: &[
            Group {
                label: "one",
                items: &[(T::A, "a"), (T::B, "b"), (T::F, "f")],
            },
            Group {
                label: "two",
                items: &[(T::C, "c"), (T::D, "d"), (T::E, "e"), (T::G, "g")],
            },
        ],
    };

    #[test]
    fn the_bar_keeps_a_slot_for_more() {
        assert_eq!(MAP.bar_items().len(), BAR_MAX - 1);
        assert!(!MAP.on_bar(T::E));
    }

    #[test]
    fn the_sheet_lists_what_the_bar_does_not() {
        let rest: Vec<T> = MAP
            .sheet_groups()
            .into_iter()
            .flat_map(|(_, i)| i.into_iter().map(|(t, _)| t))
            .collect();
        assert_eq!(rest, vec![T::F, T::E, T::G]);
    }

    #[test]
    fn back_walks_the_trail_and_closes_the_sheet_first() {
        let mut nav = Nav::default();
        let mut now = T::A;
        nav.go(&mut now, T::F);
        nav.go(&mut now, T::G);
        nav.sheet = true;
        assert!(nav.back(&mut now));
        assert_eq!(now, T::G);
        assert!(nav.back(&mut now));
        assert_eq!(now, T::F);
        assert!(nav.back(&mut now));
        assert_eq!(now, T::A);
        assert!(!nav.back(&mut now));
    }

    #[test]
    fn narrow_follows_the_breakpoint() {
        assert!(narrow(390.0) && narrow(412.0) && narrow(WIDE_MIN - 1.0));
        assert!(!narrow(WIDE_MIN) && !narrow(1280.0));
    }
}
