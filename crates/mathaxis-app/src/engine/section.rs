//! Sección: lo que corta un plano del espacio, dibujado en sus propias
//! coordenadas y sobre el propio plano.

use super::*;
use crate::space;
use mathaxis_core::{
    document::{Plane2, Section},
    expr::Cond,
    geo::Geo,
    num::fmt_sig,
};
use mathaxis_geometry::{
    curve,
    mesh::{cross, dot, unit},
    sheet::Sheet,
    surface::SurfaceProgram,
};
use mathaxis_numeric::Control;

type P3 = [f64; 3];

/// Plano de una sección con los dos ejes en los que se mide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    /// Normal unitaria.
    pub n: P3,
    pub d: f64,
    axes: [P3; 2],
    /// Eje al que es perpendicular, si lo es a alguno.
    along: Option<usize>,
    /// Normal y posición tal como están escritas.
    own: (P3, f64),
}

impl Slice {
    pub fn of(s: &Section) -> Slice {
        let size = dot(s.normal, s.normal).sqrt();
        // El lado que se oculta no cambia cómo se ve el corte.
        let lead = s.normal.iter().copied().find(|x| x.abs() > 1e-12 * size);
        let k = size * lead.unwrap_or(1.0).signum();
        let n = s.normal.map(|x| x / k);
        let along = (0..3).find(|a| (0..3).all(|j| j == *a || n[j].abs() < 1e-12));
        let one = |k: usize| std::array::from_fn(|j| f64::from(u8::from(j == k)));
        let (n, axes) = match along {
            Some(k) => (one(k), [[1, 2], [0, 2], [0, 1]][k].map(one)),
            None => {
                let u = unit(cross([0.0, 0.0, 1.0], n));
                (n, [u, cross(n, u)])
            }
        };
        Slice {
            n,
            d: s.offset / k,
            axes,
            along,
            own: (s.normal, s.offset),
        }
    }

    /// Punto del espacio de unas coordenadas del plano.
    pub fn lift(&self, q: [f64; 2]) -> P3 {
        let [a, b] = self.axes;
        std::array::from_fn(|k| self.d * self.n[k] + q[0] * a[k] + q[1] * b[k])
    }

    pub fn flat(&self, p: P3) -> [f64; 2] {
        self.axes.map(|a| dot(a, p))
    }

    /// Distancia con signo.
    pub fn side(&self, p: P3) -> f64 {
        dot(self.n, p) - self.d
    }

    /// Punto del plano más próximo.
    pub fn foot(&self, p: P3) -> P3 {
        let s = self.side(p);
        std::array::from_fn(|k| p[k] - s * self.n[k])
    }

    pub fn names(&self) -> [&'static str; 2] {
        match self.along {
            Some(0) => ["𝑦", "𝑧"],
            Some(1) => ["𝑥", "𝑧"],
            Some(_) => ["𝑥", "𝑦"],
            None => ["𝑢", "𝑣"],
        }
    }

    /// `𝑥 = 1.2` o `𝑥 + 2𝑦 = 3`.
    pub fn equation(&self) -> String {
        let names = ["𝑥", "𝑦", "𝑧"];
        if let Some(k) = self.along {
            return format!("{} = {}", names[k], fmt_sig(self.d, 5));
        }
        let mut out = String::new();
        for (x, name) in self.own.0.iter().zip(names) {
            if x.abs() < 1e-12 {
                continue;
            }
            match (out.is_empty(), *x < 0.0) {
                (true, true) => out.push('−'),
                (true, false) => {}
                (_, true) => out += " − ",
                (_, false) => out += " + ",
            }
            if x.abs() != 1.0 {
                out += &fmt_sig(x.abs(), 3);
            }
            out += name;
        }
        format!("{out} = {}", fmt_sig(self.own.1, 5))
    }

    /// Coordenada `k` del espacio en función de las del plano, `x` e `y`.
    fn coordinate(&self, k: usize) -> Expr {
        if let Some(a) = self.along {
            if a == k {
                return Expr::real(self.d);
            }
            let first = self.axes[0][k] != 0.0;
            return Expr::var(if first { "x" } else { "y" });
        }
        let [u, v] = self.axes;
        Expr::Add(vec![
            Expr::real(self.d * self.n[k]),
            Expr::Mul(vec![Expr::real(u[k]), Expr::var("x")]),
            Expr::Mul(vec![Expr::real(v[k]), Expr::var("y")]),
        ])
    }

    fn put(&self, e: &Expr) -> Expr {
        let c = [0, 1, 2].map(|k| self.coordinate(k));
        e.subst(&|v| {
            let k = ["x", "y", "z"].iter().position(|n| *n == v)?;
            Some(c[k].clone())
        })
    }

    /// Zona del plano que cubre otra del espacio.
    fn cover(&self, r: &Range3) -> [[f64; 2]; 2] {
        self.axes.map(|a| {
            let (mut lo, mut hi) = (0.0, 0.0);
            for k in 0..3 {
                let (p, q) = (a[k] * r[k][0], a[k] * r[k][1]);
                lo += p.min(q);
                hi += p.max(q);
            }
            [lo, hi]
        })
    }

    /// Zona del espacio que ocupa otra del plano.
    fn room(&self, r: &[[f64; 2]; 3]) -> Range3 {
        let mut out = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
        for i in 0..4 {
            let p = self.lift([r[0][i % 2], r[1][i / 2]]);
            for k in 0..3 {
                out[k] = [out[k][0].min(p[k]), out[k][1].max(p[k])];
            }
        }
        // El plano no tiene grosor, y buscar necesita algo de sitio.
        let size = out.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
        out.map(|[a, b]| [a - 0.02 * size, b + 0.02 * size])
    }

    fn line(&self, l: &[P3]) -> Vec<P3> {
        l.iter()
            .map(|p| {
                let [x, y] = self.flat(*p);
                [x, y, 0.0]
            })
            .collect()
    }
}

/// Corte de una superficie, en las coordenadas del plano.
fn surface(
    kind: &Kind,
    style: &Style,
    v: &Values,
    s: &Slice,
    w: &Window,
    ctl: &Control,
) -> Res<Vec<Piece>> {
    let implicit = |f: Expr, only: &[Cond]| {
        let only = only
            .iter()
            .map(|c| Cond {
                lhs: s.put(&c.lhs),
                op: c.op,
                rhs: s.put(&c.rhs),
            })
            .collect();
        let k = Kind::Implicit {
            dim: 2,
            f: s.put(&f),
            only,
        };
        pieces::build(&k, &Style::default(), v, w, ctl)
    };
    let lines: Vec<Vec<P3>> = match kind {
        Kind::Implicit { f, only, .. } => lifted(s, implicit(f.clone(), only)?),
        Kind::Surface(z) if z.form == SurfaceForm::Z => {
            lifted(s, implicit(z.value.clone().sub(Expr::var("z")), &[])?)
        }
        Kind::Surface(z) => {
            let p = SurfaceProgram::new(z)?;
            let zone = s.room(&w.range);
            let size = zone.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
            let mut parts = Vec::new();
            Sheet::new(&p, &zone, &style.domain, &value(v))?.cut(
                &mut |p| s.side(p),
                &|_| 1.0,
                size,
                &mut parts,
            );
            figure::chain(parts, 1e-7 * size)
        }
        Kind::Geo(g) => {
            let g = figure::figure(g, &value(v))?;
            let plane = Geo::Plane {
                p: s.n.map(|x| s.d * x).to_vec(),
                n: s.n.to_vec(),
            };
            figure::meet(&g, &plane, &value(v), &s.room(&w.range))?.curves
        }
        _ => Vec::new(),
    };
    let own = style.limits();
    let lines = if style.is_limited() {
        curve::clip_box(lines, &own)
    } else {
        lines
    };
    Ok(lines
        .iter()
        .map(|l| Piece::new(Prim::Line(s.line(l))))
        .collect())
}

fn lifted(s: &Slice, list: Vec<Piece>) -> Vec<Vec<P3>> {
    list.into_iter()
        .filter_map(|p| match p.prim {
            Prim::Line(l) => Some(l.iter().map(|p| s.lift([p[0], p[1]])).collect()),
            _ => None,
        })
        .collect()
}

/// Corte de unas líneas, áreas y puntos ya dibujados: lo que está en el plano se
/// queda, y lo que lo atraviesa deja un punto o un tramo.
fn crossed(list: &[Piece], s: &Slice, size: f64) -> Vec<Piece> {
    let tol = 1e-9 * size;
    let on = |p: &P3| s.side(*p).abs() <= tol;
    let mid = |a: P3, b: P3| -> Option<P3> {
        let (x, y) = (s.side(a), s.side(b));
        if (x > 0.0) == (y > 0.0) {
            return None;
        }
        let t = x / (x - y);
        let p: P3 = std::array::from_fn(|k| a[k] + t * (b[k] - a[k]));
        p.iter().all(|x| x.is_finite()).then_some(p)
    };
    let put = |p: P3| {
        let [x, y] = s.flat(p);
        [x, y, 0.0]
    };
    let mut out = Vec::new();
    for k in list {
        let mut add = |prim| {
            out.push(Piece {
                prim,
                ..Piece::new(Prim::Point([0.0; 3])).tone(k.tone)
            })
        };
        match &k.prim {
            Prim::Line(l) if l.iter().all(on) => add(Prim::Line(s.line(l))),
            Prim::Line(l) => l
                .windows(2)
                .filter_map(|w| mid(w[0], w[1]))
                .take(400)
                .for_each(|p| add(Prim::Point(put(p)))),
            Prim::Fill(v, t) if v.iter().all(on) => add(Prim::Fill(s.line(v), t.clone())),
            Prim::Fill(v, t) => {
                let mut parts = Vec::new();
                for t in t {
                    let q = t.map(|i| v[i as usize]);
                    let ends: Vec<P3> = (0..3).filter_map(|i| mid(q[i], q[(i + 1) % 3])).collect();
                    if let [a, b] = ends[..] {
                        parts.push([a, b]);
                    }
                }
                for l in figure::chain(parts, 1e-7 * size) {
                    add(Prim::Line(s.line(&l)));
                }
            }
            Prim::Point(p) if on(p) => add(Prim::Point(put(*p))),
            Prim::Name(p, t) if on(p) => add(Prim::Name(put(*p), t.clone())),
            _ => {}
        }
    }
    out
}

/// Corte de una fila: la fila y sus piezas.
type Cut = (usize, Arc<Res<Vec<Piece>>>);

impl Engine {
    /// Corte con todo lo que se ve. `w` es la zona del plano que hace falta; sin
    /// ella, la que se ve en el espacio.
    pub fn slice(&mut self, doc: &Document, s: &Slice, w: Option<&Window>) -> Vec<Cut> {
        // El tamaño de la imagen no cambia lo que se corta.
        let eye = eye_of(&doc.view, [900.0, 700.0]);
        let mut out = Vec::new();
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) {
                continue;
            }
            let zone = self.zone(doc, i, &eye, 8);
            if Self::solid_kind(&self.model.rows[i].kind).is_some() {
                self.each_member(i, &mut |e| {
                    let w = match w {
                        Some(w) => *w,
                        None => {
                            let r = e.zone(doc, i, &eye, 8).range;
                            let [x, y] = s.cover(&r);
                            let px = (x[1] - x[0]).max(y[1] - y[0]) / 900.0;
                            Window {
                                range: [x, y, [0.0; 2]],
                                px: [px; 3],
                                solid: false,
                                open: true,
                                heights: [0.0; 2],
                            }
                        }
                    };
                    out.extend(e.slice_surface(doc, i, s, &w).map(|p| (i, p)));
                });
            }
            // Curvas, puntos y polígonos dejan su huella a partir de su dibujo.
            let near = self.window(doc, i, &eye, &zone);
            let Some(p) = self.pieces_as(doc, i, &near, "|s") else {
                continue;
            };
            let Ok(list) = &*p else { continue };
            // La red de aristas de un cuerpo solo acompaña a su superficie.
            if Self::solid_kind(&self.model.rows[i].kind).is_some() || list.is_empty() {
                continue;
            }
            let size = zone.range.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
            let list = crossed(list, s, size);
            if !list.is_empty() {
                out.push((i, Arc::new(Ok(list))));
            }
        }
        out
    }

    fn slice_surface(
        &mut self,
        doc: &Document,
        i: usize,
        s: &Slice,
        w: &Window,
    ) -> Option<Arc<Res<Vec<Piece>>>> {
        let row = &doc.expressions[i];
        let k = key(|k| {
            k.add(self.row_key(i)).debug(&(s, w, &row.style.domain));
        });
        let id = format!("{}{}", self.slot(row), if w.open { "|c3" } else { "|c2" });
        let kind = Self::solid_kind(&self.model.rows[i].kind)?;
        let (style, v, s, w) = (row.style.clone(), self.values_of(doc, i), *s, *w);
        self.flats.get(&id, k, &mut self.patience, move |ctl| {
            surface(&kind, &style, &v, &s, &w, ctl)
        })
    }

    /// El corte sobre el propio plano, en el espacio.
    pub(super) fn slice_space(&mut self, doc: &Document, eye: &Eye, t: &Tokens) -> Vec<Shape> {
        let Some(section) = doc.view.section else {
            return Vec::new();
        };
        let s = Slice::of(&section);
        let here = Place::of(eye);
        let mut out = vec![Shape::Lines(Arc::new(space::clip_outline(
            eye,
            section.normal,
            section.offset,
            t.accent,
        )))];
        let bounds = (doc.view.space == SpaceMode::Box).then(|| doc.view.bounds.axes());
        // Hacia el lado que se ve, para que el corte no se tape a sí mismo.
        let e = 2e-3 * eye.unit.iter().copied().fold(f64::INFINITY, f64::min);
        let size = dot(section.normal, section.normal).sqrt();
        let near = |p: P3| -> P3 {
            std::array::from_fn(|k| {
                let back = if section.cut {
                    e * section.normal[k] / size
                } else {
                    0.0
                };
                p[k] - back
            })
        };
        for (i, list) in self.slice(doc, &s, None) {
            let Ok(list) = &*list else { continue };
            let mut l: Vec<Piece> = Vec::new();
            for p in list {
                let up = |q: &P3| near(s.lift([q[0], q[1]]));
                match &p.prim {
                    Prim::Line(q) => {
                        let q = vec![q.iter().map(up).collect()];
                        let q = match &bounds {
                            Some(b) => curve::clip_box(q, b),
                            None => q,
                        };
                        l.extend(q.into_iter().map(|q| Piece::new(Prim::Line(q))));
                    }
                    Prim::Point(q) => l.push(Piece::new(Prim::Point(up(q)))),
                    _ => {}
                }
            }
            let style = Style {
                width: doc.expressions[i].style.width.max(1.5) * 1.2,
                ..Default::default()
            };
            let l: Vec<&Piece> = l.iter().collect();
            let to = |p| here.local(p);
            out.extend(space::shapes(&l, t.accent, &style, t.is_dark(), &to).0);
        }
        out
    }

    /// Encuadre del plano que muestra todo el corte.
    pub(super) fn fit_slice(&mut self, doc: &Document, size: [f64; 2]) -> Option<Plane2> {
        let s = Slice::of(&doc.view.section?);
        let list = self.slice(doc, &s, None);
        // Lo infinito solo cuenta si no hay nada más.
        let whole: Vec<bool> = list.iter().map(|c| self.is_bounded(doc, c.0)).collect();
        let some = whole.iter().any(|w| *w);
        let mut b = [None; 3];
        for ((_, list), whole) in list.iter().zip(whole) {
            if whole || !some {
                for p in list.as_ref().as_ref().ok()? {
                    extent::grow(&mut b, p);
                }
            }
        }
        let (x, y) = (extent::pad(b[0]?, 0.12, 2.0), extent::pad(b[1]?, 0.12, 2.0));
        Some(Plane2 {
            center: [(x[0] + x[1]) / 2.0, (y[0] + y[1]) / 2.0],
            width: (x[1] - x[0]).max((y[1] - y[0]) * size[0] / size[1]),
            stretch: 1.0,
        })
    }
}
