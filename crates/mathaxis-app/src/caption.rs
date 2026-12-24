//! Textos anclados a los objetos: qué dicen y dónde van.

use crate::{
    engine::{eye_of, Engine, Range3},
    formula::{self, layout::Piece as Bit, Layout},
    pieces::{self, value, Piece, Prim},
    plane::{hex, visible},
    theme::Tokens,
};
use egui::{pos2, vec2, Painter, Pos2, Rect, Stroke, Vec2};
use mathaxis_core::{
    document::Document,
    model::SurfaceForm,
    num::fmt_sig,
    program::{eval_const, Program},
    Kind,
};
use mathaxis_geometry::surface::SurfaceProgram;
use mathaxis_render::Eye;

type P3 = [f64; 3];

/// Cuerpo de la letra.
const SIZE: f32 = 15.0;

/// Sitio del objeto al que se ancla su texto.
#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    /// Junto a un punto.
    Beside(P3),
    /// Centrado en un punto, como en un polígono.
    Over(P3),
    /// Separado de una superficie, con una línea hasta ella.
    Lead(P3),
    /// A lo largo de unas líneas; `true` si acaban y no siguen fuera de la vista.
    Along(Vec<Vec<P3>>, bool),
}

/// Trozos de un texto: `$…$` es una fórmula y `{…}`, el valor de una expresión.
fn parts(e: &Engine, text: &str) -> Vec<Bit> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut plain = String::new();
    while let Some(k) = rest.find(['$', '{']) {
        let formula = rest[k..].starts_with('$');
        let end = rest[k + 1..].find(if formula { '$' } else { '}' });
        // Un signo sin pareja es un signo más.
        let Some(end) = end else { break };
        plain += &rest[..k];
        let inside = &rest[k + 1..k + 1 + end];
        rest = &rest[k + end + 2..];
        if formula {
            if !plain.is_empty() {
                out.push(Bit::Text(std::mem::take(&mut plain)));
            }
            let text = match formula::widget::lines(inside).into_iter().next() {
                Some(l) if inside.contains('\\') => l,
                _ => inside.to_owned(),
            };
            let mut tree = formula::parse(&text, &e.model.ctx);
            formula::widget::bare_fractions(&mut tree);
            out.push(Bit::Formula(tree));
        } else {
            let x = e
                .model
                .resolve_with(inside, &[])
                .ok()
                .and_then(|x| eval_const(&x, &value(&e.values)).ok())
                .filter(|x| x.is_finite());
            plain += &x.map_or("?".into(), |x| fmt_sig(x, 5));
        }
    }
    plain += rest;
    if !plain.is_empty() {
        out.push(Bit::Text(plain));
    }
    out
}

/// Dónde anclar el texto de unas piezas ya dibujadas.
pub fn spot(list: &[Piece], whole: bool) -> Option<Spot> {
    let (mut sum, mut area) = ([0.0; 3], 0.0);
    for p in list {
        let Prim::Fill(v, t) = &p.prim else { continue };
        for t in t {
            let [a, b, c] = t.map(|i| v[i as usize]);
            let n = mathaxis_geometry::mesh::cross(
                std::array::from_fn(|k| b[k] - a[k]),
                std::array::from_fn(|k| c[k] - a[k]),
            );
            let s = mathaxis_geometry::mesh::dot(n, n).sqrt();
            area += s;
            for k in 0..3 {
                sum[k] += s * (a[k] + b[k] + c[k]) / 3.0;
            }
        }
    }
    if area > 0.0 {
        return Some(Spot::Over(sum.map(|x| x / area)));
    }
    let mut lines: Vec<Vec<P3>> = Vec::new();
    for p in list {
        match &p.prim {
            Prim::Line(l) if l.len() > 1 => lines.push(l.clone()),
            Prim::Arrow(a, b) => lines.push(vec![*a, *b]),
            _ => {}
        }
    }
    if !lines.is_empty() {
        return Some(Spot::Along(lines, whole));
    }
    list.iter().find_map(|p| match &p.prim {
        Prim::Point(a) => Some(Spot::Beside(*a)),
        Prim::Cloud(v) => v.first().map(|a| Spot::Beside(*a)),
        _ => None,
    })
}

impl Engine {
    /// Texto maquetado de una fila, si lo tiene.
    pub fn caption(&self, doc: &Document, i: usize) -> Option<Layout> {
        let text = doc.expressions[i].style.caption.trim();
        (!text.is_empty()).then(|| formula::layout::row(&parts(self, text), SIZE))
    }

    /// Punto de una superficie donde anclar su texto.
    pub fn surface_spot(&mut self, doc: &Document, i: usize, zone: &Range3) -> Option<P3> {
        if let Some(b) = self.body(doc, i) {
            let cloud = b.as_ref().as_ref().map(|b| b.cloud.clone());
            let top = cloud
                .unwrap_or_default()
                .into_iter()
                .max_by(|a, b| a[2].total_cmp(&b[2]));
            if top.is_some() {
                return top;
            }
        }
        let v = self.values.clone();
        let mid = zone.map(|r| (r[0] + r[1]) / 2.0);
        let finite = |p: P3| p.iter().all(|x| x.is_finite()).then_some(p);
        match crate::engine::exportable(&self.model.rows[i].kind)? {
            Kind::Surface(s) if s.form == SurfaceForm::Z => {
                let p = Program::one(&s.value, &["x", "y"]).ok()?;
                let z = p.bind(&value(&v)).evaluator().at(&[mid[0], mid[1]]);
                finite([mid[0], mid[1], z])
            }
            Kind::Surface(s) => {
                let p = SurfaceProgram::new(&s).ok()?;
                let own = &doc.expressions[i].style.domain;
                let d = p.domain(zone, own, &value(&v)).ok()?;
                let b = p.prog.bind(&value(&v));
                let mut o = [f64::NAN; 16];
                let q = d.map(|r| 0.25 * r[0] + 0.75 * r[1]);
                b.evaluator().eval(&q, &mut o[..p.prog.outs.len()]);
                finite([o[0], o[1], o[2]])
            }
            Kind::Implicit { f, only, .. } => {
                let f = mathaxis_render::scene::restricted(&f, &only);
                let p = Program::one(&f, &["x", "y", "z"]).ok()?;
                let b = p.bind(&value(&v));
                let mut ev = b.evaluator();
                let eye = eye_of(&doc.view, [900.0, 700.0]);
                // El primer rayo que la toca, empezando por el centro.
                let around = [
                    [0.0, 0.0],
                    [0.0, -0.3],
                    [0.3, 0.0],
                    [-0.3, 0.0],
                    [0.0, 0.3],
                    [0.3, -0.3],
                    [-0.3, -0.3],
                ];
                around.iter().find_map(|[a, b]| {
                    let r = eye.ray([450.0 * (1.0 + a), 350.0 * (1.0 + b)]);
                    let (lo, hi) = r.clip(zone)?;
                    let n = 300;
                    let t = |k: usize| lo + (hi - lo) * k as f64 / n as f64;
                    let k = (0..n).find(|k| {
                        let (x, y) = (ev.at(&r.at(t(*k))), ev.at(&r.at(t(k + 1))));
                        x.is_finite() && y.is_finite() && (x > 0.0) != (y > 0.0)
                    })?;
                    let (mut p, mut q) = (t(k), t(k + 1));
                    let up = ev.at(&r.at(p)) > 0.0;
                    for _ in 0..40 {
                        let m = (p + q) / 2.0;
                        if (ev.at(&r.at(m)) > 0.0) == up {
                            p = m;
                        } else {
                            q = m;
                        }
                    }
                    finite(r.at(p))
                })
            }
            _ => None,
        }
    }

    /// Dónde va el texto de una fila en el espacio.
    pub(crate) fn note(
        &mut self,
        doc: &Document,
        i: usize,
        zone: &Range3,
        list: Option<&[Piece]>,
    ) -> Option<Spot> {
        let row = &doc.expressions[i];
        if row.style.caption.trim().is_empty() {
            return None;
        }
        if crate::engine::exportable(&self.model.rows[i].kind).is_some() {
            return self.surface_spot(doc, i, zone).map(Spot::Lead);
        }
        let whole = pieces::is_finite(&self.model.rows[i].kind, &row.style);
        spot(list?, whole)
    }
}

/// Punto a una fracción del recorrido de unas líneas en la pantalla, y su
/// dirección.
fn along(lines: &[Vec<Pos2>], at: f32, view: Option<Rect>) -> Option<(Pos2, Vec2)> {
    let inside = |a: Pos2, b: Pos2| view.is_none_or(|r| r.contains(a) && r.contains(b));
    let steps = || {
        lines
            .iter()
            .flat_map(|l| l.windows(2).map(|w| (w[0], w[1])))
            .filter(|(a, b)| a.is_finite() && b.is_finite() && inside(*a, *b))
    };
    let total: f32 = steps().map(|(a, b)| a.distance(b)).sum();
    if !(total > 0.0) {
        return None;
    }
    let mut left = at.clamp(0.0, 1.0) * total;
    let mut last = None;
    for (a, b) in steps() {
        let d = a.distance(b);
        if d <= 0.0 {
            continue;
        }
        last = Some((b, (b - a) / d));
        if left <= d {
            return Some((a + (b - a) * (left / d), (b - a) / d));
        }
        left -= d;
    }
    last
}

/// Dibuja los textos de unas filas con sus sitios ya en la pantalla.
pub fn paint(
    p: &Painter,
    rect: Rect,
    doc: &Document,
    e: &Engine,
    t: &Tokens,
    list: &[(usize, Spot)],
    screen: &dyn Fn(P3) -> Option<Pos2>,
) {
    let mut done: Vec<usize> = Vec::new();
    let mut taken: Vec<Rect> = Vec::new();
    for (i, spot) in list {
        // Una familia lleva un solo texto.
        if done.contains(i) {
            continue;
        }
        let Some(l) = e.caption(doc, *i) else {
            continue;
        };
        let row = &doc.expressions[*i];
        let color = visible(hex(&row.color), t.is_dark());
        let half = vec2(l.width, l.height()) / 2.0;
        let mid = match spot {
            Spot::Beside(q) => {
                screen(*q).map(|a| (a, a + half + vec2(9.0, 7.0 - 2.0 * half.y - 16.0)))
            }
            Spot::Over(q) => screen(*q).map(|a| (a, a)),
            Spot::Lead(q) => screen(*q).map(|a| (a, a - vec2(0.0, half.y + 26.0))),
            Spot::Along(lines, whole) => {
                let lines: Vec<Vec<Pos2>> = lines
                    .iter()
                    .map(|l| {
                        l.iter()
                            .map(|q| screen(*q).unwrap_or(pos2(f32::NAN, f32::NAN)))
                            .collect()
                    })
                    .collect();
                along(
                    &lines,
                    row.style.caption_at as f32,
                    (!whole).then_some(rect),
                )
                .map(|(a, d)| {
                    // Al lado de la curva, hacia arriba.
                    let n = vec2(d.y, -d.x);
                    let n = if n.y > 0.0 || n.y == 0.0 && n.x < 0.0 {
                        -n
                    } else {
                        n
                    };
                    let far = (n.x * half.x).abs() + (n.y * half.y).abs();
                    (a, a + n * (far + 7.0))
                })
            }
        };
        let Some((from, c)) = mid.filter(|m| rect.contains(m.0)) else {
            continue;
        };
        done.push(*i);
        // Siempre entero dentro de la vista.
        let room = rect.shrink2(half + vec2(6.0, 4.0));
        let box_at = |c: Pos2| Rect::from_center_size(c, 2.0 * half + vec2(8.0, 4.0));
        // Dos textos no se pisan: el segundo se aparta en vertical.
        let step = vec2(0.0, 2.0 * half.y + 6.0);
        let c = [0.0, -1.0, 1.0, -2.0, 2.0]
            .map(|k| c + step * k)
            .map(|c| if room.is_positive() { room.clamp(c) } else { c })
            .into_iter()
            .find(|c| !taken.iter().any(|b| b.intersects(box_at(*c))))
            .unwrap_or(c);
        taken.push(box_at(c));
        if matches!(spot, Spot::Lead(_)) {
            p.line_segment([from, c], Stroke::new(1.0, t.text2));
            p.circle_filled(from, 2.5, t.text2);
        }
        p.rect_filled(box_at(c), 3, t.canvas.gamma_multiply(0.72));
        let base = pos2(c.x - half.x, c.y - half.y + l.ascent);
        formula::widget::paint(
            p,
            &l,
            base,
            if matches!(spot, Spot::Lead(_)) {
                t.text
            } else {
                color
            },
        );
    }
}

/// Coloca los textos de una vista del espacio.
pub fn screen_of(eye: &Eye, rect: Rect, k: f64) -> impl Fn(P3) -> Option<Pos2> + '_ {
    move |q| {
        eye.project(q)
            .map(|q| rect.min + vec2((q[0] / k) as f32, (q[1] / k) as f32))
    }
}
