//! Respuestas de las órdenes de cálculo y álgebra que también dibujan.

use super::*;
use crate::{nonlinear, series as sums};
use mathaxis_core::{
    expr::Const,
    gauss, geo,
    integrate::{self, definite},
    limit::{limit, Limit},
    model::{hessian, side, Mode, Patch, Study},
    parser::is_inf,
    rational, series,
    series::Verdict,
    solve,
    trig::pythagoras,
};

fn pi() -> Expr {
    Expr::Const(Const::Pi)
}
fn prod(v: Vec<Expr>) -> Expr {
    Expr::Mul(v)
}
fn tidy(e: &Expr) -> Expr {
    simplify(e).expr
}

/// Exacto si se puede presentar y, si no es un número corto, también su valor.
fn both(a: &mut Answer, exact: Option<Expr>, x: f64, dress: &dyn Fn(Line) -> Line) {
    let shown = exact.filter(presentable);
    if let Some(e) = &shown {
        a.lines.push(dress(Line::exact(e.clone())));
    }
    if !shown.as_ref().is_some_and(plain) {
        let x = shown.as_ref().and_then(number).unwrap_or(x);
        a.lines.push(dress(Line::approx(x)));
    }
}

/// Se lee sin necesidad de sus decimales.
fn plain(e: &Expr) -> bool {
    terminates(e) || short_decimal(e)
}

fn number(e: &Expr) -> Option<f64> {
    eval_const(e, &|_| None).ok().filter(|x| x.is_finite())
}

pub fn study(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    use OpKind::*;
    match s.op {
        Integral => primitive(a, s),
        Limit => limits(a, s, value),
        Sum | Product => sum(a, s, value, ctl)?,
        Fourier => fourier(a, s, value, ctl)?,
        PolyRoots => polyroots(a, s, value)?,
        Solve => equations(a, s, value, ctl)?,
        Critical => critical(a, s, value, ctl)?,
        Lagrange => lagrange(a, s, value, ctl)?,
        Descent => descent(a, s, value)?,
        Length | LineIntegral | Area | SurfaceIntegral | Flux => over_patches(a, s, value, ctl)?,
        Curvature | Torsion | Frenet => bend(a, s, value)?,
        Riemann => riemann(a, s, value, ctl)?,
        Newton => newton(a, s, value)?,
        Regression => data::regression(a, s, value, ctl)?,
        o if o >= Histogram => data::chart(a, s, value)?,
        _ => matrices(a, s, value)?,
    }
    Ok(())
}

// ------------------------------------------------------------------- cálculo

fn primitive(a: &mut Answer, s: &Study) {
    let x = Expr::Var(s.vars[0].clone());
    match integrate::cached(&s.f[0], &s.vars[0]) {
        Some(p) => {
            let mut terms = match p.expr {
                Expr::Add(v) => v,
                e => vec![e],
            };
            terms.push(Expr::var("C"));
            a.lines.push(Line::exact(Expr::Add(terms)));
            if p.partial {
                a.notes.push(S::PrimitivePartial.into());
            }
        }
        None => {
            a.lines.push(Line::text(Msg::with(
                S::NoPrimitive,
                [to_text(&s.f[0], false)],
            )));
            a.notes.push(Msg::with(
                S::TryDefinite,
                [to_text(&s.f[0], false), x.to_string()],
            ));
        }
    }
}

fn limits(a: &mut Answer, s: &Study, value: Value) {
    let x = &*s.vars[0];
    let f = canonical(&with_values(&s.f[0], value));
    let at = canonical(&with_values(&s.at[0], value));
    let r = limit(&f, x, &at, side(s.mode));
    let point = number(&at).unwrap_or(f64::NAN);
    let line = |a: &mut Answer, l: &Limit, from: Mode, label: Option<S>| -> Option<f64> {
        let dress = |l: Line| match label {
            Some(m) => l.label(m),
            None => l,
        };
        match l {
            Limit::Value(e) => {
                let v = number(e);
                both(a, Some(e.clone()), v.unwrap_or(f64::NAN), &dress);
                v
            }
            Limit::Infinite(up) => {
                let inf = Expr::Const(Const::Inf);
                a.lines
                    .push(dress(Line::exact(if *up { inf } else { inf.neg() })));
                None
            }
            Limit::Oscillates => {
                a.lines.push(dress(Line::text(S::LimitWaves)));
                None
            }
            _ => match estimate(&f, x, &at, from) {
                Estimate::Value(v, e) => {
                    a.lines.push(dress(Line::approx(v).error(e)));
                    Some(v)
                }
                Estimate::Outside => {
                    a.lines.push(dress(Line::text(S::LimitOutside)));
                    None
                }
                Estimate::Grows => {
                    a.lines.push(dress(Line::text(S::LimitGrows)));
                    None
                }
                Estimate::Unknown => {
                    a.lines.push(dress(Line::text(S::LimitUnknown)));
                    None
                }
            },
        }
    };
    let mut marks = Vec::new();
    match &r {
        Limit::Sides(l, r) => {
            a.lines.push(Line::text(S::LimitSides));
            marks.push(line(a, l, Mode::Left, Some(S::FromLeft)));
            marks.push(line(a, r, Mode::Right, Some(S::FromRight)));
        }
        Limit::Unknown if s.mode == Mode::Plain && !is_inf(&at) => {
            // Cada lado por separado: uno puede quedar fuera del dominio.
            let l = limit(&f, x, &at, side(Mode::Left));
            let r = limit(&f, x, &at, side(Mode::Right));
            let same = |p: &Option<f64>, q: &Option<f64>| match (p, q) {
                (Some(p), Some(q)) => (p - q).abs() < 1e-7 * (1.0 + p.abs()),
                _ => false,
            };
            let mut try_out = Answer::default();
            let p = line(&mut try_out, &l, Mode::Left, Some(S::FromLeft));
            let q = line(&mut try_out, &r, Mode::Right, Some(S::FromRight));
            if same(&p, &q) {
                line(a, &r, Mode::Right, None);
            } else {
                a.lines.extend(try_out.lines);
            }
            marks.extend([p, q]);
        }
        l => marks.push(line(
            a,
            l,
            if s.mode == Mode::Left {
                s.mode
            } else {
                Mode::Right
            },
            None,
        )),
    }
    for y in marks.into_iter().flatten() {
        let m = Mark {
            at: vec![point, y],
            kind: MarkKind::Contact,
        };
        if point.is_finite() && !a.marks.contains(&m) {
            a.marks.push(m);
        }
    }
}

enum Estimate {
    Value(f64, f64),
    Outside,
    Grows,
    Unknown,
}

/// Límite numérico: valores cada vez más próximos con extrapolación.
fn estimate(f: &Expr, x: &str, at: &Expr, from: Mode) -> Estimate {
    let Ok(p) = mathaxis_core::Program::one(f, &[x]) else {
        return Estimate::Unknown;
    };
    if !p.params.is_empty() {
        return Estimate::Unknown;
    }
    let b = p.bind(&|_| None);
    let mut ev = b.evaluator();
    let far = is_inf(at);
    let c = number(at).unwrap_or(if matches!(at, Expr::Const(_)) {
        1.0
    } else {
        -1.0
    });
    let sign = if from == Mode::Left { -1.0 } else { 1.0 };
    let v: Vec<f64> = (3..24)
        .map(|k| {
            let h = 0.5f64.powi(k);
            ev.at(&[if far { c / h } else { c + sign * h }])
        })
        .collect();
    if v.iter().rev().take(12).all(|y| !y.is_finite()) {
        return Estimate::Outside;
    }
    let tail = &v[v.len() - 12..];
    if tail
        .windows(2)
        .all(|w| w[0] * w[1] > 0.0 && w[1].abs() > 1.2 * w[0].abs())
    {
        return Estimate::Grows;
    }
    // Aitken sobre la sucesión; se queda con la estimación más estable.
    let a: Vec<f64> = v
        .windows(3)
        .map(|w| {
            let d = w[2] - 2.0 * w[1] + w[0];
            if (w[2] - w[1]).abs() > 0.98 * (w[1] - w[0]).abs() && w[2] != w[1] {
                // Los valores no se van acercando entre sí.
                f64::NAN
            } else if d == 0.0 {
                w[2]
            } else {
                w[2] - (w[2] - w[1]).powi(2) / d
            }
        })
        .collect();
    let best = a
        .windows(3)
        .map(|w| ((w[2] - w[1]).abs() + (w[1] - w[0]).abs(), w[2]))
        .filter(|e| e.0.is_finite())
        .min_by(|p, q| p.0.total_cmp(&q.0));
    match best {
        Some((e, y)) if e < 1e-5 * (1.0 + y.abs()) => {
            Estimate::Value(y, e.max(1e-15 * (1.0 + y.abs())))
        }
        _ => Estimate::Unknown,
    }
}

fn whole(e: &Expr, value: Value) -> Result<i64, Msg> {
    let x = eval_const(e, value)?;
    if x.is_finite() && x.abs() < 1e15 {
        Ok(x.floor() as i64)
    } else {
        Err(S::SumStart.into())
    }
}

fn sum(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    let product = s.op == OpKind::Product;
    let n = &s.vars[0];
    let f = canonical(&with_values(&s.f[0], value));
    let from = whole(&s.at[0], value)?;
    if !is_inf(&s.at[1]) {
        let to = whole(&s.at[1], value)?;
        if to - from >= sums::MAX_TERMS {
            return Err(Msg::with(S::TooManyTerms, [sums::MAX_TERMS.to_string()]));
        }
        let exact = (to - from < series::MAX_TERMS)
            .then(|| tidy(&series::finite(&f, n, from, to, product)));
        match sums::finite(&f, n, [from, to], product, value, ctl)? {
            Some(t) if t.value.is_finite() => both(a, exact, t.value, &|l| l),
            Some(_) => a.lines.push(Line::text(S::NotDefined)),
            None => a.lines.push(Line::text(S::Cancelled)),
        }
        return Ok(());
    }
    // Un producto infinito converge si lo hace la serie de `f − 1`.
    let term = if product {
        canonical(&f.clone().sub(Expr::int(1)))
    } else {
        f.clone()
    };
    let verdict = series::verdict(&term, n, from);
    let reason = match &verdict {
        Verdict::Diverges(m) => {
            let far = eval_const(&term, &|v| (*v == **n).then_some((from + 1000) as f64));
            let what = if product && far.is_ok_and(|x| x < 0.0) && m.id != S::TermNotZero {
                S::ToZero
            } else {
                S::Diverges
            };
            a.lines.push(Line::text(what).label(S::Convergence));
            a.notes.push(m.clone());
            return Ok(());
        }
        // Para un producto no basta con que converja una serie alternada.
        Verdict::Converges(m) if product && m.id == S::Leibniz => None,
        Verdict::Converges(m) => Some(m.clone()),
        Verdict::Unknown => None,
    };
    let numeric = if product {
        let l = Expr::func(Func::Ln, f.clone());
        sums::infinite(&l, n, from, value, ctl)?.map(|t| sums::Total {
            value: t.value.exp(),
            error: t.error * t.value.exp(),
        })
    } else {
        sums::infinite(&f, n, from, value, ctl)?
    };
    let exact = if product {
        series::product_limit(&f, n, from)
    } else {
        series::infinite(&f, n, from)
    };
    let agrees = |e: &Expr, t: &sums::Total| {
        number(e)
            .is_some_and(|v| (v - t.value).abs() <= (10.0 * t.error).max(1e-9 * (1.0 + v.abs())))
    };
    let mut done = false;
    if let (Some(e), Some(t)) = (&exact, &numeric) {
        if reason.is_some() && presentable(e) && agrees(e, t) {
            both(a, Some(e.clone()), number(e).unwrap_or(t.value), &|l| l);
            done = true;
        }
    }
    match (done, numeric) {
        (true, _) => {}
        (_, Some(t)) if reason.is_some() => {
            a.lines.push(Line::approx(t.value).error(t.error));
        }
        _ => {
            let k = 10_000;
            let t = sums::finite(&f, n, [from, from + k - 1], product, value, ctl)?;
            if let Some(t) = t.filter(|t| t.value.is_finite()) {
                a.lines
                    .push(Line::approx(t.value).label(Msg::with(S::PartialSum, [k.to_string()])));
            }
        }
    }
    match reason {
        Some(m) => {
            a.lines.push(Line::text(S::Converges).label(S::Convergence));
            a.notes.push(m);
        }
        None => a.notes.push(S::ConvergenceUnknown.into()),
    }
    Ok(())
}

fn fourier(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    let l = eval_const(&s.at[1], value)?;
    let n = whole(&s.at[0], value)?;
    if !(l > 0.0 && l.is_finite()) {
        return Err(S::FiniteInterval.into());
    }
    if !(0..=200).contains(&n) {
        return Err(Msg::with(S::TooManyTerms, ["200".into()]));
    }
    let f = canonical(&with_values(&s.f[0], value));
    let half = canonical(&with_values(&s.at[1], value));
    let over = [Range {
        var: sym("x"),
        lo: canonical(&half.clone().neg()),
        hi: half.clone(),
    }];
    let show = n.min(6);
    let mut coef = |k: i64, wave: Option<Func>, name: Expr| -> Result<(), Msg> {
        let mut g = vec![f.clone(), half.clone().recip()];
        if let Some(w) = wave {
            let u = prod(vec![
                Expr::int(k),
                pi(),
                Expr::var("x"),
                half.clone().recip(),
            ]);
            g.push(Expr::func(w, u));
        } else {
            g.push(Expr::rat(1, 2));
        }
        let g = canonical(&prod(g));
        let q = quad::integrate(&g, &over, value, ctl)?;
        if !q.value.is_finite() {
            a.lines.push(Line::text(S::NotDefined).name(name));
            return Ok(());
        }
        if q.value.abs() <= (4.0 * q.error).max(1e-13) {
            return Ok(());
        }
        let exact = definite(&g, &over).filter(|e| {
            number(e).is_some_and(|v| (v - q.value).abs() <= (10.0 * q.error).max(1e-9))
        });
        both(a, exact, q.value, &|l| l.name(name.clone()));
        Ok(())
    };
    coef(0, None, Expr::var("a_{0}"))?;
    for k in 1..=show {
        coef(k, Some(Func::Cos), Expr::var(&format!("a_{{{k}}}")))?;
        coef(k, Some(Func::Sin), Expr::var(&format!("b_{{{k}}}")))?;
    }
    if a.lines.is_empty() {
        a.lines.push(Line::text(S::FourierZero));
    }
    a.notes.push(S::FourierForm.into());
    if n > show {
        a.notes
            .push(Msg::with(S::FourierMore, [show.to_string(), n.to_string()]));
    }
    Ok(())
}

fn riemann(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    let (lo, hi) = ends(&s.at[0], &s.at[1], value)?;
    let n = whole(&s.at[2], value)?;
    if !(1..=100_000).contains(&n) {
        return Err(Msg::with(S::RiemannCount, ["100000".into()]));
    }
    let p = mathaxis_core::Program::one(&s.f[0], &["x"])?;
    let b = p.bind(value);
    let mut ev = b.evaluator();
    let h = (hi - lo) / n as f64;
    let total: f64 = (0..n)
        .map(|i| {
            let x = |t: f64| lo + h * (i as f64 + t);
            match s.mode {
                Mode::Left => ev.at(&[x(0.0)]),
                Mode::Right => ev.at(&[x(1.0)]),
                Mode::Trapezoid => 0.5 * (ev.at(&[x(0.0)]) + ev.at(&[x(1.0)])),
                _ => ev.at(&[x(0.5)]),
            }
        })
        .sum::<f64>()
        * h;
    let rule = match s.mode {
        Mode::Left => S::RiemannLeft,
        Mode::Right => S::RiemannRight,
        Mode::Trapezoid => S::RiemannTrapezoid,
        _ => S::RiemannMid,
    };
    if !total.is_finite() {
        a.lines.push(Line::text(S::NotDefined).label(rule));
        return Ok(());
    }
    a.lines.push(
        Line::approx(total)
            .label(rule)
            .name(Expr::var(&format!("S_{{{n}}}"))),
    );
    let over = [Range {
        var: sym("x"),
        lo: s.at[0].clone(),
        hi: s.at[1].clone(),
    }];
    let q = quad::integrate(&s.f[0], &over, value, ctl)?;
    let good = q.value.is_finite();
    integral_lines(a, &s.f[0], &over, q, value, Some(S::IntegralLabel.into()));
    if good {
        a.lines
            .push(Line::approx(total - q.value).label(S::Difference));
    }
    Ok(())
}

/// Integral numérica precedida de su valor exacto, si se encuentra y coincide.
pub fn integral_lines(
    a: &mut Answer,
    f: &Expr,
    over: &[Range],
    q: quad::Quad,
    value: Value,
    label: Option<Msg>,
) {
    let dress = |l: Line| match &label {
        Some(m) => l.label(m.clone()),
        None => l,
    };
    if q.status == Status::Converged || q.status == Status::Loose {
        let o: Vec<Range> = over
            .iter()
            .map(|r| Range {
                var: r.var.clone(),
                lo: canonical(&bound_values(&r.lo, over, value)),
                hi: canonical(&bound_values(&r.hi, over, value)),
            })
            .collect();
        let exact = definite(&bound_values(f, over, value), &o)
            .map(|e| tidy(&e))
            .filter(|e| {
                let near =
                    |v: f64| (v - q.value).abs() <= (10.0 * q.error).max(1e-9 * (1.0 + v.abs()));
                presentable(e) && number(e).is_some_and(near)
            });
        if exact.is_some() {
            both(a, exact, q.value, &dress);
            return;
        }
    }
    let (l, n) = quad_line(q);
    a.lines.push(dress(l));
    a.notes.extend(n);
}

/// Pone valor a los parámetros sin tocar las variables de integración.
fn bound_values(e: &Expr, over: &[Range], value: Value) -> Expr {
    with_values(e, &|n| {
        if over.iter().any(|r| *r.var == *n) {
            None
        } else {
            value(n)
        }
    })
}

/// Aproximaciones de Newton: `x₀`, `x₁`… hasta `n` o hasta donde se pueda.
pub fn newton_steps(s: &Study, value: Value) -> Result<Vec<[f64; 2]>, Msg> {
    let d = calculus::diff(&s.f[0], "x", 1)?;
    let p = mathaxis_core::Program::new(&[&s.f[0], &d], &["x"])?;
    let b = p.bind(value);
    let mut ev = b.evaluator();
    let mut x = eval_const(&s.at[0], value)?;
    let n = whole(&s.at[1], value)?.clamp(0, 200);
    let mut out = Vec::new();
    for _ in 0..=n {
        let mut y = [0.0; 2];
        ev.eval(&[x], &mut y);
        if !x.is_finite() {
            break;
        }
        out.push([x, y[0]]);
        if !y[0].is_finite() || y[1] == 0.0 {
            break;
        }
        x -= y[0] / y[1];
    }
    Ok(out)
}

fn newton(a: &mut Answer, s: &Study, value: Value) -> Result<(), Msg> {
    let v = newton_steps(s, value)?;
    let n = whole(&s.at[1], value)?.clamp(0, 200) as usize;
    let skip = v.len().saturating_sub(12);
    for (k, p) in v.iter().enumerate().skip(skip) {
        a.lines
            .push(Line::approx(p[0]).name(Expr::var(&format!("x_{{{k}}}"))));
    }
    let Some([x, y]) = v.last().copied() else {
        a.lines.push(Line::text(S::NotDefined));
        return Ok(());
    };
    a.lines
        .push(Line::approx(y).name(Expr::var(&format!("f(x_{{{}}})", v.len() - 1))));
    if v.len() <= n {
        a.notes.push(S::NewtonStopped.into());
    } else if v.len() > 1 {
        let step = (x - v[v.len() - 2][0]).abs();
        if step > 1e-6 * (1.0 + x.abs()) {
            a.notes.push(Msg::with(S::NewtonFar, [fmt_sig(step, 3)]));
        }
    }
    a.marks.push(Mark {
        at: vec![x, 0.0],
        kind: MarkKind::Contact,
    });
    Ok(())
}

// ---------------------------------------------------------------- ecuaciones

/// Región en la que se busca: la que se haya dado o `[-10, 10]`.
fn region(s: &Study, value: Value) -> Result<Vec<[f64; 2]>, Msg> {
    s.vars
        .iter()
        .map(|v| match s.over.iter().find(|r| r.var == *v) {
            Some(r) => ends(&r.lo, &r.hi, value).map(|(a, b)| [a.min(b), a.max(b)]),
            None => Ok([-10.0, 10.0]),
        })
        .collect()
}

fn region_note(vars: &[Sym], r: &[[f64; 2]]) -> Msg {
    let v: Vec<String> = vars
        .iter()
        .zip(r)
        .map(|(v, r)| format!("{} ≤ {v} ≤ {}", fmt_sig(r[0], 6), fmt_sig(r[1], 6)))
        .collect();
    Msg::with(S::SearchedIn, [v.join(", ")])
}

fn equations(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    let r = region(s, value)?;
    let own = |e: &Expr| {
        with_values(e, &|n| {
            if s.vars.iter().any(|v| **v == *n) {
                None
            } else {
                value(n)
            }
        })
    };
    let f: Vec<Expr> =
        s.f.chunks(2)
            .map(|p| canonical(&own(&p[0]).sub(own(&p[1]))))
            .collect();
    if s.vars.len() == 1 {
        return equation(a, s, &f[0], r[0], &own(&s.f[0]), ctl);
    }
    let names: Vec<&str> = s.vars.iter().map(|v| &**v).collect();
    if f.iter()
        .any(|e| !e.has_var(names[0]) && !names.iter().any(|n| e.has_var(n)))
    {
        a.lines.push(Line::text(S::NeverTrue));
        return Ok(());
    }
    // Un sistema lineal o con una incógnita que se despeja tiene solución exacta.
    let given = !s.over.is_empty();
    let exact: Option<Vec<Vec<Expr>>> = linear(&f, &names).or_else(|| {
        if f.len() != 2 {
            return None;
        }
        let p = solve::pair(&f[0], &f[1], [names[0], names[1]], [r[0], r[1]])?;
        Some(p.into_iter().map(|p| p.to_vec()).collect())
    });
    if let Some(mut e) = exact {
        if given {
            e.retain(|p| {
                p.iter()
                    .zip(&r)
                    .all(|(e, r)| number(e).is_some_and(|x| x >= r[0] && x <= r[1]))
            });
        }
        if e.is_empty() {
            a.lines.push(Line::text(if given {
                S::NoSolutionHere
            } else {
                S::NoRealSolution
            }));
        }
        for (k, p) in e.into_iter().enumerate() {
            let x: Vec<f64> = p.iter().map(|e| number(e).unwrap_or(f64::NAN)).collect();
            push_point(a, sub("P", k), &x, Some(p), MarkKind::Cross);
        }
        return Ok(());
    }
    let found = nonlinear::solve(&f, &s.vars, &r, value, ctl)?;
    if found.crowded {
        a.lines.push(Line::text(S::ManySolutions));
        return Ok(());
    }
    if found.points.is_empty() {
        a.lines.push(Line::text(if found.partial {
            S::NoneFoundPartial
        } else {
            S::NoSolutionHere
        }));
    }
    for (k, p) in found.points.iter().enumerate() {
        let e = exact_point(&f, &names, p);
        push_point(a, sub("P", k), &p.at, e, MarkKind::Cross);
        if k + 1 == MOST {
            // Las demás, solo en el dibujo.
            a.marks.extend(found.points[MOST..].iter().map(|p| Mark {
                at: p.at.clone(),
                kind: MarkKind::Cross,
            }));
            more(a, found.points.len());
            break;
        }
    }
    a.notes.push(region_note(&s.vars, &r));
    if found.partial {
        a.notes.push(S::MaybeMore.into());
    }
    Ok(())
}

/// Soluciones que se escriben como máximo.
const MOST: usize = 24;

fn more(a: &mut Answer, all: usize) {
    if all > MOST {
        a.notes.push(Msg::with(
            S::MoreSolutions,
            [MOST.to_string(), all.to_string()],
        ));
    }
}

/// Punto con su nombre: exacto y, si hace falta, con decimales.
fn push_point(a: &mut Answer, name: Expr, x: &[f64], exact: Option<Vec<Expr>>, kind: MarkKind) {
    let shown = exact.filter(|e| e.iter().all(presentable));
    if let Some(e) = &shown {
        a.lines
            .push(Line::exact(Expr::Tuple(e.clone())).name(name.clone()));
    }
    if !shown.is_some_and(|e| e.iter().all(plain)) {
        let v = x.iter().map(|x| Expr::real(*x)).collect();
        a.lines
            .push(Line::new(Rel::Approx, Expr::Tuple(v)).name(name));
    }
    a.marks.push(Mark {
        at: x.to_vec(),
        kind,
    });
}

/// Solución única de un sistema lineal con coeficientes racionales.
fn linear(f: &[Expr], names: &[&str]) -> Option<Vec<Vec<Expr>>> {
    let zero = |e: &Expr| {
        names
            .iter()
            .fold(e.clone(), |e, n| e.subst1(n, &Expr::int(0)))
    };
    let mut m = Vec::new();
    let mut b = Vec::new();
    for e in f {
        let mut row = Vec::new();
        for n in names {
            let d = canonical(&calculus::diff(e, n, 1).ok()?);
            d.as_num()?;
            row.push(d);
        }
        m.push(row);
        b.push(vec![canonical(&zero(e).neg())]);
    }
    match exact::solve(&m, &b)? {
        exact::Solution::Unique(x) => Some(vec![x.into_iter().flatten().collect()]),
        exact::Solution::None => Some(Vec::new()),
        exact::Solution::Infinite { .. } => None,
    }
}

/// Coordenadas exactas de una solución numérica, si son sencillas y cumplen
/// todas las ecuaciones.
fn exact_point(f: &[Expr], names: &[&str], p: &nonlinear::Point) -> Option<Vec<Expr>> {
    let g: Vec<Vec<Expr>> = p.at.iter().map(|x| solve::guesses(*x, p.error)).collect();
    if g.iter().any(Vec::is_empty) {
        return None;
    }
    let mut at = vec![0usize; g.len()];
    for _ in 0..64 {
        let e: Vec<Expr> = at.iter().zip(&g).map(|(i, g)| g[*i].clone()).collect();
        let on = |f: &Expr| {
            let v = f.subst(&|n| names.iter().position(|m| *m == n).map(|i| e[i].clone()));
            canonical(&v).is_zero() || tidy(&v).is_zero()
        };
        if f.iter().all(on) {
            return Some(e);
        }
        let mut k = 0;
        loop {
            at[k] += 1;
            if at[k] < g[k].len() {
                break;
            }
            at[k] = 0;
            k += 1;
            if k == g.len() {
                return None;
            }
        }
    }
    None
}

fn equation(
    a: &mut Answer,
    s: &Study,
    f: &Expr,
    r: [f64; 2],
    left: &Expr,
    ctl: &Control,
) -> Result<(), Msg> {
    let x = &*s.vars[0];
    if f.is_zero() {
        a.lines.push(Line::text(S::AlwaysTrue));
        return Ok(());
    }
    if !f.has_var(x) {
        a.lines.push(Line::text(S::NeverTrue));
        return Ok(());
    }
    let given = !s.over.is_empty();
    let found = solve::zeros(f, x, r);
    let inside = |v: f64| v >= r[0] - 1e-12 && v <= r[1] + 1e-12;
    // Exactas; dentro de la región si se ha dado una.
    let mut list: Vec<(f64, f64, Option<Expr>, bool)> = found
        .roots
        .iter()
        .filter_map(|e| Some((number(e)?, 0.0, Some(e.clone()), false)))
        .filter(|e| !given || inside(e.0))
        .collect();
    let mut partial = false;
    if !found.complete {
        let c = Curve1::new(f, x, &|_| None)?;
        let n = roots::roots(&c, r[0], r[1], ctl);
        partial = n.partial;
        for q in n.roots {
            let known = list
                .iter()
                .any(|e| (e.0 - q.x).abs() <= (8.0 * q.error).max(1e-7 * (1.0 + q.x.abs())));
            if known {
                continue;
            }
            let exact = solve::guesses(q.x, q.error).into_iter().find(|e| {
                let v = f.subst1(x, e);
                canonical(&v).is_zero() || tidy(&v).is_zero()
            });
            list.push((q.x, q.error, exact, q.touches));
        }
        list.sort_by(|p, q| p.0.total_cmp(&q.0));
    }
    let l = mathaxis_core::Program::one(left, &[x])?;
    let lb = l.bind(&|_| None);
    let mut lv = lb.evaluator();
    let only = list.len() == 1;
    for (k, (v, e, exact, touches)) in list.iter().enumerate() {
        let name = if only { Expr::var(x) } else { sub(x, k) };
        let dress = |l: Line| {
            let l = l.name(name.clone());
            if *touches {
                l.label(S::DoubleRoot)
            } else {
                l
            }
        };
        match exact {
            _ if k >= MOST => {}
            Some(_) => both(a, exact.clone(), *v, &dress),
            None => a.lines.push(dress(Line::approx(*v).error(*e))),
        }
        a.marks.push(Mark {
            at: vec![*v, lv.at(&[*v])],
            kind: MarkKind::Cross,
        });
    }
    more(a, list.len());
    if list.is_empty() {
        a.lines.push(Line::text(if partial {
            S::NoneFoundPartial
        } else if found.complete && !given {
            S::NoRealSolution
        } else {
            S::NoSolutionHere
        }));
    }
    if found.complex > 0 && !given {
        a.notes
            .push(Msg::with(S::ComplexToo, [found.complex.to_string()]));
    }
    if !found.complete || given {
        a.notes.push(region_note(&s.vars, &[r]));
    }
    if partial && !list.is_empty() {
        a.notes.push(S::MaybeMore.into());
    }
    Ok(())
}

fn polyroots(a: &mut Answer, s: &Study, value: Value) -> Result<(), Msg> {
    let x = &*s.vars[0];
    let f = canonical(&with_values(&s.f[0], &|n| {
        if n == x {
            None
        } else {
            value(n)
        }
    }));
    let not = || Msg::with(S::NotPolynomial, [f.to_string(), x.to_owned()]);
    let c = mathaxis_core::simplify::poly_coefs(&f, x);
    let c: Vec<f64> = match &c {
        Some(c) => c.iter().map(|c| c.to_f64()).collect(),
        None => return Err(not()),
    };
    if c.len() < 2 || c.len() > 41 {
        return Err(not());
    }
    let exact = mathaxis_core::simplify::poly_coefs(&f, x)
        .and_then(|c| rational::exact_roots(&c))
        .filter(|r| r.complete);
    let numeric = rational::complex_roots(&c).ok_or_else(failed)?;
    let mut k = 0;
    if let Some(r) = exact {
        for (e, m) in r.roots {
            let v = complex_value(&e);
            let dress = |l: Line| {
                let l = l.name(sub(x, k));
                if m > 1 {
                    l.label(Msg::with(S::Multiplicity, [m.to_string()]))
                } else {
                    l
                }
            };
            a.lines.push(dress(Line::exact(e.clone())));
            if let Some(v) = v {
                if !plain(&e) {
                    a.lines.push(dress(Line::new(Rel::Approx, complex(v))));
                }
                a.marks.push(Mark {
                    at: vec![v.0, v.1],
                    kind: MarkKind::Root,
                });
            }
            k += 1;
        }
    } else {
        let mut v: Vec<C64> = numeric.iter().map(|z| (z.0, z.1)).collect();
        v.sort_by(|p, q| {
            let near = (p.0 - q.0).abs() < 1e-9 * (1.0 + p.0.abs());
            if near {
                q.1.total_cmp(&p.1)
            } else {
                p.0.total_cmp(&q.0)
            }
        });
        for z in v {
            let clean = |x: f64, o: f64| {
                if x.abs() < 1e-14 * (1.0 + o.abs()) {
                    0.0
                } else {
                    x
                }
            };
            let z = (clean(z.0, z.1), clean(z.1, z.0));
            a.lines
                .push(Line::new(Rel::Approx, complex(z)).name(sub(x, k)));
            a.marks.push(Mark {
                at: vec![z.0, z.1],
                kind: MarkKind::Root,
            });
            k += 1;
        }
    }
    a.notes.push(S::ComplexPlane.into());
    Ok(())
}

/// Valor de `a + b i`.
fn complex_value(e: &Expr) -> Option<C64> {
    let at = |i: f64| eval_const(e, &|n| (n == "i").then_some(i)).ok();
    let re = at(0.0)?;
    Some((re, at(1.0)? - re))
}

// ----------------------------------------------------------- varias variables

/// Hessiana, o cualquier matriz de expresiones, en un punto.
fn at_point(m: &Mat, names: &[Sym], x: &[f64], value: Value) -> Result<Dense, Msg> {
    let v = |n: &str| match names.iter().position(|m| **m == *n) {
        Some(i) => Some(x[i]),
        None => value(n),
    };
    m.iter()
        .map(|r| r.iter().map(|e| eval_const(e, &v)).collect())
        .collect()
}

/// Clase de un punto crítico según los autovalores de su hessiana.
fn classify(h: &Dense) -> (S, MarkKind) {
    let Some(e) = linalg::eigen(h) else {
        return (S::HessianFails, MarkKind::Contact);
    };
    let big = e.values.iter().fold(0.0f64, |m, v| m.max(v.0.abs()));
    let v: Vec<f64> = e.values.iter().map(|v| v.0).collect();
    let tol = 1e-7 * big.max(1e-12);
    if v.iter().all(|x| *x > tol) {
        (S::LocalMinimum, MarkKind::Min)
    } else if v.iter().all(|x| *x < -tol) {
        (S::LocalMaximum, MarkKind::Max)
    } else if v.iter().any(|x| *x > tol) && v.iter().any(|x| *x < -tol) {
        (S::SaddlePoint, MarkKind::Saddle)
    } else {
        (S::HessianFails, MarkKind::Contact)
    }
}

/// Soluciones exactas o numéricas de un sistema en la región del estudio.
fn system(
    a: &mut Answer,
    f: &[Expr],
    s: &Study,
    value: Value,
    ctl: &Control,
) -> Result<Vec<(Vec<f64>, Option<Vec<Expr>>)>, Msg> {
    let r = region(s, value)?;
    let names: Vec<&str> = s.vars.iter().map(|v| &**v).collect();
    let f: Vec<Expr> = f
        .iter()
        .map(|e| {
            canonical(&with_values(e, &|n| {
                if names.contains(&n) {
                    None
                } else {
                    value(n)
                }
            }))
        })
        .collect();
    let inside = |p: &[Expr]| {
        p.iter()
            .zip(&r)
            .all(|(e, r)| number(e).is_some_and(|x| x >= r[0] && x <= r[1]))
    };
    let exact = match f.len() {
        1 => {
            let z = solve::zeros(&f[0], names[0], r[0]);
            z.complete
                .then(|| z.roots.into_iter().map(|e| vec![e]).collect::<Vec<_>>())
        }
        2 if names.len() == 2 => solve::pair(&f[0], &f[1], [names[0], names[1]], [r[0], r[1]])
            .map(|p| p.into_iter().map(|p| p.to_vec()).collect()),
        _ => None,
    };
    if let Some(mut e) = exact {
        if !s.over.is_empty() {
            e.retain(|p| inside(p));
            a.notes.push(region_note(&s.vars, &r));
        }
        return Ok(e
            .into_iter()
            .map(|p| {
                (
                    p.iter().map(|e| number(e).unwrap_or(f64::NAN)).collect(),
                    Some(p),
                )
            })
            .collect());
    }
    let found = nonlinear::solve(&f, &s.vars, &r, value, ctl)?;
    a.notes.push(region_note(&s.vars, &r));
    if found.crowded {
        a.notes.push(S::ManySolutions.into());
        return Ok(Vec::new());
    }
    if found.partial {
        a.notes.push(S::MaybeMore.into());
    }
    Ok(found
        .points
        .iter()
        .map(|p| (p.at.clone(), exact_point(&f, &names, p)))
        .collect())
}

/// Punto con el valor de la función, su clase y su marca en el dibujo.
fn study_point(
    a: &mut Answer,
    s: &Study,
    (x, exact): (Vec<f64>, Option<Vec<Expr>>),
    class: (S, MarkKind),
    value: Value,
) -> Result<(), Msg> {
    let with = |n: &str| match s.vars.iter().position(|v| **v == *n) {
        Some(i) => Some(x[i]),
        None => value(n),
    };
    let y = eval_const(&s.f[0], &with)?;
    let full = exact.and_then(|e| {
        let f = with_values(&s.f[0], &|n| {
            if s.vars.iter().any(|v| **v == *n) {
                None
            } else {
                value(n)
            }
        });
        let v = tidy(&f.subst(&|n| s.vars.iter().position(|v| **v == *n).map(|i| e[i].clone())));
        let mut e = e;
        e.push(v);
        e.iter().all(presentable).then_some(e)
    });
    let mut v = x.clone();
    v.push(y);
    if let Some(e) = &full {
        v = e.iter().map(|e| number(e).unwrap_or(f64::NAN)).collect();
        a.lines
            .push(Line::exact(Expr::Tuple(e.clone())).label(class.0));
    }
    if !full.is_some_and(|e| e.iter().all(plain)) {
        let t = v.iter().map(|x| Expr::real(*x)).collect();
        a.lines
            .push(Line::new(Rel::Approx, Expr::Tuple(t)).label(class.0));
    }
    // Con dos variables o menos, sobre la gráfica; con tres, en el punto.
    a.marks.push(Mark {
        at: if s.dim == Some(x.len()) { x } else { v },
        kind: class.1,
    });
    Ok(())
}

/// Si la búsqueda no se limitó a una región, no los hay en ningún sitio.
fn none_critical(a: &Answer) -> Line {
    Line::text(if a.notes.iter().any(|n| n.id == S::SearchedIn) {
        S::NoCritical
    } else {
        S::NoCriticalAtAll
    })
}

fn critical(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    let f = &s.f[0];
    let d: Vec<Expr> = s
        .vars
        .iter()
        .map(|v| calculus::diff(f, v, 1))
        .collect::<Result<_, _>>()?;
    let h = hessian(f, &s.vars)?;
    let points = system(a, &d, s, value, ctl)?;
    if points.is_empty() {
        a.lines.push(none_critical(a));
        return Ok(());
    }
    for p in points {
        let class = classify(&at_point(&h, &s.vars, &p.0, value)?);
        study_point(a, s, p, class, value)?;
    }
    Ok(())
}

fn lagrange(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    let n = s.vars.len();
    let grad = |f: &Expr| -> Result<Vec<Expr>, Msg> {
        s.vars.iter().map(|v| calculus::diff(f, v, 1)).collect()
    };
    let d: Vec<Vec<Expr>> = s.f.iter().map(grad).collect::<Result<_, _>>()?;
    let mut eqs: Vec<Expr> = s.f[1..].to_vec();
    let det2 = |a: &[Expr], b: &[Expr], i: usize, j: usize| {
        prod(vec![a[i].clone(), b[j].clone()]).sub(prod(vec![a[j].clone(), b[i].clone()]))
    };
    // Gradientes dependientes, sin necesidad de los multiplicadores.
    match (n, s.f.len() - 1) {
        (2, 1) => eqs.push(det2(&d[0], &d[1], 0, 1)),
        (3, 1) => eqs.extend(geo::cross(&d[0], &d[1])),
        (3, 2) => eqs.push(geo::dot(&d[0], &geo::cross(&d[1], &d[2]))),
        _ => {}
    }
    let eqs: Vec<Expr> = eqs.iter().map(canonical).filter(|e| !e.is_zero()).collect();
    let points = system(a, &eqs, s, value, ctl)?;
    if points.is_empty() {
        a.lines.push(none_critical(a));
        return Ok(());
    }
    let hs: Vec<Mat> =
        s.f.iter()
            .map(|f| hessian(f, &s.vars))
            .collect::<Result<_, _>>()?;
    for p in points {
        let g = at_point(&d, &s.vars, &p.0, value)?;
        // λ por mínimos cuadrados: ∇f = Σ λ ∇g.
        let m = g.len() - 1;
        let at: Dense = (0..n).map(|i| (1..=m).map(|k| g[k][i]).collect()).collect();
        let b: Dense = (0..n).map(|i| vec![g[0][i]]).collect();
        let lambda: Vec<f64> = match linalg::solve(&at, &b) {
            Some(
                linalg::Solution::Unique(x)
                | linalg::Solution::Infinite { x, .. }
                | linalg::Solution::None { x, .. },
            ) => x.iter().map(|r| r[0]).collect(),
            None => vec![0.0; m],
        };
        // Hessiana del lagrangiano sobre el espacio tangente a la restricción.
        let mut h = at_point(&hs[0], &s.vars, &p.0, value)?;
        for (k, l) in lambda.iter().enumerate() {
            let q = at_point(&hs[k + 1], &s.vars, &p.0, value)?;
            for i in 0..n {
                for j in 0..n {
                    h[i][j] -= l * q[i][j];
                }
            }
        }
        let rows: Dense = g[1..].to_vec();
        let t = linalg::null_space(&rows);
        let class = if t.len() != n - m {
            (S::HessianFails, MarkKind::Contact)
        } else {
            let k: Dense = t
                .iter()
                .map(|u| {
                    t.iter()
                        .map(|v| {
                            (0..n)
                                .map(|i| (0..n).map(|j| u[i] * h[i][j] * v[j]).sum::<f64>())
                                .sum()
                        })
                        .collect()
                })
                .collect();
            classify(&k)
        };
        let exact_at = p.1.clone();
        study_point(a, s, p, class, value)?;
        let exact = (m == 1)
            .then(|| multiplier(&d, &s.vars, exact_at.as_deref()?, value))
            .flatten();
        let big = lambda.iter().fold(1.0f64, |m, l| m.max(l.abs()));
        for (k, l) in lambda.iter().enumerate() {
            let l = if l.abs() < 1e-13 * big { 0.0 } else { *l };
            let name = if m == 1 {
                Expr::var("λ")
            } else {
                sub("λ", k)
            };
            both(a, exact.clone(), l, &|l| l.name(name.clone()));
        }
    }
    Ok(())
}

/// `∇f = λ ∇g` en un punto exacto.
fn multiplier(d: &[Vec<Expr>], names: &[Sym], p: &[Expr], value: Value) -> Option<Expr> {
    let at = |e: &Expr| {
        let e = with_values(e, &|n| {
            if names.iter().any(|m| **m == *n) {
                None
            } else {
                value(n)
            }
        });
        canonical(&e.subst(&|n| names.iter().position(|m| **m == *n).map(|i| p[i].clone())))
    };
    let (i, g) = d[1]
        .iter()
        .map(at)
        .enumerate()
        .find(|(_, g)| number(g).is_some_and(|x| x.abs() > 1e-9))?;
    Some(tidy(&prod(vec![at(&d[0][i]), g.recip()])))
}

/// Recorrido del descenso por gradiente: punto y valor en cada paso.
pub fn descent_path(s: &Study, value: Value) -> Result<Vec<Vec<f64>>, Msg> {
    let k = s.vars.len();
    let names: Vec<&str> = s.vars.iter().map(|v| &**v).collect();
    let mut e = vec![s.f[0].clone()];
    for v in &names {
        e.push(calculus::diff(&s.f[0], v, 1)?);
    }
    let p = mathaxis_core::Program::new(&e.iter().collect::<Vec<_>>(), &names)?;
    let b = p.bind(value);
    let mut ev = b.evaluator();
    let mut x: Vec<f64> = s.at[..k]
        .iter()
        .map(|e| eval_const(e, value))
        .collect::<Result<_, _>>()?;
    let h = eval_const(&s.at[k], value)?;
    let n = whole(&s.at[k + 1], value)?.clamp(0, 10_000);
    let mut out = Vec::new();
    let mut y = vec![0.0; k + 1];
    for _ in 0..=n {
        ev.eval(&x, &mut y);
        if !y[0].is_finite() || x.iter().any(|v| !v.is_finite()) {
            break;
        }
        let mut q = x.clone();
        q.push(y[0]);
        out.push(q);
        for i in 0..k {
            x[i] -= h * y[i + 1];
        }
    }
    Ok(out)
}

fn descent(a: &mut Answer, s: &Study, value: Value) -> Result<(), Msg> {
    let v = descent_path(s, value)?;
    let k = s.vars.len();
    let n = whole(&s.at[k + 1], value)?.clamp(0, 10_000) as usize;
    let Some(p) = v.last() else {
        a.lines.push(Line::text(S::NotDefined));
        return Ok(());
    };
    let t = |v: &[f64]| Expr::Tuple(v.iter().map(|x| Expr::real(*x)).collect());
    let end = if k == 1 { Expr::real(p[0]) } else { t(&p[..k]) };
    a.lines.push(
        Line::new(Rel::Approx, end).label(Msg::with(S::AfterSteps, [(v.len() - 1).to_string()])),
    );
    a.lines.push(Line::approx(p[k]).label(S::FunctionValue));
    if let [.., q, _] = &v[..] {
        let step = (0..k).map(|i| (p[i] - q[i]).powi(2)).sum::<f64>().sqrt();
        a.lines.push(Line::approx(step).label(S::LastStep));
        if p[k] > q[k] + 1e-12 * q[k].abs() {
            a.notes.push(S::DescentRises.into());
        }
    }
    if v.len() <= n {
        a.notes.push(S::DescentLost.into());
    }
    a.marks.push(Mark {
        at: p.clone(),
        kind: MarkKind::Contact,
    });
    Ok(())
}

// ------------------------------------------------------- curvas y superficies

fn over_patches(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    let mut total = quad::Quad {
        value: 0.0,
        error: 0.0,
        status: Status::Converged,
    };
    let mut exact: Option<Vec<Expr>> = Some(Vec::new());
    for p in &s.patches {
        let g = integrand(s, p)?;
        let q = quad::integrate(&g, &p.over, value, ctl)?;
        let mut one = Answer::default();
        integral_lines(&mut one, &g, &p.over, q, value, None);
        exact = match (exact, one.lines.first()) {
            (
                Some(mut v),
                Some(Line {
                    rel: Rel::Eq,
                    body: Body::Expr(e),
                    ..
                }),
            ) => {
                v.push(e.clone());
                Some(v)
            }
            _ => None,
        };
        total.value += q.value;
        total.error += q.error;
        total.status = total.status.max(q.status);
    }
    let sheet = s.patches[0].over.len() == 2;
    let label = match s.op {
        OpKind::Length => S::ArcLength,
        OpKind::Area => S::SurfaceArea,
        OpKind::Flux => S::FluxValue,
        _ if s.f.len() > 1 => S::Circulation,
        _ => S::IntegralValue,
    };
    let exact = exact.map(|v| tidy(&Expr::Add(v))).filter(presentable);
    let dress = |l: Line| l.label(label);
    if exact.is_some() && total.status <= Status::Loose {
        both(a, exact, total.value, &dress);
    } else {
        let (l, n) = quad_line(total);
        a.lines.push(dress(l));
        a.notes.extend(n);
    }
    if s.op == OpKind::Flux {
        a.notes
            .push(if sheet { S::FluxSheet } else { S::FluxCurve }.into());
    }
    Ok(())
}

/// Lo que se integra sobre el parámetro o los parámetros.
fn integrand(s: &Study, p: &Patch) -> Result<Expr, Msg> {
    let vars: Vec<Sym> = p.over.iter().map(|r| r.var.clone()).collect();
    let d = |v: &Sym| -> Result<Vec<Expr>, Msg> {
        p.pos.iter().map(|e| calculus::diff(e, v, 1)).collect()
    };
    let on = |e: &Expr| {
        e.subst(&|n| {
            s.vars
                .iter()
                .position(|v| **v == *n)
                .and_then(|i| p.pos.get(i).cloned())
        })
    };
    let f: Vec<Expr> = s.f.iter().map(on).collect();
    let size = |v: &[Expr]| {
        let q = pythagoras(&Expr::Add(
            v.iter().map(|e| e.clone().pow(Expr::int(2))).collect(),
        ));
        q.pow(Expr::rat(1, 2))
    };
    let a = d(&vars[0])?;
    let out = if vars.len() == 1 {
        match s.op {
            OpKind::Length => size(&a),
            OpKind::Flux => geo::dot(&f, &[a[1].clone(), a[0].clone().neg()]),
            _ if f.len() == 1 => prod(vec![f[0].clone(), size(&a)]),
            _ => geo::dot(&f, &a),
        }
    } else {
        let n = geo::cross(&a, &d(&vars[1])?);
        match s.op {
            OpKind::Area => size(&n),
            OpKind::Flux => geo::dot(&f, &n),
            _ => prod(vec![f[0].clone(), size(&n)]),
        }
    };
    Ok(tidy(&out))
}

/// Triedro en un punto: posición, tangente, normal, binormal, curvatura y
/// torsión.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub at: [f64; 3],
    pub t: [f64; 3],
    pub n: [f64; 3],
    pub b: [f64; 3],
    pub curvature: f64,
    pub torsion: f64,
}

pub fn frame(s: &Study, value: Value) -> Result<Option<Frame>, Msg> {
    let p = &s.patches[0];
    let v = &p.over[0].var;
    let t0 = eval_const(&s.at[0], value)?;
    let with = |n: &str| if *n == **v { Some(t0) } else { value(n) };
    let d = |k: u32| -> Result<[f64; 3], Msg> {
        let mut o = [0.0; 3];
        for (o, e) in o.iter_mut().zip(&p.pos) {
            *o = eval_const(&calculus::diff(e, v, k)?, &with)?;
        }
        Ok(o)
    };
    let (at, a, b, c) = (d(0)?, d(1)?, d(2)?, d(3)?);
    let dot = |u: [f64; 3], v: [f64; 3]| (0..3).map(|i| u[i] * v[i]).sum::<f64>();
    let cross = |u: [f64; 3], v: [f64; 3]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    let speed = dot(a, a).sqrt();
    let w = cross(a, b);
    let size = dot(w, w).sqrt();
    if !(at.iter().chain(&a).chain(&b).all(|x| x.is_finite()) && speed > 0.0) {
        return Ok(None);
    }
    let t = a.map(|x| x / speed);
    let curvature = size / speed.powi(3);
    let straight = size <= 1e-13 * speed * (speed + dot(b, b).sqrt());
    let (b, torsion) = if straight {
        ([0.0; 3], 0.0)
    } else {
        (w.map(|x| x / size), dot(w, c) / (size * size))
    };
    Ok(Some(Frame {
        at,
        t,
        n: cross(b, t),
        b,
        curvature: if straight { 0.0 } else { curvature },
        torsion,
    }))
}

fn bend(a: &mut Answer, s: &Study, value: Value) -> Result<(), Msg> {
    let Some(f) = frame(s, value)? else {
        a.lines.push(Line::text(S::NoFrame));
        return Ok(());
    };
    let n = s.patches[0].pos.len();
    let exact = |o: OpKind| -> Option<Expr> {
        let p = &s.patches[0];
        let v = &p.over[0].var;
        let pos: Vec<Expr> = p
            .pos
            .iter()
            .map(|e| with_values(e, &|m| if *m == **v { None } else { value(m) }))
            .collect();
        let e = mathaxis_core::model::bend(o, &pos, v).ok()?;
        let t = canonical(&with_values(&s.at[0], value));
        Some(tidy(&e.subst1(v, &t))).filter(|e| number(e).is_some())
    };
    let vector = |v: [f64; 3]| {
        Line::new(
            Rel::Approx,
            Expr::Tuple(v[..n].iter().map(|x| Expr::real(clean(*x))).collect()),
        )
    };
    if s.op == OpKind::Frenet {
        a.lines.push(vector(f.at).label(S::Point));
        a.lines.push(vector(f.t).name(Expr::var("T")));
        if f.curvature > 0.0 {
            a.lines.push(vector(f.n).name(Expr::var("N")));
            if n == 3 {
                a.lines.push(vector(f.b).name(Expr::var("B")));
            }
        } else {
            a.notes.push(S::StraightHere.into());
        }
    }
    if s.op != OpKind::Torsion {
        let k = exact(OpKind::Curvature);
        both(a, k.clone(), f.curvature, &|l| {
            l.label(S::CurvatureLabel).name(Expr::var("κ"))
        });
        if f.curvature > 0.0 {
            let r = k.map(|k| tidy(&k.recip()));
            both(a, r, 1.0 / f.curvature, &|l| l.label(S::CurvatureRadius));
        }
    }
    if n == 3 && s.op != OpKind::Curvature {
        both(a, exact(OpKind::Torsion), f.torsion, &|l| {
            l.label(S::TorsionLabel).name(Expr::var("τ"))
        });
    }
    a.marks.push(Mark {
        at: f.at[..n].to_vec(),
        kind: MarkKind::Contact,
    });
    Ok(())
}

fn clean(x: f64) -> f64 {
    if x.abs() < 1e-15 {
        0.0
    } else {
        x
    }
}

// ------------------------------------------------------------ álgebra lineal

/// Base ortonormal por Gram-Schmidt y lo que se descarta por depender de las
/// anteriores.
pub fn gram_schmidt(m: &Dense) -> (Dense, Vec<usize>) {
    let (r, c) = (m.len(), m[0].len());
    let mut q: Dense = Vec::new();
    let mut lost = Vec::new();
    for j in 0..c {
        let v: Vec<f64> = m.iter().map(|r| r[j]).collect();
        let size = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let mut w = v;
        // Dos pasadas conservan la ortogonalidad.
        for _ in 0..2 {
            for u in &q {
                let k: f64 = (0..r).map(|i| u[i] * w[i]).sum();
                (0..r).for_each(|i| w[i] -= k * u[i]);
            }
        }
        let l = w.iter().map(|x| x * x).sum::<f64>().sqrt();
        if l <= 1e-12 * size || size == 0.0 {
            lost.push(j);
        } else {
            q.push(w.iter().map(|x| clean(x / l)).collect());
        }
    }
    (q, lost)
}

/// Componentes principales de una nube: centro, direcciones (de mayor a menor
/// varianza) y varianzas.
pub fn principal(m: &Dense) -> Option<(Vec<f64>, Dense, Vec<f64>)> {
    let (r, c) = (m.len(), m[0].len());
    let mean: Vec<f64> = (0..c)
        .map(|j| m.iter().map(|x| x[j]).sum::<f64>() / r as f64)
        .collect();
    let d: Dense = m
        .iter()
        .map(|x| x.iter().zip(&mean).map(|(x, m)| x - m).collect())
        .collect();
    let s = linalg::svd(&d)?;
    let var = s.s.iter().map(|x| x * x / (r - 1) as f64).collect();
    let dir = (0..s.s.len())
        .map(|k| s.v.iter().map(|r| r[k]).collect())
        .collect();
    Some((mean, dir, var))
}

/// Base del núcleo en columnas.
pub fn null_basis(m: &Mat, value: Value) -> Result<(Option<Vec<Vec<Expr>>>, Dense), Msg> {
    let v = with_values_mat(m, value);
    let (_, n) = dims(m);
    let d = check_dense(m, value)?;
    let exact = matrix::is_exact(&v)
        .then(|| gauss::reduce(&v, n))
        .flatten()
        .map(|r| gauss::kernel(&r, n));
    let numeric = match &exact {
        Some(e) => e
            .iter()
            .map(|v| v.iter().map(|e| number(e).unwrap_or(0.0)).collect())
            .collect(),
        None => linalg::null_space(&d),
    };
    Ok((exact, numeric))
}

/// Columnas de la matriz que forman una base de su imagen.
pub fn column_basis(m: &Mat, value: Value) -> Result<Vec<usize>, Msg> {
    let v = with_values_mat(m, value);
    let (r, n) = dims(m);
    let d = check_dense(m, value)?;
    if let Some(g) = matrix::is_exact(&v).then(|| gauss::reduce(&v, n)).flatten() {
        return Ok(g.pivots);
    }
    let mut keep: Vec<usize> = Vec::new();
    for j in 0..n {
        let part: Dense = (0..r)
            .map(|i| keep.iter().chain([&j]).map(|k| d[i][*k]).collect())
            .collect();
        if linalg::rank(&part) == Some(keep.len() + 1) {
            keep.push(j);
        }
    }
    Ok(keep)
}

/// Forma escalonada reducida numérica con pivote parcial.
fn rref(mut m: Dense) -> Dense {
    let (r, c) = (m.len(), m[0].len());
    let big = m.iter().flatten().fold(0.0f64, |a, x| a.max(x.abs()));
    let mut k = 0;
    for j in 0..c {
        if k == r {
            break;
        }
        let p = (k..r)
            .max_by(|a, b| m[*a][j].abs().total_cmp(&m[*b][j].abs()))
            .unwrap_or(k);
        if m[p][j].abs() <= 1e-12 * big {
            (k..r).for_each(|i| m[i][j] = 0.0);
            continue;
        }
        m.swap(p, k);
        let d = m[k][j];
        m[k].iter_mut().for_each(|x| *x /= d);
        for i in 0..r {
            if i != k {
                let f = m[i][j];
                for l in 0..c {
                    m[i][l] -= f * m[k][l];
                }
                m[i][j] = 0.0;
            }
        }
        k += 1;
    }
    m
}

/// `e^A` por escalado, serie de Taylor y cuadrados sucesivos.
pub fn expm(a: &Dense) -> Dense {
    let n = a.len();
    let big = a
        .iter()
        .map(|r| r.iter().map(|x| x.abs()).sum::<f64>())
        .fold(0.0, f64::max);
    let k = if big > 1.0 {
        big.log2().ceil().clamp(0.0, 1000.0) as i32
    } else {
        0
    };
    let s = 0.5f64.powi(k);
    let x: Dense = a
        .iter()
        .map(|r| r.iter().map(|v| v * s).collect())
        .collect();
    let id = |v: f64| -> Dense {
        (0..n)
            .map(|i| (0..n).map(|j| if i == j { v } else { 0.0 }).collect())
            .collect()
    };
    let (mut sum, mut term) = (id(1.0), id(1.0));
    for j in 1..=22 {
        term = linalg::mul(&term, &x);
        for (r, t) in sum.iter_mut().zip(&mut term) {
            for (r, t) in r.iter_mut().zip(t) {
                *t /= f64::from(j);
                *r += *t;
            }
        }
    }
    for _ in 0..k {
        sum = linalg::mul(&sum, &sum);
    }
    sum
}

fn matrices(a: &mut Answer, s: &Study, value: Value) -> Result<(), Msg> {
    let m = &s.mats[0];
    let v = with_values_mat(m, value);
    let d = check_dense(m, value)?;
    let (rows, cols) = dims(m);
    let rational = matrix::is_exact(&v);
    match s.op {
        OpKind::Rref => match rational.then(|| gauss::reduce(&v, cols)).flatten() {
            Some(r) => {
                a.lines.push(Line::exact(Expr::Matrix(r.rows)));
                a.lines
                    .push(Line::exact(Expr::int(r.pivots.len() as i64)).label(S::RankLabel));
            }
            None => {
                a.lines.push(Line::new(Rel::Approx, reals(&rref(d))));
            }
        },
        OpKind::Null => {
            let (exact, numeric) = null_basis(m, value)?;
            a.lines
                .push(Line::exact(Expr::int(numeric.len() as i64)).label(S::Dimension));
            for (k, w) in numeric.iter().enumerate() {
                let l = match &exact {
                    Some(e) => Line::exact(column(e[k].iter().cloned())),
                    None => Line::new(Rel::Approx, column(w.iter().map(|x| Expr::real(*x)))),
                };
                a.lines.push(l.name(sub("n", k)));
            }
            if numeric.is_empty() {
                a.lines.push(Line::text(S::OnlyZero));
            }
        }
        OpKind::Col => {
            let keep = column_basis(m, value)?;
            a.lines
                .push(Line::exact(Expr::int(keep.len() as i64)).label(S::Dimension));
            for (k, j) in keep.iter().enumerate() {
                let l = if v.iter().all(|r| presentable(&r[*j])) {
                    Line::exact(column(v.iter().map(|r| r[*j].clone())))
                } else {
                    Line::new(Rel::Approx, column(d.iter().map(|r| Expr::real(r[*j]))))
                };
                a.lines.push(l.name(sub("c", k)));
            }
            if keep.is_empty() {
                a.lines.push(Line::text(S::OnlyZero));
            }
        }
        OpKind::GramSchmidt => {
            let (q, lost) = gram_schmidt(&d);
            let exact = (rational && rows <= 4).then(|| exact_gram(&v, &lost));
            for (k, u) in q.iter().enumerate() {
                let e = exact
                    .as_ref()
                    .map(|e| &e[k])
                    .filter(|e| e.iter().all(presentable));
                a.lines.push(
                    match e {
                        Some(e) => Line::exact(column(e.iter().cloned())),
                        None => Line::new(Rel::Approx, column(u.iter().map(|x| Expr::real(*x)))),
                    }
                    .name(sub("q", k)),
                );
            }
            if !lost.is_empty() {
                let l: Vec<String> = lost.iter().map(|j| (j + 1).to_string()).collect();
                a.notes.push(Msg::with(S::DependentColumns, [l.join(", ")]));
            }
        }
        OpKind::Diagonalize => diagonalize(a, &v, &d, rational)?,
        OpKind::Expm => {
            let exact = rational
                .then(|| exact::eigen(&v))
                .flatten()
                .and_then(|e| exact_function(&v, &e));
            let x = expm(&d);
            if !linalg::finite(&x) {
                a.lines.push(Line::text(S::Overflow));
                return Ok(());
            }
            let good = exact.filter(|e| {
                e.iter().flatten().zip(x.iter().flatten()).all(|(e, x)| {
                    presentable(e)
                        && number(e).is_some_and(|v| (v - x).abs() <= 1e-9 * (1.0 + x.abs()))
                })
            });
            if let Some(e) = good {
                let done = e.iter().flatten().all(plain);
                let x = with_reals(&e);
                a.lines.push(Line::exact(Expr::Matrix(e)));
                if !done {
                    a.lines.push(Line::new(Rel::Approx, x));
                }
                return Ok(());
            }
            a.lines.push(Line::new(Rel::Approx, reals(&x)));
        }
        OpKind::ChangeBasis => {
            let w = with_values_mat(&s.mats[1], value);
            let dw = check_dense(&s.mats[1], value)?;
            let inv = linalg::inverse(&d).ok_or(S::NotABasis)?;
            let square = dims(&w) == (rows, rows) && rows > 1;
            let exact = if rational && matrix::is_exact(&w) {
                match matrix::inverse(&v)? {
                    Some(i) => {
                        let c = matrix::product(&i, &w)?;
                        Some(if square { matrix::product(&c, &v)? } else { c })
                    }
                    None => None,
                }
            } else {
                None
            };
            let label = if square { S::MatrixInBasis } else { S::InBasis };
            a.lines.push(
                match exact {
                    Some(e) => Line::exact(Expr::Matrix(e)),
                    None => {
                        let c = linalg::mul(&inv, &dw);
                        let c = if square { linalg::mul(&c, &d) } else { c };
                        Line::new(Rel::Approx, reals(&c))
                    }
                }
                .label(label),
            );
            conditioning(a, &d, true);
        }
        OpKind::Pca => {
            let (mean, dir, var) = principal(&d).ok_or_else(failed)?;
            let t = |v: &[f64]| match v {
                [x] => Expr::real(*x),
                v => Expr::Tuple(v.iter().map(|x| Expr::real(*x)).collect()),
            };
            a.lines
                .push(Line::new(Rel::Approx, t(&mean)).label(S::Centroid));
            let total: f64 = var.iter().sum();
            for (k, (u, l)) in dir.iter().zip(&var).enumerate() {
                a.lines.push(
                    Line::new(Rel::Approx, column(u.iter().map(|x| Expr::real(*x))))
                        .name(sub("p", k)),
                );
                if total > 0.0 {
                    a.lines.push(
                        Line::approx(*l)
                            .label(Msg::with(S::VarianceShare, [fmt_sig(100.0 * l / total, 4)])),
                    );
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// La misma matriz con decimales.
fn with_reals(m: &Mat) -> Expr {
    let x: Dense = m
        .iter()
        .map(|r| r.iter().map(|e| number(e).unwrap_or(f64::NAN)).collect())
        .collect();
    reals(&x)
}

fn exact_gram(v: &Mat, lost: &[usize]) -> Vec<Vec<Expr>> {
    let mut q: Vec<Vec<Expr>> = Vec::new();
    for j in (0..v[0].len()).filter(|j| !lost.contains(j)) {
        let c: Vec<Expr> = v.iter().map(|r| r[j].clone()).collect();
        let mut w = c.clone();
        for u in &q {
            // Los vectores guardados aún no están normalizados.
            let k = prod(vec![geo::dot(&c, u), geo::dot(u, u).recip()]);
            for (w, u) in w.iter_mut().zip(u) {
                *w = canonical(&w.clone().sub(prod(vec![k.clone(), u.clone()])));
            }
        }
        q.push(w);
    }
    q.iter()
        .map(|w| {
            let l = tidy(&geo::dot(w, w)).pow(Expr::rat(-1, 2));
            w.iter()
                .map(|x| tidy(&prod(vec![x.clone(), l.clone()])))
                .collect()
        })
        .collect()
}

/// `P g(D) P⁻¹` con `g` la exponencial, si la matriz es diagonalizable.
fn exact_function(v: &Mat, e: &[exact::Eigenspace]) -> Option<Mat> {
    let n = v.len();
    let columns: Vec<(&Expr, &Vec<Expr>)> = e
        .iter()
        .flat_map(|(l, _, b)| b.iter().map(move |w| (l, w)))
        .collect();
    if columns.len() != n {
        // Con un solo autovalor, `A − λI` es nilpotente y la serie acaba.
        let [(l, ..)] = e else { return None };
        let v = &matrix::sum(v, &matrix::scale(&matrix::identity(n), &l.clone().neg())).ok()?;
        let mut sum = matrix::identity(n);
        let mut term = matrix::identity(n);
        for k in 1..n {
            term = matrix::scale(&matrix::product(&term, v).ok()?, &Expr::rat(1, k as i64));
            sum = matrix::sum(&sum, &term).ok()?;
        }
        let k = Expr::Const(Const::E).pow(l.clone());
        return Some(
            matrix::scale(&sum, &k)
                .iter()
                .map(|r| r.iter().map(tidy).collect())
                .collect(),
        );
    }
    let p: Mat = (0..n)
        .map(|i| columns.iter().map(|c| c.1[i].clone()).collect())
        .collect();
    let g: Mat = (0..n)
        .map(|i| {
            (0..n)
                .map(|j| {
                    if i == j {
                        Expr::Const(Const::E).pow(columns[i].0.clone())
                    } else {
                        Expr::int(0)
                    }
                })
                .collect()
        })
        .collect();
    let i = matrix::inverse(&p).ok()??;
    let r = matrix::product(&matrix::product(&p, &g).ok()?, &i).ok()?;
    Some(
        r.iter()
            .map(|r| {
                r.iter()
                    .map(|e| tidy(&mathaxis_core::simplify::expand(e)))
                    .collect()
            })
            .collect(),
    )
}

fn diagonalize(a: &mut Answer, v: &Mat, d: &Dense, rational: bool) -> Result<(), Msg> {
    let n = d.len();
    let exact: Option<Vec<(Expr, Vec<Expr>)>> = if !rational {
        None
    } else if let Some(e) = exact::eigen(v) {
        if e.iter().map(|x| x.2.len()).sum::<usize>() < n {
            a.lines.push(Line::text(S::NotDiagonalizable));
            return Ok(());
        }
        Some(
            e.into_iter()
                .flat_map(|(l, _, b)| b.into_iter().map(move |w| (l.clone(), w)))
                .collect(),
        )
    } else {
        exact::eigen2(v)
            .filter(|e| e.diagonalizable)
            .map(|e| e.values.iter().cloned().zip(e.vectors).collect::<Vec<_>>())
    };
    a.lines.push(Line::text(S::DiagonalForm));
    let diag = |l: &dyn Fn(usize) -> Expr| -> Expr {
        Expr::Matrix(
            (0..n)
                .map(|i| {
                    (0..n)
                        .map(|j| if i == j { l(i) } else { Expr::int(0) })
                        .collect()
                })
                .collect(),
        )
    };
    let p = |c: &dyn Fn(usize, usize) -> Expr| -> Expr {
        Expr::Matrix((0..n).map(|i| (0..n).map(|k| c(i, k)).collect()).collect())
    };
    if let Some(e) = exact.filter(|e| {
        e.iter()
            .all(|(l, w)| l.size() <= 24 && w.iter().all(|x| x.size() <= 24))
    }) {
        a.lines
            .push(Line::exact(diag(&|i| e[i].0.clone())).name(Expr::var("D")));
        a.lines
            .push(Line::exact(p(&|i, k| e[k].1[i].clone())).name(Expr::var("P")));
        return Ok(());
    }
    let e = linalg::eigen(d).ok_or_else(failed)?;
    if !e.diagonalizable {
        a.lines = vec![Line::text(S::MaybeNotDiagonalizable)];
        return Ok(());
    }
    a.lines
        .push(Line::new(Rel::Approx, diag(&|i| complex(e.values[i]))).name(Expr::var("D")));
    a.lines
        .push(Line::new(Rel::Approx, p(&|i, k| complex(e.vectors[k][i]))).name(Expr::var("P")));
    if e.symmetric {
        a.notes.push(S::OrthogonalBasis.into());
    }
    Ok(())
}
