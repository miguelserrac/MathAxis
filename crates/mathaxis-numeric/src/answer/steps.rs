//! Desarrollo de los resultados que se obtienen por reglas: derivadas,
//! primitivas y reducción de matrices.

use super::{with_values_mat, Answer, Body, Rel, Value};
use mathaxis_core::{
    calculus,
    expr::{Expr, OpKind, Sym},
    gauss, integrate,
    matrix::{dims, Mat},
    model::{Calc, Kind},
    print::to_text,
    steps::{derivative, Step},
    strings::{Lang, Msg, S},
};

/// Qué se desarrolla y, si hace falta, respecto a qué variable.
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Derivative(Sym),
    Integral(Sym),
    Matrix,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Development {
    pub work: Work,
    pub steps: Vec<Step>,
}

/// Lo que se sustituye en un paso: `u = g(x)`, o las dos partes.
pub fn change(s: &Step) -> Option<String> {
    let t = |e: &Expr| to_text(e, false);
    s.with.as_ref().map(|(a, b)| {
        if s.rule.id == S::RuleParts {
            format!("u = {}, v' = {}", t(a), t(b))
        } else {
            format!("{} = {}", t(a), t(b))
        }
    })
}

impl Development {
    /// Un paso por línea, con sangría según de cuál dependa.
    pub fn to_text(&self, l: Lang) -> Vec<String> {
        let t = |e: &Expr| to_text(e, false);
        self.steps
            .iter()
            .map(|s| {
                let with = change(s).map(|c| format!(" ({c})")).unwrap_or_default();
                let from = match (&s.from, &self.work) {
                    (Some(f), Work::Derivative(x)) => format!("d/d{x}({}) = ", t(f)),
                    (Some(f), Work::Integral(x)) => format!("∫ {} d{x} = ", t(f)),
                    (Some(f), Work::Matrix) => format!("{} = ", t(f)),
                    (None, _) => String::new(),
                };
                format!(
                    "{}{}{with}: {from}{}",
                    "  ".repeat(s.depth),
                    s.rule.text(l),
                    t(&s.to)
                )
            })
            .collect()
    }
}

fn plain(rule: impl Into<Msg>, to: Expr) -> Step {
    Step {
        depth: 0,
        rule: rule.into(),
        from: None,
        to,
        with: None,
    }
}

/// Derivadas sucesivas de cada componente.
fn derivatives(f: &Expr, x: &Sym, order: u32) -> Vec<Development> {
    let parts = match f {
        Expr::Tuple(v) => v.clone(),
        Expr::Matrix(_) => return Vec::new(),
        e => vec![e.clone()],
    };
    let mut out = Vec::new();
    for mut f in parts {
        for _ in 0..order {
            let (Ok(steps), Ok(next)) = (derivative(&f, x), calculus::diff(&f, x, 1)) else {
                break;
            };
            out.push(Development {
                work: Work::Derivative(x.clone()),
                steps,
            });
            f = next;
        }
    }
    out
}

fn primitive(f: &Expr, x: &Sym) -> Option<Development> {
    let p = integrate::cached(f, x)?;
    let mut steps = p.steps;
    // El primer paso cubre toda la función: su resultado es el que se enseña.
    match steps.first_mut() {
        Some(s) if s.depth == 0 => s.to = p.expr,
        _ => steps.push(plain(S::RuleTable, p.expr)),
    }
    Some(Development {
        work: Work::Integral(x.clone()),
        steps,
    })
}

fn reduction(m: &Mat, cols: usize, first: S) -> Option<(Development, Expr)> {
    let r = gauss::reduce(m, cols)?;
    let mut steps = vec![plain(first, Expr::Matrix(m.clone()))];
    if r.steps.is_empty() && r.rows != *m {
        return None;
    }
    steps.extend(r.steps);
    let d = Development {
        work: Work::Matrix,
        steps,
    };
    Some((d, r.scale))
}

pub fn develop(kind: &Kind, a: &Answer, value: Value) -> Vec<Development> {
    let Kind::Calc(c) = kind else {
        return Vec::new();
    };
    let one = |m: &Mat| {
        let v = with_values_mat(m, value);
        reduction(&v, dims(&v).1, S::StartMatrix).map(|r| r.0)
    };
    match &**c {
        Calc::Symbolic {
            of: Some((f, x, n)),
            ..
        } => derivatives(f, x, *n),
        Calc::Study(s) => match s.op {
            OpKind::Integral => primitive(&s.f[0], &s.vars[0]).into_iter().collect(),
            OpKind::Rref | OpKind::Null | OpKind::Col => {
                s.mats.first().and_then(one).into_iter().collect()
            }
            _ => Vec::new(),
        },
        Calc::Integral { f, over } if over.len() == 1 => {
            // Sin valor exacto, la primitiva no llega a usarse.
            let Some(exact) = a.lines.iter().find_map(|l| match &l.body {
                Body::Expr(e) if l.rel == Rel::Eq => Some(e.clone()),
                _ => None,
            }) else {
                return Vec::new();
            };
            let Some(mut d) = primitive(f, &over[0].var) else {
                return Vec::new();
            };
            let ends = [&over[0].hi, &over[0].lo].map(|e| to_text(e, false));
            d.steps.push(plain(Msg::with(S::RuleBarrow, ends), exact));
            vec![d]
        }
        Calc::Matrix(op, m) => match op {
            OpKind::Rank => one(m).into_iter().collect(),
            OpKind::Det => {
                let v = with_values_mat(m, value);
                let Some((mut d, scale)) = reduction(&v, v.len(), S::StartMatrix) else {
                    return Vec::new();
                };
                d.steps.push(plain(S::RulePivots, scale));
                vec![d]
            }
            OpKind::Inv => {
                let v = with_values_mat(m, value);
                let wide = gauss::with_identity(&v);
                reduction(&wide, v.len(), S::WithIdentity)
                    .map(|r| r.0)
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        },
        Calc::Solve(m, b) => {
            let (m, b) = (with_values_mat(m, value), with_values_mat(b, value));
            if m.len() != b.len() {
                return Vec::new();
            }
            let cols = dims(&m).1;
            let wide: Mat = m
                .into_iter()
                .zip(b)
                .map(|(mut r, t)| {
                    r.extend(t);
                    r
                })
                .collect();
            reduction(&wide, cols, S::Augmented)
                .map(|r| r.0)
                .into_iter()
                .collect()
        }
        _ => Vec::new(),
    }
}
