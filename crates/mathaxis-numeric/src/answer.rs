//! Resultado de una fila listo para mostrar: líneas con `=` o `≈`, error
//! estimado, avisos y puntos destacados.

pub mod data;
mod figure;
pub mod steps;
pub mod study;

use crate::{
    exact,
    linalg::{self, Dense, C64},
    quad::{self, Status},
    roots::{self, Curve1, ExtremumKind},
    Control,
};
use mathaxis_core::{
    calculus,
    expr::{sym, Branch, Expr, Func, OpKind, Sym},
    matrix::{self, dims, Mat},
    model::{Axis, Calc, Kind},
    num::{fmt_sig, parse_decimal},
    parser::Range,
    print::to_text,
    program::eval_const,
    simplify::{canonical, simplify},
    strings::{Lang, Msg, S},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rel {
    /// Resultado exacto.
    Eq,
    /// Resultado numérico.
    Approx,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Expr(Expr),
    Text(Msg),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub label: Option<Msg>,
    /// Lo que se escribe a la izquierda del signo.
    pub name: Option<Expr>,
    pub rel: Rel,
    pub body: Body,
    pub error: Option<f64>,
}

impl Line {
    fn new(rel: Rel, e: Expr) -> Line {
        Line {
            label: None,
            name: None,
            rel,
            body: Body::Expr(e),
            error: None,
        }
    }
    fn exact(e: Expr) -> Line {
        Line::new(Rel::Eq, e)
    }
    fn approx(x: f64) -> Line {
        Line::new(Rel::Approx, Expr::real(x))
    }
    fn text(m: impl Into<Msg>) -> Line {
        Line {
            body: Body::Text(m.into()),
            ..Line::new(Rel::Eq, Expr::int(0))
        }
    }
    fn label(mut self, m: impl Into<Msg>) -> Line {
        self.label = Some(m.into());
        self
    }
    fn name(mut self, e: Expr) -> Line {
        self.name = Some(e);
        self
    }
    fn error(mut self, e: f64) -> Line {
        self.error = Some(e);
        self
    }

    /// Texto lineal de la línea completa.
    pub fn to_text(&self, l: Lang, decimals: bool) -> String {
        let mut s = String::new();
        if let Some(m) = &self.label {
            s.push_str(&m.text(l));
            s.push_str(": ");
        }
        match &self.body {
            Body::Text(m) => s.push_str(&m.text(l)),
            Body::Expr(e) => {
                if let Some(n) = &self.name {
                    s.push_str(&to_text(n, false));
                    s.push(' ');
                }
                s.push_str(if self.rel == Rel::Eq { "= " } else { "≈ " });
                s.push_str(&to_text(e, decimals && self.rel == Rel::Eq));
                if let Some(e) = self.error {
                    s.push_str(&format!(" ± {}", fmt_sig(e, 2)));
                }
            }
        }
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Contact,
    Root,
    Max,
    Min,
    Cross,
    Saddle,
}

impl MarkKind {
    pub fn name(self) -> S {
        match self {
            MarkKind::Root => S::Root,
            MarkKind::Max => S::Maximum,
            MarkKind::Min => S::Minimum,
            MarkKind::Cross => S::Crossing,
            MarkKind::Contact => S::Contact,
            MarkKind::Saddle => S::SaddlePoint,
        }
    }
}

/// Punto destacado en el dibujo.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub at: Vec<f64>,
    pub kind: MarkKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub lines: Vec<Line>,
    pub notes: Vec<Msg>,
    pub marks: Vec<Mark>,
    /// Los exactos se escriben con decimales, como la entrada.
    pub decimals: bool,
    /// Desarrollo del resultado, si lo dan las reglas.
    pub steps: Vec<steps::Development>,
    /// Parámetros que da un ajuste.
    pub fitted: Vec<(Sym, f64)>,
}

impl Answer {
    pub fn to_text(&self, l: Lang) -> String {
        let lines = self.lines.iter().map(|x| x.to_text(l, self.decimals));
        let notes = self.notes.iter().map(|n| n.text(l));
        lines.chain(notes).collect::<Vec<_>>().join("\n")
    }
}

type Value<'a> = &'a dyn Fn(&str) -> Option<f64>;

/// Valor de un parámetro como número exacto si se escribe con pocas cifras.
fn exact_param(x: f64) -> Expr {
    match parse_decimal(&format!("{x}")) {
        Some(n) if n.is_exact() && format!("{x}").len() <= 14 => Expr::Num(n),
        _ if x < 0.0 => match parse_decimal(&format!("{}", -x)) {
            Some(n) if n.is_exact() && format!("{x}").len() <= 14 => Expr::Num(n.neg()),
            _ => Expr::real(x),
        },
        _ => Expr::real(x),
    }
}

/// Sustituye los parámetros por sus valores.
fn with_values(e: &Expr, value: Value) -> Expr {
    e.subst(&|v| value(v).map(exact_param))
}

fn with_values_mat(m: &Mat, value: Value) -> Mat {
    m.iter()
        .map(|r| {
            r.iter()
                .map(|e| canonical(&with_values(e, value)))
                .collect()
        })
        .collect()
}

/// Exacto y razonablemente corto.
fn presentable(e: &Expr) -> bool {
    !e.has_real() && e.vars().is_empty() && e.size() <= 24
}

/// Se escribe entero con decimales y con las mismas cifras que un resultado.
fn short_decimal(e: &Expr) -> bool {
    e.as_num().is_some() && {
        let s = to_text(e, true);
        !s.contains('/') && s.chars().filter(char::is_ascii_digit).count() <= 7
    }
}

/// Número que se escribe entero con pocas cifras decimales.
fn terminates(e: &Expr) -> bool {
    e.as_num().is_some_and(|n| n.as_int().is_some())
}

fn dense(m: &Mat, value: Value) -> Result<Dense, Msg> {
    m.iter()
        .map(|r| r.iter().map(|e| eval_const(e, value)).collect())
        .collect()
}

fn reals(m: &Dense) -> Expr {
    Expr::Matrix(
        m.iter()
            .map(|r| r.iter().map(|x| Expr::real(*x)).collect())
            .collect(),
    )
}

fn column(v: impl IntoIterator<Item = Expr>) -> Expr {
    Expr::Matrix(v.into_iter().map(|e| vec![e]).collect())
}

/// Número complejo como expresión `a + b i`.
pub fn complex(c: C64) -> Expr {
    let i = Expr::var("i");
    let im = |x: f64| match x {
        1.0 => i.clone(),
        -1.0 => i.clone().neg(),
        x => Expr::Mul(vec![Expr::real(x), i.clone()]),
    };
    match c {
        (a, 0.0) => Expr::real(a),
        (0.0, b) => im(b),
        (a, b) => Expr::Add(vec![Expr::real(a), im(b)]),
    }
}

fn sub(name: &str, k: usize) -> Expr {
    Expr::Var(sym(&format!("{name}_{{{}}}", k + 1)))
}

/// Resultado de una fila; `None` si no tiene nada que calcular.
pub fn answer(
    kind: &Kind,
    decimals: bool,
    value: Value,
    ctl: &Control,
) -> Option<Result<Answer, Msg>> {
    let r = match kind {
        Kind::Value(e) => scalar(e, value),
        Kind::Matrix(m) => matrix_value(m, value),
        Kind::Calc(c) => calc(c, value, ctl),
        Kind::Geo(g) => figure::describe(g, value),
        Kind::Point(p) => figure::point(p, value),
        Kind::Each(k, d) => match &**k {
            Kind::Value(e) => data::elements(e, d, value),
            _ => return None,
        },
        _ => return None,
    };
    Some(r.map(|mut a| {
        a.decimals = decimals;
        a.steps = steps::develop(kind, &a, value);
        if decimals {
            // `= 1.5` ya es su valor: repetirlo con `≈` no añade nada.
            let mut plain = false;
            a.lines.retain(|l| {
                let again = plain && l.rel == Rel::Approx && l.error.is_none();
                plain = l.rel == Rel::Eq && matches!(&l.body, Body::Expr(e) if short_decimal(e));
                !again
            });
        }
        a
    }))
}

fn scalar(e: &Expr, value: Value) -> Result<Answer, Msg> {
    let mut a = Answer::default();
    let x = eval_const(e, value)?;
    let s = simplify(&with_values(e, value)).expr;
    if x.is_nan() {
        a.lines.push(Line::text(S::NotDefined));
        return Ok(a);
    }
    if x.is_infinite() {
        a.lines.push(Line::text(S::Overflow));
        return Ok(a);
    }
    let shown = presentable(&s);
    if shown {
        a.lines.push(Line::exact(s.clone()));
    }
    if !(shown && terminates(&s)) {
        // Una fracción redondea menos: `sin(30°)` da 0.5 y no 0.49999999999999994.
        a.lines
            .push(Line::approx(s.as_num().map_or(x, |n| n.to_f64())));
    }
    Ok(a)
}

fn matrix_value(m: &Mat, value: Value) -> Result<Answer, Msg> {
    let v = with_values_mat(m, value);
    let mut a = Answer::default();
    if v.iter().flatten().all(presentable) {
        a.lines.push(Line::exact(Expr::Matrix(v.clone())));
        let rational = v.iter().flatten().all(|e| e.as_num().is_some());
        if rational {
            return Ok(a);
        }
    }
    let d = dense(m, value)?;
    if !linalg::finite(&d) {
        a.lines = vec![Line::text(S::NotDefined)];
    } else {
        a.lines.push(Line::new(Rel::Approx, reals(&d)));
    }
    Ok(a)
}

/// Lleva un punto numérico a su valor exacto si es sencillo y lo confirma.
fn nice_point(x: f64, error: f64, holds: &dyn Fn(&Expr) -> bool) -> Option<Expr> {
    for d in [1i64, 2, 3, 4, 5, 6, 8, 10, 12, 16, 100, 1000] {
        let n = (x * d as f64).round();
        if n.abs() > 1e9 || (n / d as f64 - x).abs() > (4.0 * error).max(1e-9 * (1.0 + x.abs())) {
            continue;
        }
        let e = Expr::rat(n as i64, d);
        if holds(&e) {
            return Some(e);
        }
    }
    None
}

fn point_line(x: f64, y: f64, exact: Option<(Expr, Expr)>) -> Line {
    match exact {
        Some((x, y)) => Line::exact(Expr::Tuple(vec![x, y])),
        None => Line::new(Rel::Approx, Expr::Tuple(vec![Expr::real(x), Expr::real(y)])),
    }
}

fn status_note(s: Status) -> Option<Msg> {
    Some(match s {
        Status::Converged => return None,
        Status::Loose => S::IntegralLoose.into(),
        Status::Undefined => S::IntegralUndefined.into(),
        Status::Divergent => S::IntegralDivergent.into(),
        Status::Cancelled => S::Cancelled.into(),
    })
}

fn quad_line(q: quad::Quad) -> (Line, Option<Msg>) {
    let note = status_note(q.status);
    match (q.status, note) {
        (Status::Converged, _) => (Line::approx(q.value).error(q.error), None),
        (Status::Loose, n) if q.value.is_finite() => (Line::approx(q.value).error(q.error), n),
        (_, n) => (Line::text(n.unwrap_or(S::NotDefined.into())), None),
    }
}

fn calc(c: &Calc, value: Value, ctl: &Control) -> Result<Answer, Msg> {
    let mut a = Answer::default();
    match c {
        Calc::Symbolic {
            op, result, conds, ..
        } => symbolic(&mut a, *op, result, conds, value),
        Calc::Tangent { f, a: at, line } => {
            let y = || Expr::var("y");
            let x0 = eval_const(at, value)?;
            let d = calculus::diff(f, "x", 1)?;
            let on = |e: &Expr| eval_const(&e.subst1("x", at), value);
            let (y0, m) = (on(f)?, on(&d)?);
            if !(y0.is_finite() && m.is_finite()) {
                return Err(S::NoTangent.into());
            }
            let l = simplify(line).expr;
            if !l.has_real() && l.size() <= 60 {
                a.lines.push(Line::exact(l).name(y()));
            }
            a.lines
                .push(Line::new(Rel::Approx, slope_form(y0, &[(m, "x", x0)])).name(y()));
            a.lines
                .push(value_line(&d.subst1("x", at), m, value).label(S::Slope));
            a.marks.push(Mark {
                at: vec![x0, y0],
                kind: MarkKind::Contact,
            });
        }
        Calc::TangentPlane { f, a: p, b: q, z } => {
            let (x0, y0) = (eval_const(p, value)?, eval_const(q, value)?);
            let on = |e: &Expr| {
                eval_const(
                    &e.subst(&|v| match v {
                        "x" => Some(p.clone()),
                        "y" => Some(q.clone()),
                        _ => None,
                    }),
                    value,
                )
            };
            let z0 = on(f)?;
            let fx = on(&calculus::diff(f, "x", 1)?)?;
            let fy = on(&calculus::diff(f, "y", 1)?)?;
            if !(z0.is_finite() && fx.is_finite() && fy.is_finite()) {
                return Err(S::NoTangent.into());
            }
            let l = simplify(z).expr;
            if !l.has_real() && l.size() <= 60 {
                a.lines.push(Line::exact(l).name(Expr::var("z")));
            }
            let e = slope_form(z0, &[(fx, "x", x0), (fy, "y", y0)]);
            a.lines.push(Line::new(Rel::Approx, e).name(Expr::var("z")));
            a.lines.push(
                Line::new(
                    Rel::Approx,
                    Expr::Tuple(vec![Expr::real(-fx), Expr::real(-fy), Expr::int(1)]),
                )
                .label(S::Normal),
            );
            a.marks.push(Mark {
                at: vec![x0, y0, z0],
                kind: MarkKind::Contact,
            });
        }
        Calc::Complex { re, im } => {
            let exact = |e: &Expr| simplify(&with_values(e, value)).expr;
            let (r, i) = (exact(re), exact(im));
            let (x, y) = (eval_const(re, value)?, eval_const(im, value)?);
            if !(x.is_finite() && y.is_finite()) {
                a.lines.push(Line::text(S::NotDefined));
                return Ok(a);
            }
            let shown = presentable(&r) && presentable(&i);
            if shown {
                a.lines
                    .push(Line::exact(mathaxis_core::complex::join(&r, &i)));
            }
            if !(shown && terminates(&r) && terminates(&i)) {
                a.lines.push(Line::new(Rel::Approx, complex((x, y))));
            }
            let m = mathaxis_core::complex::modulus(&r, &i)?;
            let m = simplify(&m).expr;
            if presentable(&m) {
                a.lines.push(Line::exact(m.clone()).label(S::Modulus));
            }
            if !(presentable(&m) && terminates(&m)) {
                a.lines.push(Line::approx(x.hypot(y)).label(S::Modulus));
            }
            if x != 0.0 || y != 0.0 {
                let t = match mathaxis_core::complex::argument(&r, &i) {
                    Some(t) => Line::exact(t),
                    None => Line::approx(y.atan2(x)),
                };
                a.lines.push(t.label(S::Argument));
            }
        }
        Calc::Integral { f, over } => {
            let q = quad::integrate(f, over, value, ctl)?;
            study::integral_lines(&mut a, f, over, q, value, None);
        }
        Calc::Roots {
            f,
            var,
            a: lo,
            b: hi,
        } => {
            let (lo, hi) = ends(lo, hi, value)?;
            let c = Curve1::new(f, var, value)?;
            let r = roots::roots(&c, lo, hi, ctl);
            let g = with_values(f, value);
            if r.identically_zero {
                a.lines.push(Line::text(S::AlwaysZero));
            } else if r.roots.is_empty() {
                a.lines.push(Line::text(if r.partial {
                    S::NoneFoundPartial
                } else {
                    S::NoRoots
                }));
            }
            for (k, r) in r.roots.iter().enumerate() {
                let zero = |x: &Expr| canonical(&g.subst1(var, x)).is_zero();
                let l = match nice_point(r.x, r.error, &zero) {
                    Some(e) => Line::exact(e),
                    None => Line::approx(r.x).error(r.error),
                };
                let mut l = l.name(sub("x", k));
                if r.touches {
                    l = l.label(S::DoubleRoot);
                }
                a.lines.push(l);
                a.marks.push(Mark {
                    at: vec![r.x, 0.0],
                    kind: MarkKind::Root,
                });
            }
            if r.partial && !r.roots.is_empty() {
                a.notes.push(S::MaybeMore.into());
            }
        }
        Calc::Extrema {
            f,
            var,
            a: lo,
            b: hi,
        } => {
            let (lo, hi) = ends(lo, hi, value)?;
            let e = roots::extrema(f, var, lo, hi, value, ctl)?;
            let g = with_values(f, value);
            let d = calculus::diff(&g, var, 1)?;
            if e.constant {
                a.lines.push(Line::text(S::AlwaysConstant));
            } else if e.points.is_empty() {
                a.lines.push(Line::text(if e.partial {
                    S::NoneFoundPartial
                } else {
                    S::NoExtrema
                }));
            }
            for p in &e.points {
                let zero = |x: &Expr| canonical(&d.subst1(var, x)).is_zero();
                let exact = nice_point(p.x, p.error, &zero).and_then(|x| {
                    let y = canonical(&g.subst1(var, &x));
                    presentable(&y).then_some((x, y))
                });
                let (label, kind) = match p.kind {
                    ExtremumKind::Max => (S::Maximum, MarkKind::Max),
                    ExtremumKind::Min => (S::Minimum, MarkKind::Min),
                };
                a.lines.push(point_line(p.x, p.y, exact).label(label));
                a.marks.push(Mark {
                    at: vec![p.x, p.y],
                    kind,
                });
            }
            if e.partial && !e.points.is_empty() {
                a.notes.push(S::MaybeMore.into());
            }
        }
        Calc::Intersect {
            f,
            g,
            var,
            a: lo,
            b: hi,
        } => {
            let (lo, hi) = ends(lo, hi, value)?;
            let h = f.clone().sub(g.clone());
            let c = Curve1::new(&canonical(&h), var, value)?;
            let fy = Curve1::new(f, var, value)?;
            let r = roots::roots(&c, lo, hi, ctl);
            if r.identically_zero {
                a.lines.push(Line::text(S::SameFunction));
            } else if r.roots.is_empty() {
                a.lines.push(Line::text(if r.partial {
                    S::NoneFoundPartial
                } else {
                    S::NoCrossings
                }));
            }
            let (h, f) = (with_values(&h, value), with_values(f, value));
            for (k, r) in r.roots.iter().enumerate() {
                let zero = |x: &Expr| canonical(&h.subst1(var, x)).is_zero();
                let exact = nice_point(r.x, r.error, &zero).and_then(|x| {
                    let y = canonical(&f.subst1(var, &x));
                    presentable(&y).then_some((x, y))
                });
                let y = fy.eval(r.x);
                a.lines.push(point_line(r.x, y, exact).name(sub("P", k)));
                a.marks.push(Mark {
                    at: vec![r.x, y],
                    kind: MarkKind::Cross,
                });
            }
            if r.partial && !r.roots.is_empty() {
                a.notes.push(S::MaybeMore.into());
            }
        }
        Calc::Revolve {
            f,
            a: lo,
            b: hi,
            axis,
        } => {
            let (x0, x1) = ends(lo, hi, value)?;
            if *axis == Axis::Y && x0 < 0.0 && x1 > 0.0 {
                return Err(S::RevolveSides.into());
            }
            let x = || Expr::var("x");
            let pi = || Expr::Const(mathaxis_core::expr::Const::Pi);
            let abs = |e: Expr| Expr::func(Func::Abs, e);
            let d = calculus::diff(f, "x", 1)?;
            let arc = Expr::func(
                Func::Sqrt,
                Expr::Add(vec![Expr::int(1), d.pow(Expr::int(2))]),
            );
            let (volume, area) = match axis {
                Axis::X => (
                    Expr::Mul(vec![pi(), f.clone().pow(Expr::int(2))]),
                    Expr::Mul(vec![Expr::int(2), pi(), abs(f.clone()), arc]),
                ),
                Axis::Y => (
                    Expr::Mul(vec![Expr::int(2), pi(), abs(x()), abs(f.clone())]),
                    Expr::Mul(vec![Expr::int(2), pi(), abs(x()), arc]),
                ),
            };
            for (e, label) in [(volume, S::Volume), (area, S::LateralArea)] {
                let over = [Range {
                    var: sym("x"),
                    lo: Expr::real(x0.min(x1)),
                    hi: Expr::real(x0.max(x1)),
                }];
                let (l, n) = quad_line(quad::integrate(&e, &over, value, ctl)?);
                a.lines.push(l.label(label));
                a.notes.extend(n);
            }
        }
        Calc::Contour { levels, count, .. } => {
            if levels.is_empty() {
                a.lines
                    .push(Line::text(Msg::with(S::LevelsAuto, [count.to_string()])));
            } else {
                let v = levels
                    .iter()
                    .map(|l| eval_const(l, value).map(|x| fmt_sig(x, 6)))
                    .collect::<Result<Vec<_>, _>>()?;
                a.lines
                    .push(Line::text(Msg::with(S::LevelsList, [v.join(", ")])));
            }
        }
        Calc::Matrix(op, m) => matrix_op(&mut a, *op, m, value)?,
        Calc::Solve(m, b) => solve(&mut a, m, b, value)?,
        Calc::Transform(m) => transform(&mut a, m, value)?,
        Calc::Study(s) => study::study(&mut a, s, value, ctl)?,
    }
    Ok(a)
}

/// `y₀ + m₁ (x − x₀) + …`, escrita con los números en punto y pendiente.
fn slope_form(y0: f64, terms: &[(f64, &str, f64)]) -> Expr {
    let mut v = Vec::new();
    if y0 != 0.0 {
        v.push(Expr::real(y0));
    }
    for (m, x, x0) in terms {
        if m.abs() < 1e-15 {
            continue;
        }
        let step = if *x0 == 0.0 {
            Expr::var(x)
        } else {
            Expr::Add(vec![Expr::var(x), Expr::real(-x0)])
        };
        v.push(Expr::Mul(vec![Expr::real(*m), step]));
    }
    match v.len() {
        0 => Expr::int(0),
        1 => v.remove(0),
        _ => Expr::Add(v),
    }
}

fn ends(a: &Expr, b: &Expr, value: Value) -> Result<(f64, f64), Msg> {
    let (a, b) = (eval_const(a, value)?, eval_const(b, value)?);
    if a.is_finite() && b.is_finite() && a != b {
        Ok((a, b))
    } else {
        Err(S::FiniteInterval.into())
    }
}

/// Exacto si es corto; si no, el número.
fn value_line(e: &Expr, x: f64, value: Value) -> Line {
    let s = simplify(&with_values(e, value)).expr;
    if presentable(&s) && s.as_num().is_some() {
        Line::exact(s)
    } else {
        Line::approx(x)
    }
}

fn symbolic(
    a: &mut Answer,
    op: OpKind,
    result: &Expr,
    conds: &[mathaxis_core::expr::Cond],
    value: Value,
) {
    // Un parámetro que solo decide cuántos términos hay no aparece en la fórmula.
    let result = &settle(result, value);
    let keep = matches!(op, OpKind::Factor | OpKind::Apart);
    let tidy = |e: &Expr| {
        if keep {
            // La forma pedida es la respuesta.
            return e.clone();
        }
        let mut s = simplify(e);
        s.conds.extend(conds.iter().cloned());
        s.into_expr()
    };
    let e = match result {
        Expr::Tuple(v) => Expr::Tuple(v.iter().map(tidy).collect()),
        Expr::Matrix(m) => Expr::Matrix(m.iter().map(|r| r.iter().map(tidy).collect()).collect()),
        e => tidy(e),
    };
    // Un piecewise sin condiciones no aporta nada.
    let e = match e {
        Expr::Piecewise(br, None) if br.len() == 1 && br[0].conds.is_empty() => {
            let Branch { value, .. } = br[0].clone();
            value
        }
        e => e,
    };
    let rel = if e.has_real() { Rel::Approx } else { Rel::Eq };
    a.lines.push(Line::new(rel, e.clone()));
    // Un resultado sin variables también se da en número.
    let free = e.vars();
    let number = !matches!(e, Expr::Tuple(_) | Expr::Matrix(_))
        && free.iter().all(|v| value(v).is_some())
        && !terminates(&e)
        && !short_decimal(&e);
    if number && rel == Rel::Eq {
        if let Ok(x) = eval_const(&e, value) {
            if x.is_finite() {
                a.lines.push(Line::approx(x));
            }
        }
    }
}

/// Da valor a los parámetros que solo están en condiciones.
fn settle(e: &Expr, value: Value) -> Expr {
    fn walk(e: &Expr, conds: &mut BTreeSet<Sym>, rest: &mut BTreeSet<Sym>) {
        match e {
            Expr::Piecewise(b, o) => {
                for b in b {
                    for c in &b.conds {
                        conds.extend(c.lhs.vars());
                        conds.extend(c.rhs.vars());
                    }
                    walk(&b.value, conds, rest);
                }
                if let Some(o) = o {
                    walk(o, conds, rest);
                }
            }
            Expr::Add(v) | Expr::Mul(v) => v.iter().for_each(|e| walk(e, conds, rest)),
            e => rest.extend(e.vars()),
        }
    }
    let (mut conds, mut rest) = (BTreeSet::new(), BTreeSet::new());
    walk(e, &mut conds, &mut rest);
    let v: Vec<Sym> = conds.difference(&rest).cloned().collect();
    if v.is_empty() {
        return e.clone();
    }
    canonical(&with_values(e, &|n| {
        v.iter().any(|v| **v == *n).then(|| value(n)).flatten()
    }))
}

fn check_dense(m: &Mat, value: Value) -> Result<Dense, Msg> {
    let d = dense(m, value)?;
    if linalg::finite(&d) {
        Ok(d)
    } else {
        Err(S::NotDefined.into())
    }
}

/// Aviso de condicionamiento de una matriz cuadrada.
fn conditioning(a: &mut Answer, d: &Dense, warn: bool) {
    if d.len() != d[0].len() {
        return;
    }
    let Some(c) = linalg::condition(d) else {
        return;
    };
    if c.is_infinite() {
        a.lines.push(Line::text(S::Singular).label(S::Condition));
        return;
    }
    a.lines.push(Line::approx(c).label(S::Condition));
    if warn && c > 1e8 {
        a.notes.push(Msg::with(
            S::IllConditioned,
            [(c.log10().round() as i64).to_string()],
        ));
    }
}

fn failed() -> Msg {
    S::NoConvergence.into()
}

fn matrix_op(a: &mut Answer, op: OpKind, m: &Mat, value: Value) -> Result<(), Msg> {
    let v = with_values_mat(m, value);
    let d = check_dense(m, value)?;
    let rational = matrix::is_exact(&v) && exact::rationals(&v).is_some();
    match op {
        OpKind::Trace => {
            let t = matrix::trace(&v)?;
            let x = (0..d.len()).map(|i| d[i][i]).sum();
            a.lines.push(value_line(&t, x, value));
        }
        OpKind::Det => {
            let e = if rational { matrix::det(&v)? } else { None };
            match e.map(|e| canonical(&e)).filter(presentable) {
                Some(e) => a.lines.push(Line::exact(e)),
                None => {
                    let x = linalg::det(&d).ok_or_else(failed)?;
                    a.lines.push(Line::approx(x));
                    conditioning(a, &d, true);
                }
            }
        }
        OpKind::Inv => {
            let e = if rational { matrix::inverse(&v)? } else { None };
            match e {
                Some(e) => a.lines.push(Line::exact(Expr::Matrix(e))),
                None => {
                    let x = linalg::inverse(&d).ok_or(S::SingularMatrix)?;
                    a.lines.push(Line::new(Rel::Approx, reals(&x)));
                }
            }
            conditioning(a, &d, true);
        }
        OpKind::Rank => match exact::rank(&v).filter(|_| rational) {
            Some(r) => a.lines.push(Line::exact(Expr::int(r as i64))),
            None => {
                let r = linalg::rank(&d).ok_or_else(failed)?;
                a.lines
                    .push(Line::new(Rel::Approx, Expr::int(r as i64)).label(S::NumericRank));
            }
        },
        OpKind::Eig => eig(a, &v, &d, rational)?,
        OpKind::Lu => {
            let l = linalg::lu(&d).ok_or_else(failed)?;
            let n = l.perm.len();
            let p: Mat = (0..n)
                .map(|i| (0..n).map(|j| Expr::int((l.perm[i] == j) as i64)).collect())
                .collect();
            a.lines.push(Line::text(S::LuForm));
            a.lines
                .push(Line::exact(Expr::Matrix(p)).name(Expr::var("P")));
            a.lines
                .push(Line::new(Rel::Approx, reals(&l.l)).name(Expr::var("L")));
            a.lines
                .push(Line::new(Rel::Approx, reals(&l.u)).name(Expr::var("U")));
            conditioning(a, &d, true);
        }
        OpKind::Qr => {
            let (q, r) = linalg::qr(&d).ok_or_else(failed)?;
            a.lines.push(Line::text(S::QrForm));
            a.lines
                .push(Line::new(Rel::Approx, reals(&q)).name(Expr::var("Q")));
            a.lines
                .push(Line::new(Rel::Approx, reals(&r)).name(Expr::var("R")));
        }
        OpKind::Svd => {
            let s = linalg::svd(&d).ok_or_else(failed)?;
            a.lines.push(Line::text(S::SvdForm));
            for (k, x) in s.s.iter().enumerate() {
                a.lines.push(Line::approx(*x).name(sub("σ", k)));
            }
            a.lines
                .push(Line::new(Rel::Approx, reals(&s.u)).name(Expr::var("U")));
            a.lines
                .push(Line::new(Rel::Approx, reals(&s.v)).name(Expr::var("V")));
            conditioning(a, &d, false);
        }
        _ => {}
    }
    Ok(())
}

fn eig(a: &mut Answer, v: &Mat, d: &Dense, rational: bool) -> Result<(), Msg> {
    let e = linalg::eigen(d).ok_or_else(failed)?;
    let two = if rational { exact::eigen2(v) } else { None };
    let mut diagonalizable = e.diagonalizable;
    match two {
        Some(t) => {
            diagonalizable = t.diagonalizable;
            for (k, l) in t.values.iter().enumerate() {
                a.lines.push(Line::exact(l.clone()).name(sub("λ", k)));
                if !terminates(l) {
                    a.lines
                        .push(Line::new(Rel::Approx, complex(e.values[k])).name(sub("λ", k)));
                }
            }
            for (k, w) in t.vectors.iter().enumerate() {
                a.lines
                    .push(Line::exact(column(w.iter().cloned())).name(sub("v", k)));
            }
        }
        None => {
            for (k, l) in e.values.iter().enumerate() {
                a.lines
                    .push(Line::new(Rel::Approx, complex(*l)).name(sub("λ", k)));
            }
            if e.diagonalizable {
                for (k, w) in e.vectors.iter().enumerate() {
                    a.lines.push(
                        Line::new(Rel::Approx, column(w.iter().map(|c| complex(*c))))
                            .name(sub("v", k)),
                    );
                }
            }
        }
    }
    if !diagonalizable {
        a.notes.push(
            if rational && d.len() == 2 {
                S::NotDiagonalizable
            } else {
                S::MaybeNotDiagonalizable
            }
            .into(),
        );
    }
    Ok(())
}

fn solve(a: &mut Answer, m: &Mat, b: &Mat, value: Value) -> Result<(), Msg> {
    let (vm, vb) = (with_values_mat(m, value), with_values_mat(b, value));
    let (dm, db) = (check_dense(m, value)?, check_dense(b, value)?);
    let x = || Expr::var("x");
    let least = |a: &mut Answer, d: &Dense, residual: f64| {
        a.lines.push(
            Line::new(Rel::Approx, reals(d))
                .label(S::LeastSquares)
                .name(x()),
        );
        a.lines.push(Line::approx(residual).label(S::Residual));
    };
    let numeric = linalg::solve(&dm, &db).ok_or_else(failed)?;
    if let Some(e) = exact::solve(&vm, &vb) {
        match e {
            exact::Solution::Unique(s) => {
                a.lines.push(Line::text(S::UniqueSolution));
                a.lines.push(Line::exact(Expr::Matrix(s)).name(x()));
            }
            exact::Solution::Infinite { x: s, kernel } => {
                a.lines.push(Line::text(S::InfiniteSolutions));
                a.lines
                    .push(Line::exact(Expr::Matrix(s)).label(S::Particular).name(x()));
                for (k, v) in kernel.into_iter().enumerate() {
                    a.lines.push(
                        Line::exact(column(v))
                            .label(S::FreeDirection)
                            .name(sub("n", k)),
                    );
                }
            }
            exact::Solution::None => {
                a.lines.push(Line::text(S::NoSolution));
                let (d, r) = match numeric {
                    linalg::Solution::None { x, residual } => (x, residual),
                    linalg::Solution::Unique(x) | linalg::Solution::Infinite { x, .. } => (x, 0.0),
                };
                least(a, &d, r);
            }
        }
    } else {
        match numeric {
            linalg::Solution::Unique(s) => {
                a.lines.push(Line::text(S::UniqueSolution));
                a.lines.push(Line::new(Rel::Approx, reals(&s)).name(x()));
            }
            linalg::Solution::Infinite { x: s, kernel } => {
                a.lines.push(Line::text(S::InfiniteSolutions));
                a.lines.push(
                    Line::new(Rel::Approx, reals(&s))
                        .label(S::Particular)
                        .name(x()),
                );
                for (k, v) in kernel.into_iter().enumerate() {
                    a.lines.push(
                        Line::new(Rel::Approx, column(v.into_iter().map(Expr::real)))
                            .label(S::FreeDirection)
                            .name(sub("n", k)),
                    );
                }
            }
            linalg::Solution::None { x: s, residual } => {
                a.lines.push(Line::text(S::NoSolution));
                least(a, &s, residual);
            }
        }
    }
    conditioning(a, &dm, true);
    Ok(())
}

fn transform(a: &mut Answer, m: &Mat, value: Value) -> Result<(), Msg> {
    let v = with_values_mat(m, value);
    let d = check_dense(m, value)?;
    let (n, _) = dims(m);
    let x = linalg::det(&d).ok_or_else(failed)?;
    let det = matrix::det(&v)?.unwrap_or(Expr::real(x));
    a.lines.push(value_line(&det, x, value).label(if n == 2 {
        S::AreaFactor
    } else {
        S::VolumeFactor
    }));
    let e = linalg::eigen(&d).ok_or_else(failed)?;
    let mut any = false;
    for (l, w) in e.values.iter().zip(&e.vectors) {
        if l.1 != 0.0 {
            continue;
        }
        any = true;
        a.lines.push(
            Line::new(Rel::Approx, column(w.iter().map(|c| Expr::real(c.0))))
                .label(Msg::with(S::EigenDirection, [fmt_sig(l.0, 6)])),
        );
        if !e.diagonalizable && e.values.iter().all(|x| x == l) {
            break;
        }
    }
    if !any {
        a.lines.push(Line::text(S::NoRealDirections));
    }
    let s = linalg::svd(&d).ok_or_else(failed)?;
    for (k, x) in s.s.iter().enumerate() {
        a.lines.push(Line::approx(*x).name(sub("σ", k)));
    }
    Ok(())
}
