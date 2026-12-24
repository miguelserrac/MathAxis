//! Dibujo del plano: rejilla, etiquetas y piezas.

use crate::{
    pieces::{Piece, Prim, Tone, Window, P3},
    theme::{self, Tokens},
};
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use mathaxis_core::document::{Coords, Dash, Plane2, Style, PALETTE};
use mathaxis_geometry::ticks;

/// Correspondencia entre unidades y pantalla.
#[derive(Clone, Copy, Debug)]
pub struct Map {
    pub rect: Rect,
    pub center: [f64; 2],
    /// Unidades por punto en cada eje.
    pub unit: [f64; 2],
}

impl Map {
    pub fn new(rect: Rect, p: &Plane2) -> Map {
        let u = p.width / f64::from(rect.width().max(1.0));
        Map {
            rect,
            center: p.center,
            unit: [u, u * p.stretch],
        }
    }

    pub fn to_screen(&self, p: [f64; 2]) -> Pos2 {
        let c = self.rect.center();
        // Se acota: egui pierde precisión con coordenadas enormes.
        let lim = |x: f64| x.clamp(-1e5, 1e5) as f32;
        pos2(
            c.x + lim((p[0] - self.center[0]) / self.unit[0]),
            c.y - lim((p[1] - self.center[1]) / self.unit[1]),
        )
    }

    pub fn to_world(&self, p: Pos2) -> [f64; 2] {
        let d = p - self.rect.center();
        [
            self.center[0] + f64::from(d.x) * self.unit[0],
            self.center[1] - f64::from(d.y) * self.unit[1],
        ]
    }

    pub fn range(&self) -> [[f64; 2]; 2] {
        let h = [
            0.5 * f64::from(self.rect.width()) * self.unit[0],
            0.5 * f64::from(self.rect.height()) * self.unit[1],
        ];
        std::array::from_fn(|k| [self.center[k] - h[k], self.center[k] + h[k]])
    }

    /// Ventana de cálculo: mayor que la visible y ajustada a una rejilla, para
    /// que al desplazarse no haya que recalcular en cada fotograma.
    pub fn window(&self, pixels: f64) -> Window {
        let snap = |u: f64| 2f64.powf((u.log2() * 2.0).round() / 2.0);
        let v = self.range();
        let mut range = [[0.0; 2]; 3];
        for k in 0..2 {
            let size = snap(v[k][1] - v[k][0]) * Window::MARGIN;
            let step = size / 8.0;
            let c = (self.center[k] / step).round() * step;
            range[k] = [c - size / 2.0, c + size / 2.0];
        }
        Window {
            range,
            px: [
                snap(self.unit[0]) / pixels,
                snap(self.unit[1]) / pixels,
                1.0,
            ],
            solid: false,
            open: false,
            heights: [0.0; 2],
        }
    }
}

pub fn palette(i: usize) -> Color32 {
    ink(PALETTE[i % PALETTE.len()])
}

/// Color con el que se dibuja una fila. Los de la paleta tienen otros que se
/// distinguen con cualquier daltonismo (Okabe e Ito), si así se prefiere.
pub fn ink(s: &str) -> Color32 {
    const SAFE: [&str; 6] = [
        "#E69F00", "#C9D1DA", "#56B4E9", "#009E73", "#CC79A7", "#F0E442",
    ];
    if crate::theme::is_accessible() {
        if let Some(k) = PALETTE.iter().position(|c| c.eq_ignore_ascii_case(s)) {
            return hex(SAFE[k]);
        }
    }
    hex(s)
}

pub fn hex(s: &str) -> Color32 {
    let [r, g, b] = mathaxis_core::document::parse_color(s).unwrap_or([0xF5, 0x7C, 0x24]);
    Color32::from_rgb(r, g, b)
}

/// En el tema claro los colores pálidos se oscurecen para que se distingan.
pub fn visible(c: Color32, dark: bool) -> Color32 {
    if dark {
        return c;
    }
    let l = 0.3 * f32::from(c.r()) + 0.59 * f32::from(c.g()) + 0.11 * f32::from(c.b());
    let k = (128.0 / l.max(1.0)).min(1.0);
    let f = |x: u8| (f32::from(x) * k) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

pub fn tone_color(t: Tone, own: Color32, dark: bool) -> Color32 {
    match t {
        Tone::Own => visible(own, dark),
        Tone::Muted => Tokens::get(dark).muted,
        Tone::Ink => Color32::WHITE,
        Tone::Palette(i) => visible(palette(i), dark),
        Tone::Ramp(x) => visible(ramp(x), dark),
    }
}

/// Degradado de los barridos, de azul a naranja.
pub fn ramp(x: f32) -> Color32 {
    const C: [[f32; 3]; 4] = [
        [67.0, 147.0, 195.0],
        [160.0, 196.0, 214.0],
        [246.0, 180.0, 110.0],
        [230.0, 97.0, 30.0],
    ];
    let t = x.clamp(0.0, 1.0) * 3.0;
    let i = (t as usize).min(2);
    let f = |k: usize| (C[i][k] + (C[i + 1][k] - C[i][k]) * (t - i as f32)) as u8;
    Color32::from_rgb(f(0), f(1), f(2))
}

fn text(p: &Painter, at: Pos2, a: Align2, s: String, c: Color32, halo: Color32) {
    let g = p.layout_no_wrap(s, theme::mono(10.5), c);
    let r = a.anchor_size(at, g.size());
    p.rect_filled(r.expand2(vec2(2.0, 0.0)), 2, halo.gamma_multiply(0.75));
    p.galley(r.min, g, c);
}

/// Paso de las líneas principales de la rejilla.
fn steps(m: &Map) -> [f64; 2] {
    let [x, y] = m.range();
    [
        ticks::nice_step(x[1] - x[0], f64::from(m.rect.width()) / 85.0),
        ticks::nice_step(y[1] - y[0], f64::from(m.rect.height()) / 65.0),
    ]
}

/// Cinco divisiones, o cuatro si el paso empieza por 2.
fn divisions(step: f64) -> f64 {
    let lead = step / 10f64.powf((step.log10() + 1e-9).floor());
    if (1.5..3.0).contains(&lead) {
        4.0
    } else {
        5.0
    }
}

/// Paso de las líneas más finas de la rejilla.
pub fn grain(m: &Map) -> [f64; 2] {
    steps(m).map(|s| s / divisions(s))
}

/// Rejilla, ejes y etiquetas adaptados al zoom.
pub fn grid(
    p: &Painter,
    m: &Map,
    coords: Coords,
    show_grid: bool,
    show_axes: bool,
    t: &Tokens,
    names: [&str; 2],
    reserve: Vec2,
) {
    // Los controles de la esquina superior derecha tapan esta zona.
    let bar = Rect::from_min_max(
        pos2(m.rect.right() - reserve.x, m.rect.top()),
        pos2(m.rect.right(), m.rect.top() + reserve.y),
    );
    let [x, y] = m.range();
    let minor = t.border.gamma_multiply(0.55);
    let major = t.border;
    let axis = t.muted;
    let step = steps(m);
    let polar = coords != Coords::Cartesian;
    let vline = |v: f64, s: Stroke| {
        p.vline(m.to_screen([v, 0.0]).x, m.rect.y_range(), s);
    };
    let hline = |v: f64, s: Stroke| {
        p.hline(m.rect.x_range(), m.to_screen([0.0, v]).y, s);
    };
    if show_grid && !polar {
        for (k, r) in [x, y].iter().enumerate() {
            let sub = divisions(step[k]);
            for v in ticks::multiples(r[0], r[1], step[k] / sub) {
                if k == 0 {
                    vline(v, Stroke::new(1.0, minor));
                } else {
                    hline(v, Stroke::new(1.0, minor));
                }
            }
            for v in ticks::multiples(r[0], r[1], step[k]) {
                if k == 0 {
                    vline(v, Stroke::new(1.0, major));
                } else {
                    hline(v, Stroke::new(1.0, major));
                }
            }
        }
    }
    if show_grid && polar {
        let far = [x[0], x[1]]
            .iter()
            .flat_map(|a| [y[0], y[1]].map(|b| a.hypot(b)))
            .fold(0.0, f64::max);
        let inside = x[0] < 0.0 && x[1] > 0.0 && y[0] < 0.0 && y[1] > 0.0;
        let near = if inside {
            0.0
        } else {
            let c = |r: [f64; 2]| 0f64.clamp(r[0], r[1]);
            c(x).hypot(c(y))
        };
        let s = step[0].max(step[1]);
        for r in ticks::multiples(near.max(s), far, s) {
            let pts = (0..=180)
                .map(|i| {
                    let a = i as f64 * std::f64::consts::TAU / 180.0;
                    m.to_screen([r * a.cos(), r * a.sin()])
                })
                .collect();
            p.add(Shape::line(pts, Stroke::new(1.0, major)));
        }
        for i in 0..24 {
            let a = f64::from(i) * std::f64::consts::PI / 12.0;
            let c = if i % 2 == 0 { major } else { minor };
            p.line_segment(
                [
                    m.to_screen([0.0, 0.0]),
                    m.to_screen([2.0 * far * a.cos(), 2.0 * far * a.sin()]),
                ],
                Stroke::new(1.0, c),
            );
        }
    }
    if !show_axes {
        return;
    }
    vline(0.0, Stroke::new(1.3, axis));
    hline(0.0, Stroke::new(1.3, axis));
    let o = m.to_screen([0.0, 0.0]);
    // Las etiquetas se quedan en el borde si el eje no se ve.
    let ty = o.y.clamp(m.rect.top() + 2.0, m.rect.bottom() - 18.0);
    let tx = o.x.clamp(m.rect.left() + 40.0, m.rect.right() - 4.0);
    let halo = t.canvas;
    for v in ticks::multiples(x[0], x[1], step[0]) {
        let q = m.to_screen([v, 0.0]).x;
        if v == 0.0 || q > m.rect.right() - 22.0 || q < m.rect.left() + 14.0 {
            continue;
        }
        text(
            p,
            pos2(q, ty + 3.0),
            Align2::CENTER_TOP,
            ticks::label(v, step[0]),
            t.text2,
            halo,
        );
    }
    for v in ticks::multiples(y[0], y[1], step[1]) {
        let q = m.to_screen([0.0, v]).y;
        let hidden = bar.expand(4.0).contains(pos2(tx - 12.0, q));
        if v == 0.0 || hidden || q < m.rect.top() + 22.0 || q > m.rect.bottom() - 10.0 {
            continue;
        }
        text(
            p,
            pos2(tx - 5.0, q),
            Align2::RIGHT_CENTER,
            ticks::label(v, step[1]),
            t.text2,
            halo,
        );
    }
    if m.rect.contains(o) {
        text(
            p,
            o + vec2(-5.0, 3.0),
            Align2::RIGHT_TOP,
            "0".into(),
            t.text2,
            halo,
        );
    }
    let name = |at: Pos2, a: Align2, s: &str| {
        let g = p.layout_no_wrap(s.to_owned(), egui::FontId::new(16.0, theme::math()), t.text);
        let r = a.anchor_size(at, g.size());
        // Sobre un campo de color hay que poder leerlo.
        p.rect_filled(r.shrink2(vec2(-3.0, 3.0)), 2, halo.gamma_multiply(0.75));
        p.galley(r.min, g, t.text);
    };
    name(
        pos2(m.rect.right() - 8.0, ty - 3.0),
        Align2::RIGHT_BOTTOM,
        names[0],
    );
    let top = if tx + 28.0 > bar.left() {
        bar.bottom()
    } else {
        m.rect.top()
    };
    name(pos2(tx + 8.0, top + 4.0), Align2::LEFT_TOP, names[1]);
}

/// Polilínea con el estilo pedido. Las muy largas se simplifican a la pantalla.
fn stroke(p: &Painter, pts: Vec<Pos2>, w: f32, c: Color32, dash: Dash) {
    let s = Stroke::new(w, c);
    match dash {
        Dash::Solid => {
            let mut out: Vec<Pos2> = Vec::with_capacity(pts.len());
            let last = pts.len() - 1;
            for (i, q) in pts.into_iter().enumerate() {
                let far = out.last().is_none_or(|a| a.distance_sq(q) > 0.16);
                if far || i == last {
                    out.push(q);
                }
            }
            p.add(Shape::line(out, s));
        }
        Dash::Dashed => {
            p.extend(Shape::dashed_line(&pts, s, 7.0, 5.0));
        }
        Dash::Dotted => {
            p.extend(Shape::dotted_line(&pts, c, 3.0 + w, w * 0.6));
        }
    }
}

/// Parte de una línea que pasa cerca de la zona visible.
fn visible_runs(l: &[P3], m: &Map) -> Vec<Vec<Pos2>> {
    let r = m.rect.expand(200.0);
    let mut out = Vec::new();
    let mut run: Vec<Pos2> = Vec::new();
    let mut prev: Option<Pos2> = None;
    for q in l {
        let s = m.to_screen([q[0], q[1]]);
        if let Some(a) = prev {
            let touches = Rect::from_two_pos(a, s).intersects(r);
            if touches {
                if run.is_empty() {
                    run.push(a);
                }
                run.push(s);
            } else if !run.is_empty() {
                out.push(std::mem::take(&mut run));
            }
        }
        prev = Some(s);
    }
    if run.len() > 1 {
        out.push(run);
    }
    out
}

pub fn arrow(p: &Painter, a: Pos2, b: Pos2, w: f32, c: Color32) {
    let d = b - a;
    let len = d.length();
    if len < 0.5 {
        return;
    }
    let u = d / len;
    let head = (5.0 + 2.2 * w).min(len * 0.45);
    let n = Vec2::new(-u.y, u.x) * head * 0.42;
    let base = b - u * head;
    p.line_segment([a, base + u * 0.5], Stroke::new(w, c));
    p.add(Shape::convex_polygon(
        vec![b, base + n, base - n],
        c,
        Stroke::NONE,
    ));
}

pub fn dot(p: &Painter, at: Pos2, r: f32, c: Color32, halo: Color32) {
    p.circle(at, r, c, Stroke::new(1.5, halo));
}

/// Dibuja las piezas de una fila.
pub fn pieces(p: &Painter, m: &Map, list: &[Piece], own: Color32, style: &Style, t: &Tokens) {
    let dark = t.is_dark();
    for k in list {
        let c = tone_color(k.tone, own, dark).gamma_multiply(k.alpha);
        let w = (style.width * k.width).max(0.8);
        match &k.prim {
            Prim::Fill(v, tri) => {
                let mut mesh = egui::Mesh::default();
                for q in v {
                    mesh.colored_vertex(m.to_screen([q[0], q[1]]), c);
                }
                mesh.indices = tri.iter().flatten().copied().collect();
                p.add(Shape::mesh(mesh));
            }
            Prim::Line(l) => {
                for r in visible_runs(l, m) {
                    stroke(p, r, w, c, k.dash.unwrap_or(style.dash));
                }
            }
            Prim::Point(q) => {
                let r = 2.0 + 1.3 * w;
                dot(p, m.to_screen([q[0], q[1]]), r, c, t.canvas);
            }
            Prim::Arrow(a, b) => {
                arrow(
                    p,
                    m.to_screen([a[0], a[1]]),
                    m.to_screen([b[0], b[1]]),
                    w,
                    c,
                );
            }
            Prim::Dots(v) => dots(p, m, v.iter().map(|q| q.map(f64::from)), 1.3, c),
            Prim::Cloud(v) if v.len() <= 200 => {
                for q in v.iter() {
                    p.circle_filled(m.to_screen([q[0], q[1]]), 0.7 + 0.6 * w, c);
                }
            }
            Prim::Cloud(v) => {
                let size = 0.7 + 0.8 * w;
                dots(p, m, v.iter().map(|q| [q[0], q[1]]), size, c);
            }
            Prim::Name(q, s) => {
                let at = m.to_screen([q[0], q[1]]);
                let g = p.layout_no_wrap(s.clone(), egui::FontId::new(15.0, theme::math()), c);
                p.galley(at + vec2(7.0, -5.0 - g.size().y), g, c);
            }
            Prim::Label(q, s) => {
                let at = m.to_screen([q[0], q[1]]);
                if m.rect.contains(at) {
                    text(p, at, Align2::CENTER_CENTER, s.clone(), c, t.canvas);
                }
            }
        }
    }
}

/// Nube de puntos: como mucho uno por píxel, por muchos que haya.
fn dots(p: &Painter, m: &Map, v: impl Iterator<Item = [f64; 2]>, size: f32, c: Color32) {
    let k = p.pixels_per_point();
    let (w, h) = (
        (m.rect.width() * k) as usize + 1,
        (m.rect.height() * k) as usize + 1,
    );
    let mut seen = vec![false; w * h];
    let mut mesh = egui::Mesh::default();
    let size = Vec2::splat(size.max(1.0 / k));
    for q in v {
        let at = m.to_screen(q);
        if !m.rect.contains(at) {
            continue;
        }
        let d = (at - m.rect.min) * k;
        let i = (d.y as usize).min(h - 1) * w + (d.x as usize).min(w - 1);
        if !std::mem::replace(&mut seen[i], true) {
            mesh.add_colored_rect(Rect::from_center_size(at, size), c);
        }
    }
    p.add(Shape::mesh(mesh));
}
