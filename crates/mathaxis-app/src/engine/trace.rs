//! Punto de los objetos que hay bajo el cursor, en el plano y en el espacio.

use super::*;
use mathaxis_geometry::pick::{self, Ray};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub row: usize,
    pub at: [f64; 3],
}

impl Engine {
    /// Punto de una curva cercano al cursor, dentro de `reach` puntos.
    pub fn trace_plane(
        &mut self,
        doc: &Document,
        m: &Map,
        w: &Window,
        cursor: egui::Pos2,
        reach: f32,
    ) -> Option<Hit> {
        let mut best: Option<(f32, Hit)> = None;
        for (row, list) in self.plane(doc, w) {
            for p in list.iter() {
                if matches!(p.tone, Tone::Muted) {
                    continue;
                }
                let near = match &p.prim {
                    Prim::Point(a) => Some((m.to_screen([a[0], a[1]]).distance(cursor) - 4.0, *a)),
                    Prim::Line(l) => nearest(l, cursor, &|a| m.to_screen([a[0], a[1]])),
                    _ => None,
                };
                let Some((d, at)) = near else { continue };
                if d <= reach && best.is_none_or(|b| d < b.0) {
                    best = Some((d, Hit { row, at }));
                }
            }
        }
        let mut h = best?.1;
        // El valor exacto en lugar del interpolado entre dos muestras.
        let x = m.to_world(cursor);
        let v = self.values.clone();
        let at = |e: &Expr, name: &str, t: f64| {
            let y = eval_const(e, &|n| {
                if n == name {
                    Some(t)
                } else {
                    v.get(n).copied()
                }
            });
            y.ok().filter(|y| y.is_finite())
        };
        let near = |p: [f64; 2]| m.to_screen(p).distance(cursor) < reach * 2.0;
        match curve_of(&self.model.rows[h.row].kind) {
            Some(Curve::Y(e)) => {
                if let Some(y) = at(&e, "x", x[0]).filter(|y| near([x[0], *y])) {
                    h.at = [x[0], y, 0.0];
                } else if let Some(y) = at(&e, "x", h.at[0]) {
                    h.at[1] = y;
                }
            }
            Some(Curve::X(e)) => {
                if let Some(y) = at(&e, "y", x[1]).filter(|y| near([*y, x[1]])) {
                    h.at = [y, x[1], 0.0];
                }
            }
            _ => {}
        }
        Some(h)
    }

    /// Punto visible bajo el píxel `px` de la vista en el espacio.
    pub fn trace_space(
        &mut self,
        doc: &Document,
        eye: &Eye,
        px: [f64; 2],
        reach: f64,
    ) -> Option<Hit> {
        let ray = eye.ray(px);
        let b = doc.view.bounds;
        let axes = b.axes();
        let span = ray.clip(&axes)?;
        let clips = doc.view.clip_planes.clone();
        let keep = |p: &[f64; 3]| {
            let inside = (0..3).all(|k| {
                let e = 1e-6 * (axes[k][1] - axes[k][0]);
                p[k] >= axes[k][0] - e && p[k] <= axes[k][1] + e
            });
            inside
                && clips
                    .iter()
                    .filter(|c| c.enabled)
                    .all(|c| (0..3).map(|k| c.normal[k] * p[k]).sum::<f64>() <= c.offset + 1e-9)
        };
        let mut best: Option<(f64, Hit)> = None;
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) {
                continue;
            }
            let id = doc.expressions[i].id.clone();
            let Some(kind) = Self::solid_kind(&self.model.rows[i].kind) else {
                continue;
            };
            if let Some(t) = self.hit(&kind, i, &id, &b, &ray, span, &keep) {
                if best.is_none_or(|b| t < b.0) {
                    let mut at = ray.at(t);
                    if let Kind::Surface(s) = &kind {
                        if s.form == SurfaceForm::Z {
                            if let Some([z, ..]) = gradient_at(s, &self.values, [at[0], at[1]]) {
                                at[2] = z;
                            }
                        }
                    }
                    best = Some((t, Hit { row: i, at }));
                }
            }
        }
        // Curvas y puntos: se elige el más cercano en la pantalla.
        let depth = |p: &[f64; 3]| {
            let d2: f64 = ray.dir.iter().map(|x| x * x).sum();
            (0..3)
                .map(|k| (p[k] - ray.from[k]) * ray.dir[k])
                .sum::<f64>()
                / d2
        };
        let screen = |a: &[f64; 3]| {
            eye.project(*a).map_or(egui::pos2(-1e6, -1e6), |q| {
                egui::pos2(q[0] as f32, q[1] as f32)
            })
        };
        let cursor = egui::pos2(px[0] as f32, px[1] as f32);
        let mut line: Option<(f32, Hit)> = None;
        let mut scan = |row: usize, list: &[Piece]| {
            for p in list {
                let near = match &p.prim {
                    Prim::Point(a) => Some((screen(a).distance(cursor) - 4.0, *a)),
                    Prim::Line(l) => nearest(l, cursor, &screen),
                    _ => None,
                };
                let Some((d, at)) = near else { continue };
                let hidden = best.is_some_and(|b| depth(&at) > b.0 + 0.02 * (span.1 - span.0));
                if f64::from(d) <= reach && !hidden && keep(&at) && line.is_none_or(|l| d < l.0) {
                    line = Some((d, Hit { row, at }));
                }
            }
        };
        for i in 0..doc.expressions.len() {
            let id = format!("{}|3", doc.expressions[i].id);
            if let Some(Ok(l)) = self.flats.peek(&id).map(|a| &**a) {
                if matches!(
                    curve_of(&self.model.rows[i].kind),
                    Some(Curve::Param { .. })
                ) || matches!(self.model.rows[i].kind, Kind::Point(_))
                {
                    scan(i, l);
                }
            }
        }
        for i in self.leaders(doc) {
            if let Some(l) = self.system_space(doc, i) {
                scan(i, &l);
            }
        }
        line.map(|l| l.1).or(best.map(|b| b.1))
    }

    /// Distancia sobre el rayo a la superficie de la fila `i`.
    fn hit(
        &mut self,
        kind: &Kind,
        i: usize,
        id: &str,
        b: &mathaxis_core::document::Bounds,
        ray: &Ray,
        span: (f64, f64),
        keep: &dyn Fn(&[f64; 3]) -> bool,
    ) -> Option<f64> {
        let v = self.values.clone();
        match kind {
            Kind::Implicit { f, only, .. } => {
                let f = mathaxis_render::scene::restricted(f, only);
                let p = mathaxis_core::Program::one(&f, &["x", "y", "z"]).ok()?;
                let r = pick::implicit(&p.bind(&value(&v)), ray, span, keep);
                r
            }
            _ => {
                let k = key(|k| {
                    k.add(self.row_key(i)).debug(b);
                });
                let (kind, b) = (kind.clone(), *b);
                let m = self.traces.get(id, k, &mut self.patience, move |ctl| {
                    mesh_of(&kind, &b, &v, 96, false, ctl).ok()
                })?;
                pick::mesh(m.as_ref().as_ref()?, ray, span, keep)
            }
        }
    }
}

/// Curva que dibuja una fila, propia o de su orden de cálculo.
fn curve_of(k: &Kind) -> Option<Curve> {
    match k {
        Kind::Curve(c) => Some(c.clone()),
        Kind::Calc(c) => match calc_view(c)? {
            Kind::Curve(c) => Some(c),
            _ => None,
        },
        _ => None,
    }
}

/// Punto de una línea quebrada más cercano al cursor en la pantalla.
fn nearest(
    l: &[[f64; 3]],
    c: egui::Pos2,
    screen: &dyn Fn(&[f64; 3]) -> egui::Pos2,
) -> Option<(f32, [f64; 3])> {
    let mut best: Option<(f32, [f64; 3])> = None;
    let mut prev = screen(l.first()?);
    for w in l.windows(2) {
        let q = screen(&w[1]);
        let d = q - prev;
        let len = d.length_sq();
        let u = if len > 0.0 {
            ((c - prev).dot(d) / len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let e = (prev + d * u).distance(c);
        if best.is_none_or(|b| e < b.0) {
            let u = f64::from(u);
            best = Some((
                e,
                std::array::from_fn(|k| w[0][k] + (w[1][k] - w[0][k]) * u),
            ));
        }
        prev = q;
    }
    best
}
