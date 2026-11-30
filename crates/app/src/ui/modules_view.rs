use std::time::SystemTime;

use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use egui_bench::prelude::*;
use modules::{Module, Scan, Sort, Speaks, State};

use super::{App, Pick};
use crate::export::file_stamp;
use crate::worker::{Command, ModuleDetail};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModulesView {
    List,
    Map,
}

pub const AUTO_PROFILE: &str = "auto";
const ROW: f32 = 30.0;
const WIDE: f32 = 720.0;
const BOX_W: f32 = 150.0;
const BOX_H: f32 = 44.0;
const GAP: f32 = 10.0;
const TRUNK: f32 = 28.0;

pub fn state_tint(m: &Module) -> Color32 {
    match m.state {
        State::NoAnswer => LEGEND,
        State::Faults if m.faults.is_some_and(|f| f.confirmed > 0) => FAULT,
        State::Faults => WARN,
        State::Ok => OK,
    }
}

fn clipped(
    p: &egui::Painter,
    r: Rect,
    at: Pos2,
    align: Align2,
    text: &str,
    font: egui::FontId,
    col: Color32,
) {
    p.with_clip_rect(r.intersect(p.clip_rect()))
        .text(at, align, text, font, col);
}

fn badge(p: &egui::Painter, centre_left: Pos2, m: &Module) -> f32 {
    let text = match m.state {
        State::NoAnswer => "no answer".to_string(),
        _ => m.faults_text(),
    };
    let tint = state_tint(m);
    let lit = m.state == State::Faults;
    let galley = p.layout_no_wrap(text, figure(11.0), if lit { tint } else { LEGEND });
    let size = galley.size() + vec2(12.0, 6.0);
    let r = Rect::from_min_size(Pos2::new(centre_left.x, centre_left.y - size.y / 2.0), size);
    if lit {
        p.rect_filled(r, 2.0, tint.gamma_multiply(0.18));
        p.rect_stroke(r, 2.0, Stroke::new(1.0, tint), StrokeKind::Inside);
    }
    p.galley(r.center() - galley.size() / 2.0, galley, tint);
    size.x
}

fn protocol(m: &Module) -> String {
    modules::protocol_text(m)
}

impl App {
    pub(super) fn scan_modules(&mut self) {
        if self.connected().is_none() || self.modules_busy {
            return;
        }
        self.modules_busy = true;
        self.modules_progress = None;
        let profile = match self.modules_profile.as_str() {
            AUTO_PROFILE => None,
            other => Some(other.to_string()),
        };
        self.worker.send(Command::ScanModules { profile });
    }

    pub(super) fn stop_modules(&mut self) {
        self.worker.cancel_scan();
    }

    pub(super) fn open_module(&mut self, m: &Module) {
        self.module_open = Some(m.request);
        self.module_detail = None;
        if m.answered() {
            self.module_detail_busy = true;
            self.worker.send(Command::ModuleDetail(Box::new(m.clone())));
        }
    }

    pub(super) fn take_module_detail(&mut self, d: ModuleDetail) {
        if self.module_open == Some(d.request) {
            self.module_detail = Some(d);
        }
        self.module_detail_busy = false;
    }

    pub fn export_modules(&mut self, dir: &std::path::Path) {
        let Some(scan) = &self.modules else {
            return;
        };
        let stamp = file_stamp(SystemTime::now());
        let adapter = self
            .connected()
            .map(|c| format!("{} on {}", c.adapter.title(), c.link))
            .unwrap_or_else(|| scan.link.clone());
        let sheet = modules::Sheet {
            scan,
            date: modules::utc_stamp(SystemTime::now()),
            adapter,
        };
        let csv = dir.join(format!("modules-{stamp}.csv"));
        let report = dir.join(format!("modules-{stamp}.md"));
        let written = std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(&csv, modules::csv(scan)))
            .and_then(|_| std::fs::write(&report, modules::report(&sheet)))
            .map(|_| (csv.clone(), report.clone()))
            .map_err(|e| format!("could not write to {}: {e}", dir.display()));
        self.modules_note = Some(written);
    }

    pub(super) fn modules_view(&mut self, ui: &mut Ui) {
        if self.connected().is_none() {
            self.not_connected(ui, "list the control units");
            return;
        }
        self.modules_toolbar(ui);
        let Some(scan) = self.modules.clone() else {
            if !self.modules_busy {
                section(ui, "control units", "", |ui| {
                    note(
                        ui,
                        "Scan to list every control unit the car has: who answers on 7DF and 18DB33F1, then a sweep of the standard diagnostic addresses. Each one is asked for its identity and its fault count. Nothing is written.",
                        LEGEND,
                    );
                });
            }
            return;
        };
        self.modules_summary(ui, &scan);
        let mut view = self.modules_view_kind;
        let n = scan.modules.len();
        segments(
            ui,
            &mut view,
            &[
                (ModulesView::List, "list", Some(n)),
                (ModulesView::Map, "network map", Some(scan.buses.len())),
            ],
        );
        self.modules_view_kind = view;
        ui.add_space(4.0);
        let clicked = match view {
            ModulesView::List => self.module_list(ui, &scan),
            ModulesView::Map => module_map(ui, &scan),
        };
        if let Some(req) = clicked
            && let Some(m) = scan.module(req)
        {
            let m = m.clone();
            self.open_module(&m);
        }
        if !scan.notes.is_empty() {
            for n in &scan.notes {
                hint(ui, n);
            }
        }
    }

    fn modules_toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.modules_busy {
                if ui
                    .add(Key::new("stop scan").outline(FAULT).min_width(120.0))
                    .clicked()
                {
                    self.stop_modules();
                }
            } else if ui
                .add(
                    Key::new(if self.modules.is_some() {
                        "scan again"
                    } else {
                        "scan modules"
                    })
                    .solid(READOUT)
                    .min_width(130.0),
                )
                .clicked()
            {
                self.scan_modules();
            }
            let mut options: Vec<(String, String)> = vec![
                (AUTO_PROFILE.into(), "profile: by VIN or network".into()),
                ("none".into(), "profile: none".into()),
            ];
            options.extend(
                modules::shipped()
                    .into_iter()
                    .map(|p| (p.profile.id.clone(), format!("profile: {}", p.profile.id))),
            );
            ui.allocate_ui(vec2(230.0_f32.min(ui.available_width()), KEY_H), |ui| {
                choice(ui, "scan profile", &mut self.modules_profile, options);
            });
            if self.modules.is_some()
                && !self.modules_busy
                && ui
                    .add(Key::new("export").outline(VALUE).min_width(100.0))
                    .on_hover_text("Save the list as CSV and a job sheet report")
                    .clicked()
            {
                self.browser = Some((
                    Pick::ModuleExport,
                    Browser::new("Save the module list in", self.dir.clone()).folders(true),
                ));
            }
        });
        if self.modules_busy {
            match &self.modules_progress {
                Some(p) => progress(
                    ui,
                    p.stage.label(),
                    p.done as f32,
                    Some(p.total.max(1) as f32),
                    &p.line(),
                ),
                None => progress(ui, "scan", 0.0, None, "starting"),
            }
            hint(
                ui,
                "One request at a time, a short wait per address. Stop keeps what was read so far.",
            );
        }
        match &self.modules_note {
            Some(Ok((csv, report))) => status(
                ui,
                true,
                &format!("saved {} and {}", csv.display(), report.display()),
            ),
            Some(Err(e)) => status(ui, false, e),
            None => {}
        }
    }

    fn modules_summary(&self, ui: &mut Ui, scan: &Scan) {
        let faults = scan
            .modules
            .iter()
            .filter(|m| m.state == State::Faults)
            .count();
        let mut items = vec![
            ("answered", scan.answered().to_string(), TRACE),
            (
                "with faults",
                faults.to_string(),
                if faults > 0 { FAULT } else { OK },
            ),
            ("faults", scan.total_faults().to_string(), TRACE),
        ];
        if scan.silent() > 0 {
            items.push(("no answer", scan.silent().to_string(), LEGEND));
        }
        readouts(ui, &items);
        let mut facts = Vec::new();
        if let Some(v) = &scan.vin {
            facts.push(format!("VIN {v}"));
        }
        facts.push(format!(
            "profile {}",
            scan.profile.as_deref().unwrap_or("none")
        ));
        facts.push(format!(
            "{} requests in {:.1} s",
            scan.requests,
            scan.millis as f64 / 1000.0
        ));
        hint(ui, &facts.join(", "));
        if scan.cancelled {
            status(
                ui,
                false,
                "stopped before the end: the list is what was read so far",
            );
        }
    }

    fn module_list(&mut self, ui: &mut Ui, scan: &Scan) -> Option<isotp::CanId> {
        let mut sort = self.modules_sort;
        ui.horizontal_wrapped(|ui| {
            Line::new().legend("sort").show(ui);
            segments(
                ui,
                &mut sort,
                &[
                    (Sort::Address, "address", None),
                    (Sort::Faults, "faults", None),
                ],
            );
        });
        self.modules_sort = sort;
        let rows = modules::sorted(&scan.modules, sort);
        if ui.available_width() >= WIDE {
            wide_list(ui, &rows)
        } else {
            narrow_list(ui, &rows)
        }
    }

    pub(super) fn module_dialog(&mut self, ctx: &egui::Context) {
        let Some(req) = self.module_open else {
            return;
        };
        let Some(m) = self.modules.as_ref().and_then(|s| s.module(req)).cloned() else {
            self.module_open = None;
            return;
        };
        let (mut close, mut again) = (false, false);
        let mut to_coding = None;
        let coding_file = self
            .coding
            .modules
            .iter()
            .position(|c| c.ecu == m.request)
            .map(|i| {
                (
                    i,
                    self.coding.modules[i].title.clone(),
                    self.coding.modules[i].settings.len(),
                )
            });
        let width = (ctx.content_rect().width() - 32.0).clamp(300.0, 600.0);
        let detail = self.module_detail.clone();
        let busy = self.module_detail_busy;
        let r = egui::Modal::new(egui::Id::unique("module detail"))
            .backdrop_color(Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(width);
                modal_title(ui, &format!("{} at {}", m.name, m.address()));
                let w = ui.available_width();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height((ctx.content_rect().height() * 0.7).clamp(260.0, 640.0))
                    .show(ui, |ui| {
                        ui.set_max_width(w);
                        module_identity(ui, &m);
                        ui.add_space(8.0);
                        module_codes(ui, &m, detail.as_ref(), busy);
                        ui.add_space(8.0);
                        module_live(ui, &m, detail.as_ref(), busy);
                        ui.add_space(8.0);
                        section(ui, "coding", "adaptations and coding", |ui| match &coding_file {
                            Some((i, title, n)) => {
                                hint(
                                    ui,
                                    &format!(
                                        "The coding file {title} has {n} settings for this module. Read and change them in the coding tab."
                                    ),
                                );
                                if ui
                                    .add(Key::new("open in coding").outline(READOUT).min_width(120.0))
                                    .clicked()
                                {
                                    to_coding = Some(*i);
                                }
                            }
                            None => hint(
                                ui,
                                "No coding file covers this module. Import one in the coding tab to read and change its settings.",
                            ),
                        });
                    });
                footer(ui, |ui| {
                    if ui
                        .add(
                            Key::new("read again")
                                .solid(READOUT)
                                .min_width(110.0)
                                .enabled(m.answered() && !busy),
                        )
                        .clicked()
                    {
                        again = true;
                    }
                    if ui
                        .add(Key::new("close").outline(VALUE).min_width(100.0))
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        if r.should_close() {
            close = true;
        }
        if again {
            self.open_module(&m);
        }
        if let Some(i) = to_coding {
            if i != self.coding.picked {
                self.coding.picked = i;
                self.coding.reset();
            }
            self.tab = super::Tab::Coding;
            close = true;
        }
        if close {
            self.module_open = None;
            self.module_detail = None;
        }
    }
}

fn module_identity(ui: &mut Ui, m: &Module) {
    let source = match m.name_from {
        modules::NameFrom::Ecu => "the module's own name",
        modules::NameFrom::Profile => "the name from the scan profile",
        modules::NameFrom::Unknown => "no name was given",
    };
    section(ui, "identity", source, |ui| {
        reading(ui, "request", m.request.hex());
        reading(ui, "response", m.response.hex());
        reading(ui, "bus", m.bus.clone());
        reading(ui, "protocol", protocol(m));
        if let Some(p) = &m.profile_name
            && *p != m.name
        {
            reading(ui, "profile name", p.clone());
        }
        if !m.answered() {
            status(
                ui,
                false,
                "no answer: the scan profile lists it, it did not reply",
            );
            return;
        }
        for i in &m.identity {
            let label = format!("{} {:04X}", i.label, i.did);
            match &i.value {
                modules::IdValue::Read(v) => Line::new()
                    .legend(&label)
                    .column(ui, LABEL_W + 30.0)
                    .measured(v.clone())
                    .size(12.0)
                    .wrapped(ui),
                other => Line::new()
                    .legend(&label)
                    .column(ui, LABEL_W + 30.0)
                    .note(other.shown())
                    .size(11.0)
                    .wrapped(ui),
            };
        }
        if m.speaks == Some(Speaks::ObdOnly) {
            hint(
                ui,
                "This module answers only the legislated OBD services, so it has no identity identifiers.",
            );
        }
        for n in &m.notes {
            hint(ui, n);
        }
    });
}

fn module_codes(ui: &mut Ui, m: &Module, d: Option<&ModuleDetail>, busy: bool) {
    let note = match m.speaks {
        Some(Speaks::Uds) => "UDS 19 02, every status",
        Some(Speaks::Kwp) => "KWP 18 02",
        Some(Speaks::ObdOnly) => "OBD mode 03",
        _ => "",
    };
    section(ui, "fault codes", note, |ui| {
        if !m.answered() {
            hint(ui, "Nothing to read from a module that does not answer.");
            return;
        }
        match (d, busy) {
            (None, true) => status(ui, true, "reading this module's codes"),
            (None, false) => {}
            (Some(d), _) => match &d.codes {
                Err(e) => status(ui, false, e),
                Ok(list) if list.is_empty() => status(ui, true, "no codes stored"),
                Ok(list) => {
                    for c in list {
                        let status = c.status.map(|s| format!("status {s:02X}"));
                        Line::new()
                            .legend(&c.code)
                            .column(ui, LABEL_W + 30.0)
                            .measured(c.meaning.clone())
                            .size(11.5)
                            .gap(8.0)
                            .note(status.unwrap_or_default())
                            .size(10.5)
                            .wrapped(ui);
                    }
                }
            },
        }
        if let Some(p) = &m.faults_problem {
            status(ui, false, &format!("count: {p}"));
        }
    });
}

fn module_live(ui: &mut Ui, m: &Module, d: Option<&ModuleDetail>, busy: bool) {
    section(ui, "live data", "OBD service 01 from this module", |ui| {
        if !m.obd {
            hint(ui, "This module does not answer OBD service 01.");
            return;
        }
        match (d, busy) {
            (None, true) => status(ui, true, "reading live data"),
            (None, false) => {}
            (Some(d), _) => match &d.live {
                Err(e) => status(ui, false, e),
                Ok(list) if list.is_empty() => hint(ui, "No value this build has a formula for."),
                Ok(list) => {
                    for r in list {
                        let v = format!("{:.1} {}", r.value, r.unit);
                        Line::new()
                            .legend(&r.name.to_lowercase())
                            .column(ui, LABEL_W + 60.0)
                            .measured(v)
                            .size(12.0)
                            .elided(ui);
                    }
                }
            },
        }
    });
}

fn row_click(ui: &mut Ui, r: Rect, m: &Module) -> egui::Response {
    let resp = ui.interact(r, ui.scope_id().with(("module", m.request)), Sense::click());
    let label = format!("open {}", m.request.hex());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    resp
}

fn wide_list(ui: &mut Ui, rows: &[&Module]) -> Option<isotp::CanId> {
    let w = ui.available_width();
    let cols: [(&str, f32); 7] = [
        ("address", 0.14),
        ("name", 0.22),
        ("part", 0.17),
        ("software", 0.11),
        ("faults", 0.10),
        ("protocol", 0.10),
        ("bus", 0.16),
    ];
    let (head, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    let p = ui.painter_at(head);
    p.rect_filled(head, 0.0, WELL);
    let mut x = head.left() + 10.0;
    let mut starts = Vec::new();
    for (name, frac) in cols {
        starts.push(x);
        p.text(
            Pos2::new(x, head.center().y),
            Align2::LEFT_CENTER,
            name.to_uppercase(),
            legend_font(10.5),
            LEGEND,
        );
        x += frac * (w - 10.0);
    }
    let width_of = |i: usize| cols[i].1 * (w - 10.0) - 8.0;
    let mut clicked = None;
    for (i, m) in rows.iter().enumerate() {
        let (r, _) = ui.allocate_exact_size(vec2(w, ROW), Sense::hover());
        let resp = row_click(ui, r, m);
        let p = ui.painter_at(r);
        let bg = if resp.hovered() {
            BAND
        } else if i % 2 == 1 {
            WELL.gamma_multiply(0.6)
        } else {
            Color32::TRANSPARENT
        };
        p.rect_filled(r, 0.0, bg);
        p.rect_filled(
            Rect::from_min_size(r.min, vec2(3.0, r.height())),
            0.0,
            state_tint(m),
        );
        let quiet = !m.answered();
        let main = if quiet { LEGEND } else { VALUE };
        let read = if quiet { LEGEND } else { TRACE };
        let y = r.center().y;
        let cell = |i: usize| {
            Rect::from_min_size(Pos2::new(starts[i], r.top()), vec2(width_of(i), r.height()))
        };
        let put = |i: usize, text: &str, font: egui::FontId, col: Color32| {
            clipped(
                &p,
                cell(i),
                Pos2::new(starts[i], y),
                Align2::LEFT_CENTER,
                text,
                font,
                col,
            );
        };
        put(0, &m.address(), figure(12.0), main);
        let name_col = if m.name_from == modules::NameFrom::Unknown {
            LEGEND
        } else {
            main
        };
        put(1, &m.name, legend_font(12.5), name_col);
        put(2, m.part().unwrap_or(""), figure(11.5), read);
        put(3, m.software().unwrap_or(""), figure(11.5), read);
        badge(&p, Pos2::new(starts[4], y), m);
        put(5, &protocol(m), legend_font(11.5), LEGEND);
        put(6, &m.bus, legend_font(11.5), LEGEND);
        if resp.clicked() {
            clicked = Some(m.request);
        }
    }
    clicked
}

fn narrow_list(ui: &mut Ui, rows: &[&Module]) -> Option<isotp::CanId> {
    let w = ui.available_width();
    let mut clicked = None;
    for m in rows {
        let (r, _) = ui.allocate_exact_size(vec2(w, 52.0), Sense::hover());
        let resp = row_click(ui, r, m);
        let p = ui.painter_at(r);
        p.rect_filled(r, 2.0, if resp.hovered() { BAND } else { PANEL });
        p.rect_stroke(r, 2.0, Stroke::new(1.0, ETCH), StrokeKind::Inside);
        p.rect_filled(
            Rect::from_min_size(r.min, vec2(3.0, r.height())),
            0.0,
            state_tint(m),
        );
        let quiet = !m.answered();
        let main = if quiet { LEGEND } else { VALUE };
        let left = r.left() + 12.0;
        let top = r.top() + 15.0;
        let bottom = r.bottom() - 14.0;
        let badge_w = {
            let text = m.faults_text();
            p.layout_no_wrap(text, figure(11.0), LEGEND).size().x + 12.0
        };
        let name_r = Rect::from_min_max(
            Pos2::new(left, r.top()),
            Pos2::new(r.right() - badge_w - 14.0, r.center().y),
        );
        clipped(
            &p,
            name_r,
            Pos2::new(left, top),
            Align2::LEFT_CENTER,
            &m.name,
            legend_font(13.0),
            main,
        );
        badge(&p, Pos2::new(r.right() - badge_w - 8.0, top), m);
        let line = format!(
            "{}  {}  {}",
            m.address(),
            protocol(m),
            m.part().unwrap_or(&m.bus)
        );
        let low = Rect::from_min_max(
            Pos2::new(left, r.center().y),
            Pos2::new(r.right() - 8.0, r.bottom()),
        );
        clipped(
            &p,
            low,
            Pos2::new(left, bottom),
            Align2::LEFT_CENTER,
            &line,
            figure(11.0),
            LEGEND,
        );
        if resp.clicked() {
            clicked = Some(m.request);
        }
        ui.add_space(4.0);
    }
    clicked
}

fn module_box(ui: &mut Ui, r: Rect, m: &Module) -> bool {
    let resp = row_click(ui, r, m);
    let p = ui.painter();
    let tint = state_tint(m);
    let fill = if resp.hovered() {
        BAND
    } else if m.answered() {
        PANEL
    } else {
        WELL
    };
    p.rect_filled(r, 2.0, fill);
    p.rect_stroke(
        r,
        2.0,
        Stroke::new(
            1.0,
            tint.gamma_multiply(if m.answered() { 0.9 } else { 0.5 }),
        ),
        StrokeKind::Inside,
    );
    p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), 3.0)), 0.0, tint);
    let main = if m.answered() { VALUE } else { LEGEND };
    let inner = r.shrink2(vec2(7.0, 3.0));
    clipped(
        p,
        inner,
        Pos2::new(inner.left(), r.top() + 16.0),
        Align2::LEFT_CENTER,
        &m.name,
        legend_font(12.0),
        main,
    );
    let low = match m.state {
        State::NoAnswer => "no answer".to_string(),
        State::Faults => format!("{}  {}", m.request.hex(), m.faults_text()),
        State::Ok => m.request.hex(),
    };
    let low_col = match m.state {
        State::Faults => tint,
        _ => LEGEND,
    };
    clipped(
        p,
        inner,
        Pos2::new(inner.left(), r.bottom() - 11.0),
        Align2::LEFT_CENTER,
        &low,
        figure(11.0),
        low_col,
    );
    resp.clicked()
}

fn bus_order(scan: &Scan) -> Vec<&modules::Bus> {
    let mut order: Vec<&modules::Bus> = Vec::new();
    let hub = scan
        .gateways
        .first()
        .and_then(|g| scan.buses.iter().find(|b| b.name == g.from));
    if let Some(h) = hub {
        order.push(h);
    }
    for b in &scan.buses {
        if !order.iter().any(|o| o.name == b.name) {
            order.push(b);
        }
    }
    order
}

pub fn module_map(ui: &mut Ui, scan: &Scan) -> Option<isotp::CanId> {
    let w = ui.available_width();
    let has_trunk = !scan.gateways.is_empty();
    let left = if has_trunk { TRUNK } else { 0.0 };
    let usable = (w - left - 4.0).max(BOX_W);
    let per_row = (((usable + GAP) / (BOX_W + GAP)).floor() as usize).max(1);
    let box_w = ((usable - GAP * (per_row as f32 - 1.0)) / per_row as f32).min(190.0);
    let order = bus_order(scan);
    let mut clicked = None;
    let origin = ui.cursor().min;
    let mut bus_y: Vec<(String, f32)> = Vec::new();
    for b in &order {
        let mods: Vec<&Module> = modules::sorted(&scan.modules, Sort::Address)
            .into_iter()
            .filter(|m| m.bus == b.name)
            .collect();
        let gateway = scan.gateways.iter().find(|g| g.to == b.name);
        if let Some(g) = gateway {
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
            let gr = Rect::from_min_size(
                Pos2::new(r.left() + 6.0, r.top() + 2.0),
                vec2((w - 12.0).min(260.0), 22.0),
            );
            let p = ui.painter();
            p.rect_filled(gr, 2.0, WELL);
            p.rect_stroke(gr, 2.0, Stroke::new(1.0, READOUT_DIM), StrokeKind::Inside);
            clipped(
                p,
                gr.shrink(4.0),
                Pos2::new(gr.left() + 8.0, gr.center().y),
                Align2::LEFT_CENTER,
                &format!("{}  {} to {}", g.name, g.from, g.to),
                legend_font(11.0),
                VALUE,
            );
        }
        ui.add_space(6.0);
        let (line_r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
        let y = line_r.bottom() - 3.0;
        let p = ui.painter();
        p.line_segment(
            [Pos2::new(line_r.left(), y), Pos2::new(line_r.right(), y)],
            Stroke::new(2.0, ETCH.gamma_multiply(1.6)),
        );
        let title = if b.note.is_empty() {
            b.name.clone()
        } else {
            format!("{}  {}", b.name, b.note)
        };
        let lab = Rect::from_min_max(line_r.min, Pos2::new(line_r.right(), y - 2.0));
        clipped(
            p,
            lab,
            Pos2::new(line_r.left() + left, y - 4.0),
            Align2::LEFT_BOTTOM,
            &title.to_uppercase(),
            legend_font(11.5),
            VALUE,
        );
        let count = format!("{} modules", mods.len());
        clipped(
            p,
            lab,
            Pos2::new(line_r.right(), y - 4.0),
            Align2::RIGHT_BOTTOM,
            &count,
            figure(10.5),
            LEGEND,
        );
        bus_y.push((b.name.clone(), y));
        if mods.is_empty() {
            ui.add_space(4.0);
            hint(ui, "no module found on this bus");
            continue;
        }
        for chunk in mods.chunks(per_row) {
            ui.add_space(8.0);
            let (row_r, _) = ui.allocate_exact_size(vec2(w, BOX_H), Sense::hover());
            for (i, m) in chunk.iter().enumerate() {
                let x = row_r.left() + left + i as f32 * (box_w + GAP);
                let r = Rect::from_min_size(Pos2::new(x, row_r.top()), vec2(box_w, BOX_H));
                let stub = r.center().x;
                ui.painter().line_segment(
                    [Pos2::new(stub, row_r.top() - 8.0), Pos2::new(stub, r.top())],
                    Stroke::new(1.0, ETCH),
                );
                if module_box(ui, r, m) {
                    clicked = Some(m.request);
                }
            }
        }
        ui.add_space(6.0);
    }
    if has_trunk {
        let x = origin.x + 12.0;
        let p = ui.painter();
        for g in &scan.gateways {
            let from = bus_y.iter().find(|(n, _)| *n == g.from).map(|(_, y)| *y);
            let to = bus_y.iter().find(|(n, _)| *n == g.to).map(|(_, y)| *y);
            if let (Some(a), Some(b)) = (from, to) {
                p.line_segment(
                    [Pos2::new(x, a.min(b)), Pos2::new(x, a.max(b))],
                    Stroke::new(2.0, READOUT_DIM),
                );
                for y in [a, b] {
                    p.circle_filled(Pos2::new(x, y), 3.5, READOUT);
                }
            }
        }
    }
    ui.add_space(4.0);
    let legend = [
        (OK, "answered, no faults"),
        (WARN, "pending faults"),
        (FAULT, "confirmed faults"),
        (LEGEND, "no answer"),
    ];
    ui.horizontal_wrapped(|ui| {
        for (tint, text) in legend {
            chip(ui, text, tint, tint != LEGEND);
        }
    });
    clicked
}
