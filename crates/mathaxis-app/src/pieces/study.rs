//! Lo que acompaña a las órdenes de cálculo y álgebra: barras de Riemann,
//! pasos de Newton, sumas parciales, triedros, bases…

use super::*;
use mathaxis_core::{
    expr::OpKind,
    limit::{limit, Limit},
    matrix::dims,
    model::{side, Mode, Study},
    parser::is_inf,
    series::{self, Verdict},
    simplify::canonical,
};
use mathaxis_numeric::{
    answer::{
        answer,
        study::{
            column_basis, descent_path, frame, gram_schmidt, newton_steps, null_basis, principal,
        },
    },
    series as sums,
};

/// Barras de Riemann y puntos de una suma parcial que se dibujan como máximo.
const BARS: i64 = 2000;
const DOTS: i64 = 400;

fn line(v: Vec<P3>) -> Piece {
    Piece::new(Prim::Line(v))
}

fn guide(a: P3, b: P3) -> Piece {
    line(vec![a, b])
        .tone(Tone::Muted)
        .dash(Dash::Dashed)
        .width(0.6)
}

fn arrow(a: P3, d: P3) -> Piece {
    Piece::new(Prim::Arrow(a, std::array::from_fn(|k| a[k] + d[k])))
}

fn xyz(v: &[f64]) -> P3 {
    std::array::from_fn(|k| v.get(k).copied().unwrap_or(0.0))
}

fn scale(v: P3, s: f64) -> P3 {
    v.map(|x| x * s)
}

fn norm(v: P3) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn with(e: &Expr, v: &Values) -> Expr {
    canonical(&e.subst(&|n| v.get(n).map(|x| Expr::real(*x))))
}

pub fn draw(s: &Study, style: &Style, v: &Values, w: &Window, ctl: &Control) -> Res {
    use OpKind::*;
    if s.op >= Histogram {
        return data::draw(s, style, v, w, ctl);
    }
    let aux = Style {
        contours: false,
        ..style.clone()
    };
    let mut out = Vec::new();
    let val = value(v);
    // Objetos que se dibujan tal cual; el primero, con el color de la fila.
    let soft = matches!(s.op, Fourier);
    for (k, o) in s.show.iter().enumerate() {
        for p in shape(o, &aux, v, w, ctl)? {
            out.push(match (k, s.op) {
                (0, _) if soft => p.tone(Tone::Muted).width(0.8),
                (0, _) => p,
                (_, Length | Area | LineIntegral | SurfaceIntegral | Flux) => p,
                (k, _) => p.tone(Tone::Palette(k + 1)),
            });
        }
    }
    let flat = !w.solid;
    match s.op {
        Integral => {
            // El integrando, para comparar pendientes con alturas.
            if !s.show.is_empty() {
                let f = Kind::Curve(Curve::Y(s.f[0].subst1(&s.vars[0], &Expr::var("x"))));
                out.extend(
                    shape(&f, &aux, v, w, ctl)?
                        .into_iter()
                        .map(|p| p.tone(Tone::Muted).dash(Dash::Dashed).width(0.7)),
                );
            }
        }
        Limit => limits(s, v, w, &mut out),
        Sum | Product => partial_sums(s, v, w, ctl, &mut out)?,
        Fourier => fourier(s, v, w, &mut out)?,
        Critical | Lagrange | Descent => {
            let a = answer(
                &Kind::Calc(Box::new(Calc::Study(s.clone()))),
                false,
                &val,
                ctl,
            );
            let marks: Vec<P3> = match &a {
                Some(Ok(a)) => a.marks.iter().map(|m| xyz(&m.at)).collect(),
                _ => Vec::new(),
            };
            // La superficie se ve desde arriba: los puntos también.
            if flat && s.dim == Some(3) && s.vars.len() == 2 {
                out.extend(
                    marks
                        .iter()
                        .map(|p| Piece::new(Prim::Point([p[0], p[1], 0.0]))),
                );
            }
            if s.op == Lagrange && s.vars.len() == 2 && !marks.is_empty() {
                // Las curvas de nivel que tocan la restricción.
                let names = ["x", "y"].map(Expr::var);
                let f = s.f[0].subst(&|n| {
                    s.vars
                        .iter()
                        .position(|v| **v == *n)
                        .map(|i| names[i].clone())
                });
                let p = Program::one(&f, &["x", "y"])?;
                let b = p.bind(&val);
                let mut ev = b.evaluator();
                let mut l: Vec<f64> = marks.iter().map(|p| ev.at(&p[..2])).collect();
                l.sort_by(f64::total_cmp);
                l.dedup_by(|a, b| (*a - *b).abs() < 1e-9 * (1.0 + b.abs()));
                out.extend(
                    contour_pieces(&f, &l, v, w, &|_| 0.0, false)?
                        .into_iter()
                        .map(|p| p.tone(Tone::Muted).dash(Dash::Dashed)),
                );
            }
            if s.op == Descent {
                let path: Vec<P3> = descent_path(s, &val)?
                    .iter()
                    .map(|p| {
                        let mut p = xyz(p);
                        if flat && s.vars.len() == 2 {
                            p[2] = 0.0;
                        }
                        p
                    })
                    .collect();
                if path.len() <= 200 {
                    out.extend(path.iter().map(|p| {
                        Piece::new(Prim::Point(*p))
                            .tone(Tone::Palette(1))
                            .width(0.7)
                    }));
                }
                out.push(line(path).tone(Tone::Palette(1)).width(0.9));
            }
        }
        LineIntegral | Flux if s.f.len() > 1 => along(s, v, &mut out)?,
        Curvature | Torsion | Frenet => trihedron(s, v, &mut out)?,
        Riemann => riemann(s, v, w, &mut out)?,
        Newton => {
            let steps = newton_steps(s, &val)?;
            for (k, q) in steps.windows(2).enumerate() {
                let ([x, y], [n, _]) = (q[0], q[1]);
                out.push(guide([x, 0.0, 0.0], [x, y, 0.0]));
                out.push(
                    line(vec![[x, y, 0.0], [n, 0.0, 0.0]])
                        .tone(Tone::Palette(1))
                        .width(0.8),
                );
                out.push(Piece::new(Prim::Point([x, y, 0.0])).tone(Tone::Palette(1)));
                if k < 4 {
                    out.push(
                        Piece::new(Prim::Name([x, 0.0, 0.0], format!("x{}", low(k))))
                            .tone(Tone::Muted),
                    );
                }
            }
        }
        Null | Col | GramSchmidt | ChangeBasis | Pca => bases(s, v, &mut out)?,
        _ => {}
    }
    out.retain(
        |p| !matches!(&p.prim, Prim::Line(l) if l.len() < 2 || l[0] == l[1] && l.len() == 2),
    );
    Ok(out)
}

/// Subíndice.
fn low(n: usize) -> String {
    n.to_string()
        .chars()
        .filter_map(|c| char::from_u32(0x2080 + c.to_digit(10)?))
        .collect()
}

fn limits(s: &Study, v: &Values, w: &Window, out: &mut Vec<Piece>) {
    let x = &*s.vars[0];
    let f = with(&s.f[0], v);
    let at = with(&s.at[0], v);
    let num = |e: &Expr| eval_const(e, &|_| None).ok();
    let [xs, ys, _] = w.range;
    let level = |y: f64| guide([xs[0], y, 0.0], [xs[1], y, 0.0]);
    let Some(a) = num(&at) else { return };
    let mut one = |l: &Limit| match l {
        Limit::Value(e) => {
            let Some(y) = num(e) else { return };
            if a.is_finite() {
                out.push(guide([a, 0.0, 0.0], [a, y, 0.0]));
                out.push(guide([0.0, y, 0.0], [a, y, 0.0]));
            } else {
                out.push(level(y));
            }
        }
        Limit::Infinite(_) if a.is_finite() => {
            out.push(guide([a, ys[0], 0.0], [a, ys[1], 0.0]));
        }
        _ => {}
    };
    match limit(&f, x, &at, side(s.mode)) {
        Limit::Sides(l, r) => {
            one(&l);
            one(&r);
        }
        l => one(&l),
    }
}

fn partial_sums(
    s: &Study,
    v: &Values,
    w: &Window,
    ctl: &Control,
    out: &mut Vec<Piece>,
) -> Result<(), Msg> {
    let val = value(v);
    let product = s.op == OpKind::Product;
    let n = &s.vars[0];
    let from = eval_const(&s.at[0], &val)?.floor();
    let endless = is_inf(&s.at[1]);
    let right = w.range[0][1].max(from + 40.0);
    let to = if endless {
        right
    } else {
        eval_const(&s.at[1], &val)?.floor()
    };
    if !(from.is_finite() && to.is_finite()) || to < from {
        return Ok(());
    }
    let (from, to) = (from as i64, (to as i64).min(from as i64 + DOTS));
    let p = Program::one(&s.f[0], &[n])?;
    let bound = p.bind(&val);
    let mut ev = bound.evaluator();
    let mut f = |x: f64| ev.at(&[x]);
    let mut t = if product { 1.0 } else { 0.0 };
    let mut path = Vec::new();
    for k in from..=to {
        let y = f(k as f64);
        if product {
            t *= y;
        } else {
            t += y;
        }
        if !t.is_finite() || t.abs() > 1e12 {
            break;
        }
        path.push([k as f64, t, 0.0]);
    }
    out.push(line(path.clone()).width(0.45).alpha(0.45));
    if path.len() <= 80 {
        out.extend(path.iter().map(|p| Piece::new(Prim::Point(*p)).width(0.75)));
    } else {
        out.push(Piece::new(Prim::Cloud(Arc::new(path))));
    }
    if endless && !product {
        let g = with(&s.f[0], v);
        if let Verdict::Converges(_) = series::verdict(&g, n, from) {
            if let Some(t) = sums::infinite(&g, n, from, &val, ctl)? {
                let x = w.range[0];
                out.push(guide([x[0], t.value, 0.0], [x[1], t.value, 0.0]));
            }
        }
    }
    Ok(())
}

fn fourier(s: &Study, v: &Values, w: &Window, out: &mut Vec<Piece>) -> Result<(), Msg> {
    let val = value(v);
    let n = eval_const(&s.at[0], &val)?.floor().clamp(0.0, 200.0) as usize;
    let l = eval_const(&s.at[1], &val)?;
    if !(l > 0.0 && l.is_finite()) {
        return Ok(());
    }
    let p = Program::one(&s.f[0], &["x"])?;
    let bound = p.bind(&val);
    let mut ev = bound.evaluator();
    let mut f = |x: f64| ev.at(&[x]);
    let c = sums::fourier(&mut f, l, n);
    let [a, b] = w.range[0];
    // Unos doce puntos por onda del último armónico, sin pasar de la pantalla.
    let waves = (b - a) / (2.0 * l) * n.max(1) as f64;
    let m = ((12.0 * waves) as usize).clamp(600, 8000);
    let path = (0..=m)
        .map(|i| {
            let x = a + (b - a) * i as f64 / m as f64;
            let mut y = 0.5 * c[0][0];
            // Recurrencia de senos y cosenos de los múltiplos.
            let (s1, c1) = (std::f64::consts::PI * x / l).sin_cos();
            let (mut sk, mut ck) = (0.0, 1.0);
            for q in &c[1..] {
                (sk, ck) = (sk * c1 + ck * s1, ck * c1 - sk * s1);
                y += q[0] * ck + q[1] * sk;
            }
            [x, y, 0.0]
        })
        .collect();
    out.push(line(path));
    Ok(())
}

/// Flechas del campo a lo largo de una curva o sobre una superficie.
fn along(s: &Study, v: &Values, out: &mut Vec<Piece>) -> Result<(), Msg> {
    let val = value(v);
    let e: Vec<&Expr> = s.f.iter().collect();
    let names: Vec<&str> = s.vars.iter().map(|v| &**v).collect();
    let p = Program::new(&e, &names)?;
    let b = p.bind(&val);
    let mut ev = b.evaluator();
    let mut found: Vec<(P3, P3)> = Vec::new();
    let mut size = 0.0f64;
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for patch in &s.patches {
        let vars: Vec<&str> = patch.over.iter().map(|r| &*r.var).collect();
        let q = Program::new(&patch.pos.iter().collect::<Vec<_>>(), &vars)?;
        let qb = q.bind(&val);
        let mut at = qb.evaluator();
        let ends: Vec<[f64; 2]> = patch
            .over
            .iter()
            .map(|r| {
                Ok([
                    eval_const(&r.lo, &val)?,
                    // Los extremos interiores pueden depender de la otra variable.
                    eval_const(&r.hi, &val)?,
                ])
            })
            .collect::<Result<_, Msg>>()?;
        let sheet = vars.len() == 2;
        let (m, n) = if sheet { (9, 14) } else { (18, 1) };
        for i in 0..m {
            for j in 0..n {
                let t = |r: [f64; 2], k: usize, n: usize| {
                    r[0] + (r[1] - r[0]) * (k as f64 + 0.5) / n as f64
                };
                let mut u = vec![t(ends[0], i, m)];
                if sheet {
                    u.push(t(ends[1], j, n));
                }
                let mut x = vec![0.0; patch.pos.len()];
                at.eval(&u, &mut x);
                let mut d = vec![0.0; s.f.len()];
                ev.eval(&x, &mut d);
                let (x, d) = (xyz(&x), xyz(&d));
                if x.iter().chain(&d).all(|x| x.is_finite()) {
                    size = size.max(norm(d));
                    for k in 0..3 {
                        lo[k] = lo[k].min(x[k]);
                        hi[k] = hi[k].max(x[k]);
                    }
                    found.push((x, d));
                }
            }
        }
    }
    let wide = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
    if size > 0.0 && wide > 0.0 {
        let k = 0.2 * wide / size;
        out.extend(
            found
                .into_iter()
                .map(|(x, d)| arrow(x, scale(d, k)).tone(Tone::Palette(1)).width(0.6)),
        );
    }
    Ok(())
}

fn trihedron(s: &Study, v: &Values, out: &mut Vec<Piece>) -> Result<(), Msg> {
    let Some(f) = frame(s, &value(v))? else {
        return Ok(());
    };
    let n = s.patches[0].pos.len();
    let mut show = |d: P3, name: &str, k: usize| {
        if norm(d) > 0.5 {
            let tip = std::array::from_fn(|i| f.at[i] + d[i]);
            out.push(arrow(f.at, d).tone(Tone::Palette(k)));
            out.push(Piece::new(Prim::Name(tip, name.to_owned())).tone(Tone::Palette(k)));
        }
    };
    show(f.t, "T", 1);
    show(f.n, "N", 2);
    if n == 3 {
        show(f.b, "B", 3);
    }
    // Circunferencia osculatriz.
    if s.op != OpKind::Torsion && f.curvature > 1e-9 {
        let r = 1.0 / f.curvature;
        let c: P3 = std::array::from_fn(|k| f.at[k] + r * f.n[k]);
        let ring = (0..=180)
            .map(|i| {
                let (s, k) = (TAU * f64::from(i) / 180.0).sin_cos();
                std::array::from_fn(|j| c[j] + r * (k * f.t[j] + s * f.n[j]))
            })
            .collect();
        out.push(line(ring).tone(Tone::Muted).dash(Dash::Dashed).width(0.7));
    }
    Ok(())
}

fn riemann(s: &Study, v: &Values, w: &Window, out: &mut Vec<Piece>) -> Result<(), Msg> {
    let val = value(v);
    let (a, b) = (eval_const(&s.at[0], &val)?, eval_const(&s.at[1], &val)?);
    let n = eval_const(&s.at[2], &val)?.floor();
    if !(a.is_finite() && b.is_finite() && n >= 1.0) {
        return Ok(());
    }
    let n = (n as i64).min(BARS);
    let p = Program::one(&s.f[0], &["x"])?;
    let bound = p.bind(&val);
    let mut ev = bound.evaluator();
    let mut f = |x: f64| ev.at(&[x]);
    let h = (b - a) / n as f64;
    let (mut pts, mut tri) = (Vec::new(), Vec::new());
    let mut edges = Vec::new();
    for i in 0..n {
        let x = [a + h * i as f64, a + h * (i + 1) as f64];
        let y = match s.mode {
            Mode::Left => [f(x[0]); 2],
            Mode::Right => [f(x[1]); 2],
            Mode::Trapezoid => [f(x[0]), f(x[1])],
            _ => [f(0.5 * (x[0] + x[1])); 2],
        };
        if !(y[0].is_finite() && y[1].is_finite()) {
            continue;
        }
        let y = y.map(|y| y.clamp(-1e9, 1e9));
        let q = [[x[0], 0.0], [x[0], y[0]], [x[1], y[1]], [x[1], 0.0]].map(|p| [p[0], p[1], 0.0]);
        let k = pts.len() as u32;
        if y[0] * y[1] < 0.0 {
            // Un trapecio que cruza el eje son dos triángulos.
            let m = [x[0] + (x[1] - x[0]) * y[0] / (y[0] - y[1]), 0.0, 0.0];
            pts.extend([q[0], q[1], m, m, q[2], q[3]]);
            tri.extend([[k, k + 1, k + 2], [k + 3, k + 4, k + 5]]);
        } else {
            pts.extend(q);
            tri.extend([[k, k + 1, k + 2], [k, k + 2, k + 3]]);
        }
        edges.push(q.to_vec());
    }
    out.push(
        Piece::new(Prim::Fill(pts, tri))
            .tone(Tone::Palette(1))
            .alpha(0.22),
    );
    // Con barras de menos de tres píxeles los bordes taparían el relleno.
    if (h / w.px[0]).abs() > 3.0 {
        out.extend(
            edges
                .into_iter()
                .map(|e| line(e).tone(Tone::Palette(1)).width(0.5).alpha(0.9)),
        );
    }
    Ok(())
}

/// Recta o plano que generan unos vectores, y ellos mismos.
fn span(basis: &[P3], reach: f64, out: &mut Vec<Piece>) {
    let unit = |v: P3| {
        let l = norm(v);
        scale(v, reach / l.max(1e-300))
    };
    match basis {
        [a] => {
            let u = unit(*a);
            out.push(line(vec![scale(u, -1.0), u]).width(0.7).alpha(0.6));
        }
        [a, b] => {
            let e = unit(*a);
            let k = (0..3).map(|i| b[i] * e[i]).sum::<f64>() / (reach * reach);
            let f = unit(std::array::from_fn(|i| b[i] - k * e[i]));
            let c = |s: f64, t: f64| std::array::from_fn(|i| s * e[i] + t * f[i]);
            let p = vec![c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)];
            out.push(Piece::new(Prim::Fill(p, vec![[0, 1, 2], [0, 2, 3]])).alpha(0.22));
        }
        _ => {}
    }
}

fn bases(s: &Study, v: &Values, out: &mut Vec<Piece>) -> Result<(), Msg> {
    let Some(dim) = s.dim else { return Ok(()) };
    let val = value(v);
    let m = dense(&s.mats[0], v)?;
    if !linalg::finite(&m) {
        return Ok(());
    }
    let columns = |m: &linalg::Dense| -> Vec<P3> {
        (0..m[0].len())
            .map(|j| xyz(&m.iter().map(|r| r[j]).collect::<Vec<_>>()))
            .collect()
    };
    let named = |d: P3, name: String, tone: Tone, out: &mut Vec<Piece>| {
        out.push(arrow([0.0; 3], d).tone(tone));
        out.push(Piece::new(Prim::Name(d, name)).tone(tone));
    };
    let reach = |v: &[P3]| 2.0 * v.iter().map(|v| norm(*v)).fold(1.0, f64::max);
    match s.op {
        OpKind::Null => {
            let b: Vec<P3> = null_basis(&s.mats[0], &val)?
                .1
                .iter()
                .map(|v| xyz(v))
                .collect();
            if b.len() < dim {
                span(&b, reach(&b), out);
            }
            for (k, d) in b.iter().enumerate() {
                named(*d, format!("n{}", low(k + 1)), Tone::Own, out);
            }
            if b.is_empty() {
                out.push(Piece::new(Prim::Point([0.0; 3])));
            }
        }
        OpKind::Col => {
            let all = columns(&m);
            let keep = column_basis(&s.mats[0], &val)?;
            let b: Vec<P3> = keep.iter().map(|j| all[*j]).collect();
            if b.len() < dim {
                span(&b, reach(&b), out);
            }
            for (j, d) in all.iter().enumerate() {
                if !keep.contains(&j) && norm(*d) > 0.0 {
                    out.push(arrow([0.0; 3], *d).tone(Tone::Muted).width(0.7));
                }
            }
            for (k, d) in b.iter().enumerate() {
                named(*d, format!("c{}", low(k + 1)), Tone::Own, out);
            }
        }
        OpKind::GramSchmidt => {
            for d in columns(&m).into_iter().filter(|d| norm(*d) > 0.0) {
                out.push(arrow([0.0; 3], d).tone(Tone::Muted).width(0.7));
            }
            for (k, d) in gram_schmidt(&m).0.iter().enumerate() {
                named(
                    xyz(d),
                    format!("q{}", low(k + 1)),
                    Tone::Palette(k + 1),
                    out,
                );
            }
        }
        OpKind::ChangeBasis => {
            let b = columns(&m);
            for (k, d) in b.iter().enumerate() {
                named(*d, format!("b{}", low(k + 1)), Tone::Palette(k + 1), out);
            }
            let x = dense(&s.mats[1], v)?;
            if dims(&s.mats[1]).1 == 1 && linalg::finite(&x) {
                // El vector, sumando sus componentes en la base.
                let Some(i) = linalg::inverse(&m) else {
                    return Ok(());
                };
                let c = linalg::mul(&i, &x);
                let mut at = [0.0; 3];
                for (k, d) in b.iter().enumerate() {
                    let next = std::array::from_fn(|i| at[i] + c[k][0] * d[i]);
                    out.push(
                        line(vec![at, next])
                            .tone(Tone::Palette(k + 1))
                            .dash(Dash::Dashed),
                    );
                    at = next;
                }
                named(columns(&x)[0], "v".into(), Tone::Own, out);
            }
        }
        OpKind::Pca => {
            let pts: Vec<P3> = m.iter().map(|r| xyz(r)).collect();
            if pts.len() <= 400 {
                out.extend(pts.iter().map(|p| Piece::new(Prim::Point(*p)).width(0.8)));
            } else {
                out.push(Piece::new(Prim::Cloud(Arc::new(pts))));
            }
            if let Some((c, dir, var)) = principal(&m) {
                let c = xyz(&c);
                for (k, (d, l)) in dir.iter().zip(&var).enumerate() {
                    let d = scale(xyz(d), 2.0 * l.sqrt());
                    if norm(d) > 1e-9 {
                        out.push(arrow(c, d).tone(Tone::Palette(k + 1)).width(1.2));
                        let tip = std::array::from_fn(|i| c[i] + d[i]);
                        out.push(
                            Piece::new(Prim::Name(tip, format!("p{}", low(k + 1))))
                                .tone(Tone::Palette(k + 1)),
                        );
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}
