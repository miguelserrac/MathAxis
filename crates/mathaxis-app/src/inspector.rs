//! Inspector: análisis, estilo y ajustes del visor.

use crate::{
    actions::{Cmd, Side},
    app::{App, InspectorTab},
    dynamics::{self, Source},
    engine::gradient_at,
    icons::Icon,
    list::{self, show_line},
    stage,
    theme::{self, Tokens},
    tools::{self, Subject},
    widgets::{self, card, field, segmented, Btn},
};
use egui::{vec2, DragValue, Id, Margin, RichText, ScrollArea, TextEdit, Ui};
use mathaxis_core::{
    colormap::Colormap,
    document::{
        Coords, Crossing, EdgeRule, Event, Method, PdeLook, RowType, SectionKind, SimView,
        Simulation, SpaceMode, Style, ViewMode, MAX_CLIPS, MAX_EVENTS, MAX_KEEP, MAX_SECTION,
        MAX_SWEEP,
    },
    model::{tint, Curve, FractalSet, Kind, PdeSystem, SurfaceForm},
    num::fmt_sig,
    strings::Lang,
    Calc, S,
};
use mathaxis_numeric::{
    lyapunov::Motion,
    ode::Stop,
    pde::{End, Scheme, Solution},
    phase::Stability,
};

/// Integradores con su nombre, del más general al más específico.
pub const METHODS: [(Method, S); 4] = [
    (Method::Auto, S::MethodAuto),
    (Method::Dopri5, S::MethodDopri),
    (Method::Radau, S::MethodRadau),
    (Method::Rk4, S::MethodRk4),
];

/// Valores que se escriben en el inspector.
pub struct Forms {
    pub at: [String; 2],
    pub limits: [[String; 2]; 3],
    /// Resultados visibles, para copiarlos.
    pub copied: Vec<String>,
    pub latex: Vec<String>,
    /// Resultados con el desarrollo desplegado.
    pub steps: std::collections::BTreeSet<String>,
    /// Sistemas para los que se han pedido los exponentes de Lyapunov.
    pub exponents: std::collections::BTreeSet<String>,
    /// Punto e instante en los que se consulta una EDP.
    pub spot: Option<[f64; 3]>,
}

impl Default for Forms {
    fn default() -> Self {
        let unit = || ["0".to_owned(), "1".to_owned()];
        Self {
            at: ["1".into(), "1".into()],
            limits: [unit(), unit(), unit()],
            copied: Vec::new(),
            latex: Vec::new(),
            steps: Default::default(),
            exponents: Default::default(),
            spot: None,
        }
    }
}

/// Descripción breve del objeto de una fila.
pub fn kind_name(k: &Kind) -> S {
    match k {
        Kind::Empty | Kind::Error => S::Expression,
        Kind::Param(..) => S::Parameter,
        Kind::Value(_) => S::ScalarValue,
        Kind::Matrix(_) => S::MatrixObject,
        Kind::Curve(Curve::Y(_) | Curve::X(_)) => S::ExplicitCurve,
        Kind::Curve(Curve::R(_) | Curve::Theta(_)) => S::PolarCurve,
        Kind::Curve(Curve::Param { .. }) => S::ParamCurve,
        Kind::Surface(s) => match s.form {
            SurfaceForm::Param => S::ParamSurface,
            _ => S::ExplicitSurface,
        },
        Kind::Implicit { dim: 2, .. } => S::ImplicitCurve,
        Kind::Implicit { .. } => S::ImplicitSurface,
        Kind::Region(_) => S::Region,
        Kind::Point(_) => S::Point,
        Kind::Vector { .. } => S::Vector,
        Kind::Plane { .. } => S::PlaneObject,
        Kind::Geo(g) => g.noun(),
        Kind::Field(_) => S::Field,
        Kind::Ode(_) => S::OdeSystem,
        Kind::Init(_) | Kind::Start(_) => S::InitialValue,
        Kind::Pde(_) => S::PdeObject,
        Kind::PdeCond(_) => S::PdeCondition,
        Kind::Map { ref var, .. } if var.contains('_') => S::SequenceLabel,
        Kind::Map { .. } => S::MapSystem,
        Kind::Sequence(_) => S::SequenceLabel,
        Kind::Func => S::Function,
        Kind::Table(_) => S::TableObject,
        Kind::Complex(_) => S::ComplexFunction,
        Kind::Fractal(f) => match f.set {
            FractalSet::Mandelbrot => S::Mandelbrot,
            FractalSet::Julia => S::Julia,
            FractalSet::Newton => S::NewtonFractal,
        },
        Kind::Each(..) => S::ListObject,
        Kind::Calc(c) if matches!(**c, Calc::Complex { .. }) => S::ComplexNumber,
        Kind::Calc(_) => S::Calculation,
    }
}

/// Selector de mapa de color con una muestra del elegido.
pub fn colormap_form(ui: &mut Ui, name: &str, lang: Lang, m: &mut Colormap) {
    let items = Colormap::ALL.map(|m| (m, m.label().text(lang).to_owned()));
    field(ui, name, |ui| {
        let w = ui.available_width();
        widgets::combo(ui, "colormap", m, &items, w)
    });
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), egui::Sense::hover());
    let mut mesh = egui::Mesh::default();
    let n = 48;
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let [red, g, b] = m.rgb(f64::from(t));
        let c = egui::Color32::from_rgb(red, g, b);
        let x = egui::lerp(r.x_range(), t);
        mesh.colored_vertex(egui::pos2(x, r.top()), c);
        mesh.colored_vertex(egui::pos2(x, r.bottom()), c);
        if k > 0 {
            let i = 2 * k as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Color con el que se dibuja la raíz o el atractor `k`.
fn tag_color(k: usize) -> egui::Color32 {
    let [r, g, b] = mathaxis_render::field::encode(mathaxis_render::field::category(k, 0.66));
    egui::Color32::from_rgb(r, g, b)
}

/// Subíndice de una cifra.
fn sub(k: usize) -> String {
    let digit = |c: char| char::from_u32('₀' as u32 + c.to_digit(10).unwrap_or(0));
    k.to_string().chars().filter_map(digit).collect()
}

/// Valor con su error estándar, con las cifras que este permite.
pub fn with_error(v: f64, d: f64) -> String {
    if d <= 0.0 || !d.is_finite() {
        return fmt_sig(v, 5);
    }
    let places = (1.0 - d.log10().floor()).clamp(0.0, 10.0) as usize;
    let v = format!("{v:.places$}").replace('-', "−");
    format!("{v} ± {}", fmt_sig(d, 2))
}

pub fn stability_name(s: Stability) -> S {
    match s {
        Stability::StableNode => S::StableNode,
        Stability::UnstableNode => S::UnstableNode,
        Stability::StableFocus => S::StableFocus,
        Stability::UnstableFocus => S::UnstableFocus,
        Stability::Saddle => S::SaddlePoint,
        Stability::Center => S::Center,
        Stability::Degenerate => S::Degenerate,
    }
}

/// Número complejo con pocas cifras.
fn complex((re, im): (f64, f64)) -> String {
    let s = |x| fmt_sig(x, 4);
    if im.abs() <= 1e-12 * re.abs().max(1e-300) || im == 0.0 {
        s(re)
    } else if re.abs() <= 1e-12 * im.abs() {
        format!("{}{}", if im < 0.0 { "−" } else { "" }, imaginary(im))
    } else {
        let sign = if im < 0.0 { "−" } else { "+" };
        format!("{} {sign} {}", s(re), imaginary(im))
    }
}

/// Módulo de la parte imaginaria seguido de `i`; el uno no se escribe.
fn imaginary(im: f64) -> String {
    let s = fmt_sig(im.abs(), 4);
    if s == "1" {
        "i".into()
    } else {
        format!("{s}i")
    }
}

/// Lista de autovalores; una pareja conjugada se escribe `a ± bi`.
pub fn eigenvalues(v: &[(f64, f64)]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut k = 0;
    while k < v.len() {
        let (re, im) = v[k];
        let pair = v.get(k + 1).is_some_and(|w| {
            let e = 1e-9 * (re.abs() + im.abs());
            im != 0.0 && (w.0 - re).abs() <= e && (w.1 + im).abs() <= e
        });
        if pair {
            let i = imaginary(im);
            out.push(if re.abs() <= 1e-12 * im.abs() {
                format!("±{i}")
            } else {
                format!("{} ± {i}", fmt_sig(re, 4))
            });
            k += 2;
        } else {
            out.push(complex((re, im)));
            k += 1;
        }
    }
    out.join(",  ")
}

/// Control numérico a todo el ancho.
fn number(ui: &mut Ui, v: &mut f64, speed: f64, range: std::ops::RangeInclusive<f64>) -> bool {
    ui.add_sized(
        vec2(ui.available_width(), 22.0),
        DragValue::new(v).speed(speed).range(range).max_decimals(8),
    )
    .changed()
}

impl App {
    pub fn inspector_panel(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::Frame::new()
            .inner_margin(Margin::symmetric(6, 0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let items = [
                        (InspectorTab::Analysis, self.t(S::Analysis).to_owned()),
                        (InspectorTab::Style, self.t(S::StyleTab).to_owned()),
                        (InspectorTab::View, self.t(S::ViewerTab).to_owned()),
                    ];
                    widgets::tabs(ui, &mut self.tab, &items);
                });
            });
        let r = ui.min_rect();
        ui.painter().hline(
            ui.max_rect().x_range(),
            r.bottom(),
            egui::Stroke::new(1.0, t.border),
        );
        ScrollArea::vertical()
            .id_salt("inspector")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.set_width(ui.available_width());
                        match self.tab {
                            InspectorTab::Analysis => self.analysis(ui),
                            InspectorTab::Style => self.style_tab(ui),
                            InspectorTab::View => self.view_tab(ui),
                        }
                    });
            });
    }

    fn row_title(&mut self, ui: &mut Ui, i: usize) {
        let t = Tokens::of(ui);
        let kind = self.t(kind_name(&self.engine.model.rows[i].kind));
        let row = &self.doc.expressions[i];
        ui.horizontal(|ui| {
            widgets::swatch(ui, crate::engine::row_color(row, t.is_dark()));
            ui.label(RichText::new(kind).font(theme::strong(13.0)));
            ui.label(
                RichText::new(format!("#{}", i + 1))
                    .font(theme::mono(10.5))
                    .color(t.muted),
            );
        });
    }

    // --- Análisis ----------------------------------------------------------

    fn analysis(&mut self, ui: &mut Ui) {
        self.forms.copied.clear();
        self.forms.latex.clear();
        let Some(i) = self.index().filter(|i| {
            let k = self.doc.expressions[*i].kind;
            matches!(k, RowType::Expression | RowType::Table)
        }) else {
            widgets::empty(ui, self.t(S::SelectRow));
            return;
        };
        self.row_title(ui, i);
        let row = self.doc.expressions[i].clone();
        let m = self.engine.model.rows[i].clone();
        if let Some(e) = &m.error {
            if !row.input.trim().is_empty() {
                let t = Tokens::of(ui);
                ui.label(RichText::new(e.msg.text(self.lang())).color(t.alert_text()));
            }
            return;
        }
        if !m.missing.is_empty() {
            widgets::empty(ui, self.t(S::MissingFirst));
            return;
        }
        match &m.kind {
            Kind::Empty | Kind::Error => widgets::empty(ui, self.t(S::EmptyHint)),
            Kind::Table(_) => self.table_card(ui, i),
            Kind::Param(n, _) => {
                let p = self.doc.param(n).cloned();
                if let Some(p) = p {
                    if let Some(patch) = self.param_form(ui, &p) {
                        self.set_param(n, patch);
                    }
                }
            }
            Kind::Ode(_)
            | Kind::Init(_)
            | Kind::Map { .. }
            | Kind::Sequence(_)
            | Kind::Start(_) => {
                if let Some(s) = self.engine.source(i) {
                    self.system_form(ui, i, &s);
                }
            }
            Kind::Pde(_) | Kind::PdeCond(_) => {
                if let Some(Source::Pde(s)) = self.engine.source(i) {
                    self.pde_form(ui, &s);
                }
            }
            Kind::Calc(_) | Kind::Value(_) | Kind::Geo(_) => {
                self.full_answer(ui, i);
                if let Kind::Calc(c) = &m.kind {
                    if matches!(**c, Calc::Transform(_)) {
                        self.transform_form(ui, &row.id, &row.style);
                    }
                }
            }
            Kind::Fractal(_) => self.fractal_card(ui, i),
            Kind::Point(p) => {
                let v = &self.engine.values;
                let at: Vec<f64> = p
                    .iter()
                    .filter_map(|e| {
                        mathaxis_core::program::eval_const(e, &|n| v.get(n).copied()).ok()
                    })
                    .collect();
                if at.len() == p.len() {
                    self.point_card(ui, &at);
                }
            }
            _ => {}
        }
        let text = &self.doc.expressions[i].input;
        if self.engine.model.sampled
            && ["random", "randn"].iter().any(|w| text.contains(w))
            && list::wide(ui, Icon::Restart, self.t(S::NewSample))
        {
            self.exec(Cmd::Resample);
        }
        if let Some((s, o)) = tools::measure(&m.kind, m.decimals) {
            self.probe_card(ui, s, "m", &[o]);
        }
        if let Some(g) = tools::target(&self.engine.model, &self.doc, i) {
            self.operations(ui, i, &g.text, &g.subject);
        }
        if !self.forms.copied.is_empty() {
            ui.add_space(4.0);
            if list::wide(ui, Icon::Copy, self.t(S::CopyResults)) {
                let text = self.forms.copied.join("\n");
                ui.copy_text(text);
                self.notify(self.t(S::ResultsCopied));
            }
            if !self.forms.latex.is_empty()
                && list::wide(ui, Icon::Glyph("𝑓"), self.t(S::CopyLatex))
            {
                ui.copy_text(self.forms.latex.join("\n"));
                self.notify(self.t(S::LatexCopied));
            }
        }
    }

    fn point_card(&mut self, ui: &mut Ui, at: &[f64]) {
        let short = |x: f64| fmt_sig(x, 6);
        let deg = |x: f64| format!("{}°", fmt_sig(x.to_degrees(), 5));
        let (x, y) = (at[0], at[1]);
        let mut rows = vec![(
            self.t(S::Cartesian),
            format!(
                "({})",
                at.iter().map(|x| short(*x)).collect::<Vec<_>>().join(", ")
            ),
        )];
        if at.len() == 2 {
            rows.push((
                self.t(S::Polar),
                format!("({}, {})", short(x.hypot(y)), deg(y.atan2(x))),
            ));
        } else {
            for c in [Coords::Cylindrical, Coords::Spherical] {
                rows.push((self.coords_name(c), stage::coords_text([x, y, at[2]], c)));
            }
        }
        let n: f64 = at.iter().map(|x| x * x).sum::<f64>().sqrt();
        rows.push((self.t(S::Norm), short(n)));
        card(ui, |ui| {
            for (k, v) in &rows {
                widgets::kv(ui, k, v);
            }
        });
        self.forms
            .copied
            .extend(rows.into_iter().map(|(k, v)| format!("{k}: {v}")));
    }

    /// Resultado completo de una fila.
    fn full_answer(&mut self, ui: &mut Ui, i: usize) {
        let id = self.doc.expressions[i].id.clone();
        let a = self.engine.answer(i, &id);
        if let Some(p) = self.engine.answer_progress(&id) {
            widgets::progress(ui, p);
        }
        if let Some(a) = a {
            self.answer_card(ui, &id, &a, None);
        }
    }

    fn answer_card(
        &mut self,
        ui: &mut Ui,
        slot: &str,
        a: &std::sync::Arc<Option<Result<mathaxis_numeric::answer::Answer, mathaxis_core::Msg>>>,
        title: Option<&str>,
    ) {
        let t = Tokens::of(ui);
        if let Some(Err(e)) = &**a {
            ui.label(RichText::new(e.text(self.lang())).size(11.5).color(t.text2));
            return;
        }
        self.shown(slot, a, 15.0);
        let Some(s) = self.shown.get(slot) else {
            return;
        };
        for (k, l) in s.lines.iter().enumerate() {
            show_line(ui, Id::unique("inspector").with((slot, k)), l);
        }
        for n in &s.notes {
            ui.label(RichText::new(n).size(11.0).color(t.text2));
        }
        let head = title.map(|t| format!("{t}: ")).unwrap_or_default();
        self.forms.copied.push(format!("{head}{}", s.text));
        self.forms.latex.extend(s.latex.iter().cloned());
        let Some(Ok(a)) = &**a else { return };
        if a.steps.is_empty() {
            return;
        }
        let open = self.forms.steps.contains(slot);
        let text = self.t(if open { S::HideSteps } else { S::ShowSteps });
        let flip = ui.link(RichText::new(text).size(11.5)).clicked();
        if open {
            s.show_steps(ui, Id::unique("steps").with(slot), a, 14.0);
            let lang = self.lang();
            let lines = a.steps.iter().flat_map(|d| d.to_text(lang));
            self.forms.copied.extend(lines);
        }
        if flip && !self.forms.steps.remove(slot) {
            self.forms.steps.insert(slot.to_owned());
        }
    }

    /// Tarjeta con el resultado de una orden y un botón para llevarla a la lista.
    fn probe_card(&mut self, ui: &mut Ui, title: S, slot: &str, orders: &[String]) {
        self.probes(ui, title, slot, orders, &[]);
    }

    /// Como `probe_card`, con un rótulo para cada orden.
    fn probes(&mut self, ui: &mut Ui, title: S, slot: &str, orders: &[String], names: &[String]) {
        let name = self.t(title);
        let mut add = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::heading(ui, name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    add = Btn::icon(Icon::Plus)
                        .height(18.0)
                        .hint(self.t(S::AddToList))
                        .show(ui)
                        .clicked();
                });
            });
            for (k, o) in orders.iter().enumerate() {
                if let Some(n) = names.get(k) {
                    let c = Tokens::of(ui).text2;
                    let f = egui::FontId::new(13.0, theme::math());
                    ui.label(RichText::new(n).font(f).color(c));
                }
                let slot = format!("|{slot}{k}");
                match self.engine.probe(&slot, o) {
                    Some(a) => self.answer_card(ui, &slot, &a, Some(o)),
                    None => {
                        let p = self.engine.answer_progress(&format!("probe|{slot}"));
                        widgets::progress(ui, p.unwrap_or(0.0));
                    }
                }
            }
        });
        if add {
            self.insert(orders.to_vec(), title);
        }
    }

    fn input(ui: &mut Ui, v: &mut String, w: f32) -> egui::Response {
        ui.add(
            TextEdit::singleline(v)
                .font(theme::mono(11.5))
                .align(egui::Align2::LEFT_CENTER)
                .min_size(vec2(0.0, 22.0))
                .desired_width(w),
        )
    }

    /// Límites editables de una integral.
    fn limits(&mut self, ui: &mut Ui, vars: &[String]) {
        let t = Tokens::of(ui);
        for (k, v) in vars.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let w = (ui.available_width() - 72.0) / 2.0;
                Self::input(ui, &mut self.forms.limits[k][0], w);
                ui.label(RichText::new(format!("≤ {} ≤", crate::engine::italic(v))).color(t.text2));
                Self::input(ui, &mut self.forms.limits[k][1], w);
            });
        }
    }

    fn operations(&mut self, ui: &mut Ui, i: usize, f: &str, subject: &Subject) {
        let t = Tokens::of(ui);
        match subject {
            Subject::Scalar(v) if v.len() == 1 => {
                let x = &v[0];
                self.probe_card(ui, S::Derivative, "d", &[format!("diff({f}, {x})")]);
                self.notable_card(ui, i);
                self.section(ui, S::TangentAt);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} =", crate::engine::italic(x))).color(t.text2),
                    );
                    let w = ui.available_width() - 4.0;
                    Self::input(ui, &mut self.forms.at[0], w);
                });
                let a = self.forms.at[0].trim().to_owned();
                self.probe_card(ui, S::Tangent, "t", &[format!("tangent({f}, {a})")]);
                self.section(ui, S::DefiniteIntegral);
                self.limits(ui, v);
                let [a, b] = self.forms.limits[0].clone();
                self.probe_card(
                    ui,
                    S::IntegralValue,
                    "i",
                    &[format!("integral({f}, {x}, {a}, {b})")],
                );
            }
            Subject::Scalar(v) if v.len() <= 3 => {
                let d: Vec<String> = v.iter().map(|x| format!("diff({f}, {x})")).collect();
                let names: Vec<String> = v
                    .iter()
                    .map(|x| format!("∂/∂{}", crate::engine::italic(x)))
                    .collect();
                self.probes(ui, S::PartialDerivatives, "p", &d, &names);
                let kind = &self.engine.model.rows[i].kind;
                // Integrar los dos lados de una ecuación no significa nada.
                if matches!(kind, Kind::Implicit { .. }) {
                    return;
                }
                if matches!(kind, Kind::Surface(s) if s.form == SurfaceForm::Z) {
                    self.gradient_card(ui, i, f, v);
                }
                self.section(ui, S::DefiniteIntegral);
                self.limits(ui, v);
                let l = self.forms.limits[..v.len()]
                    .iter()
                    .zip(v)
                    .map(|([a, b], x)| format!("{x}, {a}, {b}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.probe_card(
                    ui,
                    S::IntegralValue,
                    "i",
                    &[format!("integral{}({f}, {l})", v.len())],
                );
            }
            Subject::Scalar(_) => {}
            Subject::Field(v) => {
                if v.len() == 1 {
                    self.probe_card(ui, S::Derivative, "d", &[format!("diff({f}, {})", v[0])]);
                } else {
                    self.probe_card(ui, S::Jacobian, "j", &[format!("jacobian({f})")]);
                }
            }
            Subject::Matrix(n, k) => {
                ui.label(
                    RichText::new(format!("{n} × {k}"))
                        .font(theme::mono(11.0))
                        .color(t.muted),
                );
                if n == k {
                    self.probe_card(ui, S::Determinant, "det", &[format!("det({f})")]);
                    self.probe_card(ui, S::Eigenvalues, "eig", &[format!("eig({f})")]);
                    self.probe_card(ui, S::Inverse, "inv", &[format!("inv({f})")]);
                }
                self.probe_card(ui, S::Rank, "rank", &[format!("rank({f})")]);
            }
        }
    }

    pub(crate) fn section(&self, ui: &mut Ui, s: S) {
        widgets::section(ui, self.t(s));
    }

    /// Gradiente y plano tangente en un punto editable.
    fn gradient_card(&mut self, ui: &mut Ui, i: usize, f: &str, v: &[String]) {
        let t = Tokens::of(ui);
        self.section(ui, S::AtPoint);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let w = (ui.available_width() - 56.0) / 2.0;
            for (k, x) in v.iter().enumerate() {
                ui.label(RichText::new(crate::engine::italic(x)).color(t.text2));
                Self::input(ui, &mut self.forms.at[k], w);
            }
        });
        let at: Vec<f64> = self
            .forms
            .at
            .iter()
            .filter_map(|s| {
                let e = self.engine.model.resolve_text(s).ok()?;
                let v = &self.engine.values;
                mathaxis_core::program::eval_const(&e, &|n| v.get(n).copied()).ok()
            })
            .collect();
        let Kind::Surface(s) = self.engine.model.rows[i].kind.clone() else {
            return;
        };
        if let [a, b] = at[..] {
            if let Some([z, dx, dy]) = gradient_at(&s, &self.engine.values, [a, b]) {
                let rows = [
                    (self.t(S::Value), fmt_sig(z, 8)),
                    (
                        self.t(S::Gradient),
                        format!("({}, {})", fmt_sig(dx, 6), fmt_sig(dy, 6)),
                    ),
                    (self.t(S::MaxSlope), fmt_sig(dx.hypot(dy), 6)),
                ];
                card(ui, |ui| {
                    for (k, v) in &rows {
                        widgets::kv(ui, k, v);
                    }
                });
                self.forms
                    .copied
                    .extend(rows.iter().map(|(k, v)| format!("{k}: {v}")));
            }
        }
        let [a, b] = self.forms.at.clone();
        self.probe_card(
            ui,
            S::TangentPlane,
            "tp",
            &[format!("tangentplane({f}, {a}, {b})")],
        );
    }

    /// Raíces, extremos y cortes visibles; cada uno se puede fijar en el dibujo.
    fn notable_card(&mut self, ui: &mut Ui, i: usize) {
        let Some(w) = self.viewer.window else { return };
        let doc = self.doc.clone();
        let marks = self.engine.notable(&doc, i, &w);
        if marks.is_empty() {
            return;
        }
        let t = Tokens::of(ui);
        self.section(ui, S::NotablePoints);
        let mut go = None;
        card(ui, |ui| {
            for m in marks.iter().take(14) {
                let name = self.t(m.kind.name());
                let v = stage::pair(m.at[0], m.at[1]);
                let r = ui
                    .scope(|ui| widgets::kv(ui, name, &v))
                    .response
                    .interact(egui::Sense::click());
                if r.hovered() {
                    ui.painter()
                        .rect_filled(r.rect, 3, t.hover.gamma_multiply(0.6));
                }
                if r.on_hover_text(self.t(S::PinHint)).clicked() {
                    go = Some([m.at[0], m.at[1]]);
                }
            }
        });
        let text = marks
            .iter()
            .map(|m| format!("{}: ({}, {})", self.t(m.kind.name()), m.at[0], m.at[1]));
        let text: Vec<String> = text.collect();
        self.forms.copied.extend(text);
        if let Some([x, y]) = go {
            self.view(|v| {
                v.pins.push(mathaxis_core::document::Pin {
                    at: [x, y, 0.0],
                    flat: true,
                });
            });
        }
    }

    fn transform_form(&mut self, ui: &mut Ui, id: &str, style: &Style) {
        self.section(ui, S::Animation);
        let mut s = style.clone();
        let mut changed = field(ui, self.t(S::Progress), |ui| {
            widgets::slider(ui, &mut s.progress, 0.0..=1.0, false).changed()
        });
        changed |= ui.checkbox(&mut s.svd, self.t(S::SvdSteps)).changed();
        if changed {
            self.viewer.morph = None;
            self.style(id, |x| *x = s);
        }
        if list::wide(ui, Icon::Play, self.t(S::Animate)) {
            self.exec(Cmd::Animate);
        }
    }

    // --- Sistemas dinámicos ------------------------------------------------

    fn system_form(&mut self, ui: &mut Ui, i: usize, src: &Source) {
        let key = src.key();
        let old = self.doc.simulation(&key);
        let mut s = old.clone();
        let states = src.states();
        let map = src.is_map();
        self.warnings(ui, &key);
        let views = [
            (SimView::Trajectory, S::Trajectory),
            (SimView::Phase, S::Phases),
            (SimView::Series, S::Series),
            (SimView::Sweep, S::Sweep),
            (SimView::Bifurcation, S::Bifurcation),
            (SimView::Poincare, S::Poincare),
            (SimView::Basins, S::Basins),
            (SimView::Lyapunov, S::Lyapunov),
        ];
        let items: Vec<(SimView, String)> = views
            .iter()
            .filter(|v| self.why(&Cmd::SimView(v.0)).is_none())
            .map(|(v, n)| (*v, self.t(*n).to_owned()))
            .collect();
        let mut view = s.view;
        field(ui, self.t(S::ViewKind), |ui| {
            let w = ui.available_width();
            widgets::combo(ui, "sim-view", &mut view, &items, w)
        });
        if view != s.view {
            self.sim_view(view);
            return;
        }
        if map {
            field(ui, self.t(S::Iterations), |ui| {
                number(ui, &mut s.duration, 1.0, 2.0..=5000.0)
            });
            s.duration = s.duration.round();
        } else {
            self.section(ui, S::Integrator);
            self.integrator_form(ui, &mut s);
            field(ui, self.t(S::Duration), |ui| {
                number(ui, &mut s.duration, 0.2, 1e-3..=1e6)
            });
            field(ui, self.t(S::Trail), |ui| {
                number(ui, &mut s.trail, 0.1, 0.0..=1e6)
            });
            self.axes_form(ui, &mut s, &states);
        }
        if s.view == SimView::Phase {
            ui.checkbox(&mut s.direction_field, self.t(S::DirectionField));
            ui.checkbox(&mut s.nullclines, self.t(S::Nullclines));
            ui.checkbox(&mut s.equilibria, self.t(S::Equilibria));
        }
        if s.view.is_study() {
            self.study_form(ui, i, &mut s, &states, map);
        }
        if s.view == SimView::Poincare {
            self.section_form(ui, &key, &mut s);
        } else if !map && !matches!(s.view, SimView::Bifurcation | SimView::Lyapunov) {
            self.events_form(ui, &key, &mut s);
        }
        if s != old {
            // Los límites del barrido se corrigen antes de comprobarlos.
            if s.study.from == s.study.to {
                s.study.to += 1.0;
            }
            self.simulate(&key, |x| *x = s.clone());
        }
        if !map {
            self.starts_form(ui, &key, &s, &states);
        }
        if s.view == SimView::Phase {
            self.equilibria_card(ui, &key);
        }
        if matches!(src, Source::Map(_)) {
            self.cycle_card(ui, &key);
        }
        if s.view == SimView::Basins {
            self.basins_card(ui, &key);
        }
        if !matches!(src, Source::Terms(_)) {
            self.exponents_card(ui, i, &key, &s);
        }
    }

    /// Motivo por el que una solución se detuvo o puede no ser fiable.
    fn warnings(&mut self, ui: &mut Ui, key: &str) {
        let t = Tokens::of(ui);
        let list = self.run_warnings(key);
        for w in list {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(w).size(11.5).color(t.warn_text()));
            });
        }
    }

    pub fn run_warnings(&self, key: &str) -> Vec<String> {
        let l = self.lang();
        let mut out = Vec::new();
        match self.engine.last_pde(key).map(|r| &**r) {
            Some(Err(e)) => out.push(e.text(l)),
            Some(Ok(s)) => {
                let h = &s.health;
                if h.unstable {
                    out.push(self.tf(S::PdeUnstable, &[&fmt_sig(h.stable_step, 3)]));
                }
                match h.end {
                    End::BlewUp(t) => out.push(self.tf(S::PdeBlewUp, &[&fmt_sig(t, 4)])),
                    End::Exhausted(t) => out.push(self.tf(S::PdeExhausted, &[&fmt_sig(t, 4)])),
                    End::Done | End::Cancelled(_) => {}
                }
            }
            None => {}
        }
        match self.engine.solution(key).map(|r| &**r) {
            Some(Err(e)) => out.push(e.text(l)),
            Some(Ok(r)) => {
                for (k, x) in r.tracks.iter().enumerate() {
                    let at = x.t.last().copied().unwrap_or(0.0);
                    let s = match x.stop {
                        Stop::End | Stop::Cancelled => None,
                        Stop::Diverged => Some(S::StopDiverged),
                        Stop::Undefined => Some(S::StopUndefined),
                        Stop::MinStep => Some(S::StopMinStep),
                        Stop::TooManySteps => Some(S::StopTooMany),
                        Stop::Event(e) => {
                            let at = fmt_sig(at, 6);
                            let n = [(k + 1).to_string(), (e + 1).to_string()];
                            out.push(self.tf(S::StopEvent, &[&n[0], &at, &n[1]]));
                            None
                        }
                    };
                    if let Some(s) = s {
                        out.push(self.tf(s, &[&(k + 1).to_string(), &fmt_sig(at, 4)]));
                    }
                    if self.doc.simulation(key).view == SimView::Poincare && x.is_empty() {
                        out.push(self.tf(S::SectionNone, &[&(k + 1).to_string()]));
                    }
                    if let Some(t) = x.switched.filter(|_| k == 0) {
                        out.push(self.tf(S::StiffSwitched, &[&fmt_sig(t, 3)]));
                    }
                    if x.stiff {
                        out.push(self.tf(S::StiffWarning, &[&(k + 1).to_string()]));
                    }
                }
                if let Some(d) = &r.diagram {
                    if d.diverged > 0 {
                        out.push(self.tf(S::SweepDiverged, &[&d.diverged.to_string()]));
                    }
                    if d.partial {
                        out.push(self.t(S::SweepPartial).into());
                    }
                }
            }
            None => {}
        }
        out.truncate(6);
        out
    }

    pub fn integrator_form(&mut self, ui: &mut Ui, s: &mut Simulation) {
        let items = METHODS.map(|(m, name)| (m, self.t(name).to_owned()));
        field(ui, self.t(S::MethodLabel), |ui| {
            let w = ui.available_width();
            widgets::combo(ui, "method", &mut s.method, &items, w)
        });
        if s.method == Method::Rk4 {
            field(ui, self.t(S::Step), |ui| {
                ui.add_sized(
                    vec2(ui.available_width(), 22.0),
                    DragValue::new(&mut s.step)
                        .speed(0.001)
                        .range(1e-6..=10.0)
                        .max_decimals(6),
                )
            });
        } else {
            for (l, v) in [
                (S::RelTolerance, &mut s.rtol),
                (S::AbsTolerance, &mut s.atol),
            ] {
                let items: Vec<(i32, String)> = (3..=13).map(|k| (-k, format!("1e-{k}"))).collect();
                let mut e = v.log10().round() as i32;
                field(ui, self.t(l), |ui| {
                    let w = ui.available_width();
                    if widgets::combo(ui, self.t(l), &mut e, &items, w) {
                        *v = 10f64.powi(e);
                    }
                });
            }
        }
    }

    fn axes_form(&mut self, ui: &mut Ui, s: &mut Simulation, states: &[String]) {
        let plain = matches!(
            s.view,
            SimView::Series | SimView::Bifurcation | SimView::Lyapunov
        );
        if states.len() < 2 || plain {
            return;
        }
        let flat = self.doc.view.mode == ViewMode::D2;
        let n = states.len().min(if flat { 2 } else { 3 });
        let mut ax = dynamics::axes(s, states.len(), n);
        let items: Vec<(usize, String)> = states
            .iter()
            .enumerate()
            .map(|(k, s)| (k, crate::engine::italic(s)))
            .collect();
        let mut changed = false;
        field(ui, self.t(S::Axes), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (ui.available_width() - 4.0 * (n as f32 - 1.0)) / n as f32;
            for (k, a) in ax.iter_mut().enumerate() {
                changed |= widgets::combo(ui, &format!("axis{k}"), a, &items, w);
            }
        });
        if changed {
            s.axes = ax;
            self.viewer.fit = true;
        }
    }

    fn study_form(
        &mut self,
        ui: &mut Ui,
        i: usize,
        s: &mut Simulation,
        states: &[String],
        map: bool,
    ) {
        let bif = s.view != SimView::Sweep;
        self.section(
            ui,
            match s.view {
                SimView::Bifurcation => S::Bifurcation,
                SimView::Lyapunov => S::Lyapunov,
                _ => S::Sweep,
            },
        );
        let params: Vec<(String, String)> = self
            .engine
            .params_of(i)
            .into_iter()
            .map(|p| (p.clone(), crate::engine::italic(&p)))
            .collect();
        let y = &mut s.study;
        let mut param = y.param.clone();
        let changed = field(ui, self.t(S::Parameter), |ui| {
            let w = ui.available_width();
            widgets::combo(ui, "study-param", &mut param, &params, w)
        });
        if changed {
            if let Some(p) = self.doc.param(&param) {
                (y.from, y.to) = (p.min, p.max);
            }
            y.param = param;
            self.viewer.fit = true;
        }
        let span = (y.to - y.from).abs().max(1e-6);
        for (l, v) in [(S::From, &mut y.from), (S::To, &mut y.to)] {
            field(ui, self.t(l), |ui| number(ui, v, span / 200.0, -1e9..=1e9));
        }
        field(ui, self.t(S::ValuesCount), |ui| {
            ui.add_sized(
                vec2(ui.available_width(), 22.0),
                DragValue::new(&mut y.count)
                    .speed(1.0)
                    .range(2..=if bif { MAX_SWEEP } else { dynamics::MAX_TRACKS }),
            )
        });
        if s.view != SimView::Bifurcation {
            return;
        }
        let names: Vec<(usize, String)> = states
            .iter()
            .enumerate()
            .map(|(k, s)| (k, crate::engine::italic(s)))
            .collect();
        if !map {
            field(ui, self.t(S::Observe), |ui| {
                let w = ui.available_width();
                widgets::combo(ui, "observe", &mut y.observe, &names, w)
            });
            segmented(
                ui,
                &mut y.section,
                &[
                    (SectionKind::Maxima, self.t(S::LocalMaxima)),
                    (SectionKind::Poincare, self.t(S::PoincareSection)),
                ],
            );
            if y.section == SectionKind::Poincare {
                field(ui, self.t(S::CrossState), |ui| {
                    let w = ui.available_width();
                    widgets::combo(ui, "cross", &mut y.cross, &names, w)
                });
                field(ui, self.t(S::Level), |ui| {
                    number(ui, &mut y.level, 0.02, -1e9..=1e9)
                });
            }
        }
        let l = if map { S::DiscardSteps } else { S::DiscardTime };
        field(ui, self.t(l), |ui| {
            number(ui, &mut y.transient, 1.0, 0.0..=1e6)
        });
        field(ui, self.t(S::KeepPoints), |ui| {
            ui.add_sized(
                vec2(ui.available_width(), 22.0),
                DragValue::new(&mut y.keep).speed(1.0).range(1..=MAX_KEEP),
            )
        });
    }

    fn direction_form(&self, ui: &mut Ui, d: &mut Crossing) {
        let items = [
            (Crossing::Both, self.t(S::CrossBoth)),
            (Crossing::Up, self.t(S::CrossUp)),
            (Crossing::Down, self.t(S::CrossDown)),
        ];
        segmented(ui, d, &items);
    }

    fn section_form(&mut self, ui: &mut Ui, key: &str, s: &mut Simulation) {
        self.section(ui, S::PoincareSection);
        let p = &mut s.poincare;
        field(ui, self.t(S::SectionAt), |ui| {
            let w = ui.available_width();
            Self::input(ui, &mut p.expr, w).on_hover_text(self.t(S::SectionHint));
        });
        self.direction_form(ui, &mut p.direction);
        field(ui, self.t(S::DiscardTime), |ui| {
            number(ui, &mut p.transient, 1.0, 0.0..=1e6)
        });
        field(ui, self.t(S::KeepPoints), |ui| {
            ui.add_sized(
                vec2(ui.available_width(), 22.0),
                DragValue::new(&mut p.keep)
                    .speed(10.0)
                    .range(1..=MAX_SECTION),
            )
        });
        if let Some(Ok(r)) = self.engine.solution(key).map(|r| &**r) {
            let n: usize = r.tracks.iter().map(|t| t.len()).sum();
            let text = self.tf(S::SectionCount, &[&n.to_string()]);
            ui.label(RichText::new(text).size(11.5).color(Tokens::of(ui).text2));
        }
    }

    /// Funciones cuyos ceros se marcan sobre la solución.
    fn events_form(&mut self, ui: &mut Ui, key: &str, s: &mut Simulation) {
        self.section(ui, S::Events);
        let muted = Tokens::of(ui).text2;
        let run = self.engine.solution(key).cloned();
        let run = run.as_ref().and_then(|r| r.as_ref().as_ref().ok());
        let mut drop_ = None;
        for (k, e) in s.events.iter_mut().enumerate() {
            ui.push_id(("event", k), |ui| {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new((k + 1).to_string()).color(muted));
                        let w = ui.available_width() - 26.0;
                        Self::input(ui, &mut e.expr, w).on_hover_text(self.t(S::EventHint));
                        if Btn::icon(Icon::Close)
                            .height(20.0)
                            .hint(self.t(S::Delete))
                            .show(ui)
                            .clicked()
                        {
                            drop_ = Some(k);
                        }
                    });
                    self.direction_form(ui, &mut e.direction);
                    ui.checkbox(&mut e.stop, self.t(S::EventStop));
                    let Some(r) = run.filter(|_| !e.expr.trim().is_empty()) else {
                        return;
                    };
                    let hits = || {
                        r.tracks
                            .iter()
                            .flat_map(|t| &t.hits)
                            .filter(move |h| h.event == k)
                    };
                    let n = hits().count();
                    if n == 0 {
                        ui.label(RichText::new(self.t(S::EventNone)).size(11.5).color(muted));
                        return;
                    }
                    let mut list: Vec<String> = hits().take(6).map(|h| fmt_sig(h.t, 6)).collect();
                    if n > list.len() {
                        list.push("…".into());
                    }
                    widgets::kv(ui, &self.tf(S::EventCount, &[&n.to_string()]), "");
                    let text = format!("t ≈ {}", list.join(", "));
                    ui.label(RichText::new(text).font(theme::mono(11.0)));
                });
            });
        }
        if let Some(k) = drop_ {
            s.events.remove(k);
        }
        if s.events.len() < MAX_EVENTS && list::wide(ui, Icon::Plus, self.t(S::AddEvent)) {
            s.events.push(Event::default());
        }
        if let Some(r) = run.filter(|r| r.tracks.iter().any(|t| !t.hits.is_empty())) {
            if list::wide(ui, Icon::Copy, self.t(S::EventTable)) {
                ui.ctx().copy_text(r.events(key).to_tsv());
            }
        }
    }

    /// Condiciones iniciales añadidas además de las escritas en la lista.
    fn starts_form(&mut self, ui: &mut Ui, key: &str, s: &Simulation, states: &[String]) {
        self.section(ui, S::MoreStarts);
        let mut list = s.starts.clone();
        let mut drop_ = None;
        for (k, y) in list.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let color = crate::plane::tone_color(
                    dynamics::tone(k + 1),
                    crate::plane::palette(0),
                    Tokens::of(ui).is_dark(),
                );
                widgets::swatch(ui, color);
                let n = y.len().max(1) as f32;
                let w = ((ui.available_width() - 28.0) / n - 4.0).max(28.0);
                for (j, v) in y.iter_mut().enumerate() {
                    ui.add_sized(vec2(w, 20.0), DragValue::new(v).speed(0.02).max_decimals(5))
                        .on_hover_text(states.get(j).map_or("", String::as_str));
                }
                if Btn::icon(Icon::Close)
                    .height(20.0)
                    .hint(self.t(S::Delete))
                    .show(ui)
                    .clicked()
                {
                    drop_ = Some(k);
                }
            });
        }
        if let Some(k) = drop_ {
            list.remove(k);
        }
        if list.len() + 1 < mathaxis_core::document::MAX_STARTS
            && list::wide(ui, Icon::Plus, self.t(S::AddStart))
        {
            // Cerca de la primera, para comparar las dos soluciones.
            let first = self
                .engine
                .solution(key)
                .and_then(|r| r.as_ref().as_ref().ok())
                .and_then(|r| r.tracks.first().map(|t| t.state(0).to_vec()));
            let mut y = first.unwrap_or_else(|| vec![0.0; states.len()]);
            let step = 0.1 * (list.len() + 1) as f64;
            y[0] += step;
            list.push(y);
        }
        if list != s.starts {
            self.simulate(key, |s| s.starts = list);
        }
    }

    fn equilibria_card(&mut self, ui: &mut Ui, key: &str) {
        let t = Tokens::of(ui);
        let Some(p) = self.engine.equilibria(key).cloned() else {
            return;
        };
        let Ok(p) = &*p else { return };
        self.section(ui, S::Equilibria);
        if !p.autonomous {
            ui.label(
                RichText::new(self.t(S::NotAutonomous))
                    .size(11.5)
                    .color(t.text2),
            );
            return;
        }
        if p.equilibria.points.is_empty() {
            ui.label(
                RichText::new(self.t(S::NoEquilibria))
                    .size(11.5)
                    .color(t.text2),
            );
            return;
        }
        for e in p.equilibria.points.iter().take(20) {
            let at =
                e.at.iter()
                    .map(|x| fmt_sig(*x, 5))
                    .collect::<Vec<_>>()
                    .join(", ");
            let name = self.t(stability_name(e.stability));
            let values = eigenvalues(&e.eigenvalues);
            card(ui, |ui| {
                ui.label(RichText::new(name).font(theme::strong(12.0)));
                widgets::kv(ui, self.t(S::Point), &format!("({at})"));
                widgets::kv(ui, "λ", &values);
            });
            self.forms
                .copied
                .push(format!("{name}: ({at}); λ = {values}"));
        }
        ui.label(
            RichText::new(self.t(S::LinearizationNote))
                .size(11.0)
                .color(t.muted),
        );
    }

    /// Datos de un fractal y, si es de Newton, sus raíces con su color.
    fn fractal_card(&mut self, ui: &mut Ui, i: usize) {
        let doc = self.doc.clone();
        let Some(o) = self.engine.orbits_of(&doc, i) else {
            return;
        };
        let limit = self.t(S::FractalLimit);
        card(ui, |ui| widgets::kv(ui, limit, &o.count.to_string()));
        if o.roots.is_empty() {
            return;
        }
        self.section(ui, S::FractalRoots);
        card(ui, |ui| {
            for (k, z) in o.roots.iter().enumerate() {
                ui.horizontal(|ui| {
                    widgets::swatch(ui, tag_color(k));
                    ui.label(RichText::new(stage::complex(*z)).font(theme::mono(11.5)));
                });
            }
        });
        let list = o
            .roots
            .iter()
            .map(|z| format!("z ≈ {}", stage::complex(*z)));
        self.forms.copied.extend(list);
    }

    /// Atractores de las cuencas dibujadas, con su color y lo que ocupan.
    fn basins_card(&mut self, ui: &mut Ui, key: &str) {
        let t = Tokens::of(ui);
        self.section(ui, S::Attractors);
        let Some(b) = self.engine.last_basins(key).cloned() else {
            return;
        };
        let note = |ui: &mut Ui, s: &str| {
            ui.label(RichText::new(s).size(11.5).color(t.text2));
        };
        let b = match &*b {
            Ok(b) => b,
            Err(e) => return note(ui, e.text(self.lang()).as_ref()),
        };
        let percent = |x: f64| format!("{} %", fmt_sig(100.0 * x, 3));
        if b.attractors.is_empty() {
            note(ui, self.t(S::NoAttractors));
        }
        for (k, a) in b.attractors.iter().enumerate() {
            let name = format!("{} · {}", k + 1, self.t(stage::attractor(a.shape)));
            let at: Vec<String> = a.points[0][..b.n].iter().map(|x| fmt_sig(*x, 5)).collect();
            let at = format!("({})", at.join(", "));
            let part = percent(a.share);
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    widgets::swatch(ui, tag_color(a.tag));
                    ui.label(RichText::new(&name).font(theme::strong(12.0)));
                });
                widgets::kv(ui, self.t(S::Point), &at);
                widgets::kv(ui, self.t(S::BasinShare), &part);
            });
            self.forms.copied.push(format!("{name}: {at}; {part}"));
        }
        for (l, x) in [
            (S::BasinEscapes, b.escaping),
            (S::BasinUnsettled, b.unsettled),
        ] {
            if x > 0.0 {
                widgets::kv(ui, self.t(l), &percent(x));
            }
        }
        ui.label(
            RichText::new(self.t(S::BasinNote))
                .size(11.0)
                .color(t.muted),
        );
    }

    /// Ajustes, fiabilidad y valores de una EDP.
    fn pde_form(&mut self, ui: &mut Ui, s: &PdeSystem) {
        let key = s.key();
        let old = self.doc.simulation(&key);
        let mut sim = old.clone();
        self.warnings(ui, &key);
        let q = &mut sim.pde;
        let steady = s.is_steady();
        if s.dims == 1 && !steady {
            let items = [(PdeLook::Profile, S::PdeProfile), (PdeLook::Map, S::PdeMap)]
                .map(|(v, n)| (v, self.t(n).to_owned()));
            field(ui, self.t(S::PdeLookLabel), |ui| {
                let w = ui.available_width();
                widgets::combo(ui, "pde-look", &mut q.look, &items, w)
            });
        }
        if s.vars.len() > 1 {
            let names = s.vars.iter().enumerate();
            let items: Vec<(usize, String)> =
                names.map(|(k, v)| (k, crate::engine::italic(v))).collect();
            field(ui, self.t(S::PdeShown), |ui| {
                let w = ui.available_width();
                widgets::combo(ui, "pde-shown", &mut q.shown, &items, w)
            });
        }
        self.section(ui, S::PdeMesh);
        let sizes: &[u32] = match s.dims {
            1 => &[50, 100, 200, 400, 800, 1600],
            _ => &[32, 64, 96, 128, 192, 256, 384],
        };
        let mut items: Vec<(u32, String)> = vec![(0, self.t(S::MethodAuto).to_owned())];
        items.extend(sizes.iter().map(|n| (*n, n.to_string())));
        if !items.iter().any(|x| x.0 == q.nodes) {
            // Un número elegido por MCP o a mano en el proyecto.
            items.push((q.nodes, q.nodes.to_string()));
        }
        field(ui, self.t(S::PdeNodes), |ui| {
            let w = ui.available_width();
            widgets::combo(ui, "pde-nodes", &mut q.nodes, &items, w)
        });
        let last = self.engine.last_pde(&key).cloned();
        let done = last.as_ref().and_then(|r| r.as_ref().as_ref().ok());
        if !steady {
            let items = [(false, S::PdeAdaptive), (true, S::PdeFixed)]
                .map(|(v, n)| (v, self.t(n).to_owned()));
            let mut fixed = q.step > 0.0;
            let changed = field(ui, self.t(S::PdeStep), |ui| {
                let w = ui.available_width();
                widgets::combo(ui, "pde-step", &mut fixed, &items, w)
            });
            if changed {
                // El mayor que es estable, con algo de margen.
                let h = done.map_or(1e-3, |r| 0.8 * r.health.stable_step);
                q.step = if fixed { h.clamp(1e-9, 1e3) } else { 0.0 };
            }
            if q.step > 0.0 {
                field(ui, "", |ui| {
                    let speed = q.step * 0.01;
                    ui.add_sized(
                        vec2(ui.available_width(), 22.0),
                        DragValue::new(&mut q.step)
                            .speed(speed)
                            .range(1e-9..=1e3)
                            .max_decimals(9),
                    )
                });
            }
        }
        let assumed = done.map_or(0, |r| r.health.assumed);
        if assumed > 0 || q.edges != EdgeRule::Insulated {
            let items = [
                (EdgeRule::Insulated, S::PdeInsulated),
                (EdgeRule::Zero, S::PdeZero),
                (EdgeRule::Periodic, S::PdePeriodic),
            ]
            .map(|(v, n)| (v, self.t(n).to_owned()));
            field(ui, self.t(S::PdeEdges), |ui| {
                let w = ui.available_width();
                widgets::combo(ui, "pde-edges", &mut q.edges, &items, w)
            });
        }
        if sim != old {
            if sim.pde.look != old.pde.look {
                self.viewer.fit = true;
            }
            self.simulate(&key, |x| *x = sim.clone());
        }
        if let Some(r) = done {
            self.pde_health(ui, s, r);
            self.pde_spot(ui, &key, r);
        }
    }

    fn pde_health(&mut self, ui: &mut Ui, s: &PdeSystem, r: &Solution) {
        let t = Tokens::of(ui);
        self.section(ui, S::PdeHealth);
        let h = &r.health;
        let scheme = match h.scheme {
            Scheme::Chebyshev => S::PdeChebyshev,
            Scheme::Explicit => S::PdeExplicit,
            Scheme::Fixed => S::PdeFixedStep,
            Scheme::Newton => S::PdeNewton,
        };
        let n: Vec<String> = r.nodes[..r.dims].iter().map(|n| n.to_string()).collect();
        let steps = match h.rejected {
            0 => h.steps.to_string(),
            k => self.tf(S::PdeStepsBoth, &[&h.steps.to_string(), &k.to_string()]),
        };
        let mut rows = vec![
            (S::PdeScheme, self.t(scheme).to_owned()),
            (S::PdeMeshUsed, n.join(" × ")),
            (S::PdeStepsUsed, steps),
        ];
        if let Some(e) = h.error {
            rows.push((S::PdeError, format!("≈ {}", fmt_sig(e, 2))));
        }
        if !r.steady() && h.stable_step < 1e100 {
            rows.push((S::PdeStableStep, format!("≤ {}", fmt_sig(h.stable_step, 3))));
        }
        card(ui, |ui| {
            for (k, v) in &rows {
                widgets::kv(ui, self.t(*k), v);
            }
        });
        for (k, v) in rows {
            self.forms.copied.push(format!("{}: {v}", self.t(k)));
        }
        let mut notes = Vec::new();
        if !s.assumed.is_empty() {
            let list: Vec<&str> = s.assumed.iter().map(|v| &**v).collect();
            notes.push(self.tf(S::PdeAssumedRange, &[&list.join(", ")]));
        }
        if h.assumed > 0 {
            notes.push(self.tf(S::PdeAssumedEdges, &[&h.assumed.to_string()]));
        }
        for n in notes {
            ui.label(RichText::new(n).size(11.0).color(t.muted));
        }
    }

    /// Valor de las incógnitas en un punto y un instante.
    fn pde_spot(&mut self, ui: &mut Ui, key: &str, r: &Solution) {
        let t = Tokens::of(ui);
        self.section(ui, S::AtPoint);
        let end = r.times.last().copied().unwrap_or(0.0);
        let mid = |k: usize| (r.lo[k] + r.hi[k]) / 2.0;
        // Mientras se reproduce, el instante es el que se ve.
        let playing = self.engine.play.get(key).is_some_and(|p| p.playing);
        let mut at = self.forms.spot.unwrap_or([mid(0), mid(1), end]);
        if playing {
            at[2] = self.engine.pde_time(key);
        }
        let mut names = vec![("𝑥", 0, [r.lo[0], r.hi[0]])];
        if r.dims == 2 {
            names.push(("𝑦", 1, [r.lo[1], r.hi[1]]));
        }
        if !r.steady() {
            names.push(("𝑡", 2, [r.times[0], end]));
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let n = names.len() as f32;
            let w = (ui.available_width() - 20.0 * n) / n;
            for (name, k, range) in &names {
                ui.label(RichText::new(*name).color(t.text2));
                at[*k] = at[*k].clamp(range[0], range[1]);
                ui.add_sized(
                    vec2(w, 22.0),
                    DragValue::new(&mut at[*k])
                        .speed((range[1] - range[0]) / 200.0)
                        .range(range[0]..=range[1])
                        .max_decimals(6),
                );
            }
        });
        self.forms.spot = Some(at);
        let list: Vec<(String, String)> = r
            .vars
            .iter()
            .enumerate()
            .map(|(k, v)| {
                let x = r.value(k, [at[0], at[1]], at[2]);
                // Solo las cifras que el error estimado deja creer.
                let e = r.health.error.unwrap_or(0.0).max(1e-9 * r.scale(k));
                let x = x.map_or("—".into(), |x| {
                    let n = (x.abs() / e).log10() + 2.0;
                    let n = if n < 0.0 {
                        0
                    } else {
                        n.clamp(1.0, 9.0) as usize
                    };
                    format!("≈ {}", if n == 0 { "0".into() } else { fmt_sig(x, n) })
                });
                (crate::engine::italic(v), x)
            })
            .collect();
        card(ui, |ui| {
            for (n, v) in &list {
                widgets::kv(ui, n, v);
            }
        });
        for (n, v) in list {
            self.forms.copied.push(format!("{n} {v}"));
        }
    }

    /// Exponentes de Lyapunov: se calculan al pedirlos y siguen al sistema.
    fn exponents_card(&mut self, ui: &mut Ui, i: usize, key: &str, s: &Simulation) {
        self.section(ui, S::LyapunovExponents);
        if !self.forms.exponents.contains(key) {
            if list::wide(ui, Icon::Lyapunov, self.t(S::LyapunovCompute)) {
                self.forms.exponents.insert(key.to_owned());
            }
            return;
        }
        let t = Tokens::of(ui);
        let r = self.engine.exponents(i, s);
        if let Some(p) = self.engine.exponents_progress(key) {
            widgets::progress(ui, p);
        }
        let Some(r) = r else { return };
        let e = match &*r {
            Ok(e) => e,
            Err(e) => {
                ui.label(RichText::new(e.text(self.lang())).size(11.5).color(t.text2));
                return;
            }
        };
        let motion = match e.motion() {
            Motion::Chaos => S::LyapunovChaos,
            Motion::Neutral => S::LyapunovNeutral,
            Motion::Settles => S::LyapunovSettles,
        };
        let mut rows: Vec<(String, String)> = e
            .values
            .iter()
            .zip(&e.errors)
            .enumerate()
            .map(|(k, (v, d))| (format!("𝜆{}", sub(k + 1)), with_error(*v, *d)))
            .collect();
        if let Some(d) = e.dimension() {
            rows.push((self.t(S::LyapunovDimension).into(), fmt_sig(d, 4)));
        }
        rows.push((self.t(S::LyapunovTime).into(), fmt_sig(e.time, 4)));
        card(ui, |ui| {
            ui.label(RichText::new(self.t(motion)).font(theme::strong(12.0)));
            for (k, v) in &rows {
                widgets::kv(ui, k, v);
            }
        });
        let lines = rows.iter().map(|(k, v)| format!("{k}: {v}"));
        self.forms.copied.extend(lines);
    }

    fn cycle_card(&mut self, ui: &mut Ui, key: &str) {
        let Some(Ok(r)) = self.engine.solution(key).map(|r| &**r) else {
            return;
        };
        let (n, list) = (
            r.cycle.len(),
            r.cycle
                .iter()
                .take(16)
                .map(|x| fmt_sig(*x, 8))
                .collect::<Vec<_>>(),
        );
        self.section(ui, S::LongRun);
        card(ui, |ui| {
            if n == 0 {
                ui.label(self.t(S::NoCycle));
                return;
            }
            widgets::kv(ui, self.t(S::Period), &n.to_string());
            for x in &list {
                ui.label(RichText::new(x).font(theme::mono(11.0)));
            }
        });
        if n > 0 {
            self.forms
                .copied
                .push(format!("{}: {n}\n{}", self.t(S::Period), list.join("\n")));
        }
    }

    // --- Estilo ------------------------------------------------------------

    fn style_tab(&mut self, ui: &mut Ui) {
        let Some(i) = self.index().filter(|i| {
            let k = self.doc.expressions[*i].kind;
            matches!(k, RowType::Expression | RowType::Table)
        }) else {
            widgets::empty(ui, self.t(S::SelectRow));
            return;
        };
        self.row_title(ui, i);
        let row = self.doc.expressions[i].clone();
        let kind = self.engine.model.rows[i].kind.clone();
        let system = matches!(
            kind,
            Kind::Ode(_) | Kind::Pde(_) | Kind::Map { .. } | Kind::Sequence(_)
        );
        if kind.dim().is_none() && !system {
            widgets::empty(ui, self.t(S::NothingDrawn));
            return;
        }
        self.section(ui, S::Color);
        self.color_row(ui, &row);
        let mut s = row.style.clone();
        let solid = crate::engine::exportable(&kind).is_some();
        let explicit = matches!(&kind, Kind::Surface(f) if f.form == SurfaceForm::Z);
        if solid {
            self.section(ui, S::Surface);
            let fills = self.fills();
            segmented(ui, &mut s.fill, &fills);
            if s.fill == mathaxis_core::document::Fill::Translucent {
                field(ui, self.t(S::Opacity), |ui| {
                    widgets::slider(ui, &mut s.opacity, 0.05..=1.0, false)
                });
            }
            ui.checkbox(&mut s.grid, self.t(S::SurfaceGrid));
            self.tint_form(ui, i, &mut s);
            self.section(ui, S::LevelCurves);
            ui.checkbox(&mut s.contours, self.t(S::ContoursOn));
            if explicit {
                ui.checkbox(&mut s.projected, self.t(S::ContoursBase));
            }
            field(ui, self.t(S::LevelCount), |ui| {
                widgets::slider(ui, &mut s.contour_count, 1..=60, false)
            });
        }
        if let Kind::Field(_) = &kind {
            self.section(ui, S::Field);
            ui.checkbox(&mut s.arrows, self.t(S::Arrows));
            field(ui, self.t(S::Density), |ui| {
                widgets::slider(ui, &mut s.density, 3..=40, false)
            });
            ui.checkbox(&mut s.streamlines, self.t(S::Streamlines));
            ui.checkbox(&mut s.flow, self.t(S::FlowAnimation));
        }
        if !solid && !matches!(kind, Kind::Complex(_) | Kind::Fractal(_)) {
            self.section(ui, S::Line);
            field(ui, self.t(S::Width), |ui| {
                widgets::slider(ui, &mut s.width, 0.5..=12.0, false)
            });
            if !system && !matches!(kind, Kind::Field(_) | Kind::Point(_)) {
                let d = self.dashes();
                segmented(ui, &mut s.dash, &d);
            }
        }
        let listed = matches!(&kind, Kind::Each(k, _) if matches!(**k, Kind::Point(_)));
        if listed || matches!(kind, Kind::Table(_)) {
            ui.checkbox(&mut s.join, self.t(S::JoinPoints));
        }
        if crate::app::is_fit(&kind) {
            ui.checkbox(&mut s.residuals, self.t(S::ShowResiduals));
        }
        if matches!(kind, Kind::Point(_) | Kind::Vector { .. }) {
            ui.checkbox(&mut s.label, self.t(S::ShowLabel));
        }
        if matches!(kind, Kind::Point(_) | Kind::Geo(_) | Kind::Curve(_)) {
            ui.checkbox(&mut s.trail, self.t(S::LeaveTrail));
        }
        if matches!(&kind, Kind::Pde(_))
            || matches!(&kind, Kind::Fractal(f) if f.set != FractalSet::Newton)
        {
            colormap_form(ui, self.t(S::ColormapLabel), self.lang(), &mut s.colormap);
        }
        if !system && !matches!(kind, Kind::Field(_) | Kind::Complex(_) | Kind::Fractal(_)) {
            self.caption_form(ui, solid, &kind, &mut s);
        }
        self.own_domain(ui, &kind, &mut s);
        if s != row.style {
            self.style(&row.id, |x| *x = s);
        }
        ui.add_space(4.0);
        if row.style != Style::default() && list::wide(ui, Icon::Undo, self.t(S::ResetStyle)) {
            self.style(&row.id, |x| *x = Style::default());
        }
    }

    /// Color de una superficie: uniforme o según una expresión.
    fn caption_form(&mut self, ui: &mut Ui, solid: bool, kind: &Kind, s: &mut Style) {
        self.section(ui, S::CaptionLabel);
        let hint = self.t(S::CaptionHint);
        ui.add(
            egui::TextEdit::singleline(&mut s.caption)
                .desired_width(f32::INFINITY)
                .char_limit(200),
        )
        .on_hover_text(hint);
        if !s.caption.is_empty() && !solid && !matches!(kind, Kind::Point(_)) {
            field(ui, self.t(S::CaptionPlace), |ui| {
                widgets::slider(ui, &mut s.caption_at, 0.0..=1.0, false)
            });
        }
    }

    fn tint_form(&mut self, ui: &mut Ui, i: usize, s: &mut Style) {
        const FREE: &str = "x y";
        let known = [tint::HEIGHT, tint::CURVATURE, tint::MEAN_CURVATURE];
        let choice = |s: &Style| match s.paint() {
            None if s.tint.is_empty() => 0,
            None => 4,
            Some(t) => known.iter().position(|k| *k == t).map_or(4, |k| k + 1),
        };
        let names = [
            S::TintUniform,
            S::TintHeight,
            S::CurvatureLabel,
            S::TintMean,
            S::Expression,
        ];
        let names: Vec<(usize, String)> = names
            .iter()
            .enumerate()
            .map(|(k, n)| (k, self.t(*n).to_owned()))
            .collect();
        let old = choice(s);
        let mut pick = old;
        field(ui, self.t(S::Color), |ui| {
            let w = ui.available_width();
            widgets::combo(ui, "tint", &mut pick, &names, w)
        });
        if pick != old {
            s.by_height = pick == 1;
            s.tint = match pick {
                0 | 1 => String::new(),
                4 => FREE.into(),
                k => known[k - 1].into(),
            };
            s.tint_range = None;
        }
        if pick == 0 {
            return;
        }
        if pick == 4 {
            let w = ui.available_width() - 8.0;
            Self::input(ui, &mut s.tint, w).on_hover_text(self.t(S::TintHint));
            // Borrar el texto no debe cambiar de opción mientras se escribe.
            if s.tint.is_empty() {
                s.tint = " ".into();
            }
        }
        if let Some(e) = self.engine.tint_error(i) {
            let c = Tokens::of(ui).alert_text();
            ui.label(RichText::new(e.text(self.lang())).size(11.5).color(c));
        }
        colormap_form(ui, self.t(S::ColormapLabel), self.lang(), &mut s.colormap);
        let mut auto = s.tint_range.is_none();
        if ui.checkbox(&mut auto, self.t(S::TintAuto)).changed() {
            s.tint_range = (!auto).then(|| self.engine.tint_shown(&self.doc, i));
        }
        if let Some(r) = &mut s.tint_range {
            widgets::interval(ui, "", r);
        }
    }

    /// Límites que el usuario pone a un objeto en sus ejes y parámetros.
    fn own_domain(&mut self, ui: &mut Ui, kind: &Kind, s: &mut Style) {
        let names = crate::pieces::domain_names(kind);
        if names.is_empty() {
            return;
        }
        self.section(ui, S::OwnDomain);
        let around = crate::engine::around(&self.doc.view, 1.0);
        for n in names {
            let mut on = s.domain.contains_key(&n);
            let label = RichText::new(crate::engine::italic(&n))
                .font(egui::FontId::new(15.0, theme::math()));
            ui.horizontal(|ui| {
                let hint = self.t(S::OwnDomainHint);
                if ui.checkbox(&mut on, label).on_hover_text(hint).changed() {
                    if on {
                        let v = self.engine.values.clone();
                        let r = crate::pieces::default_range(kind, &n, &around, &v);
                        s.domain.insert(n.clone(), r);
                    } else {
                        s.domain.remove(&n);
                    }
                }
                if let Some(r) = s.domain.get_mut(&n) {
                    ui.push_id(&n, |ui| widgets::interval(ui, "", r));
                }
            });
        }
    }

    // --- Visor -------------------------------------------------------------

    fn view_tab(&mut self, ui: &mut Ui) {
        let old = self.doc.view.clone();
        let mut v = old.clone();
        self.section(ui, S::ViewKind);
        segmented(
            ui,
            &mut v.mode,
            &[
                (ViewMode::D2, "2D"),
                (ViewMode::D3, "3D"),
                (ViewMode::Split, self.t(S::ModeSplit)),
            ],
        );
        let coords = [
            Coords::Cartesian,
            Coords::Polar,
            Coords::Cylindrical,
            Coords::Spherical,
        ]
        .map(|c| (c, self.coords_name(c).to_owned()));
        field(ui, self.t(S::Coordinates), |ui| {
            let w = ui.available_width();
            widgets::combo(ui, "coords", &mut v.coords, &coords, w)
        });
        ui.checkbox(&mut v.grid, self.t(S::Grid));
        ui.checkbox(&mut v.axes, self.t(S::Axes));
        if v.mode != ViewMode::D2 {
            ui.checkbox(&mut v.lighting, self.t(S::Lighting));
            ui.checkbox(&mut v.occlusion, self.t(S::Occlusion))
                .on_hover_text(self.t(S::OcclusionHint));
            self.section(ui, S::SpaceKind);
            let items = [
                (SpaceMode::Open, self.t(S::SpaceOpen)),
                (SpaceMode::Box, self.t(S::BoundingBox)),
            ];
            let mut space = v.space;
            segmented(ui, &mut space, &items);
            if space != v.space {
                self.exec(Cmd::Space(space));
                return;
            }
            if v.space == SpaceMode::Box {
                ui.checkbox(&mut v.show_box, self.t(S::ShowEdges));
                self.section(ui, S::Bounds);
                for (k, name) in ["𝑥", "𝑦", "𝑧"].iter().enumerate() {
                    let mut r = v.bounds.axes()[k];
                    widgets::interval(ui, name, &mut r);
                    v.bounds.set(k, r);
                }
                if list::wide(ui, Icon::Fit, self.t(S::FitBox)) {
                    self.exec(Cmd::Fit);
                }
            }
            ui.checkbox(&mut v.equal, self.t(S::EqualScale));
            self.section(ui, S::CameraSection);
            segmented(
                ui,
                &mut v.camera.orthographic,
                &[
                    (false, self.t(S::Perspective)),
                    (true, self.t(S::Orthographic)),
                ],
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (s, n) in [
                    (Side::Iso, "Iso"),
                    (Side::Xy, "XY"),
                    (Side::Xz, "XZ"),
                    (Side::Yz, "YZ"),
                ] {
                    if Btn::new(n).height(24.0).show(ui).clicked() {
                        self.exec(Cmd::Side(s));
                    }
                }
            });
            self.slice(ui, &mut v);
            self.clips(ui, &mut v);
        }
        if v.mode != ViewMode::D3 {
            self.section(ui, S::PlaneSection);
            let mut equal = v.plane.stretch == 1.0;
            if ui.checkbox(&mut equal, self.t(S::EqualScale)).changed() {
                v.plane.stretch = if equal { 1.0 } else { 0.5 };
            }
            field(ui, self.t(S::VisibleWidth), |ui| {
                let speed = v.plane.width / 200.0;
                number(ui, &mut v.plane.width, speed, 1e-9..=1e9)
            });
        }
        if v != old {
            self.view(|x| *x = v);
        }
        ui.add_space(4.0);
        if list::wide(ui, Icon::Fit, self.t(S::Fit)) {
            self.exec(Cmd::Fit);
        }
        self.saved_views(ui);
        if !old.pins.is_empty() {
            self.section(ui, S::Pins);
            let mut del = None;
            card(ui, |ui| {
                for (k, p) in old.pins.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let s = if p.flat {
                            stage::pair(p.at[0], p.at[1])
                        } else {
                            stage::coords_text(p.at, old.coords)
                        };
                        let w = ui.available_width() - 28.0;
                        ui.add_sized(
                            vec2(w, 18.0),
                            egui::Label::new(RichText::new(s).font(theme::mono(11.0)))
                                .truncate()
                                .halign(egui::Align::Min),
                        );
                        if Btn::icon(Icon::Close)
                            .height(18.0)
                            .hint(self.t(S::Delete))
                            .show(ui)
                            .clicked()
                        {
                            del = Some(k);
                        }
                    });
                }
            });
            if let Some(k) = del {
                self.view(|v| {
                    v.pins.remove(k);
                });
            }
        }
    }

    /// Orientación y posición de un plano.
    fn place_plane(
        &mut self,
        ui: &mut Ui,
        normal: &mut [f64; 3],
        offset: &mut f64,
        b: &[[f64; 2]; 3],
    ) {
        let n = *normal;
        let axis = (0..3).find(|a| (0..3).all(|j| (j == *a) != (n[j] == 0.0)));
        let mut pick = axis;
        segmented(
            ui,
            &mut pick,
            &[
                (Some(0), "X"),
                (Some(1), "Y"),
                (Some(2), "Z"),
                (None, self.t(S::Oblique)),
            ],
        );
        if pick != axis {
            *normal = match pick {
                Some(a) => std::array::from_fn(|j| if j == a { 1.0 } else { 0.0 }),
                None => [1.0, 1.0, 0.0],
            };
            *offset = 0.0;
        }
        if pick.is_none() {
            field(ui, self.t(S::NormalVector), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let w = (ui.available_width() - 8.0) / 3.0;
                let mut n = *normal;
                for x in &mut n {
                    ui.add_sized(vec2(w, 22.0), DragValue::new(x).speed(0.02).max_decimals(3));
                }
                if n.iter().any(|x| x.abs() > 1e-9) {
                    *normal = n;
                }
            });
        }
        // Recorrido del plano dentro de la caja.
        let (mut lo, mut hi) = (0.0, 0.0);
        for j in 0..3 {
            let (p, q) = (normal[j] * b[j][0], normal[j] * b[j][1]);
            lo += p.min(q);
            hi += p.max(q);
        }
        if hi > lo {
            field(ui, self.t(S::Position), |ui| {
                widgets::slider(ui, offset, lo..=hi, false)
            });
        }
    }

    /// Sección interactiva: el corte con un plano, visto en 2D.
    fn slice(&mut self, ui: &mut Ui, v: &mut mathaxis_core::document::View) {
        self.section(ui, S::Slice);
        let Some(s) = &mut v.section else {
            if list::wide(ui, Icon::Slice, self.t(S::Slice)) {
                self.exec(Cmd::Slice);
            }
            return;
        };
        let b = crate::engine::around(&self.doc.view, 2.0);
        let mut gone = false;
        card(ui, |ui| {
            self.place_plane(ui, &mut s.normal, &mut s.offset, &b);
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.cut, self.t(S::SliceHide));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = Btn::icon(Icon::Trash).height(20.0);
                    gone = b.hint(self.t(S::SliceClose)).show(ui).clicked();
                    let b = Btn::icon(Icon::Redo).height(20.0);
                    if b.hint(self.t(S::FlipSide)).show(ui).clicked() {
                        s.normal = s.normal.map(|x| -x);
                        s.offset = -s.offset;
                    }
                });
            });
        });
        if gone {
            self.exec(Cmd::Slice);
        }
    }

    fn clips(&mut self, ui: &mut Ui, v: &mut mathaxis_core::document::View) {
        self.section(ui, S::ClipPlanes);
        let b = crate::engine::around(v, 2.0);
        let mut del = None;
        for (k, c) in v.clip_planes.iter_mut().enumerate() {
            ui.push_id(("clip", k), |ui| {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        let name = format!("{} {}", self.t(S::CutPlane), k + 1);
                        ui.checkbox(&mut c.enabled, name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if Btn::icon(Icon::Trash)
                                .height(20.0)
                                .hint(self.t(S::Delete))
                                .show(ui)
                                .clicked()
                            {
                                del = Some(k);
                            }
                            if Btn::icon(Icon::Redo)
                                .height(20.0)
                                .hint(self.t(S::FlipSide))
                                .show(ui)
                                .clicked()
                            {
                                c.normal = c.normal.map(|x| -x);
                                c.offset = -c.offset;
                            }
                        });
                    });
                    self.place_plane(ui, &mut c.normal, &mut c.offset, &b);
                });
            });
        }
        if let Some(k) = del {
            v.clip_planes.remove(k);
        }
        if v.clip_planes.len() < MAX_CLIPS && list::wide(ui, Icon::Cut, self.t(S::AddClip)) {
            self.exec(Cmd::Cut3);
        }
    }
}
