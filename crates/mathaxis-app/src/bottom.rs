//! Panel inferior: resultados, tabla de valores y registro MCP.

use crate::{
    actions::{BottomTab, Cmd, DataFormat},
    app::{App, Pick},
    dynamics::Source,
    engine::Engine,
    icons::Icon,
    list::show_line,
    pieces::Values,
    theme::{self, Tokens},
    widgets::{self, Btn},
};
use egui::{pos2, vec2, DragValue, Id, Margin, RichText, ScrollArea, Sense, Stroke, Ui};
use mathaxis_core::{
    model::{Curve, Kind},
    num::fmt_sig,
    strings::fill,
    table::Table,
    Calc, Document, Lang, Program, S,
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
        Self::new(-5.0, 5.0, 101)
    }
}

impl TableForm {
    pub fn new(from: f64, to: f64, rows: usize) -> TableForm {
        TableForm {
            from,
            to,
            rows,
            cache: None,
        }
    }
}

/// Hay datos que tabular en la fila seleccionada o en el sistema activo.
pub fn has_table(app: &App) -> bool {
    match app.kind() {
        Some(Kind::Curve(_) | Kind::Surface(_) | Kind::Matrix(_) | Kind::Table(_)) => true,
        Some(Kind::Each(k, _)) => matches!(**k, Kind::Point(_) | Kind::Value(_)),
        Some(Kind::Calc(c)) if is_data(c) => true,
        Some(Kind::Calc(c)) => mathaxis_core::model::calc_view(c).is_some(),
        _ => app.system().is_some(),
    }
}

/// Ajustes e histogramas, que tienen su propia tabla.
fn is_data(c: &Calc) -> bool {
    use mathaxis_core::expr::OpKind::*;
    matches!(c, Calc::Study(s) if matches!(s.op, Regression | Histogram | Spline | Interpolate))
}

/// Datos de una tabla, una lista, un ajuste o un histograma.
fn data_table(kind: &Kind, source: &str, v: &Values) -> Option<Table> {
    use mathaxis_core::{expr::OpKind, model};
    let value = crate::pieces::value(v);
    let by_rows = |names: Vec<String>, c: Vec<Vec<f64>>| {
        let n = c.iter().map(Vec::len).min().unwrap_or(0);
        Some(Table {
            source: source.into(),
            columns: names,
            rows: (0..n).map(|r| c.iter().map(|c| c[r]).collect()).collect(),
        })
    };
    match kind {
        Kind::Table(t) => {
            let e: Vec<_> = t.cols.iter().collect();
            let c = model::columnar(&e, &t.data, t.rows, &value).ok()?;
            by_rows(t.names.iter().map(ToString::to_string).collect(), c)
        }
        Kind::Each(k, data) => {
            let (names, e): (Vec<String>, Vec<_>) = match &**k {
                Kind::Point(p) => {
                    let n = ["x", "y", "z"].iter().map(|s| (*s).to_owned());
                    (n.take(p.len()).collect(), p.iter().collect())
                }
                Kind::Value(e) => (vec!["value".into()], vec![e]),
                _ => return None,
            };
            by_rows(
                names,
                model::columnar(&e, data, model::length(data), &value).ok()?,
            )
        }
        Kind::Calc(c) => {
            let Calc::Study(s) = &**c else { return None };
            match s.op {
                OpKind::Regression => {
                    let own = crate::pieces::data::fitted(s, v, &Default::default()).ok()?;
                    let mut rows = crate::pieces::data::observed(s, &own).ok()?;
                    for r in &mut rows {
                        let n = r.len();
                        r.push(r[n - 2] - r[n - 1]);
                    }
                    let by = s.data.iter().filter(|d| s.f[1].has_var(&d.name));
                    let mut columns: Vec<String> = by.map(|d| d.name.to_string()).collect();
                    columns.push(match &s.f[0] {
                        mathaxis_core::expr::Expr::Var(n) => n.to_string(),
                        _ => "observed".into(),
                    });
                    columns.extend(["predicted".into(), "residual".into()]);
                    Some(Table {
                        source: source.into(),
                        columns,
                        rows,
                    })
                }
                OpKind::Histogram => {
                    let h = mathaxis_numeric::answer::data::bins(s, &value).ok()?;
                    let mut t = Table::new(source, &["from", "to", "count"]);
                    for (k, c) in h.counts.iter().enumerate() {
                        let x = h.from + h.width * k as f64;
                        t.rows.push(vec![x, x + h.width, *c as f64]);
                    }
                    Some(t)
                }
                _ => {
                    let (p, _) = mathaxis_numeric::answer::data::knots(s, &value).ok()?;
                    let mut t = Table::new(source, &["x", "y"]);
                    t.rows = p.into_iter().map(|p| p.to_vec()).collect();
                    Some(t)
                }
            }
        }
        _ => None,
    }
}

/// Datos de la fila seleccionada; el sistema activo si no tiene.
pub fn table(app: &mut App) -> Option<Table> {
    if let Some(i) = app.index() {
        let (kind, id) = (app.kind()?.clone(), &app.doc.expressions[i].id);
        let r = row_table(&kind, id, &app.doc, &app.engine.values, &app.table);
        if r.is_some() {
            return r;
        }
    }
    let (_, src) = app.system()?;
    system_table(app, &src)
}

/// Tabla de una curva, una superficie o una matriz.
pub fn row_table(
    kind: &Kind,
    source: &str,
    doc: &Document,
    v: &Values,
    f: &TableForm,
) -> Option<Table> {
    let own = match kind {
        Kind::Table(_) | Kind::Each(..) => true,
        Kind::Calc(c) => is_data(c),
        _ => false,
    };
    if own {
        return data_table(kind, source, v);
    }
    let kind = match kind {
        Kind::Calc(c) => mathaxis_core::model::calc_view(c)?,
        k => k.clone(),
    };
    let line = |names: &[&str], var: &str, e: &[&mathaxis_core::expr::Expr], range: [f64; 2]| {
        let p = Program::new(e, &[var]).ok()?;
        let b = p.bind(&|n| v.get(n).copied());
        let mut ev = b.evaluator();
        let mut t = Table::new(source, names);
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
        Kind::Curve(c) => match &c {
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
        Kind::Surface(s) => {
            let own = doc
                .row(source)
                .map(|r| r.style.domain.clone())
                .unwrap_or_default();
            let p = mathaxis_geometry::surface::SurfaceProgram::new(&s).ok()?;
            let val = |n: &str| v.get(n).copied();
            let d = p
                .domain(&crate::engine::around(&doc.view, 1.0), &own, &val)
                .ok()?;
            const N: usize = 40;
            let b = p.prog.bind(&val);
            let mut ev = b.evaluator();
            let mut out = vec![0.0; b.prog.outs.len()];
            let mut t = Table::new(source, &["x", "y", "z"]);
            let at = |r: [f64; 2], k: usize| r[0] + (r[1] - r[0]) * k as f64 / N as f64;
            for j in 0..=N {
                for i in 0..=N {
                    ev.eval(&[at(d[0], i), at(d[1], j)], &mut out);
                    if out[..3].iter().all(|x| x.is_finite()) {
                        t.rows.push(out[..3].to_vec());
                    }
                }
            }
            Some(t)
        }
        Kind::Matrix(m) => {
            let (_, k) = mathaxis_core::matrix::dims(&m);
            let mut t = Table {
                source: source.into(),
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
        _ => None,
    }
}

/// Órbita, trayectorias, barrido o diagrama de un sistema.
pub fn system_table(app: &App, src: &Source) -> Option<Table> {
    let key = src.key();
    if src.is_pde() {
        let s = app.engine.last_pde(&key)?.as_ref().as_ref().ok()?;
        return Some(s.table(&key, app.engine.pde_time(&key)));
    }
    let sim = app.doc.simulation(&key);
    let r = app.engine.solution(&key)?;
    Some(r.as_ref().as_ref().ok()?.table(&key, &sim))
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
                    if let Some(src) = self.engine.source(i).filter(|_| {
                        matches!(
                            self.engine.model.rows[i].kind,
                            Kind::Ode(_) | Kind::Pde(_) | Kind::Map { .. } | Kind::Sequence(_)
                        ) && self.engine.leaders(&doc).contains(&i)
                    }) {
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
        let Some(lines) = system_lines(&self.engine, src, self.lang()) else {
            return false;
        };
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
            Some(Kind::Calc(c)) => !matches!(**c, Calc::Transform(_)) && !is_data(c),
            _ => false,
        };
        let known = match self.kind() {
            Some(Kind::Curve(_)) => true,
            Some(Kind::Calc(c)) => !is_data(c),
            _ => false,
        };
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
                let own = self.engine.last_pde(&s.key());
                k.add(own.map(|r| Arc::as_ptr(r) as usize));
                k.num(self.engine.pde_time(&s.key()));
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
                            RichText::new(format!("{} UTC", e.time))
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

/// Resumen de la última solución de un sistema.
pub fn system_lines(e: &Engine, src: &Source, l: Lang) -> Option<Vec<String>> {
    let tf = |s: S, a: &[&str]| {
        let a: Vec<String> = a.iter().map(|x| (*x).to_owned()).collect();
        fill(s.text(l), &a)
    };
    let key = src.key();
    let mut lines: Vec<String> = Vec::new();
    if src.is_pde() {
        let Some(Ok(s)) = e.last_pde(&key).map(|r| &**r) else {
            return None;
        };
        let n = s.nodes[..s.dims].iter().map(|n| n.to_string());
        let n = n.collect::<Vec<_>>().join(" × ");
        let last = s.times.last().map_or("—".into(), |t| fmt_sig(*t, 5));
        for (v, r) in s.vars.iter().zip(&s.range) {
            let k = [&n, &last, &fmt_sig(r[0], 6), &fmt_sig(r[1], 6)];
            lines.push(format!("{v}: {}", tf(S::PdeSummary, &k.map(|x| &**x))));
        }
    }
    let run = match e.solution(&key).map(|r| &**r) {
        Some(Ok(r)) => Some(r),
        _ if src.is_pde() => None,
        _ => return None,
    };
    let tracks = run.map_or(&[][..], |r| &r.tracks);
    for (k, x) in tracks.iter().enumerate() {
        let last = x.t.last().copied().unwrap_or(0.0);
        let end = if x.is_empty() {
            Vec::new()
        } else {
            x.state(x.len() - 1).to_vec()
        };
        let end = run
            .iter()
            .flat_map(|r| &r.states)
            .zip(end)
            .map(|(n, v)| format!("{n} = {}", fmt_sig(v, 7)))
            .collect::<Vec<_>>()
            .join(",  ");
        lines.push(tf(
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
    if let Some(r) = run.filter(|r| !r.orbit.is_empty()) {
        let last = r.orbit.last().copied().unwrap_or(f64::NAN);
        lines.push(tf(
            S::OrbitSummary,
            &[
                &(r.first + r.orbit.len() as i64 - 1).to_string(),
                &fmt_sig(last, 9),
            ],
        ));
    }
    if let Some(d) = run.and_then(|r| r.diagram.as_ref()) {
        lines.push(tf(S::DiagramSummary, &[&d.points.len().to_string()]));
    }
    Some(lines)
}
