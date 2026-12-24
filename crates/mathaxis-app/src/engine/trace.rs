//! Punto de los objetos que hay bajo el cursor, en el plano y en el espacio.

use super::*;
use mathaxis_geometry::pick::{self, Ray};
use std::time::Instant;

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
        skip: &dyn Fn(usize) -> bool,
    ) -> Option<Hit> {
        let mut best: Option<(f32, Hit)> = None;
        for (row, list) in self.plane(doc, w) {
            if skip(row) {
                continue;
            }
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
        let v = self.values_of(doc, h.row);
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
        let pace = pace(eye, &ray);
        let keep = kept(doc, eye);
        let best = self.first_solid(doc, eye, &ray, f64::INFINITY, false);
        if best.is_none() && !eye.open && ray.clip(&doc.view.bounds.axes()).is_none() {
            return None;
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
                let hidden = best.is_some_and(|b| depth(&at) > b.0 + 0.04 * pace);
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
                ) || matches!(
                    self.model.rows[i].kind,
                    Kind::Point(_) | Kind::Geo(_) | Kind::Table(_) | Kind::Each(..)
                ) {
                    scan(i, l);
                }
            }
        }
        for i in self.leaders(doc) {
            if let Some((_, l)) = self.system_space(doc, i) {
                scan(i, &l);
            }
        }
        line.map(|l| l.1).or(best.map(|b| b.1))
    }

    /// Primera superficie que encuentra un rayo antes de `far`. Con `opaque` no
    /// cuentan las que dejan ver lo que hay detrás.
    fn first_solid(
        &mut self,
        doc: &Document,
        eye: &Eye,
        ray: &Ray,
        far: f64,
        opaque: bool,
    ) -> Option<(f64, Hit)> {
        // Con caja, todo se recorta con ella.
        let mut span = if eye.open {
            (0.0, f64::INFINITY)
        } else {
            ray.clip(&doc.view.bounds.axes())?
        };
        span.1 = span.1.min(far);
        let keep = kept(doc, eye);
        // Lo que ya se ha desvanecido no se toca.
        let edge = if opaque { 0.75 } else { 0.9 } * eye.zone();
        let near = |p: &[f64; 3]| {
            let q = eye.to_norm(*p);
            keep(p) && q.iter().map(|x| x * x).sum::<f64>().sqrt() < edge
        };
        let mut best: Option<(f64, Hit)> = None;
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) || (opaque && doc.expressions[i].style.fill != Fill::Solid) {
                continue;
            }
            let id = doc.expressions[i].id.clone();
            let Some(kind) = Self::solid_kind(&self.model.rows[i].kind) else {
                continue;
            };
            let zone = self.zone(doc, i, eye, 4);
            let own = doc.expressions[i].style.clone();
            let inside = |p: &[f64; 3]| {
                let l = own.limits();
                let ok = if zone.fade { near(p) } else { keep(p) };
                ok && (0..3).all(|k| p[k] >= l[k][0] && p[k] <= l[k][1])
            };
            let t = self.hit(
                doc,
                &kind,
                i,
                &id,
                &zone.range,
                &own.domain,
                ray,
                span,
                &inside,
            );
            let Some(t) = t.filter(|t| best.is_none_or(|b| *t < b.0)) else {
                continue;
            };
            let mut at = ray.at(t);
            if let Kind::Surface(s) = &kind {
                if s.form == SurfaceForm::Z {
                    let v = self.values_of(doc, i);
                    if let Some([z, ..]) = gradient_at(s, &v, [at[0], at[1]]) {
                        at[2] = z;
                    }
                }
            }
            best = Some((t, Hit { row: i, at }));
        }
        best
    }

    /// Quita las marcas de los ejes que tapa una superficie. En un visor se
    /// reparte entre fotogramas: devuelve si queda alguna por comprobar.
    pub fn uncover(&mut self, doc: &Document, eye: &Eye, tags: &mut Vec<Tag>) -> bool {
        let start = Instant::now();
        let id = |t: &Tag| t.at.map(f64::to_bits);
        let k = key(|k| {
            k.add(self.values_key)
                .debug(&(eye.center, eye.unit, eye.forward, eye.size, eye.from));
            for i in 0..self.model.rows.len() {
                k.add(self.row_key(i))
                    .num(f64::from(u8::from(self.drawable(doc, i))));
                k.debug(&doc.expressions[i].style.fill);
            }
        });
        let n = tags.iter().filter(|t| t.tick).count();
        let mut left = n;
        // Se empieza por las que llevan más tiempo sin mirarse.
        let mut order: Vec<usize> = (0..tags.len()).filter(|i| tags[*i].tick).collect();
        order.sort_by_key(|i| self.covered.get(&id(&tags[*i])).map_or(0, |c| c.1));
        for i in order {
            let q = id(&tags[i]);
            if self.covered.get(&q).is_some_and(|c| c.2 == k) {
                left -= 1;
                continue;
            }
            if !self.is_sync() && start.elapsed().as_secs_f64() > 0.002 {
                continue;
            }
            left -= 1;
            self.turn += 1;
            let hidden = eye.project(tags[i].at).is_some_and(|p| {
                let ray = eye.ray([p[0], p[1]]);
                let d2: f64 = ray.dir.iter().map(|x| x * x).sum();
                let t = (0..3)
                    .map(|k| (tags[i].at[k] - ray.from[k]) * ray.dir[k])
                    .sum::<f64>()
                    / d2;
                let far = t - 0.03 * pace(eye, &ray);
                far > 0.0 && self.first_solid(doc, eye, &ray, far, true).is_some()
            });
            self.covered.insert(q, (hidden, self.turn, k));
        }
        let now: Vec<bool> = tags
            .iter()
            .map(|t| !t.tick || !self.covered.get(&id(t)).is_some_and(|c| c.0))
            .collect();
        if self.covered.len() > 4 * n.max(64) {
            let used: std::collections::HashSet<_> = tags.iter().map(id).collect();
            self.covered.retain(|k, _| used.contains(k));
        }
        let mut it = now.into_iter();
        tags.retain(|_| it.next().unwrap_or(true));
        left > 0
    }

    /// Distancia sobre el rayo a la superficie de la fila `i`.
    #[allow(clippy::too_many_arguments)]
    fn hit(
        &mut self,
        doc: &Document,
        kind: &Kind,
        i: usize,
        id: &str,
        b: &Range3,
        own: &Own,
        ray: &Ray,
        span: (f64, f64),
        keep: &dyn Fn(&[f64; 3]) -> bool,
    ) -> Option<f64> {
        let v = self.values_of(doc, i);
        match kind {
            Kind::Implicit { f, only, .. } => {
                let f = mathaxis_render::scene::restricted(f, only);
                let p = mathaxis_core::Program::one(&f, &["x", "y", "z"]).ok()?;
                let (lo, hi) = ray.clip(b)?;
                let span = (lo.max(span.0), hi.min(span.1));
                let r = pick::implicit(&p.bind(&value(&v)), ray, span, keep);
                r
            }
            _ => {
                let k = key(|k| {
                    k.add(self.row_key(i)).debug(&(b, own));
                });
                let (kind, b, own) = (kind.clone(), *b, own.clone());
                let m = self.traces.get(id, k, &mut self.patience, move |ctl| {
                    mesh_of(&kind, &b, &own, &v, 96, false, ctl).ok()
                })?;
                pick::mesh(m.as_ref().as_ref()?, ray, span, keep)
            }
        }
    }
}

/// Parámetro del rayo que avanza una unidad normalizada.
fn pace(eye: &Eye, ray: &Ray) -> f64 {
    let (a, b) = (eye.to_norm(ray.at(0.0)), eye.to_norm(ray.at(1.0)));
    1.0 / (0..3).map(|k| (b[k] - a[k]).powi(2)).sum::<f64>().sqrt()
}

/// Si un punto queda dentro de la caja y de los planos de corte.
fn kept(doc: &Document, eye: &Eye) -> impl Fn(&[f64; 3]) -> bool {
    let frame = doc.view.bounds.axes();
    let clips = doc.view.clip_planes.clone();
    let open = eye.open;
    move |p| {
        let inside = open
            || (0..3).all(|k| {
                let e = 1e-6 * (frame[k][1] - frame[k][0]);
                p[k] >= frame[k][0] - e && p[k] <= frame[k][1] + e
            });
        inside
            && clips
                .iter()
                .filter(|c| c.enabled)
                .all(|c| (0..3).map(|k| c.normal[k] * p[k]).sum::<f64>() <= c.offset + 1e-9)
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
