//! Tablas, listas, ajustes, histogramas y distribuciones.

use super::*;
use mathaxis_core::{
    data::interpolate,
    expr::OpKind,
    model::{columnar, length, Series, Study, TableModel},
    strings::S,
};
use mathaxis_numeric::{
    answer::data::{bins, distribution, heights, knots},
    chart::Dist,
    fit,
};

/// Puntos que se dibujan como círculos; con más, una nube.
const DISCS: usize = 2000;
/// Curvas de una familia que se dibujan a la vez.
const FAMILY: usize = 200;

fn points(v: Vec<P3>) -> Vec<Piece> {
    let v: Vec<P3> = v
        .into_iter()
        .filter(|p| p.iter().all(|x| x.is_finite()))
        .collect();
    if v.len() > DISCS {
        return vec![Piece::new(Prim::Cloud(Arc::new(v))).whole()];
    }
    v.into_iter()
        .map(|p| Piece::new(Prim::Point(p)).whole())
        .collect()
}

/// Tramos seguidos sin huecos.
fn runs(v: &[P3]) -> Vec<Piece> {
    v.split(|p| p.iter().any(|x| !x.is_finite()))
        .filter(|l| l.len() > 1)
        .map(|l| Piece::new(Prim::Line(l.to_vec())).width(0.8).whole())
        .collect()
}

pub fn table(t: &TableModel, style: &Style, v: &Values, w: &Window) -> Res {
    let e: Vec<&Expr> = t.cols.iter().collect();
    let c = columnar(&e, &t.data, t.rows, &value(v))?;
    if t.dim == 3 {
        if !w.solid {
            return Ok(Vec::new());
        }
        let all: Vec<P3> = (0..t.rows).map(|r| [c[0][r], c[1][r], c[2][r]]).collect();
        let mut out = if style.join { runs(&all) } else { Vec::new() };
        out.extend(points(all));
        return Ok(out);
    }
    let mut out = Vec::new();
    for (k, y) in c.iter().enumerate().skip(1) {
        let all: Vec<P3> = c[0].iter().zip(y).map(|(x, y)| [*x, *y, 0.0]).collect();
        let mut l = if style.join { runs(&all) } else { Vec::new() };
        l.extend(points(all));
        // La segunda columna, del color de la fila; las demás, de la paleta.
        out.extend(l.into_iter().map(|p| {
            if k == 1 {
                p
            } else {
                p.tone(Tone::Palette(k - 1))
            }
        }));
    }
    Ok(out)
}

/// Superficies de una familia que se dibujan a la vez.
pub const SOLIDS: usize = 24;

/// Valores con los que se dibuja cada elemento de una familia; los de siempre si
/// la fila no lo es.
pub fn members(k: &Kind, v: &Values) -> Vec<Values> {
    let Kind::Each(_, data) = k else {
        return vec![v.clone()];
    };
    (0..length(data).min(FAMILY))
        .map(|r| {
            let mut own = (**v).clone();
            own.extend(data.iter().map(|s| (s.name.to_string(), s.values[r])));
            Arc::new(own)
        })
        .collect()
}

/// Un objeto por elemento de la lista.
pub fn each(
    k: &Kind,
    data: &[Series],
    style: &Style,
    v: &Values,
    w: &Window,
    ctl: &Control,
) -> Res {
    let n = length(data);
    if let Kind::Point(e) = k {
        if e.len() == 3 && !w.solid {
            return Ok(Vec::new());
        }
        let e: Vec<&Expr> = e.iter().collect();
        let c = columnar(&e, data, n, &value(v))?;
        let at = |r: usize| std::array::from_fn(|k| c.get(k).map_or(0.0, |c| c[r]));
        let all: Vec<P3> = (0..n).map(at).collect();
        let mut out = if style.join { runs(&all) } else { Vec::new() };
        out.extend(points(all));
        return Ok(out);
    }
    let most = if w.solid && crate::engine::exportable(k).is_some() {
        SOLIDS
    } else {
        FAMILY
    };
    if n > most {
        return Err(Msg::with(S::FamilyTooBig, [most.to_string()]));
    }
    let mut out = Vec::new();
    let mut own = (**v).clone();
    for r in 0..n {
        if ctl.is_cancelled() {
            break;
        }
        if data.iter().any(|s| s.values[r].is_nan()) {
            continue;
        }
        for s in data {
            own.insert(s.name.to_string(), s.values[r]);
        }
        out.extend(shape(k, style, &Arc::new(own.clone()), w, ctl)?);
    }
    Ok(out)
}

/// Valores con los del propio ajuste, que pueden no ser los de las demás filas.
pub fn fitted(s: &Study, v: &Values, ctl: &Control) -> Result<Values, Msg> {
    let r = fit::cached(s, &value(v), ctl);
    let f = r.as_ref().as_ref().map_err(Clone::clone)?;
    let mut own = (**v).clone();
    for (n, x) in f.names.iter().zip(&f.values) {
        own.insert(n.to_string(), *x);
    }
    Ok(Arc::new(own))
}

/// Datos de un ajuste: predictores, valor observado y valor del modelo.
pub fn observed(s: &Study, v: &Values) -> Result<Vec<Vec<f64>>, Msg> {
    let by: Vec<Expr> = s
        .data
        .iter()
        .filter(|d| s.f[1].has_var(&d.name))
        .map(|d| Expr::Var(d.name.clone()))
        .collect();
    let mut e: Vec<&Expr> = by.iter().collect();
    e.extend(&s.f);
    let n = length(&s.data);
    let mut c = columnar(&e, &s.data, n, &value(v))?;
    let only = c.pop().unwrap_or_default();
    Ok((0..n)
        .filter(|r| only[*r] == 1.0 && c.iter().all(|c| c[*r].is_finite()))
        .map(|r| c.iter().map(|c| c[r]).collect())
        .collect())
}

fn regression(s: &Study, style: &Style, v: &Values, w: &Window, ctl: &Control) -> Res {
    if s.show.is_empty() {
        return Ok(Vec::new());
    }
    let v = &fitted(s, v, ctl)?;
    let mut out = Vec::new();
    for k in &s.show {
        out.extend(shape(k, style, v, w, ctl)?);
    }
    if style.residuals && (s.show.len() == 1) && (w.solid || s.dim == Some(2)) {
        let n = observed(s, v)?;
        out.extend(n.iter().take(DISCS).map(|r| {
            let (a, b) = match r[..] {
                [x, y, f] => ([x, y, 0.0], [x, f, 0.0]),
                [x, y, z, f] => ([x, y, z], [x, y, f]),
                _ => ([0.0; 3], [0.0; 3]),
            };
            Piece::new(Prim::Line(vec![a, b]))
                .tone(Tone::Muted)
                .dash(Dash::Solid)
                .width(0.6)
                .whole()
        }));
    }
    Ok(out)
}

fn quad(pts: &mut Vec<P3>, tri: &mut Vec<[u32; 3]>, x: [f64; 2], y: [f64; 2]) {
    let k = pts.len() as u32;
    pts.extend([
        [x[0], 0.0, 0.0],
        [x[0], y[0], 0.0],
        [x[1], y[1], 0.0],
        [x[1], 0.0, 0.0],
    ]);
    tri.extend([[k, k + 1, k + 2], [k, k + 2, k + 3]]);
}

/// Barras desde el eje; los bordes, solo si caben.
fn bars(list: &[([f64; 2], f64)], fill: f32, w: &Window) -> Vec<Piece> {
    let (mut pts, mut tri) = (Vec::new(), Vec::new());
    let mut out = Vec::new();
    for (x, h) in list.iter().filter(|b| b.1 > 0.0) {
        let k = pts.len();
        quad(&mut pts, &mut tri, *x, [*h; 2]);
        if (x[1] - x[0]) / w.px[0] > 3.0 {
            out.push(
                Piece::new(Prim::Line(pts[k..].to_vec()))
                    .dash(Dash::Solid)
                    .width(0.6)
                    .whole(),
            );
        }
    }
    out.insert(0, Piece::new(Prim::Fill(pts, tri)).alpha(fill).whole());
    out
}

/// Puntos de una interpolación, y su curva.
fn joined(s: &Study, v: &Values, w: &Window) -> Res {
    let (p, g) = knots(s, &value(v))?;
    let n = p.len();
    let at = |x: f64| [x, interpolate(&p, &g, x), 0.0];
    let line: Vec<P3> = if s.op == OpKind::Interpolate {
        p.iter().map(|p| [p[0], p[1], 0.0]).collect()
    } else {
        // Los puntos dados y otros entre ellos, tantos como se distingan.
        let each = (1200 / n).clamp(4, 60);
        let mut l: Vec<P3> = p
            .windows(2)
            .flat_map(|q| {
                let [a, b] = [q[0][0], q[1][0]];
                (0..each).map(move |k| a + (b - a) * k as f64 / each as f64)
            })
            .map(at)
            .collect();
        l.push([p[n - 1][0], p[n - 1][1], 0.0]);
        l
    };
    let mut out = vec![Piece::new(Prim::Line(line)).whole()];
    if (p[n - 1][0] - p[0][0]) / w.px[0] > 6.0 * n as f64 {
        out.extend(
            points(p.iter().map(|p| [p[0], p[1], 0.0]).collect())
                .into_iter()
                .map(|p| p.width(0.6)),
        );
    }
    if let Some(e) = s.at.first() {
        let q = at(eval_const(e, &value(v))?);
        if q[1].is_finite() {
            out.push(Piece::new(Prim::Point(q)).tone(Tone::Palette(1)).whole());
        }
    }
    Ok(out)
}

/// Densidad de una distribución y la probabilidad entre los extremos.
fn density(s: &Study, v: &Values, w: &Window) -> Res {
    let (d, ends) = distribution(s, &value(v))?;
    let seen = w.range[0];
    if d.is_discrete() {
        let [a, b] = d.window();
        let list: Vec<([f64; 2], f64)> = (0..=((b - a) as usize).min(20_000))
            .map(|k| a + k as f64)
            .map(|x| ([x - 0.45, x + 0.45], d.density(x)))
            .collect();
        let inside = |b: &&([f64; 2], f64)| {
            ends.is_some_and(|e| b.0[0] + 0.45 >= e[0] && b.0[0] + 0.45 <= e[1])
        };
        let on: Vec<_> = list.iter().filter(inside).copied().collect();
        let off: Vec<_> = list.iter().filter(|b| !inside(b)).copied().collect();
        let mut out = bars(&off, 0.18, w);
        if !on.is_empty() {
            out.extend(bars(&on, 0.6, w));
        }
        return Ok(out);
    }
    let own = d.window();
    let far = if w.open || !w.solid {
        [seen[0].min(own[0]), seen[1].max(own[1])]
    } else {
        seen
    };
    let grid = |[a, b]: [f64; 2], n: usize| -> Vec<f64> {
        (0..=n).map(|k| a + (b - a) * k as f64 / n as f64).collect()
    };
    let mut x = grid(far, 200);
    x.extend(grid(own, 600));
    // χ² empieza en cero, a veces sin límite superior.
    x.extend((1..40).map(|k| own[1] * 1e-9f64.powf(f64::from(k) / 40.0)));
    x.sort_by(f64::total_cmp);
    x.dedup();
    let top = 4.0 * w.range[1][1].abs().max(1.0);
    let f = |x: f64| d.density(x).min(top);
    let mut out = Vec::new();
    if let Some([a, b]) = ends {
        let (a, b) = (a.max(far[0]), b.min(far[1]));
        if b > a {
            let mut q: Vec<f64> = x.iter().copied().filter(|x| *x > a && *x < b).collect();
            q.insert(0, a);
            q.push(b);
            let (mut pts, mut tri) = (Vec::new(), Vec::new());
            for k in q.windows(2) {
                quad(&mut pts, &mut tri, [k[0], k[1]], [f(k[0]), f(k[1])]);
            }
            out.push(Piece::new(Prim::Fill(pts, tri)).alpha(0.35).whole());
        }
        for e in [a, b] {
            out.push(
                Piece::new(Prim::Line(vec![[e, 0.0, 0.0], [e, f(e), 0.0]]))
                    .dash(Dash::Solid)
                    .width(0.6)
                    .whole(),
            );
        }
    }
    let line = x.into_iter().map(|x| [x, f(x), 0.0]).collect();
    out.push(Piece::new(Prim::Line(line)));
    Ok(out)
}

pub fn draw(s: &Study, style: &Style, v: &Values, w: &Window, ctl: &Control) -> Res {
    match s.op {
        OpKind::Regression => regression(s, style, v, w, ctl),
        OpKind::Histogram => {
            let h = bins(s, &value(v))?;
            let list: Vec<([f64; 2], f64)> = heights(&h, s.mode)
                .into_iter()
                .enumerate()
                .map(|(k, y)| {
                    let x = h.from + h.width * k as f64;
                    ([x, x + h.width], y)
                })
                .collect();
            Ok(bars(&list, 0.35, w))
        }
        OpKind::Spline | OpKind::Interpolate => joined(s, v, w),
        _ => density(s, v, w),
    }
}

/// Zona del plano que interesa de un ajuste o una distribución, cuya curva no
/// se acaba.
pub fn frame(s: &Study, v: &Values, ctl: &Control) -> Option<[[f64; 2]; 2]> {
    if s.op == OpKind::Regression {
        let v = fitted(s, v, ctl).ok()?;
        let p = observed(s, &v).ok()?;
        let mut b = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        for r in p.iter().filter(|r| r.len() == 3) {
            for (k, x) in [(0, r[0]), (1, r[1]), (1, r[2])] {
                b[k] = [b[k][0].min(x), b[k][1].max(x)];
            }
        }
        return b[0][0].is_finite().then_some(b);
    }
    let (d, _) = distribution(s, &value(v)).ok()?;
    let [a, b] = d.window();
    let top = (0..=400)
        .map(|k| {
            let x = a + (b - a) * f64::from(k) / 400.0;
            d.density(if d.is_discrete() { x.round() } else { x })
        })
        .filter(|y| y.is_finite())
        .fold(0.0, f64::max);
    let top = if matches!(d, Dist::ChiSquare(v) if v < 2.0) {
        1.0
    } else {
        top
    };
    Some([[a, b], [0.0, top]])
}
