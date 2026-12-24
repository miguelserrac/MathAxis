//! Columna de expresiones: filas, resultados y deslizadores.

use crate::{
    actions::Cmd,
    app::App,
    engine::row_color,
    formula::{
        layout::Layout,
        widget::{self as formula, Field, State},
    },
    icons::{self, Icon},
    plane::ink,
    theme::{self, Tokens},
    widgets::{self, Btn, Kind as Weight},
};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, DragValue, FontId, Id, Key, Popup, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
};
use mathaxis_core::{
    document::{Animation, Dash, Fill, Param, ParamPatch, Row, RowType, PALETTE},
    expr::Expr,
    model::Kind,
    num::fmt_sig,
    steps::Step,
    Command, Lang, Msg, S,
};
use mathaxis_numeric::answer::{
    steps::{change, Development, Work},
    Answer, Body, Rel,
};
use std::{collections::HashMap, sync::Arc, time::Instant};

const MARGIN: f32 = 42.0;
/// Líneas de resultado que caben bajo una fila.
const LINES: usize = 6;
const SIZE: f32 = 17.0;

/// Estado de la columna entre fotogramas.
#[derive(Default)]
pub struct ListState {
    heights: HashMap<String, f32>,
    drag: Option<String>,
}

/// Resultado con sus fórmulas maquetadas.
pub struct Shown {
    key: usize,
    lang: Lang,
    pub lines: Vec<ShownLine>,
    pub notes: Vec<String>,
    pub text: String,
    /// Lo mismo en LaTeX, si hay alguna fórmula.
    pub latex: Vec<String>,
    /// Desarrollo, maquetado la primera vez que se despliega.
    steps: std::cell::OnceCell<Vec<Vec<ShownStep>>>,
}

/// Un paso del desarrollo: la regla y, debajo, `antes = después`.
struct ShownStep {
    depth: usize,
    rule: String,
    with: Option<Layout>,
    before: Vec<Layout>,
    after: Layout,
}

impl ShownStep {
    fn new(s: &Step, w: &Work, lang: Lang, size: f32) -> ShownStep {
        let plain = |t: &str| formula::text_layout(t, &Expr::var("x"), size);
        let expr = |e: &Expr| formula::expr_layout(e, false, size);
        let before = match (&s.from, w) {
            (None, _) => Vec::new(),
            (Some(f), Work::Derivative(x)) => {
                let body = format!("({})", mathaxis_core::print::to_text(f, false));
                vec![
                    plain(&format!("d/(d{x})")),
                    formula::text_layout(&body, f, size),
                ]
            }
            (Some(f), Work::Integral(x)) => {
                vec![plain("∫"), expr(f), plain(&format!("d{x}"))]
            }
            (Some(f), Work::Matrix) => vec![expr(f)],
        };
        let names = match &s.with {
            Some((a, b)) => Expr::Tuple(vec![a.clone(), b.clone()]),
            None => Expr::int(0),
        };
        ShownStep {
            depth: s.depth,
            rule: s.rule.text(lang),
            with: change(s).map(|c| formula::text_layout(&c, &names, size - 2.0)),
            before,
            after: expr(&s.to),
        }
    }
}

pub struct ShownLine {
    pub label: String,
    pub name: Option<Layout>,
    pub rel: &'static str,
    pub body: Result<Layout, String>,
    pub error: String,
    pub text: String,
}

/// Resultados en LaTeX: `x = \frac{1}{2}`.
pub fn latex(a: &Answer, digits: usize) -> Vec<String> {
    let line = |l: &mathaxis_numeric::answer::Line| {
        let Body::Expr(e) = &l.body else { return None };
        let e = rounded(e, l.rel, digits);
        let body = formula::expr_latex(&e, a.decimals || l.rel == Rel::Approx);
        let rel = if l.rel == Rel::Eq { "=" } else { "\\approx" };
        let name = l.name.as_ref().map(|n| formula::expr_latex(n, false));
        Some(
            format!("{} {rel} {body}", name.unwrap_or_default())
                .trim()
                .to_owned(),
        )
    };
    a.lines.iter().filter_map(line).collect()
}

impl Shown {
    pub fn new(key: usize, a: &Answer, lang: Lang, digits: usize, size: f32) -> Shown {
        let lines = a
            .lines
            .iter()
            .enumerate()
            .map(|(k, l)| ShownLine {
                // El valor decimal va justo debajo del exacto, sin repetir el rótulo.
                label: match &l.label {
                    Some(m) if l.rel == Rel::Eq || k == 0 || a.lines[k - 1].label != l.label => {
                        m.text(lang)
                    }
                    _ => String::new(),
                },
                name: l
                    .name
                    .as_ref()
                    .map(|e| formula::expr_layout(e, false, size)),
                rel: if l.rel == Rel::Eq { "=" } else { "≈" },
                body: match &l.body {
                    // Un valor menor que su error de cálculo no se distingue de cero;
                    // el error estándar de un ajuste es otra cosa.
                    Body::Expr(e)
                        if a.fitted.is_empty()
                            && e.as_num()
                                .zip(l.error)
                                .is_some_and(|(n, err)| n.to_f64().abs() <= err) =>
                    {
                        Ok(formula::expr_layout(&Expr::int(0), true, size))
                    }
                    Body::Expr(e) => Ok(formula::expr_layout(
                        &rounded(e, l.rel, digits),
                        a.decimals || l.rel == Rel::Approx,
                        size,
                    )),
                    Body::Text(m) => Err(m.text(lang)),
                },
                error: l
                    .error
                    .map(|e| format!("± {}", fmt_sig(e, 2)))
                    .unwrap_or_default(),
                text: l.to_text(lang, a.decimals),
            })
            .collect();
        Shown {
            key,
            lang,
            lines,
            notes: a.notes.iter().map(|n| n.text(lang)).collect(),
            text: a.to_text(lang),
            latex: latex(a, digits),
            steps: std::cell::OnceCell::new(),
        }
    }

    /// Dibuja el desarrollo regla a regla.
    pub fn show_steps(&self, ui: &mut Ui, id: Id, a: &Answer, size: f32) {
        let t = Tokens::of(ui);
        let all = self.steps.get_or_init(|| {
            let one = |d: &Development| {
                let step = |s| ShownStep::new(s, &d.work, self.lang, size);
                d.steps.iter().map(step).collect()
            };
            a.steps.iter().map(one).collect()
        });
        for (d, steps) in all.iter().enumerate() {
            if d > 0 {
                ui.separator();
            }
            for (k, s) in steps.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_space(10.0 * s.depth.min(6) as f32);
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&s.rule).size(11.0).color(t.text2));
                            if let Some(w) = &s.with {
                                formula::show(ui, w, t.text2);
                            }
                        });
                        strip(ui, id.with((d, k)), |ui| {
                            for b in &s.before {
                                formula::show(ui, b, t.text);
                            }
                            if !s.before.is_empty() {
                                ui.label(RichText::new("=").size(14.0).color(t.muted));
                            }
                            formula::show(ui, &s.after, t.text);
                        });
                    });
                });
            }
        }
    }
}

/// Los valores aproximados se ven con pocas cifras; el texto copiado las tiene
/// todas.
fn rounded(e: &Expr, rel: Rel, digits: usize) -> Expr {
    match e.as_num() {
        _ if rel == Rel::Eq => e.clone(),
        Some(n) if !n.is_exact() => {
            let x = n.to_f64();
            Expr::real(fmt_sig(x, digits).parse().unwrap_or(x))
        }
        Some(_) => e.clone(),
        None => e.map(&mut |x| rounded(x, rel, digits)),
    }
}

/// Dibuja una línea de resultado con desplazamiento horizontal si no cabe.
pub fn show_line(ui: &mut Ui, id: Id, l: &ShownLine) -> egui::Response {
    let t = Tokens::of(ui);
    if !l.label.is_empty() {
        ui.label(RichText::new(&l.label).size(11.0).color(t.text2));
    }
    let r = strip(ui, id, |ui| match &l.body {
        Err(m) => {
            ui.label(RichText::new(m).color(t.text));
        }
        Ok(body) => {
            if let Some(n) = &l.name {
                formula::show(ui, n, t.text);
            }
            ui.label(RichText::new(l.rel).size(14.0).color(t.muted));
            formula::show(ui, body, t.text);
            if !l.error.is_empty() {
                ui.label(
                    RichText::new(&l.error)
                        .font(theme::mono(10.5))
                        .color(t.muted),
                );
            }
        }
    });
    r.on_hover_text(&l.text)
}

/// Contenido en una línea, con desplazamiento horizontal si no cabe.
fn strip(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui)) -> egui::Response {
    let out = ScrollArea::horizontal()
        .id_salt(id)
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .scroll_source(egui::scroll_area::ScrollSource::ALL)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                add(ui);
            });
        });
    let rest = out.content_size.x - out.state.clamped_offset().x - out.inner_rect.width();
    let mut seen = out.inner_rect;
    seen.max.y = seen.max.y.min(seen.min.y + out.content_size.y);
    fade_edge(ui, seen, rest);
    ui.interact(out.inner_rect, id.with("line"), Sense::click())
}

/// Difumina el borde derecho cuando `rest` puntos quedan ocultos.
pub fn fade_edge(ui: &Ui, r: Rect, rest: f32) {
    if rest <= 1.0 {
        return;
    }
    let c = ui.visuals().panel_fill;
    let x = r.right() - 26.0;
    let mut m = egui::Mesh::default();
    for (x, c) in [(x, Color32::TRANSPARENT), (r.right(), c)] {
        m.colored_vertex(pos2(x, r.top()), c);
        m.colored_vertex(pos2(x, r.bottom()), c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    ui.painter().add(m);
}

/// Nombre de un símbolo en la fuente matemática.
pub fn symbol(ui: &mut Ui, name: &str, color: Color32) {
    let l = formula::expr_layout(&Expr::var(name), false, 15.0);
    formula::show(ui, &l, color);
}

pub fn field_id(row: &str) -> Id {
    Id::unique("formula").with(row)
}

impl App {
    /// Maqueta un resultado la primera vez que se ve.
    pub fn shown(&mut self, slot: &str, a: &Arc<Option<Result<Answer, Msg>>>, size: f32) {
        let key = Arc::as_ptr(a) as usize;
        let lang = self.lang();
        if self
            .shown
            .get(slot)
            .is_some_and(|s| s.key == key && s.lang == lang)
        {
            return;
        }
        match &**a {
            Some(Ok(x)) => {
                self.shown.insert(
                    slot.into(),
                    Shown::new(key, x, lang, self.settings.digits, size),
                );
            }
            _ => {
                self.shown.remove(slot);
            }
        }
    }

    pub fn rows_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        self.rows_header(ui);
        let doc = self.doc.clone();
        let model = self.engine.model.clone();
        // Cada parámetro bajo la fila que lo define o la primera que lo usa.
        let mut owners: HashMap<usize, Vec<&Param>> = HashMap::new();
        let mut loose = Vec::new();
        for p in &doc.parameters {
            let defines = model
                .rows
                .iter()
                .position(|r| matches!(&r.kind, Kind::Param(n, _) if **n == *p.name));
            let uses = || {
                model
                    .rows
                    .iter()
                    .position(|r| r.uses.iter().any(|u| **u == *p.name))
            };
            match defines.or_else(uses) {
                Some(i) => owners.entry(i).or_default().push(p),
                None => loose.push(p),
            }
        }
        let hidden = |r: &Row| {
            let f = r.folder.as_ref().and_then(|f| doc.row(f).ok());
            f.is_some_and(|f| f.collapsed)
        };
        let before = self.editing.clone();
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, row) in doc.expressions.iter().enumerate() {
                    if hidden(row) {
                        continue;
                    }
                    // Lo que no se ve solo ocupa su sitio.
                    let top = ui.cursor().top();
                    let keep = self.editing.as_deref() == Some(&row.id)
                        || self.focus.as_deref() == Some(&row.id)
                        || self.viewer.reveal.as_deref() == Some(&row.id);
                    if let Some(h) = self.list.heights.get(&row.id).filter(|_| !keep) {
                        let r = Rect::from_min_size(
                            pos2(ui.min_rect().left(), top),
                            vec2(ui.available_width(), *h),
                        );
                        if !ui.clip_rect().intersects(r) {
                            ui.allocate_space(r.size());
                            rects.push((i, r));
                            continue;
                        }
                    }
                    let params = owners.get(&i).map_or(&[][..], Vec::as_slice);
                    let r = ui
                        .push_id(&row.id, |ui| self.row(ui, i, row, params))
                        .response
                        .rect;
                    self.list.heights.insert(row.id.clone(), r.height());
                    rects.push((i, r));
                    if self.viewer.reveal.as_deref() == Some(&row.id) {
                        ui.scroll_to_rect(r, None);
                        self.viewer.reveal = None;
                    }
                }
                let empty = doc
                    .expressions
                    .last()
                    .is_some_and(|r| r.is_expression() && r.input.trim().is_empty());
                if !empty {
                    self.ghost(ui, doc.expressions.len());
                }
                if !loose.is_empty() {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(12, 4))
                        .show(ui, |ui| {
                            widgets::heading(ui, self.t(S::UnusedParams));
                            for p in &loose {
                                self.param_slider(ui, p, false);
                            }
                        });
                }
                ui.add_space(40.0);
            });
        self.reorder(ui, &rects);
        // Al salir de una fila se crean los parámetros que le faltan.
        if let Some(id) = &before {
            if !ui.memory(|m| m.has_focus(field_id(id))) {
                if self.editing.as_ref() == Some(id) {
                    self.editing = None;
                }
                self.commit(id);
            }
        }
    }

    fn rows_header(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
        let mut c = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(10.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui2 = &mut c;
        widgets::heading(ui2, self.t(S::Expressions));
        ui2.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for c in [Cmd::Folder, Cmd::Note, Cmd::NewRow] {
                if Btn::icon(match c {
                    Cmd::NewRow => Icon::Plus,
                    _ => c.icon(),
                })
                .height(22.0)
                .hint(self.t(c.label()))
                .show(ui)
                .clicked()
                {
                    self.exec(c);
                }
            }
        });
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, t.border),
        );
    }

    /// Hueco final donde se escribe la siguiente fila.
    fn ghost(&mut self, ui: &mut Ui, n: usize) {
        let t = Tokens::of(ui);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, S::EmptyHint.text(self.lang()))
        });
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, 0, t.hover.gamma_multiply(0.5));
        }
        p.text(
            pos2(r.left() + 12.0, r.center().y),
            Align2::LEFT_CENTER,
            (n + 1).to_string(),
            theme::mono(10.0),
            t.muted,
        );
        let hint = widgets::elide(
            ui,
            self.t(S::EmptyHint),
            FontId::proportional(12.5),
            t.muted,
            r.width() - MARGIN - 8.0,
        );
        p.galley(
            pos2(r.left() + MARGIN + 3.0, r.center().y - hint.size().y / 2.0),
            hint,
            t.muted,
        );
        if resp.on_hover_cursor(egui::CursorIcon::Text).clicked() {
            self.append(n);
        }
    }

    fn append(&mut self, at: usize) {
        let ids = self.run(
            Command::Add {
                input: String::new(),
                kind: RowType::Expression,
                index: Some(at),
                folder: None,
                color: None,
            },
            S::AddRow,
        );
        if let Some(id) = ids.first() {
            self.selected = Some(id.clone());
            self.focus = Some(id.clone());
        }
    }

    fn row(&mut self, ui: &mut Ui, i: usize, row: &Row, params: &[&Param]) {
        let t = Tokens::of(ui);
        let selected = self.selected.as_deref() == Some(&row.id);
        // El fondo va debajo del contenido, que aún no se ha medido.
        let back = ui.painter().add(egui::Shape::Noop);
        let bar = ui.painter().add(egui::Shape::Noop);
        let left = ui.min_rect().left();
        let width = ui.available_width();
        let indent = if row.folder.is_some() { 12.0 } else { 0.0 };
        let frame = ui.scope(|ui| {
            ui.set_width(width);
            if selected {
                // Los bordes difuminados acaban en el color de la fila.
                let base = ui.visuals().panel_fill;
                ui.visuals_mut().panel_fill = base.blend(t.selection);
            }
            ui.horizontal_top(|ui| {
                ui.add_space(MARGIN + indent);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - 28.0);
                    ui.add_space(3.0);
                    match row.kind {
                        RowType::Expression => self.expression(ui, i, row, params),
                        RowType::Note => self.note(ui, row),
                        RowType::Table => self.table_row(ui, i, row),
                        RowType::Folder => self.folder(ui, row),
                    }
                    ui.add_space(4.0);
                });
            });
        });
        let rect = Rect::from_min_size(
            pos2(left, frame.response.rect.top()),
            vec2(width, frame.response.rect.height().max(38.0)),
        );
        if frame.response.rect.height() < 38.0 {
            ui.add_space(38.0 - frame.response.rect.height());
        }
        let over = ui.rect_contains_pointer(rect);
        if selected || over {
            let c = if selected {
                t.selection
            } else {
                t.hover.gamma_multiply(0.4)
            };
            ui.painter().set(back, egui::Shape::rect_filled(rect, 0, c));
        }
        if selected {
            let b = Rect::from_min_size(rect.min, vec2(2.0, rect.height()));
            ui.painter()
                .set(bar, egui::Shape::rect_filled(b, 0, t.accent));
        }
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, t.border.gamma_multiply(0.7)),
        );
        self.margin(ui, i, row, rect, indent);
        if selected || over || Popup::is_id_open(ui.ctx(), menu_id(row)) {
            let m = Rect::from_min_size(
                pos2(rect.right() - 27.0, rect.top() + 7.0),
                vec2(22.0, 24.0),
            );
            let mut c = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("more", &row.id))
                    .max_rect(m),
            );
            let b = Btn::icon(Icon::More)
                .height(22.0)
                .hint(self.t(S::RowMenu))
                .show(&mut c);
            Popup::menu(&b)
                .id(menu_id(row))
                .show(|ui| self.row_menu(ui, i, row));
        }
    }

    /// Número y círculo de color: clic para ocultar, menú para el aspecto y
    /// arrastre para reordenar.
    fn margin(&mut self, ui: &mut Ui, i: usize, row: &Row, rect: Rect, indent: f32) {
        let t = Tokens::of(ui);
        let m = Rect::from_min_size(rect.min, vec2(MARGIN + indent, rect.height()));
        let r = ui.interact(m, field_id(&row.id).with("margin"), Sense::click_and_drag());
        r.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::CheckBox,
                true,
                row.visible,
                format!("{} {}", S::Visible.text(self.lang()), i + 1),
            )
        });
        let p = ui.painter();
        let y = rect.top() + 19.0;
        p.text(
            pos2(rect.left() + 12.0, y),
            Align2::CENTER_CENTER,
            (i + 1).to_string(),
            theme::mono(10.0),
            t.muted,
        );
        if row.kind == RowType::Note {
            let c = Rect::from_center_size(pos2(rect.left() + indent + 30.0, y), vec2(13.0, 13.0));
            icons::paint(p, c, Icon::Note, t.muted);
        } else if self.has_dot(i, row) {
            let c = pos2(rect.left() + indent + 30.0, y);
            let color = if row.kind == RowType::Folder {
                t.text2
            } else {
                row_color(row, t.is_dark())
            };
            if row.visible {
                p.circle_filled(c, 5.5, color);
            } else {
                p.circle_stroke(c, 5.0, Stroke::new(1.5, color));
            }
            if r.hovered() {
                p.circle_stroke(c, 8.0, Stroke::new(1.0, t.muted));
            }
            if r.clicked() {
                self.run(
                    Command::SetVisible {
                        ids: vec![row.id.clone()],
                        visible: !row.visible,
                    },
                    if row.visible { S::Hide } else { S::Show },
                );
                self.selected = Some(row.id.clone());
            }
        } else if r.clicked() {
            self.selected = Some(row.id.clone());
        }
        if r.drag_started() {
            self.list.drag = Some(row.id.clone());
        }
        let hint = format!(
            "{}\n{}",
            self.t(if row.visible { S::Hide } else { S::Show }),
            self.t(S::MarginHint)
        );
        Popup::context_menu(&r).show(|ui| self.row_menu(ui, i, row));
        r.on_hover_text(hint);
    }

    /// Solo lo que se dibuja lleva círculo de color.
    fn has_dot(&self, i: usize, row: &Row) -> bool {
        row.kind == RowType::Folder
            || self.engine.model.rows.get(i).is_some_and(|r| {
                r.kind.dim().is_some()
                    || matches!(
                        r.kind,
                        Kind::Ode(_)
                            | Kind::Pde(_)
                            | Kind::Map { .. }
                            | Kind::Sequence(_)
                            | Kind::Error
                    )
            })
    }

    fn expression(&mut self, ui: &mut Ui, i: usize, row: &Row, params: &[&Param]) {
        let t = Tokens::of(ui);
        let model = self.engine.model.clone();
        let Some(m) = model.rows.get(i) else { return };
        let mut st = self
            .editors
            .remove(&row.id)
            .unwrap_or_else(|| State::new(&row.input, &model.ctx));
        st.sync(&row.input, &model.ctx);
        let id = field_id(&row.id);
        if self.focus.as_deref() == Some(&row.id) {
            self.focus = None;
            ui.memory_mut(|m| m.request_focus(id));
            st.editor.key(crate::formula::edit::Key::End, false);
            self.viewer.reveal = Some(row.id.clone());
        }
        let hot = ui.memory(|m| m.has_focus(id));
        // Mientras se escribe, una fórmula a medias no es un error.
        let calm = !hot || self.typed.is_none();
        let error = m.error.as_ref().filter(|_| calm);
        let out;
        let r;
        if row.text_mode {
            (r, out) = self.text_field(ui, id, &mut st, t);
        } else {
            (r, out) = Field {
                id,
                ctx: &model.ctx,
                size: SIZE,
                error,
                hint: self.t(S::EmptyHint),
            }
            .show(ui, &mut st);
        }
        if hot && st.editor.matrix().is_some() && !row.text_mode {
            self.matrix_buttons(ui, &mut st, row);
        }
        if out.changed {
            self.edit(row, &st.text);
        }
        if r.clicked() || out.gained {
            self.selected = Some(row.id.clone());
        }
        if ui.memory(|m| m.has_focus(id)) {
            self.editing = Some(row.id.clone());
            self.selected = Some(row.id.clone());
            if clicked_away(ui, &r) {
                ui.memory_mut(|m| m.surrender_focus(id));
            }
        }
        let extra = std::mem::take(&mut st.extra);
        self.editors.insert(row.id.clone(), st);
        self.keys(ui, i, row, &out, extra);

        if let Some(e) = error.filter(|_| !row.input.trim().is_empty()) {
            self.problem(ui, &e.msg);
        } else if m.error.is_none() && !m.missing.is_empty() {
            self.offer(ui, row, &m.missing);
        } else if m.error.is_none() {
            if let Some(e) = self.engine.draw_error(&row.id) {
                self.problem(ui, &e);
            }
        }
        self.result(ui, i, row);
        for p in params {
            let own = matches!(&m.kind, Kind::Param(n, _) if **n == *p.name);
            self.param_slider(ui, p, own);
        }
    }

    fn edit(&mut self, row: &Row, text: &str) {
        self.run(
            Command::Edit {
                id: row.id.clone(),
                input: text.into(),
            },
            S::EditRow,
        );
        self.typed = Some(Instant::now());
    }

    /// Fila en texto lineal.
    fn text_field(
        &mut self,
        ui: &mut Ui,
        id: Id,
        st: &mut State,
        t: Tokens,
    ) -> (egui::Response, formula::Output) {
        let mut text = st.text.clone();
        let mut out = formula::Output::default();
        let hot = ui.memory(|m| m.has_focus(id));
        if hot {
            let key = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
            out.enter = key(Key::Enter);
            out.up = key(Key::ArrowUp);
            out.down = key(Key::ArrowDown);
            out.erase = text.is_empty() && key(Key::Backspace);
            out.escape = key(Key::Escape);
        }
        let r = ui.add(
            TextEdit::singleline(&mut text)
                .id(id)
                .frame(egui::Frame::NONE)
                .font(theme::mono(13.0))
                .hint_text(self.t(S::EmptyHint))
                .margin(egui::Margin::symmetric(3, 7))
                .text_color(t.text)
                .desired_width(ui.available_width()),
        );
        if r.changed() {
            let ctx = self.engine.model.ctx.clone();
            st.sync(&text, &ctx);
            out.changed = true;
        }
        out.gained = r.gained_focus();
        (r, out)
    }

    fn matrix_buttons(&mut self, ui: &mut Ui, st: &mut State, row: &Row) {
        let list = [
            (S::MatrixRow, true, true),
            (S::MatrixRow, true, false),
            (S::MatrixColumn, false, true),
            (S::MatrixColumn, false, false),
        ];
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (s, is_row, add) in list {
                let text = format!("{} {}", if add { "+" } else { "−" }, self.t(s));
                let b = Btn::new(&text).height(20.0).show(ui);
                if b.clicked() {
                    changed |= st.edit(|e| match (is_row, add) {
                        (true, true) => e.add_row(),
                        (true, false) => e.remove_row(),
                        (false, true) => e.add_column(),
                        (false, false) => e.remove_column(),
                    });
                }
            }
        });
        ui.add_space(3.0);
        if changed {
            self.edit(row, &st.text);
        }
    }

    /// Teclas que mueven el cursor entre filas.
    fn keys(&mut self, ui: &Ui, i: usize, row: &Row, out: &formula::Output, extra: Vec<String>) {
        let doc = self.doc.clone();
        let e = &doc.expressions;
        let near = |down: bool| {
            let ok = |r: &&Row| r.is_expression();
            if down {
                e[i + 1..].iter().find(ok)
            } else {
                e[..i].iter().rev().find(ok)
            }
            .map(|r| r.id.clone())
        };
        if !extra.is_empty() {
            let folder = row.folder.clone();
            let list = extra
                .into_iter()
                .enumerate()
                .map(|(k, input)| Command::Add {
                    input,
                    kind: RowType::Expression,
                    index: Some(i + 1 + k),
                    folder: folder.clone(),
                    color: None,
                })
                .collect();
            self.run(Command::Batch(list), S::Paste);
            self.commit_all();
        }
        if out.enter {
            self.commit(&row.id);
            let next = e.get(i + 1);
            if let Some(n) = next.filter(|n| n.is_expression() && n.input.trim().is_empty()) {
                self.focus = Some(n.id.clone());
            } else {
                let folder = row.folder.clone();
                let ids = self.run(
                    Command::Add {
                        input: String::new(),
                        kind: RowType::Expression,
                        index: Some(i + 1),
                        folder,
                        color: None,
                    },
                    S::AddRow,
                );
                self.focus = ids.first().cloned();
            }
        } else if out.erase {
            let to = near(false).or_else(|| near(true));
            if to.is_some() || row.input.is_empty() && e.len() > 1 {
                self.remove(&row.id);
                self.focus = to;
            }
        } else if out.up || out.down {
            if let Some(id) = near(out.down) {
                self.focus = Some(id);
            }
        } else if out.escape {
            ui.memory_mut(|m| m.surrender_focus(field_id(&row.id)));
        }
        if let Some(f) = &self.focus {
            self.selected = Some(f.clone());
            // Si esta fila conservara el foco, en el próximo fotograma escribirían
            // las dos.
            ui.memory_mut(|m| m.surrender_focus(field_id(&row.id)));
            ui.ctx().request_repaint();
        }
    }

    pub fn problem(&self, ui: &mut Ui, m: &Msg) {
        let t = Tokens::of(ui);
        ui.add(
            egui::Label::new(
                RichText::new(m.text(self.lang()))
                    .size(11.0)
                    .color(t.alert_text()),
            )
            .wrap(),
        );
        ui.add_space(3.0);
    }

    /// Ofrece crear como parámetros los símbolos sin definir.
    pub fn offer(&mut self, ui: &mut Ui, row: &Row, missing: &[mathaxis_core::expr::Sym]) {
        let t = Tokens::of(ui);
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
            ui.label(
                RichText::new(self.t(S::AddParameter))
                    .size(11.0)
                    .color(t.text2),
            );
            for s in missing {
                let shown = crate::engine::italic(s);
                if Btn::new(&shown).height(21.0).show(ui).clicked() {
                    add = Some(vec![s.to_string()]);
                }
            }
            if missing.len() > 1 && Btn::new(self.t(S::All)).height(21.0).show(ui).clicked() {
                add = Some(missing.iter().map(|s| s.to_string()).collect());
            }
        });
        ui.add_space(3.0);
        if let Some(names) = add {
            self.run(Command::AddParams(names), S::AddParameter);
            if row.is_expression() {
                self.focus = Some(row.id.clone());
            }
        }
    }

    /// Resultado de la fila, limitado a unas pocas líneas.
    fn result(&mut self, ui: &mut Ui, i: usize, row: &Row) {
        let t = Tokens::of(ui);
        let a = self.engine.answer(i, &row.id);
        if let Some(p) = self.engine.answer_progress(&row.id) {
            ui.horizontal(|ui| {
                ui.set_height(18.0);
                ui.allocate_ui(vec2(ui.available_width() - 26.0, 4.0), |ui| {
                    widgets::progress(ui, p)
                });
                if Btn::icon(Icon::Close)
                    .height(18.0)
                    .hint(self.t(S::Cancel))
                    .show(ui)
                    .clicked()
                {
                    self.engine.cancel_answer(&row.id);
                }
            });
        }
        let Some(a) = a else { return };
        if let Some(Err(e)) = &*a {
            self.problem(ui, e);
            return;
        }
        self.shown(&row.id, &a, 15.0);
        let Some(s) = self.shown.remove(&row.id) else {
            return;
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut copy = None;
        for (k, l) in s.lines.iter().take(LINES).enumerate() {
            let r = show_line(ui, field_id(&row.id).with(("answer", k)), l);
            r.context_menu(|ui| {
                if ui.button(self.t(S::Copy)).clicked() {
                    copy = Some(l.text.clone());
                    ui.close();
                }
            });
        }
        if s.lines.len() > LINES {
            let more = match s.lines.len() - LINES {
                1 => self.t(S::OneMoreLine).to_owned(),
                n => self.tf(S::MoreLines, &[&n.to_string()]),
            };
            if ui.link(RichText::new(more).size(11.0)).clicked() {
                self.selected = Some(row.id.clone());
                self.settings.bottom = true;
                self.bottom = crate::actions::BottomTab::Results;
            }
        }
        for n in &s.notes {
            ui.add(egui::Label::new(RichText::new(n).size(11.0).color(t.text2)).wrap());
        }
        ui.add_space(3.0);
        self.shown.insert(row.id.clone(), s);
        if let Some(c) = copy {
            ui.copy_text(c);
        }
    }

    fn note(&mut self, ui: &mut Ui, row: &Row) {
        let t = Tokens::of(ui);
        let mut text = row.input.clone();
        let id = field_id(&row.id);
        let r = ui.add(
            TextEdit::multiline(&mut text)
                .id(id)
                .frame(egui::Frame::NONE)
                .desired_rows(1)
                .hint_text(self.t(S::NoteHint))
                .margin(egui::Margin::symmetric(3, 7))
                .text_color(t.text2)
                .desired_width(ui.available_width()),
        );
        self.after_text(&r, row, text);
    }

    fn after_text(&mut self, r: &egui::Response, row: &Row, text: String) {
        if self.focus.as_deref() == Some(&row.id) {
            self.focus = None;
            r.request_focus();
        }
        if r.changed() {
            self.edit(row, &text);
        }
        if r.gained_focus() {
            self.selected = Some(row.id.clone());
        }
    }

    fn folder(&mut self, ui: &mut Ui, row: &Row) {
        let t = Tokens::of(ui);
        ui.horizontal(|ui| {
            ui.set_height(31.0);
            let icon = if row.collapsed {
                Icon::Right
            } else {
                Icon::Down
            };
            let hint = self.t(if row.collapsed {
                S::Expand
            } else {
                S::Collapse
            });
            if Btn::icon(icon).height(22.0).hint(hint).show(ui).clicked() {
                self.run(
                    Command::SetCollapsed {
                        id: row.id.clone(),
                        on: !row.collapsed,
                    },
                    if row.collapsed {
                        S::Expand
                    } else {
                        S::Collapse
                    },
                );
            }
            let n = self
                .doc
                .expressions
                .iter()
                .filter(|r| r.folder.as_deref() == Some(&row.id))
                .count();
            let mut text = row.input.clone();
            let r = ui.add(
                TextEdit::singleline(&mut text)
                    .id(field_id(&row.id))
                    .frame(egui::Frame::NONE)
                    .font(theme::strong(12.5))
                    .text_color(t.text)
                    .desired_width(ui.available_width() - 34.0),
            );
            ui.label(
                RichText::new(n.to_string())
                    .font(theme::mono(10.5))
                    .color(t.muted),
            );
            self.after_text(&r, row, text);
        });
    }

    /// Deslizador de un parámetro. `own` indica que la fila ya muestra su valor.
    fn param_slider(&mut self, ui: &mut Ui, p: &Param, own: bool) {
        let t = Tokens::of(ui);
        let mut patch = None;
        ui.push_id(("param", &p.name), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.set_height(26.0);
                let on = self.hub.animated.lock().contains_key(&p.name);
                let icon = if on { Icon::Pause } else { Icon::Play };
                let hint = self.t(if on { S::Pause } else { S::AnimateParam });
                if Btn::icon(icon)
                    .active(on)
                    .height(20.0)
                    .hint(hint)
                    .show(ui)
                    .clicked()
                {
                    self.toggle_param(&p.name);
                }
                if !own {
                    symbol(ui, &p.name, t.text);
                }
                let mut v = p.value;
                let digits = (-p.step.max(1e-6).log10()).ceil().clamp(0.0, 6.0) as usize;
                if ui
                    .add_sized(
                        vec2(56.0, 20.0),
                        DragValue::new(&mut v)
                            .speed((p.max - p.min) / 400.0)
                            .max_decimals(digits.max(4)),
                    )
                    .changed()
                {
                    patch = Some(ParamPatch {
                        value: Some(v),
                        ..Default::default()
                    });
                }
                let clock = p.animation == Animation::Clock;
                if clock
                    && Btn::icon(Icon::Restart)
                        .height(20.0)
                        .hint(self.t(S::RewindClock))
                        .show(ui)
                        .clicked()
                {
                    patch = Some(ParamPatch {
                        value: Some(p.min),
                        ..Default::default()
                    });
                }
                // Sin final no hay recorrido que enseñar.
                let w = (ui.available_width() - 28.0).max(30.0);
                if clock {
                    ui.allocate_space(vec2(w, 1.0));
                } else if let Some(v) = self.track(ui, p, w) {
                    patch = Some(ParamPatch {
                        value: Some(v),
                        ..Default::default()
                    });
                }
                let b = Btn::icon(Icon::Settings)
                    .height(20.0)
                    .hint(self.t(S::ParamSettings))
                    .show(ui);
                Popup::menu(&b)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.set_width(230.0);
                        if let Some(x) = self.param_form(ui, p) {
                            patch = Some(x);
                        }
                    });
            });
        });
        if let Some(patch) = patch {
            // Mover un parámetro a mano detiene su animación.
            if patch.value.is_some() {
                self.hub.set_animated(&p.name, false);
            }
            self.set_param(&p.name, patch);
        }
    }

    pub fn set_param(&mut self, name: &str, patch: ParamPatch) {
        self.run(
            Command::SetParam {
                name: name.into(),
                patch,
            },
            S::ChangeParam,
        );
    }

    fn track(&self, ui: &mut Ui, p: &Param, w: f32) -> Option<f64> {
        let t = Tokens::of(ui);
        let (rect, r) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::slider(true, p.value, &p.name));
        let (a, b) = (rect.left() + 6.0, rect.right() - 6.0);
        let y = rect.center().y;
        let u = ((p.value - p.min) / (p.max - p.min)).clamp(0.0, 1.0) as f32;
        let x = egui::lerp(a..=b, u);
        let q = ui.painter();
        let rail = |a: f32, b: f32| Rect::from_min_max(pos2(a, y - 1.5), pos2(b, y + 1.5));
        q.rect_filled(rail(a, b), 2, t.border);
        // El tramo recorrido parte del cero si está en el intervalo.
        let zero = ((0.0 - p.min) / (p.max - p.min)).clamp(0.0, 1.0) as f32;
        let z = egui::lerp(a..=b, zero);
        q.rect_filled(rail(z.min(x), z.max(x)), 2, t.muted);
        let hot = r.hovered() || r.dragged() || r.has_focus();
        q.circle(
            pos2(x, y),
            6.0,
            if hot { t.accent } else { t.panel },
            Stroke::new(1.5, t.accent),
        );
        let mut out = None;
        if r.has_focus() {
            let d = ui.input(|i| {
                f64::from(
                    i.num_presses(Key::ArrowRight) as i32 - i.num_presses(Key::ArrowLeft) as i32,
                )
            });
            if d != 0.0 {
                let step = if p.step > 0.0 {
                    p.step
                } else {
                    (p.max - p.min) / 100.0
                };
                out = Some(p.snap(p.value + d * step));
            }
        }
        if let Some(c) = r.interact_pointer_pos() {
            let u = f64::from(((c.x - a) / (b - a)).clamp(0.0, 1.0));
            out = Some(p.snap(p.min + u * (p.max - p.min)));
        }
        out.filter(|v| *v != p.value)
    }

    /// Límites, paso y animación de un parámetro.
    pub fn param_form(&mut self, ui: &mut Ui, p: &Param) -> Option<ParamPatch> {
        let mut n = p.clone();
        let num = |ui: &mut Ui, label: S, v: &mut f64| {
            let speed = (p.max - p.min) / 200.0;
            widgets::field(ui, self.t(label), |ui| {
                ui.add_sized(
                    vec2(ui.available_width(), 22.0),
                    DragValue::new(v).speed(speed).max_decimals(6),
                )
                .changed()
            })
        };
        let mut patch = ParamPatch::default();
        if num(ui, S::MinValue, &mut n.min) {
            patch.min = Some(n.min);
        }
        if num(ui, S::MaxValue, &mut n.max) {
            patch.max = Some(n.max);
        }
        if num(ui, S::Step, &mut n.step) {
            patch.step = Some(n.step.max(0.0));
        }
        widgets::field(ui, self.t(S::Speed), |ui| {
            let r = ui.add_sized(
                vec2(ui.available_width(), 22.0),
                DragValue::new(&mut n.speed)
                    .range(0.01..=100.0)
                    .speed(0.02)
                    .suffix("×"),
            );
            if r.changed() {
                patch.speed = Some(n.speed);
            }
        });
        let items = [
            Animation::Loop,
            Animation::Bounce,
            Animation::Once,
            Animation::Clock,
        ]
        .map(|a| (a, self.animation_name(a)));
        if widgets::segmented(ui, &mut n.animation, &items) {
            patch.animation = Some(n.animation);
        }
        let used =
            self.engine.model.rows.iter().any(|r| {
                r.uses.iter().any(|u| **u == *p.name) || r.name.as_deref() == Some(&*p.name)
            });
        if !used
            && Btn::new(self.t(S::DeleteParam))
                .with(Icon::Trash)
                .full()
                .show(ui)
                .clicked()
        {
            self.run(Command::RemoveParam(p.name.clone()), S::DeleteParam);
            ui.close();
        }
        // Unos límites cruzados se corrigen antes de aplicarlos.
        if let Some(a) = patch.min.filter(|a| *a >= p.max) {
            patch.max = Some(a + 1.0);
        }
        if let Some(b) = patch.max.filter(|b| *b <= p.min) {
            patch.min = Some(b - 1.0);
        }
        (patch != ParamPatch::default()).then_some(patch)
    }

    /// Menú de una fila: acciones, color y aspecto.
    fn row_menu(&mut self, ui: &mut Ui, i: usize, row: &Row) {
        ui.set_width(210.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        let id = row.id.clone();
        if matches!(row.kind, RowType::Expression | RowType::Table) {
            self.color_row(ui, row);
            let mut style = row.style.clone();
            let dim = self.engine.model.rows.get(i).and_then(|r| r.kind.dim());
            if dim.is_some() {
                let solid = self
                    .engine
                    .model
                    .rows
                    .get(i)
                    .is_some_and(|r| crate::engine::exportable(&r.kind).is_some());
                let changed = if solid {
                    widgets::segmented(ui, &mut style.fill, &self.fills())
                } else {
                    widgets::segmented(ui, &mut style.dash, &self.dashes())
                };
                if changed {
                    self.style(&id, |s| *s = style);
                }
            }
            ui.separator();
        }
        if row.kind == RowType::Expression {
            let text = self.t(if row.text_mode {
                S::EditFormula
            } else {
                S::EditText
            });
            if item(ui, Icon::Text, text, "").clicked() {
                self.run(
                    Command::SetTextMode {
                        id: id.clone(),
                        on: !row.text_mode,
                    },
                    S::EditText,
                );
                self.focus = Some(id.clone());
                ui.close();
            }
            if item(ui, Icon::Copy, self.t(S::CopyRow), "").clicked() {
                ui.copy_text(row.input.clone());
                ui.close();
            }
            if item(ui, Icon::Glyph("𝑓"), self.t(S::CopyLatex), "").clicked() {
                let s = crate::formula::parse(&row.input, &self.engine.model.ctx);
                ui.copy_text(crate::formula::latex::write(&s));
                self.notify(self.t(S::LatexCopied));
                ui.close();
            }
        }
        if row.kind != RowType::Folder
            && row.folder.is_some()
            && item(ui, Icon::Folder, self.t(S::LeaveFolder), "").clicked()
        {
            let e = &self.doc.expressions;
            let before = e[i + 1..]
                .iter()
                .find(|r| r.folder != row.folder)
                .map(|r| r.id.clone());
            self.run(
                Command::Move {
                    id: id.clone(),
                    before,
                    folder: None,
                },
                S::LeaveFolder,
            );
            ui.close();
        }
        if item(ui, Icon::Copy, self.t(S::Duplicate), "Ctrl+D").clicked() {
            self.selected = Some(id.clone());
            self.exec(Cmd::Duplicate);
            ui.close();
        }
        if item(ui, Icon::Trash, self.t(S::Delete), "").clicked() {
            self.remove(&id);
            ui.close();
        }
    }

    pub fn fills(&self) -> [(Fill, &'static str); 3] {
        [
            (Fill::Solid, self.t(S::FillSolid)),
            (Fill::Mesh, self.t(S::FillMesh)),
            (Fill::Translucent, self.t(S::FillGlass)),
        ]
    }

    pub fn dashes(&self) -> [(Dash, &'static str); 3] {
        [
            (Dash::Solid, self.t(S::DashSolid)),
            (Dash::Dashed, self.t(S::DashDashed)),
            (Dash::Dotted, self.t(S::DashDotted)),
        ]
    }

    /// Colores de la paleta y uno a medida.
    pub fn color_row(&mut self, ui: &mut Ui, row: &Row) {
        let t = Tokens::of(ui);
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for c in PALETTE {
                let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, c));
                let color = crate::plane::visible(ink(c), t.is_dark());
                ui.painter().circle_filled(r.center(), 7.5, color);
                if row.color.eq_ignore_ascii_case(c) {
                    ui.painter()
                        .circle_stroke(r.center(), 10.0, Stroke::new(1.5, t.text));
                } else if resp.hovered() {
                    ui.painter()
                        .circle_stroke(r.center(), 10.0, Stroke::new(1.0, t.muted));
                }
                if resp.clicked() {
                    pick = Some(c.to_owned());
                }
            }
            let mut c = row.rgb();
            if ui
                .color_edit_button_srgb(&mut c)
                .on_hover_text(self.t(S::CustomColor))
                .changed()
            {
                pick = Some(format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]));
            }
        });
        if let Some(color) = pick {
            self.run(
                Command::SetColor {
                    id: row.id.clone(),
                    color,
                },
                S::ChangeColor,
            );
        }
    }

    /// Arrastre de filas: muestra dónde caerá y la mueve al soltar.
    fn reorder(&mut self, ui: &mut Ui, rects: &[(usize, Rect)]) {
        let Some(id) = self.list.drag.clone() else {
            return;
        };
        let t = Tokens::of(ui);
        let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
        let (Some(p), Some(last)) = (pointer, rects.last()) else {
            self.list.drag = None;
            return;
        };
        ui.set_cursor_icon(egui::CursorIcon::Grabbing);
        let k = rects
            .iter()
            .position(|(_, r)| p.y < r.center().y)
            .unwrap_or(rects.len());
        let y = rects.get(k).map_or(last.1.bottom(), |r| r.1.top());
        let doc = self.doc.clone();
        let next = rects.get(k).map(|r| &doc.expressions[r.0]);
        let prev = (k > 0).then(|| &doc.expressions[rects[k - 1].0]);
        // Dentro de una carpeta si hay contenido suyo debajo, o si se arrastra
        // hacia la derecha bajo ella.
        let inside = p.x > last.1.left() + MARGIN + 14.0;
        let folder = match (prev, next) {
            (_, Some(n)) if n.folder.is_some() => n.folder.clone(),
            (Some(q), _) if inside && q.kind == RowType::Folder => Some(q.id.clone()),
            (Some(q), _) if inside => q.folder.clone(),
            _ => None,
        };
        let x = last.1.left() + if folder.is_some() { MARGIN + 12.0 } else { 6.0 };
        let clip = ui.clip_rect();
        if y >= clip.top() && y <= clip.bottom() {
            ui.painter()
                .hline(x..=last.1.right() - 6.0, y, Stroke::new(2.0, t.accent));
        }
        if let Ok(row) = doc.row(&id) {
            let r = Rect::from_min_size(p + vec2(10.0, -10.0), vec2(180.0, 24.0));
            let q = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                Id::unique("row drag"),
            ));
            q.rect(
                r,
                theme::RADIUS,
                t.card,
                Stroke::new(1.0, t.accent),
                StrokeKind::Inside,
            );
            let g = widgets::elide(ui, &row.input, theme::mono(11.5), t.text, 164.0);
            q.galley(r.min + vec2(8.0, 5.0), g, t.text);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.list.drag = None;
            let before = next.map(|n| n.id.clone());
            if before.as_deref() != Some(&id)
                || folder != doc.row(&id).ok().and_then(|r| r.folder.clone())
            {
                let before = if before.as_deref() == Some(&id) {
                    let i = doc.index(&id).unwrap_or(0);
                    doc.expressions.get(i + 1).map(|r| r.id.clone())
                } else {
                    before
                };
                self.run(Command::Move { id, before, folder }, S::MoveRow);
            }
        }
        ui.ctx().request_repaint();
    }
}

fn menu_id(row: &Row) -> Id {
    field_id(&row.id).with("menu")
}

/// Entrada de menú con icono y atajo.
pub fn item(ui: &mut Ui, icon: Icon, text: &str, keys: &str) -> egui::Response {
    let t = Tokens::of(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::click());
    let on = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, text));
    let p = ui.painter();
    if (resp.hovered() || resp.has_focus()) && on {
        p.rect_filled(r, CornerRadius::same(4), t.hover);
    }
    let c = if on { t.text } else { t.muted };
    let i = Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), vec2(14.0, 14.0));
    icons::paint(p, i, icon, if on { t.text2 } else { t.muted });
    let k = p.layout_no_wrap(keys.to_owned(), theme::mono(10.5), t.muted);
    let room = r.width() - 40.0 - k.size().x;
    let g = widgets::elide(ui, text, FontId::proportional(12.5), c, room);
    p.galley(pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0), g, c);
    p.galley(
        pos2(
            r.right() - 9.0 - k.size().x,
            r.center().y - k.size().y / 2.0,
        ),
        k,
        t.muted,
    );
    resp
}

/// Se ha pulsado fuera de la fórmula, salvo en un menú o en la barra superior.
fn clicked_away(ui: &Ui, r: &egui::Response) -> bool {
    if !r.clicked_elsewhere() {
        return false;
    }
    let Some(p) = ui.input(|i| i.pointer.interact_pos()) else {
        return false;
    };
    let menu = ui
        .ctx()
        .layer_id_at(p)
        .is_some_and(|l| l.order >= egui::Order::Foreground);
    p.y > crate::panels::TOP && !menu
}

/// Botón secundario a todo el ancho.
pub fn wide(ui: &mut Ui, icon: Icon, text: &str) -> bool {
    Btn::new(text)
        .with(icon)
        .kind(Weight::Normal)
        .full()
        .show(ui)
        .clicked()
}
