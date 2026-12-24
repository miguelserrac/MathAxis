//! Datos de las figuras: ecuaciones, radios, áreas, puntos de corte y medidas.

use super::*;
use mathaxis_core::geo::{self, Geo, What};
use mathaxis_geometry::figure::{self, line_length};

/// Zona donde se buscan los cortes de dos figuras sin fin.
const WIDE: [[f64; 2]; 3] = [[-50.0, 50.0]; 3];
/// Soluciones que se enumeran.
const MANY: usize = 12;

struct Sheet<'a> {
    out: Answer,
    value: Value<'a>,
}

impl Sheet<'_> {
    /// Un dato: exacto si es corto y, si no se lee de un vistazo, también su
    /// valor aproximado.
    fn number(&mut self, label: Option<S>, e: &Expr) -> Result<(), Msg> {
        let a = scalar(e, self.value)?;
        for (k, mut l) in a.lines.into_iter().enumerate() {
            l.label = label.filter(|_| k == 0).map(Msg::from);
            self.out.lines.push(l);
        }
        Ok(())
    }

    fn some(&mut self, label: S, e: Option<Expr>) -> Result<(), Msg> {
        e.map_or(Ok(()), |e| self.number(Some(label), &e))
    }

    /// Un punto o un vector en una sola línea; `None` si no existe.
    fn tuple(&self, v: &[Expr]) -> Result<Option<Line>, Msg> {
        let x: Vec<f64> = v
            .iter()
            .map(|e| eval_const(e, self.value))
            .collect::<Result<_, _>>()?;
        if x.iter().any(|x| !x.is_finite()) {
            return Ok(None);
        }
        let e: Vec<Expr> = v
            .iter()
            .map(|e| simplify(&with_values(e, self.value)).expr)
            .collect();
        let neat = |e: &Expr| presentable(e) && e.size() <= 12;
        Ok(Some(if e.iter().all(neat) {
            Line::exact(Expr::Tuple(e))
        } else {
            approx_point(&x)
        }))
    }

    fn vector(&mut self, label: S, v: &[Expr]) -> Result<(), Msg> {
        let l = match self.tuple(v)? {
            Some(l) => l,
            None => Line::text(S::NotDefined),
        };
        self.out.lines.push(l.label(label));
        Ok(())
    }

    fn line(&mut self, p: &[Expr], d: &[Expr]) -> Result<(), Msg> {
        if p.len() == 3 {
            self.vector(S::Point, p)?;
            return self.vector(S::DirectionVector, d);
        }
        let dx = eval_const(&d[0], self.value)?;
        let dy = eval_const(&d[1], self.value)?;
        if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
            self.out.lines.push(Line::text(S::NotDefined));
            return Ok(());
        }
        // `y = m x + b`, o `x = c` si es vertical.
        let (name, e) = if dx == 0.0 {
            ("x", p[0].clone())
        } else {
            let m = Expr::Mul(vec![d[1].clone(), d[0].clone().recip()]);
            let x = Expr::var("x").sub(p[0].clone());
            ("y", Expr::Add(vec![p[1].clone(), Expr::Mul(vec![m, x])]))
        };
        let e = canonical(&mathaxis_core::simplify::expand(&with_values(
            &e, self.value,
        )));
        let l = if e.has_real() || e.size() > 24 {
            let at = |x: f64| {
                eval_const(&e, &|n| {
                    if n == "x" {
                        Some(x)
                    } else {
                        (self.value)(n)
                    }
                })
            };
            let b = at(0.0)?;
            let m = if dx == 0.0 { 0.0 } else { dy / dx };
            Line::new(Rel::Approx, slope_form(b, &[(m, "x", 0.0)]))
        } else {
            Line::exact(e)
        };
        self.out
            .lines
            .push(l.name(Expr::var(name)).label(S::Equation));
        Ok(())
    }
}

fn approx_point(x: &[f64]) -> Line {
    Line::new(
        Rel::Approx,
        Expr::Tuple(x.iter().map(|x| Expr::real(*x)).collect()),
    )
}

/// Coordenadas de un punto construido.
pub(super) fn point(p: &[Expr], value: Value) -> Result<Answer, Msg> {
    let mut s = Sheet {
        out: Answer::default(),
        value,
    };
    let l = s.tuple(p)?.unwrap_or_else(|| Line::text(S::NotDefined));
    // Con raíces, también su valor.
    let radicals =
        matches!(&l.body, Body::Expr(Expr::Tuple(v)) if v.iter().any(|e| e.as_num().is_none()));
    s.out.lines.push(l);
    if radicals {
        let x: Vec<f64> = p
            .iter()
            .map(|e| eval_const(e, value))
            .collect::<Result<_, _>>()?;
        s.out.lines.push(approx_point(&x));
    }
    Ok(s.out)
}

pub(super) fn describe(g: &Geo, value: Value) -> Result<Answer, Msg> {
    let mut s = Sheet {
        out: Answer::default(),
        value,
    };
    match g {
        Geo::Point(p) => return point(p, value),
        Geo::Line {
            span: geo::Span::Segment,
            ..
        } => s.some(S::Length, geo::length(g))?,
        Geo::Line { p, d, .. } => s.line(p, d)?,
        Geo::Circle { c, r, .. } => {
            s.vector(S::Center, c)?;
            s.number(Some(S::Radius), r)?;
        }
        Geo::Sphere { c, r } => {
            s.vector(S::Center, c)?;
            s.number(Some(S::Radius), r)?;
            s.some(S::Volume, geo::volume(g))?;
        }
        Geo::Polygon(_) => {
            s.some(S::Area, geo::area(g))?;
            s.some(S::Perimeter, geo::perimeter(g))?;
        }
        Geo::Cylinder { .. } | Geo::Cone { .. } => {
            s.some(S::Volume, geo::volume(g))?;
            s.some(S::SolidArea, geo::area(g))?;
        }
        Geo::Solid { v, f, .. } => {
            s.some(S::Volume, geo::volume(g))?;
            s.some(S::SolidArea, geo::area(g))?;
            let edges = f.iter().map(Vec::len).sum::<usize>() / 2;
            let n = [v.len(), edges, f.len()].map(|n| n.to_string());
            s.out.notes.push(Msg::with(S::VertexCount, n));
        }
        Geo::Many(l) => many(&mut s, l)?,
        Geo::Meet(a, b) => meet(&mut s, a, b)?,
        Geo::Measure { what, value: e, .. } => {
            s.number(None, e)?;
            if *what == What::Angle {
                let turn = Expr::Mul(vec![
                    e.clone(),
                    Expr::int(180),
                    Expr::Const(mathaxis_core::expr::Const::Pi).recip(),
                ]);
                let d = simplify(&with_values(&turn, value)).expr;
                let unit = |x| Expr::Mul(vec![x, Expr::var("°")]);
                if let Some(x) = eval_const(e, value).ok().filter(|x| x.is_finite()) {
                    s.out.lines.retain(|l| l.rel == Rel::Eq || !terminates(&d));
                    s.out
                        .lines
                        .push(if presentable(&d) && d.as_num().is_some() {
                            Line::exact(unit(d))
                        } else {
                            Line::new(Rel::Approx, unit(Expr::real(x.to_degrees())))
                        });
                }
            }
        }
        Geo::Plane { .. } | Geo::Graph { .. } | Geo::Skin(_) => {}
    }
    Ok(s.out)
}

/// Las soluciones que existen, numeradas como se piden al construir con ellas.
fn many(s: &mut Sheet, l: &[Geo]) -> Result<(), Msg> {
    let lines = matches!(l.first(), Some(Geo::Line { .. }));
    let before = s.out.lines.len();
    for (k, g) in l.iter().enumerate().take(MANY) {
        let start = s.out.lines.len();
        match g {
            Geo::Point(p) => s.out.lines.extend(s.tuple(p)?),
            Geo::Line { p, d, .. } => {
                let f = |v: &[Expr]| {
                    v.iter()
                        .map(|e| eval_const(e, s.value))
                        .collect::<Result<Vec<_>, _>>()
                };
                if f(p)?.iter().chain(&f(d)?).all(|x| x.is_finite()) {
                    s.line(p, d)?;
                }
            }
            _ => {}
        }
        if l.len() > 1 {
            for x in &mut s.out.lines[start..] {
                x.label = Some(Msg::with(S::Numbered, [(k + 1).to_string()]));
            }
        }
    }
    if s.out.lines.len() == before {
        s.out.lines.push(Line::text(if lines {
            S::NoTangents
        } else {
            S::NoIntersection
        }));
    }
    Ok(())
}

fn meet(s: &mut Sheet, a: &Geo, b: &Geo) -> Result<(), Msg> {
    let (fa, fb) = (figure::figure(a, s.value)?, figure::figure(b, s.value)?);
    let bounded = [&fa, &fb]
        .iter()
        .any(|g| figure::occupied(g, s.value).is_some());
    if !bounded {
        s.out.notes.push(S::OpenIntersection.into());
        return Ok(());
    }
    let m = figure::meet(&fa, &fb, s.value, &WIDE)?;
    let mut p = m.points;
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let dim = a.dim();
    let many = p.len() > 1;
    for (k, p) in p.iter().take(MANY).enumerate() {
        // Un cero con el error del método se escribe como cero.
        let q = p.map(|x| if x.abs() < 1e-14 { 0.0 } else { x });
        let l = approx_point(&q[..dim]);
        s.out.lines.push(if many {
            l.label(Msg::with(S::Numbered, [(k + 1).to_string()]))
        } else {
            l
        });
    }
    if !m.curves.is_empty() {
        let l: f64 = m.curves.iter().map(|c| line_length(c)).sum();
        s.out.lines.push(Line::approx(l).label(S::Length));
        if m.curves.len() > 1 {
            s.out
                .notes
                .push(Msg::with(S::CurveCount, [m.curves.len().to_string()]));
        }
    }
    if s.out.lines.is_empty() {
        s.out.lines.push(Line::text(S::NoIntersectionFound));
    }
    Ok(())
}
