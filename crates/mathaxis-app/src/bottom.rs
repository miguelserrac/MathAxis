//! Panel inferior: resultados, tabla de valores y registro MCP.

use crate::{
    actions::{BottomTab, Cmd, DataFormat},
    app::{App, Pick},
    dynamics::{self, Source},
    icons::Icon,
    list::show_line,
    theme::{self, Tokens},
    widgets::{self, Btn},
};
use egui::{pos2, vec2, DragValue, Id, Margin, RichText, ScrollArea, Sense, Stroke, Ui};
use mathaxis_core::{
    document::SimView,
    model::{Curve, Kind},
    num::fmt_sig,
    table::Table,
    Calc, Program, S,
};
use std::sync::Arc;

/// Intervalo de la tabla de una función.
#[derive(Clone, Debug, PartialEq)]
pub struct TableForm {
    pub from: f64,
    pub to: f64,
    pub rows: usize,
    cache: Option<(u64, Arc<Table>)>,
}

impl Default for TableForm {
    fn default() -> Self {
        Self {
            from: -5.0,
            to: 5.0,
            rows: 101,
            cache: None,
        }
    }
}

/// Hay datos que tabular en la fila seleccionada o en el sistema activo.
pub fn has_table(app: &App) -> bool {
    match app.kind() {
        Some(Kind::Curve(_) | Kind::Surface(_) | Kind::Matrix(_)) => true,
        Some(Kind::Calc(c)) => mathaxis_core::model::calc_view(c).is_some(),
        _ => app.system().is_some(),
    }
}

/// Datos de la fila seleccionada; el sistema activo si no tiene.
pub fn table(app: &mut App) -> Option<Table> {
    let i = app.index();
    let kind = app.kind().cloned();
    let source = i.map_or_else(String::new, |i| app.doc.expressions[i].id.clone());
    let f = app.table.clone();
    let v = app.engine.values.clone();
    let kind = match kind {
        Some(Kind::Calc(c)) => mathaxis_core::model::calc_view(&c),
        k => k,
    };
    let line = |names: &[&str], var: &str, e: &[&mathaxis_core::expr::Expr], range: [f64; 2]| {
        let p = Program::new(e, &[var]).ok()?;
        let b = p.bind(&|n| v.get(n).copied());
        let mut ev = b.evaluator();
        let mut t = Table::new(source.clone(), names);
        let mut out = vec![0.0; e.len()];
        for k in 0..f.rows {
            let x = range[0] + (range[1] - range[0]) * k as f64 / (f.rows - 1) as f64;
            ev.eval(&[x], &mut out);
            let mut r = vec![x];
            r.extend(&out);
            t.rows.push(r);
        }
        Some(t)
    };
    let whole = [f.from, f.to];
    match kind {
        Some(Kind::Curve(c)) => match &c {
            Curve::Y(e) => line(&["x", "y"], "x", &[e], whole),
            Curve::X(e) => line(&["y", "x"], "y", &[e], whole),
            Curve::R(e) => line(&["θ", "r"], "θ", &[e], whole),
            Curve::Theta(e) => line(&["r", "θ"], "r", &[e], whole),
            Curve::Param { var, pos, lo, hi } => {
                let num = |e| mathaxis_core::program::eval_const(e, &|n| v.get(n).copied()).ok();
                let names = [&**var, "x", "y", "z"];
                line(
                    &names[..=pos.len()],
                    var,
                    &pos.iter().collect::<Vec<_>>(),
                    [num(lo)?, num(hi)?],
                )
            }
        },
        Some(Kind::Surface(s)) => {
            let p = mathaxis_geometry::surface::SurfaceProgram::new(&s).ok()?;
            let val = |n: &str| v.get(n).copied();
            let d = p.domain(&app.doc.view.bounds, &val).ok()?;
            let m = mathaxis_geometry::mesh::grid(&p.prog.bind(&val), d, 40, 40);
            let mut t = Table::new(source, &["x", "y", "z"]);
            t.rows = m.points.iter().map(|p| p.to_vec()).collect();
            Some(t)
        }
        Some(Kind::Matrix(m)) => {
            let (_, k) = mathaxis_core::matrix::dims(&m);
            let mut t = Table {
                source,
                columns: (1..=k).map(|j| format!("c{j}")).collect(),
                rows: Vec::new(),
            };
            for r in &m {
                t.rows.push(
                    r.iter()
                        .map(|e| {
                            mathaxis_core::program::eval_const(e, &|n| v.get(n).copied())
                                .unwrap_or(f64::NAN)
                        })
                        .collect(),
                );
            }
            Some(t)
        }
        _ => {
            let (_, src) = app.system()?;
            system_table(app, &src)
        }
    }
}

/// Órbita, trayectorias, barrido o diagrama de un sistema.
pub fn system_table(app: &App, src: &Source) -> Option<Table> {
    let key = src.key();
    let sim = app.doc.simulation(&key);
    let r = app.engine.solution(&key)?;
    run_table(&key, &sim, r.as_ref().as_ref().ok()?)
}

pub fn run_table(
    key: &str,
    sim: &mathaxis_core::document::Simulation,
    r: &dynamics::Run,
) -> Option<Table> {
    let y = &sim.study;
    if let (SimView::Bifurcation, Some(d)) = (sim.view, &r.diagram) {
        let seen = r.states.get(y.observe).map_or("value", String::as_str);
        let mut t = Table::new(key, &[&y.param, seen]);
        t.rows = d
            .points
            .iter()
            .map(|p| vec![f64::from(p[0]), f64::from(p[1])])
            .collect();
        return Some(t);
    }
    if !r.orbit.is_empty() {
        let mut t = Table::new(key, &["n", &r.states[0]]);
        t.rows = r
            .orbit
            .iter()
            .enumerate()
            .map(|(n, x)| vec![n as f64, *x])
            .collect();
        return Some(t);
    }
    if sim.view == SimView::Sweep && !r.sweep.is_empty() {
        let mut t = Table::new(key, &[&y.param, "t"]);
        t.columns.extend(r.states.iter().cloned());
        for (p, track) in &r.sweep {
            for j in 0..track.len() {
                let mut row = vec![*p, track.t[j]];
                row.extend(track.state(j));
                t.rows.push(row);
            }
        }
        return Some(t);
    }
    let many = r.tracks.len() > 1;
    let mut t = Table::new(key, if many { &["run", "t"] } else { &["t"] });
    t.columns.extend(r.states.iter().cloned());
    for (k, track) in r.tracks.iter().enumerate() {
        for j in 0..track.len() {
            let mut row = if many { vec![(k + 1) as f64] } else { vec![] };
            row.push(track.t[j]);
            row.extend(track.state(j));
            t.rows.push(row);
        }
    }
    Some(t)
}

/// Prepara los datos y pide dónde guardarlos.
pub fn export(app: &mut App, f: DataFormat) {
    let Some(t) = table(app) else {
        app.error(app.t(S::WhyTable));
        return;
    };
    let (text, ext, name) = match f {
        DataFormat::Csv => (t.to_csv(), "csv", S::CsvFile),
        DataFormat::Json => (t.to_json(), "json", S::JsonFile),
    };
    app.pick(Pick::Write(Arc::new(text.into_bytes()), ext, name));
}

impl App {
    pub fn bottom_panel(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        ui.set_min_height(ui.available_height());
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::Frame::new()
            .inner_margin(Margin::symmetric(6, 0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let items = [
                        (BottomTab::Results, self.t(S::Results).to_owned()),
                        (BottomTab::Table, self.t(S::ValueTable).to_owned()),
                        (BottomTab::Log, self.t(S::McpLog).to_owned()),
                    ];
                    widgets::tabs(ui, &mut self.bottom, &items);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if Btn::icon(Icon::Close)
                            .height(22.0)
                            .hint(self.t(S::Close))
                            .show(ui)
                            .clicked()
                        {
                            self.settings.bottom = false;
                        }
                    });
                });
            });
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.min_rect().bottom(),
            Stroke::new(1.0, t.border),
        );
        egui::Frame::new()
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| match self.bottom {
                BottomTab::Results => self.results_tab(ui),
                BottomTab::Table => self.table_tab(ui),
                BottomTab::Log => self.log_tab(ui),
            });
    }

    fn results_tab(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let doc = self.doc.clone();
        let mut any = false;
        ScrollArea::vertical()
            .id_salt("results")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (i, row) in doc.expressions.iter().enumerate() {
                    if let Some(src @ (Source::Ode(_) | Source::Map(_))) =
                        self.engine.source(i).filter(|_| {
                            matches!(
                                self.engine.model.rows[i].kind,
                                Kind::Ode(_) | Kind::Map { .. }
                            ) && self.engine.leaders(&doc).contains(&i)
                        })
                    {
                        any |= self.system_summary(ui, i, &src);
                        continue;
                    }
                    let Some(a) = self.engine.answer(i, &row.id) else {
                        continue;
                    };
                    let Some(a_ok) = &*a else { continue };
                    any = true;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}", i + 1))
                                .font(theme::mono(10.5))
                                .color(t.muted),
                        );
                        if ui
                            .link(RichText::new(&row.input).font(theme::mono(11.5)))
                            .clicked()
                        {
                            self.selected = Some(row.id.clone());
                            self.viewer.reveal = Some(row.id.clone());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Ok(x) = a_ok {
                                if Btn::icon(Icon::Copy)
                                    .height(18.0)
                                    .hint(self.t(S::Copy))
                                    .show(ui)
                                    .clicked()
                                {
                                    ui.copy_text(x.to_text(self.lang()));
                                }
                            }
                        });
                    });
                    match a_ok {
                        Err(e) => {
                            ui.label(RichText::new(e.text(self.lang())).color(t.alert_text()));
                        }
                        Ok(_) => {
                            self.shown(&row.id, &a, 15.0);
                            if let Some(s) = self.shown.get(&row.id) {
                                for (k, l) in s.lines.iter().enumerate() {
                                    show_line(ui, Id::unique("results").with((&row.id, k)), l);
                                }
                                for n in &s.notes {
                                    ui.label(RichText::new(n).size(11.0).color(t.text2));
                                }
                            }
                        }
                    }
                    ui.separator();
                }
                if !any {
                    widgets::empty(ui, self.t(S::NoResults));
                }
            });
    }

    fn system_summary(&mut self, ui: &mut Ui, i: usize, src: &Source) -> bool {
        let t = Tokens::of(ui);
        let key = src.key();
        let Some(Ok(r)) = self.engine.solution(&key).map(|r| &**r) else {
            return false;
        };
        let mut lines: Vec<String> = Vec::new();
        for (k, x) in r.tracks.iter().enumerate() {
            let last = x.t.last().copied().unwrap_or(0.0);
            let end = if x.is_empty() {
                Vec::new()
            } else {
                x.state(x.len() - 1).to_vec()
            };
            let end = r
                .states
                .iter()
                .zip(end)
                .map(|(n, v)| format!("{n} = {}", fmt_sig(v, 7)))
                .collect::<Vec<_>>()
                .join(",  ");
            lines.push(self.tf(
                S::TrackSummary,
                &[
                    &(k + 1).to_string(),
                    &x.steps.to_string(),
                    &x.rejected.to_string(),
                    &fmt_sig(last, 5),
                    &end,
                ],
            ));
        }
        if !r.orbit.is_empty() {
            let last = r.orbit.last().copied().unwrap_or(f64::NAN);
            lines.push(self.tf(
                S::OrbitSummary,
                &[&(r.orbit.len() - 1).to_string(), &fmt_sig(last, 9)],
            ));
        }
        if let Some(d) = &r.diagram {
            lines.push(self.tf(S::DiagramSummary, &[&d.points.len().to_string()]));
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{}", i + 1))
                    .font(theme::mono(10.5))
                    .color(t.muted),
            );
            ui.label(
                RichText::new(format!("{} ({key})", self.t(S::DynamicSystem)))
                    .font(theme::strong(12.0)),
            );
        });
        for l in lines {
            ui.label(RichText::new(l).font(theme::mono(11.0)).color(t.text));
        }
        for w in self.run_warnings(&key) {
            ui.label(RichText::new(w).size(11.5).color(t.warn_text()));
        }
        ui.separator();
        true
    }

    fn table_tab(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let curve = match self.kind() {
            Some(Kind::Curve(c)) => !matches!(c, Curve::Param { .. }),
            Some(Kind::Calc(c)) => !matches!(**c, Calc::Transform(_)),
            _ => false,
        };
        let known = matches!(self.kind(), Some(Kind::Curve(_) | Kind::Calc(_)));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if curve {
                for (l, k) in [(S::From, 0), (S::To, 1)] {
                    ui.label(RichText::new(self.t(l)).color(t.text2));
                    let v = if k == 0 {
                        &mut self.table.from
                    } else {
                        &mut self.table.to
                    };
                    ui.add_sized(
                        vec2(70.0, 22.0),
                        DragValue::new(v).speed(0.05).max_decimals(6),
                    );
                }
            }
            if known {
                ui.label(RichText::new(self.t(S::RowsCount)).color(t.text2));
                ui.add_sized(
                    vec2(70.0, 22.0),
                    DragValue::new(&mut self.table.rows).range(2..=20_000),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for c in [
                    Cmd::Data(DataFormat::Json),
                    Cmd::Data(DataFormat::Csv),
                    Cmd::CopyTable,
                ] {
                    let on = self.why(&c).is_none();
                    let b = ui
                        .add_enabled_ui(on, |ui| Btn::new(self.t(c.short())).height(22.0).show(ui))
                        .inner;
                    if b.clicked() {
                        self.exec(c);
                    }
                }
            });
        });
        ui.add_space(6.0);
        // La tabla se rehace solo si cambia algo de lo que depende.
        let key = crate::worker::key(|k| {
            k.add(Arc::as_ptr(&self.doc) as usize)
                .add(&self.selected)
                .add(self.table.rows)
                .num(self.table.from)
                .num(self.table.to);
            if let Some((_, s)) = self.system() {
                k.add(
                    self.engine
                        .solution(&s.key())
                        .map(|r| Arc::as_ptr(r) as usize),
                );
            }
        });
        let data = match &self.table.cache {
            Some((k, d)) if *k == key => Some(d.clone()),
            _ => table(self).map(|d| {
                let d = Arc::new(d);
                self.table.cache = Some((key, d.clone()));
                d
            }),
        };
        let Some(d) = data else {
            widgets::empty(ui, self.t(S::WhyTable));
            return;
        };
        grid(ui, &d, &t);
    }

    fn log_tab(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let log = self.hub.log.lock().clone();
        if log.is_empty() {
            widgets::empty(ui, self.t(S::LogEmpty));
            return;
        }
        ScrollArea::vertical()
            .id_salt("log")
            .auto_shrink([false, false])
            .show_rows(ui, 18.0, log.len(), |ui, range| {
                for e in log.iter().rev().skip(range.start).take(range.len()) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.set_height(18.0);
                        let c = if e.ok { t.text } else { t.alert_text() };
                        ui.label(
                            RichText::new(&e.time)
                                .font(theme::mono(10.5))
                                .color(t.muted),
                        );
                        ui.label(RichText::new(&e.tool).font(theme::mono(11.0)).color(c));
                        ui.label(
                            RichText::new(format!("{} ms", e.ms))
                                .font(theme::mono(10.5))
                                .color(t.muted),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(&e.detail)
                                    .font(theme::mono(10.5))
                                    .color(t.text2),
                            )
                            .truncate(),
                        );
                    });
                }
            });
    }
}

/// Tabla numérica; solo se dibujan las filas visibles.
fn grid(ui: &mut Ui, d: &Table, t: &Tokens) {
    let n = d.columns.len();
    let w = ((ui.available_width() - 60.0) / n.max(1) as f32).clamp(96.0, 190.0);
    ScrollArea::horizontal()
        .id_salt("table-x")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let line = |ui: &mut Ui, first: &str, cells: &mut dyn Iterator<Item = String>, head| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(56.0 + w * n as f32, 19.0), Sense::hover());
                let p = ui.painter();
                let f = |head| {
                    if head {
                        theme::strong(11.0)
                    } else {
                        theme::mono(11.0)
                    }
                };
                p.text(
                    pos2(r.left() + 40.0, r.center().y),
                    egui::Align2::RIGHT_CENTER,
                    first,
                    theme::mono(10.0),
                    t.muted,
                );
                for (k, c) in cells.enumerate() {
                    p.text(
                        pos2(r.left() + 50.0 + w * (k + 1) as f32, r.center().y),
                        egui::Align2::RIGHT_CENTER,
                        c,
                        f(head),
                        if head { t.text2 } else { t.text },
                    );
                }
                if head {
                    p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, t.border));
                }
            };
            ui.spacing_mut().item_spacing.y = 0.0;
            line(ui, "", &mut d.columns.iter().cloned(), true);
            ScrollArea::vertical()
                .id_salt("table-y")
                .auto_shrink([false, false])
                .show_rows(ui, 19.0, d.rows.len(), |ui, range| {
                    for i in range {
                        let mut c = d.rows[i].iter().map(|x| {
                            if x.is_finite() {
                                fmt_sig(*x, 9)
                            } else {
                                "—".into()
                            }
                        });
                        line(ui, &(i + 1).to_string(), &mut c, false);
                    }
                });
        });
}
