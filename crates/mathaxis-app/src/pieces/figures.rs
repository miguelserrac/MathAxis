//! Dibujo de las figuras geométricas y de sus medidas.

use super::*;
use mathaxis_core::{
    expr::Func,
    geo::{Geo, Span, What},
    num::fmt_sig,
};
use mathaxis_geometry::{
    figure::{self, p3, Figure},
    mesh::{cross, dot, sub, unit},
};

/// Radio del arco que marca un ángulo, en píxeles.
const ARC: f64 = 34.0;

pub(super) fn draw(g: &Geo, v: &Values, w: &Window) -> Res {
    if g.dim() == 3 && !w.solid {
        return Ok(Vec::new());
    }
    let f = figure::figure(g, &value(v))?;
    let mut out = Vec::new();
    add(&f, v, w, &mut out)?;
    Ok(out)
}

fn finite(p: &P3) -> bool {
    p.iter().all(|x| x.is_finite())
}

fn add(g: &Figure, v: &Values, w: &Window, out: &mut Vec<Piece>) -> Result<(), Msg> {
    match g {
        Geo::Point(p) => {
            let p = p3(p);
            if finite(&p) {
                out.push(Piece::new(Prim::Point(p)));
            }
        }
        Geo::Circle { c, r, n } => {
            if finite(&p3(c)) && r.is_finite() && *r != 0.0 {
                out.extend(circle(c, *r, n, v, w)?);
            }
        }
        Geo::Polygon(q) => {
            let q: Vec<P3> = q.iter().map(|p| p3(p)).collect();
            if q.iter().all(finite) {
                let t = figure::triangulate(&q);
                out.push(Piece::new(Prim::Fill(q, t)).alpha(0.18));
            }
            out.extend(lines(figure::outline(g, &w.range)));
        }
        Geo::Many(l) => {
            for g in l {
                add(g, v, w, out)?;
            }
        }
        Geo::Meet(a, b) => {
            let m = figure::meet(a, b, &value(v), &w.range)?;
            out.extend(lines(m.curves));
            out.extend(m.points.into_iter().map(|p| Piece::new(Prim::Point(p))));
        }
        Geo::Measure { what, value, of } => measure(*what, *value, of, w, out),
        // Las aristas ayudan a leer un cuerpo sin taparlo.
        Geo::Cylinder { .. } | Geo::Cone { .. } | Geo::Solid { .. } => out.extend(
            lines(figure::outline(g, &w.range))
                .into_iter()
                .map(|p| p.width(0.6)),
        ),
        g => out.extend(lines(figure::outline(g, &w.range))),
    }
    Ok(())
}

/// Circunferencia con el detalle que pide la pantalla.
fn circle(c: &[f64], r: f64, n: &[f64], v: &Values, w: &Window) -> Res {
    let axes = if n.is_empty() {
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    } else {
        figure::frame(unit(p3(n)))
    };
    let t = Expr::var("𝑡");
    let pos = (0..c.len())
        .map(|k| {
            let turn = |f, a: f64| Expr::Mul(vec![Expr::real(r * a), Expr::func(f, t.clone())]);
            Expr::Add(vec![
                Expr::real(c[k]),
                turn(Func::Cos, axes[0][k]),
                turn(Func::Sin, axes[1][k]),
            ])
        })
        .collect();
    let c = Curve::Param {
        var: mathaxis_core::expr::sym("𝑡"),
        pos,
        lo: Expr::int(0),
        hi: Expr::real(TAU),
    };
    Ok(lines(curve_lines(&c, &Style::default(), v, w)?))
}

/// Guía de una medida y su valor junto a lo que mide.
fn measure(what: What, value: f64, of: &[Figure], w: &Window, out: &mut Vec<Piece>) {
    if !value.is_finite() {
        return;
    }
    let guide = |l| Piece::new(Prim::Line(l)).width(0.7).dash(Dash::Dashed);
    let text = if what == What::Angle {
        format!("{}°", fmt_sig(value.to_degrees(), 5))
    } else {
        fmt_sig(value, 5)
    };
    let mid = |a: P3, b: P3| -> P3 { std::array::from_fn(|k| 0.5 * (a[k] + b[k])) };
    let at = match (what, of) {
        (What::Distance, [a, b]) => {
            let Some([p, q]) = nearest(a, b) else { return };
            if p != q {
                out.push(guide(vec![p, q]));
            }
            mid(p, q)
        }
        (What::Angle, [Geo::Point(a), Geo::Point(o), Geo::Point(b)]) => {
            let (a, o, b) = (p3(a), p3(o), p3(b));
            angle(o, sub(a, o), sub(b, o), value, w, out)
        }
        (What::Angle, [a, b]) => {
            let Some((o, u, t)) = corner(a, b, value) else {
                return;
            };
            angle(o, u, t, value, w, out)
        }
        (_, [g]) => match middle(g) {
            Some(p) => p,
            None => return,
        },
        _ => return,
    };
    if finite(&at) {
        out.push(Piece::new(Prim::Label(at, text)));
    }
}

/// Arco entre dos direcciones; devuelve el sitio de su etiqueta.
fn angle(o: P3, u: P3, t: P3, value: f64, w: &Window, out: &mut Vec<Piece>) -> P3 {
    let len = |a: P3| dot(a, a).sqrt();
    let short = 0.45 * len(u).min(len(t));
    let px = w.px[0].max(w.px[1]);
    let r = (ARC * px).min(short);
    let e = unit(u);
    // Perpendicular a `u` en el plano del ángulo.
    let n = cross(u, t);
    let f = if len(n) > 1e-12 * len(u) * len(t) {
        unit(cross(n, u))
    } else {
        figure::frame(e)[0]
    };
    let at = |a: f64, r: f64| -> P3 {
        std::array::from_fn(|k| o[k] + r * (a.cos() * e[k] + a.sin() * f[k]))
    };
    let arc = (0..=48)
        .map(|i| at(value * f64::from(i) / 48.0, r))
        .collect();
    out.push(Piece::new(Prim::Line(arc)).width(0.8).dash(Dash::Solid));
    at(0.5 * value, r + 18.0 * px)
}

/// Vértice y direcciones del ángulo entre dos rectas o planos.
fn corner(a: &Figure, b: &Figure, value: f64) -> Option<(P3, P3, P3)> {
    let (Geo::Line { p, d, .. }, Geo::Line { p: q, d: e, .. }) = (a, b) else {
        return None;
    };
    let (p, u, q, t) = (p3(p), p3(d), p3(q), p3(e));
    let n = cross(u, t);
    let nn = dot(n, n);
    if nn == 0.0 {
        return None;
    }
    let k = dot(cross(sub(q, p), t), n) / nn;
    let o: P3 = std::array::from_fn(|i| p[i] + k * u[i]);
    // Rectas que se cruzan sin tocarse: no hay vértice que dibujar.
    let gap = dot(sub(q, p), n).abs() / nn.sqrt();
    if gap > 1e-9 * (1.0 + dot(o, o).sqrt()) {
        return None;
    }
    // El ángulo entre rectas es el agudo.
    let obtuse = dot(u, t) < 0.0 && value < std::f64::consts::FRAC_PI_2;
    Some((o, u, if obtuse { t.map(|x| -x) } else { t }))
}

/// Extremos del segmento que mide una distancia.
fn nearest(a: &Figure, b: &Figure) -> Option<[P3; 2]> {
    match (a, b) {
        (Geo::Point(a), Geo::Point(b)) => Some([p3(a), p3(b)]),
        (Geo::Point(q), g) => Some([p3(q), foot(g, p3(q))?]),
        (g, Geo::Point(q)) => Some([foot(g, p3(q))?, p3(q)]),
        (Geo::Line { p, d, .. }, Geo::Line { p: q, d: e, .. }) => {
            let (p, u, q, t) = (p3(p), p3(d), p3(q), p3(e));
            let n = cross(u, t);
            let nn = dot(n, n);
            if nn <= 1e-18 * dot(u, u) * dot(t, t) {
                return Some([p, foot(b, p)?]);
            }
            let w = sub(q, p);
            let (i, j) = (dot(cross(w, t), n) / nn, dot(cross(w, u), n) / nn);
            Some([
                std::array::from_fn(|k| p[k] + i * u[k]),
                std::array::from_fn(|k| q[k] + j * t[k]),
            ])
        }
        (Geo::Line { p, .. } | Geo::Plane { p, .. }, g) => Some([p3(p), foot(g, p3(p))?]),
        (g, Geo::Line { p, .. } | Geo::Plane { p, .. }) => Some([foot(g, p3(p))?, p3(p)]),
        _ => None,
    }
}

/// Punto de una figura más próximo a `q`.
fn foot(g: &Figure, q: P3) -> Option<P3> {
    let away = |c: P3, r: f64, d: P3| -> P3 {
        let d = if d == [0.0; 3] {
            [1.0, 0.0, 0.0]
        } else {
            unit(d)
        };
        std::array::from_fn(|k| c[k] + r * d[k])
    };
    match g {
        Geo::Line { p, d, span } => {
            let (p, d) = (p3(p), p3(d));
            let t = dot(sub(q, p), d) / dot(d, d);
            let t = match span {
                Span::Line => t,
                Span::Ray => t.max(0.0),
                Span::Segment => t.clamp(0.0, 1.0),
            };
            Some(std::array::from_fn(|k| p[k] + t * d[k]))
        }
        Geo::Plane { p, n } => {
            let (p, n) = (p3(p), unit(p3(n)));
            let t = dot(sub(q, p), n);
            Some(std::array::from_fn(|k| q[k] - t * n[k]))
        }
        Geo::Circle { c, r, n } => {
            let c = p3(c);
            let mut d = sub(q, c);
            if !n.is_empty() {
                let n = unit(p3(n));
                let t = dot(d, n);
                d = std::array::from_fn(|k| d[k] - t * n[k]);
            }
            Some(away(c, r.abs(), d))
        }
        Geo::Sphere { c, r } => Some(away(p3(c), r.abs(), sub(q, p3(c)))),
        Geo::Point(p) => Some(p3(p)),
        _ => None,
    }
}

/// Sitio de la etiqueta de una longitud, un área o un volumen.
fn middle(g: &Figure) -> Option<P3> {
    let mean = |v: &[Vec<f64>]| -> P3 {
        let n = v.len().max(1) as f64;
        std::array::from_fn(|k| v.iter().map(|p| p3(p)[k]).sum::<f64>() / n)
    };
    match g {
        Geo::Line { p, d, .. } => {
            let (p, d) = (p3(p), p3(d));
            Some(std::array::from_fn(|k| p[k] + 0.5 * d[k]))
        }
        Geo::Circle { c, .. } | Geo::Sphere { c, .. } => Some(p3(c)),
        Geo::Polygon(v) | Geo::Solid { v, .. } => Some(mean(v)),
        Geo::Cylinder { a, b, .. } | Geo::Cone { a, b, .. } => Some(mean(&[a.clone(), b.clone()])),
        _ => None,
    }
}

/// Puntos por los que se define una figura sin fin, para encuadrarla.
pub fn anchors(g: &Geo, v: &Values) -> Vec<P3> {
    fn collect(g: &Figure, out: &mut Vec<P3>) {
        match g {
            Geo::Line { p, d, .. } => {
                let (p, d) = (p3(p), p3(d));
                let d = unit(d);
                out.extend([-1.0, 1.0].map(|s| std::array::from_fn(|k| p[k] + s * d[k])));
            }
            Geo::Many(l) => l.iter().for_each(|g| collect(g, out)),
            Geo::Point(p) => out.push(p3(p)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(f) = figure::figure(g, &value(v)) {
        collect(&f, &mut out);
    }
    out.retain(finite);
    out
}
