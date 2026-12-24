//! Control de egui: dibuja una fórmula y la edita en el sitio.

use super::{
    edit::{Editor, Key},
    layout::{layout, Draw, Layout},
    tree::{
        complex_words, is_complex, parse, seq_at, to_text, to_text_map, words, Cursor, Delim, Node,
        Seq,
    },
};
use crate::theme::{self, Tokens};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Event, EventFilter, FontId, Id, Painter, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};
use mathaxis_core::{
    expr::{Expr, Func, OpKind},
    lexer::SynError,
    parser::ParseCtx,
    print,
};
use std::{collections::VecDeque, sync::Arc};

/// Relación entre el cuerpo de la fuente y el tamaño que entiende egui.
fn font_scale(p: &Painter) -> f32 {
    let id = Id::unique("formula font scale");
    if let Some(k) = p.ctx().data(|d| d.get_temp::<f32>(id)) {
        return k;
    }
    let g = p.layout_no_wrap(
        "0".into(),
        FontId::new(100.0, theme::math()),
        Color32::WHITE,
    );
    let shown = g.rows[0].glyphs[0].advance_width;
    let k = 100.0 * super::metrics::glyph('0').advance / shown.max(1.0);
    p.ctx().data_mut(|d| d.insert_temp(id, k));
    k
}

/// Dibuja una fórmula maquetada con la línea base en `at`.
pub fn paint(p: &Painter, l: &Layout, at: Pos2, color: Color32) {
    let k = font_scale(p);
    let ghost = color.gamma_multiply(0.4);
    for i in &l.items {
        let c = if i.ghost { ghost } else { color };
        match &i.draw {
            Draw::Glyph { c: ch, x, y, size } => {
                let g = p.layout_no_wrap(ch.to_string(), FontId::new(size * k, theme::math()), c);
                let base = g.rows.first().and_then(|r| r.glyphs.first());
                let Some(base) = base.map(|b| b.pos) else {
                    continue;
                };
                p.galley(at + vec2(x - base.x, y - base.y), g, c);
            }
            Draw::Stroke { points, width } => {
                let pts = points.iter().map(|q| at + vec2(q[0], q[1])).collect();
                p.add(Shape::line(pts, Stroke::new(*width, c)));
            }
            Draw::Hole { x, y, w, h } => {
                let r = Rect::from_min_size(at + vec2(*x, *y), vec2(*w, *h));
                p.rect(
                    r,
                    2,
                    color.gamma_multiply(0.08),
                    Stroke::new(1.0, color.gamma_multiply(0.35)),
                    StrokeKind::Inside,
                );
            }
        }
    }
}

/// Fórmula de un resultado.
pub fn expr_layout(e: &Expr, decimals: bool, size: f32) -> Layout {
    let text = powers_of_ten(&print::to_text(e, decimals));
    let mut s = parse(&text, &ctx_of(e));
    bare_fractions(&mut s);
    layout(&s, size)
}

/// La misma fórmula en LaTeX.
pub fn expr_latex(e: &Expr, decimals: bool) -> String {
    let text = powers_of_ten(&print::to_text(e, decimals));
    super::latex::write(&parse(&text, &ctx_of(e)))
}

/// Fórmula escrita como texto; `e` da los nombres que aparecen en ella.
pub fn text_layout(text: &str, e: &Expr, size: f32) -> Layout {
    let mut s = parse(text, &ctx_of(e));
    bare_fractions(&mut s);
    layout(&s, size)
}

/// Filas de un texto pegado, que puede estar en LaTeX.
pub fn lines(text: &str) -> Vec<String> {
    super::latex::read(text).unwrap_or_else(|| {
        let l = text.lines().map(str::trim).filter(|l| !l.is_empty());
        l.map(str::to_owned).collect()
    })
}

/// `1.5e-7` se ve como 1.5 · 10⁻⁷. Una suma lleva espacios, así que `2e - 7` no
/// se confunde.
fn powers_of_ten(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        let sign = usize::from(c.get(i + 1) == Some(&'-'));
        if c[i] == 'e' && i > 0 && digit(i - 1) && digit(i + 1 + sign) {
            let mut j = i + 1 + sign;
            while digit(j) {
                j += 1;
            }
            out.push_str("*10^(");
            out.extend(&c[i + 1..j]);
            out.push(')');
            i = j;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

/// Una fracción sola no necesita paréntesis, salvo como base de una potencia o
/// argumento de una función.
pub(crate) fn bare_fractions(s: &mut Seq) {
    for i in 0..s.len() {
        for k in 0..s[i].children() {
            bare_fractions(s[i].child_mut(k));
        }
        let next = s.get(i + 1);
        let free = i == 0 || s[i - 1].char().is_some_and(|c| "+-*=,<> ".contains(c));
        if !free || matches!(next, Some(Node::Sup(_))) || next.and_then(Node::char) == Some('!') {
            continue;
        }
        if let Node::Group {
            delim: Delim::Paren,
            body,
            ..
        } = &mut s[i]
        {
            if let [Node::Frac(..)] = body[..] {
                s[i] = body.remove(0);
            }
        }
    }
}

/// Las funciones que aparecen en la expresión se leen como tales.
fn ctx_of(e: &Expr) -> ParseCtx {
    fn walk(e: &Expr, c: &mut ParseCtx) {
        if let Expr::Call(f, _) | Expr::Prime(f, ..) = e {
            c.functions.insert(f.clone());
        }
        e.for_children(&mut |x| walk(x, c));
    }
    let mut c = ParseCtx::default();
    walk(e, &mut c);
    c
}

/// Fórmula fija; si no cabe, se reduce y al final se recorta.
pub fn show(ui: &mut Ui, l: &Layout, color: Color32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(l.width.ceil(), l.height().ceil()), Sense::hover());
    paint(
        ui.painter(),
        l,
        pos2(rect.left(), rect.top() + l.ascent),
        color,
    );
    r
}

/// Lo que ha pasado en el editor durante el fotograma.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Output {
    pub changed: bool,
    pub enter: bool,
    /// Retroceso con la fila vacía.
    pub erase: bool,
    pub up: bool,
    pub down: bool,
    pub escape: bool,
    /// Texto de varias líneas pegado: cada una es una fila.
    pub gained: bool,
}

/// Estado de una fórmula que se está editando.
pub struct State {
    pub editor: Editor,
    /// Último texto que se ha leído o escrito en el documento.
    pub text: String,
    /// Fórmulas anteriores, para que deshacer recupere también el cursor.
    history: VecDeque<(String, Editor)>,
    /// Opción resaltada del completado.
    choice: Option<usize>,
    dismissed: bool,
    /// Desplazamiento horizontal de una fórmula más ancha que su hueco.
    scroll: f32,
    /// Instante del último cambio, para el parpadeo del cursor.
    touched: f64,
    /// Filas que sobran al pegar varias líneas.
    pub extra: Vec<String>,
    /// Maquetación de la fórmula mientras no se edita.
    cache: Option<(String, f32, Arc<Layout>)>,
}

impl State {
    pub fn new(text: &str, ctx: &ParseCtx) -> State {
        State {
            editor: Editor::new(parse(text, ctx)),
            text: text.into(),
            history: VecDeque::new(),
            choice: None,
            dismissed: false,
            scroll: 0.0,
            touched: 0.0,
            extra: Vec::new(),
            cache: None,
        }
    }

    /// Recoge un cambio hecho fuera del editor, como deshacer.
    pub fn sync(&mut self, text: &str, ctx: &ParseCtx) {
        if self.text == text {
            return;
        }
        self.text = text.into();
        self.cache = None;
        let old = self.history.iter().rev().find(|h| h.0 == text);
        self.editor = match old {
            Some((_, e)) => e.clone(),
            None => Editor::new(parse(text, ctx)),
        };
    }

    /// Fórmula maquetada; solo se rehace si cambia.
    fn layout(&mut self, size: f32) -> Arc<Layout> {
        match &self.cache {
            Some((t, s, l)) if *t == self.text && *s == size => l.clone(),
            _ => {
                let l = Arc::new(layout(&self.editor.root, size));
                self.cache = Some((self.text.clone(), size, l.clone()));
                l
            }
        }
    }

    fn remember(&mut self) {
        if self.history.back().is_none_or(|h| h.0 != self.text) {
            self.history
                .push_back((self.text.clone(), self.editor.clone()));
            if self.history.len() > 200 {
                self.history.pop_front();
            }
        }
    }

    /// Aplica una edición y anota el texto resultante.
    pub fn edit(&mut self, f: impl FnOnce(&mut Editor)) -> bool {
        self.remember();
        f(&mut self.editor);
        let t = self.editor.text();
        let changed = t != self.text;
        self.text = t;
        self.remember();
        changed
    }
}

/// Firma y categoría de una palabra del completado.
pub struct Hint {
    pub word: &'static str,
    pub signature: String,
}

fn hints() -> &'static [Hint] {
    static H: std::sync::OnceLock<Vec<Hint>> = std::sync::OnceLock::new();
    H.get_or_init(|| {
        words()
            .iter()
            .map(|w| Hint {
                word: w.as_str(),
                signature: signature(w),
            })
            .collect()
    })
}

/// Las que solo existen en las filas `complex:`.
fn complex_hints() -> &'static [Hint] {
    static H: std::sync::OnceLock<Vec<Hint>> = std::sync::OnceLock::new();
    H.get_or_init(|| {
        complex_words()
            .map(|word| Hint {
                word,
                signature: format!("{word}(z)"),
            })
            .collect()
    })
}

/// Cómo se escribe una función u orden con sus argumentos.
pub fn signature(w: &str) -> String {
    let s = match w {
        "diff" => "diff(f, x, n)",
        "grad" => "grad(f)",
        "jacobian" => "jacobian(F)",
        "tangent" => "tangent(f, a)",
        "tangentplane" => "tangentplane(f, a, b)",
        "taylor" => "taylor(f, x, a, n)",
        "integral" => "integral(f, x)",
        "integral2" => "integral2(f, x, a, b, y, c, d)",
        "integral3" => "integral3(f, x, a, b, y, c, d, z, p, q)",
        "roots" => "roots(f, a, b)",
        "extrema" => "extrema(f, a, b)",
        "intersect" => "intersect(f, g, a, b)",
        "revolve" => "revolve(f, a, b, x)",
        "contour" => "contour(f, [0, 1, 2])",
        "transpose" => "transpose(A)",
        "solve" => "solve(f = g, x)",
        "transform" => "transform(A)",
        "vector" => "vector(P, (1, 0, 1))",
        "plane" => "plane(P, (0, 0, 1))",
        "segment" => "segment(A, B)",
        "line" => "line(A, B)",
        "ray" => "ray(A, B)",
        "circle" => "circle(C, r)",
        "polygon" => "polygon(A, B, C)",
        "midpoint" => "midpoint(A, B)",
        "center" => "center(c)",
        "perpendicular" => "perpendicular(l, P)",
        "parallel" => "parallel(l, P)",
        "bisector" => "bisector(A, B)",
        "pointon" => "pointon(c, 0.25)",
        "locus" => "locus(P, Q)",
        "sphere" => "sphere(C, r)",
        "cylinder" => "cylinder(A, B, r)",
        "cone" => "cone(A, B, r)",
        "prism" => "prism(p, h)",
        "pyramid" => "pyramid(p, h)",
        "distance" => "distance(A, B)",
        "angle" => "angle(A, O, B)",
        "length" => "length(f, x = a..b)",
        "perimeter" => "perimeter(p)",
        "area" => "area(p)",
        "volume" => "volume(s)",
        "tetrahedron" => "tetrahedron(C, a)",
        "cube" => "cube(C, a)",
        "octahedron" => "octahedron(C, a)",
        "dodecahedron" => "dodecahedron(C, a)",
        "icosahedron" => "icosahedron(C, a)",
        "limit" => "limit(f, x, a)",
        "sum" => "sum(1/n^2, n, 1, inf)",
        "product" => "product(f, n, 1, N)",
        "fourier" => "fourier(f, n)",
        "expand" => "expand(f)",
        "factor" => "factor(f)",
        "apart" => "apart(f)",
        "implicitdiff" => "implicitdiff(f = g, y, x)",
        "polyroots" => "polyroots(p)",
        "critical" => "critical(f)",
        "hessian" => "hessian(f)",
        "lagrange" => "lagrange(f, g = c)",
        "descent" => "descent(f, (a, b), h, n)",
        "div" => "div(F)",
        "curl" => "curl(F)",
        "laplacian" => "laplacian(f)",
        "lineintegral" => "lineintegral(F, (x, y), t = a..b)",
        "surfaceintegral" => "surfaceintegral(f, S)",
        "flux" => "flux(F, S)",
        "curvature" => "curvature((x, y), t)",
        "torsion" => "torsion((x, y, z), t)",
        "frenet" => "frenet((x, y, z), t)",
        "riemann" => "riemann(f, a, b, n, left)",
        "newton" => "newton(f, x₀, n)",
        "histogram" => "histogram(L, 10)",
        "spline" => "spline(X, Y)",
        "interpolate" => "interpolate(X, Y)",
        "normal" => "normal(μ, σ, a, b)",
        "binomial" => "binomial(n, p, a, b)",
        "poisson" => "poisson(λ, a, b)",
        "student" => "student(ν, a, b)",
        "chisq" => "chisq(k, a, b)",
        "changebasis" => "changebasis(B, v)",
        "nthroot" => "nthroot(n, x)",
        "atan2" => "atan2(y, x)",
        "min" => "min(a, b)",
        "max" => "max(a, b)",
        "mod" => "mod(a, b)",
        "clamp" => "clamp(x, a, b)",
        "map" => "map: x -> f(x)",
        "complex" => "complex: w = f(z)",
        "pde" => "pde: u_t = u_xx",
        "for" => "[f(n) for n = 1...5]",
        w if OpKind::ALL.iter().any(|o| o.name() == w) => return format!("{w}(A)"),
        w if Func::ALL.iter().any(|f| f.name() == w) => return format!("{w}(x)"),
        w => {
            return super::tree::symbol(w).map_or_else(String::new, |c| c.to_string());
        }
    };
    s.into()
}

/// Propuestas para un prefijo, las más cortas primero.
fn matches(prefix: &str, complex: bool) -> Vec<&'static Hint> {
    let own = if complex { complex_hints() } else { &[] };
    let mut v: Vec<&Hint> = hints()
        .iter()
        .chain(own)
        .filter(|h| h.word.starts_with(prefix) && h.word != prefix)
        .collect();
    v.sort_by_key(|h| (h.word.len(), h.word));
    v.truncate(7);
    v
}

pub struct Field<'a> {
    pub id: Id,
    pub ctx: &'a ParseCtx,
    pub size: f32,
    pub error: Option<&'a SynError>,
    /// Texto atenuado cuando la fórmula está vacía.
    pub hint: &'a str,
}

impl Field<'_> {
    /// Muestra el editor en todo el ancho disponible.
    pub fn show(&self, ui: &mut Ui, s: &mut State) -> (Response, Output) {
        let mut out = Output::default();
        let t = Tokens::of(ui);
        let width = ui.available_width();
        let mut l = s.layout(self.size);
        let pad = 5.0;
        let height = |l: &Layout| (l.height() + 2.0 * pad).max(self.size * 1.9);
        let focused = ui.memory(|m| m.has_focus(self.id));
        // La altura es la del fotograma anterior si la edición la cambia.
        let (_, space) = ui.allocate_space(vec2(width, height(&l)));
        let r = ui
            .interact(space, self.id, Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Text);
        r.widget_info(|| {
            let mut w = egui::WidgetInfo::labeled(egui::Role::TextInput, true, self.hint);
            w.current_text_value = Some(s.text.clone());
            w
        });
        let origin = |l: &Layout, scroll: f32| {
            pos2(
                space.left() + 2.0 - scroll,
                space.top() + 0.5 * (space.height() - l.height()) + l.ascent,
            )
        };
        let now = ui.input(|i| i.time);
        if let Some(p) = r.interact_pointer_pos() {
            let o = origin(&l, s.scroll);
            let press = r.drag_started() || r.clicked() || ui.input(|i| i.pointer.any_pressed());
            if let Some(c) = l.hit(p.x - o.x, p.y - o.y) {
                let at = c.at.clone();
                if r.double_clicked() {
                    s.editor.select_all();
                } else if press || r.dragged() {
                    let extend = r.dragged() && !press || ui.input(|i| i.modifiers.shift);
                    s.editor.place(at, extend);
                }
                s.touched = now;
            }
            if !focused {
                ui.memory_mut(|m| m.request_focus(self.id));
                out.gained = true;
            }
        }
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    self.id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
            let list = match s.editor.prefix() {
                Some(p) if !s.dismissed => matches(&p, is_complex(&s.editor.root)),
                _ => Vec::new(),
            };
            let before = (s.editor.cursor.clone(), s.text.clone());
            self.keys(ui, s, &l, &list, &mut out);
            if before != (s.editor.cursor.clone(), s.text.clone()) {
                s.touched = now;
                if before.1 != s.text {
                    s.choice = None;
                    s.dismissed = false;
                }
            }
            // Lo que se está escribiendo puede cambiar de forma sin cambiar de
            // texto: un hueco vacío que se abre o se cierra.
            s.cache = None;
            l = s.layout(self.size);
            // El cursor siempre a la vista.
            if let Some(c) = l.caret(&s.editor.cursor) {
                let view = width - 6.0;
                if c.x - s.scroll > view {
                    s.scroll = c.x - view;
                } else if c.x - s.scroll < 4.0 {
                    s.scroll = (c.x - 4.0).max(0.0);
                }
            }
            s.scroll = s.scroll.min((l.width + 8.0 - width).max(0.0));
        } else {
            s.scroll = 0.0;
        }

        let o = origin(&l, s.scroll);
        let p = ui.painter().with_clip_rect(space.intersect(ui.clip_rect()));
        if focused {
            if let Some((path, range)) = s.editor.selection() {
                let at = |pos: usize| {
                    l.caret(&Cursor {
                        path: path.clone(),
                        pos,
                    })
                };
                if let (Some(a), Some(b)) = (at(range.start), at(range.end)) {
                    let (top, bottom) = extent(&l, &s.editor.root, &path, a.top, a.bottom);
                    let r = Rect::from_min_max(o + vec2(a.x, top), o + vec2(b.x, bottom));
                    p.rect_filled(r, 2, t.accent.gamma_multiply(0.28));
                }
            }
        }
        if s.editor.is_empty() && !self.hint.is_empty() {
            p.text(
                pos2(space.left() + 3.0, space.center().y),
                Align2::LEFT_CENTER,
                self.hint,
                FontId::proportional(12.5),
                t.muted,
            );
        } else if !s.editor.is_empty() {
            paint(&p, &l, o, t.text);
            crate::list::fade_edge(ui, space, l.width + 4.0 - s.scroll - space.width());
        }
        if let Some(e) = self.error {
            if !s.editor.is_empty() {
                underline(&p, &l, &s.editor.root, e, o, &t);
            }
        }
        if focused {
            if let Some(c) = l.caret(&s.editor.cursor) {
                let phase = (now - s.touched) % 1.06;
                let (x, y0, y1) = (o.x + c.x, o.y + c.top, o.y + c.bottom);
                if phase < 0.53 {
                    p.vline(x, y0..=y1, Stroke::new(1.5, t.text));
                }
                let wait = if phase < 0.53 {
                    0.53 - phase
                } else {
                    1.06 - phase
                };
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.02)));
                let cursor = Rect::from_min_max(pos2(x, y0), pos2(x + 1.0, y1));
                ui.output_mut(|out| {
                    out.ime = Some(egui::output::IMEOutput {
                        purpose: egui::IMEPurpose::Normal,
                        rect: space,
                        cursor_rect: cursor,
                        should_interrupt_composition: false,
                    });
                });
                if let Some(prefix) = s.editor.prefix().filter(|_| !s.dismissed) {
                    let list = matches(&prefix, is_complex(&s.editor.root));
                    if let Some(k) = popup(
                        ui,
                        self.id,
                        pos2(x, space.bottom()),
                        &prefix,
                        &list,
                        s.choice,
                    ) {
                        out.changed |= s.edit(|e| e.complete(&prefix, list[k].word));
                    }
                }
            }
        }
        (r, out)
    }

    fn keys(&self, ui: &Ui, s: &mut State, l: &Layout, list: &[&Hint], out: &mut Output) {
        let events = ui.input(|i| i.events.clone());
        for e in events {
            match e {
                Event::Text(t) | Event::Ime(egui::ImeEvent::Commit(t)) => {
                    out.changed |= s.edit(|e| e.type_text(&t));
                }
                Event::Paste(t) => {
                    let mut lines = lines(&t).into_iter();
                    let first = lines.next().unwrap_or_default();
                    s.extra = lines.collect();
                    let seq = parse(&first, self.ctx);
                    out.changed |= s.edit(|e| e.insert_seq(seq));
                }
                Event::Copy => {
                    if let Some(t) = s.editor.selected_text() {
                        ui.copy_text(t);
                    }
                }
                Event::Cut => {
                    let mut cut = None;
                    out.changed |= s.edit(|e| cut = e.cut());
                    if let Some(t) = cut {
                        ui.copy_text(t);
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let shift = modifiers.shift;
                    if modifiers.command {
                        if key == egui::Key::A {
                            s.editor.select_all();
                        }
                        continue;
                    }
                    if modifiers.alt {
                        continue;
                    }
                    let k = match key {
                        egui::Key::Backspace => {
                            if s.editor.is_empty() {
                                out.erase = true;
                                continue;
                            }
                            Key::Backspace
                        }
                        egui::Key::Delete => Key::Delete,
                        egui::Key::ArrowLeft => Key::Left,
                        egui::Key::ArrowRight => Key::Right,
                        egui::Key::Home => Key::Home,
                        egui::Key::End => Key::End,
                        egui::Key::ArrowUp | egui::Key::ArrowDown => {
                            let down = key == egui::Key::ArrowDown;
                            if !list.is_empty() {
                                let n = list.len();
                                s.choice = Some(match (s.choice, down) {
                                    (None, true) => 0,
                                    (None, false) => n - 1,
                                    (Some(k), true) => (k + 1) % n,
                                    (Some(k), false) => (k + n - 1) % n,
                                });
                            } else if let Some(c) = l.vertical(&s.editor.cursor, down) {
                                let at = c.at.clone();
                                s.editor.place(at, shift);
                            } else if down {
                                out.down = true;
                            } else {
                                out.up = true;
                            }
                            continue;
                        }
                        egui::Key::Tab => {
                            match list.get(s.choice.unwrap_or(0)) {
                                Some(h) if !shift => {
                                    let p = s.editor.prefix().unwrap_or_default();
                                    out.changed |= s.edit(|e| e.complete(&p, h.word));
                                }
                                // Tab salta de hueco en hueco.
                                _ => {
                                    let k = if shift { Key::Left } else { Key::Right };
                                    next_slot(&mut s.editor, k);
                                }
                            }
                            continue;
                        }
                        egui::Key::Enter => {
                            match s.choice.and_then(|k| list.get(k)) {
                                Some(h) => {
                                    let p = s.editor.prefix().unwrap_or_default();
                                    out.changed |= s.edit(|e| e.complete(&p, h.word));
                                }
                                None => out.enter = true,
                            }
                            continue;
                        }
                        egui::Key::Escape => {
                            if list.is_empty() {
                                out.escape = true;
                            } else {
                                s.dismissed = true;
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    if matches!(k, Key::Backspace | Key::Delete) {
                        out.changed |= s.edit(|e| {
                            e.key(k, shift);
                        });
                    } else {
                        s.editor.key(k, shift);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Mueve el cursor hasta entrar en otro hueco.
fn next_slot(e: &mut Editor, k: Key) {
    let from = e.cursor.path.clone();
    while e.key(k, false) {
        if e.cursor.path != from {
            return;
        }
    }
}

/// Altura que cubre la selección: la de lo que contiene.
fn extent(l: &Layout, root: &Seq, path: &[(usize, usize)], top: f32, bottom: f32) -> (f32, f32) {
    let _ = seq_at(root, path);
    l.carets
        .iter()
        .filter(|c| c.at.path.len() > path.len() && c.at.path.starts_with(path))
        .fold((top, bottom), |(a, b), c| (a.min(c.top), b.max(c.bottom)))
}

/// Subrayado ondulado del trozo que explica el error.
fn underline(p: &Painter, l: &Layout, root: &Seq, e: &SynError, o: Pos2, t: &Tokens) {
    let (_, map) = to_text_map(root);
    let end = Cursor {
        path: Vec::new(),
        pos: root.len(),
    };
    let at = map.get(e.pos).cloned().unwrap_or(end);
    let Some(a) = l.caret(&at) else { return };
    // Hasta el siguiente cursor del mismo hueco.
    let last = map
        .get(e.pos + e.len.max(1) - 1)
        .filter(|c| c.path == at.path);
    let next = Cursor {
        path: at.path.clone(),
        pos: last.unwrap_or(&at).pos + 1,
    };
    let x1 = l.caret(&next).map_or(a.x + 8.0, |c| c.x.max(a.x + 6.0));
    let y = o.y + a.bottom + 1.0;
    let n = ((x1 - a.x) / 2.5).ceil().max(2.0) as usize;
    let pts = (0..=n)
        .map(|k| {
            let x = o.x + a.x + (x1 - a.x) * k as f32 / n as f32;
            pos2(x, y + if k % 2 == 0 { 0.0 } else { 2.0 })
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(1.2, t.alert_text())));
}

/// Lista de propuestas. Devuelve la elegida con el ratón.
fn popup(
    ui: &Ui,
    id: Id,
    at: Pos2,
    prefix: &str,
    list: &[&Hint],
    choice: Option<usize>,
) -> Option<usize> {
    if list.is_empty() {
        return None;
    }
    let t = Tokens::of(ui);
    let mut picked = None;
    egui::Area::new(id.with("completion"))
        .order(egui::Order::Foreground)
        .fixed_pos(at + vec2(-8.0, 4.0))
        .constrain(true)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for (k, h) in list.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(vec2(270.0, 23.0), Sense::click());
                        let on = choice == Some(k) || resp.hovered();
                        if on {
                            ui.painter().rect_filled(r, CornerRadius::same(4), t.hover);
                        }
                        let p = ui.painter();
                        let y = r.center().y;
                        let a = p.text(
                            pos2(r.left() + 8.0, y),
                            Align2::LEFT_CENTER,
                            prefix,
                            theme::mono(12.0),
                            t.accent_text(),
                        );
                        p.text(
                            pos2(a.right(), y),
                            Align2::LEFT_CENTER,
                            &h.word[prefix.len()..],
                            theme::mono(12.0),
                            t.text,
                        );
                        p.with_clip_rect(r).text(
                            pos2(r.right() - 8.0, y),
                            Align2::RIGHT_CENTER,
                            &h.signature,
                            theme::mono(10.5),
                            t.muted,
                        );
                        if resp.clicked() {
                            picked = Some(k);
                        }
                    }
                });
        });
    picked
}

/// Texto lineal de una fórmula escrita, para comparar.
pub fn canonical(text: &str, ctx: &ParseCtx) -> String {
    to_text(&parse(text, ctx))
}
