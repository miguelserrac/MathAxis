//! Respuestas sobre datos: ajustes, histogramas, interpolación, listas y
//! distribuciones de probabilidad.

use super::*;
use crate::{
    chart::{histogram, Dist, Histogram, MAX_BINS},
    fit::{self, Fit},
};
use mathaxis_core::{
    data::{interpolate, segments, sorted},
    model::{columnar, length, Mode, Series, Study},
};

/// Número con `n` cifras significativas.
fn rounded(x: f64, n: usize) -> f64 {
    format!("{x:.*e}", n - 1).parse().unwrap_or(x)
}

pub fn regression(a: &mut Answer, s: &Study, value: Value, ctl: &Control) -> Result<(), Msg> {
    let r = fit::cached(s, value, ctl);
    let f: &Fit = r.as_ref().as_ref().map_err(Clone::clone)?;
    let error = |k: usize| f.errors.as_ref().map(|e| e[k]);
    if !f.converged {
        a.notes.push(S::FitNotConverged.into());
    }
    for (k, (n, x)) in f.names.iter().zip(&f.values).enumerate() {
        let mut l = Line::approx(rounded(*x, 10)).name(Expr::Var(n.clone()));
        l.error = error(k);
        a.lines.push(l);
        a.fitted.push((n.clone(), *x));
    }
    if let Some(r2) = f.r2 {
        a.lines
            .push(Line::approx(r2).name(Expr::var("R").pow(Expr::int(2))));
    }
    if let Some(d) = f.deviation {
        a.lines.push(Line::approx(d).label(S::FitDeviation));
    }
    if f.errors.is_some() {
        a.notes
            .push(Msg::with(S::FitErrors, [f.points.to_string()]));
    } else if !f.dependent && f.converged {
        a.notes
            .push(Msg::with(S::FitExactCount, [f.points.to_string()]));
    }
    if f.dependent {
        a.notes.push(S::FitDependent.into());
    }
    if f.skipped > 0 {
        a.notes
            .push(Msg::with(S::RowsSkipped, [f.skipped.to_string()]));
    }
    Ok(())
}

/// Valores finitos de la lista de un estudio.
fn list(e: &Expr, data: &[Series], value: Value) -> Result<Vec<f64>, Msg> {
    let mut v = columnar(&[e], data, length(data), value)?.remove(0);
    v.retain(|x| x.is_finite());
    Ok(v)
}

pub fn bins(s: &Study, value: Value) -> Result<Histogram, Msg> {
    let v = list(&s.f[0], &s.data, value)?;
    let n = match s.at.first() {
        Some(e) => {
            let n = eval_const(e, value)?.round();
            if !(1.0..=MAX_BINS as f64).contains(&n) {
                return Err(Msg::with(S::BadBins, [MAX_BINS.to_string()]));
            }
            Some(n as usize)
        }
        None => None,
    };
    histogram(&v, n).ok_or_else(|| S::NoData.into())
}

/// Altura de cada barra según la escala elegida.
pub fn heights(h: &Histogram, mode: Mode) -> Vec<f64> {
    let k = if mode == Mode::Density {
        1.0 / (h.total as f64 * h.width)
    } else {
        1.0
    };
    h.counts.iter().map(|c| *c as f64 * k).collect()
}

fn summary(a: &mut Answer, v: &[f64]) {
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    a.lines.push(Line::approx(mean).label(S::MeanLabel));
    if v.len() > 1 {
        let s = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
        a.lines
            .push(Line::approx(s.sqrt()).label(S::DeviationLabel));
    }
}

/// Datos de una interpolación, ordenados, y sus tramos.
#[allow(clippy::type_complexity)]
pub fn knots(s: &Study, value: Value) -> Result<(Vec<[f64; 2]>, Vec<[f64; 4]>), Msg> {
    let c = columnar(&[&s.f[0], &s.f[1]], &s.data, length(&s.data), value)?;
    let p = sorted(&c[0], &c[1]);
    if p.len() < 2 {
        return Err(Msg::with(
            S::ListTooShort,
            [s.op.name().to_owned(), "2".into()],
        ));
    }
    let g = segments(&p, s.op == OpKind::Spline);
    Ok((p, g))
}

pub fn distribution(s: &Study, value: Value) -> Result<(Dist, Option<[f64; 2]>), Msg> {
    let v: Vec<f64> =
        s.at.iter()
            .map(|e| eval_const(e, value))
            .collect::<Result<_, _>>()?;
    let d =
        Dist::new(s.op, &v).ok_or_else(|| Msg::with(S::BadDistribution, [s.op.name().into()]))?;
    let n = if matches!(s.op, OpKind::Normal | OpKind::Binomial) {
        2
    } else {
        1
    };
    let ends = match v[n..] {
        [a, b] if a.is_nan() || b.is_nan() => return Err(S::NotDefined.into()),
        [a, b] => Some([a.min(b), a.max(b)]),
        _ => None,
    };
    Ok((d, ends))
}

pub fn chart(a: &mut Answer, s: &Study, value: Value) -> Result<(), Msg> {
    match s.op {
        OpKind::Histogram => {
            let h = bins(s, value)?;
            a.lines
                .push(Line::exact(Expr::int(h.total as i64)).label(S::CountLabel));
            let w = exact_param(h.width);
            let w = if w.has_real() {
                Line::approx(h.width)
            } else {
                Line::exact(w)
            };
            a.lines.push(w.label(S::BinWidth));
            summary(a, &list(&s.f[0], &s.data, value)?);
        }
        OpKind::Spline | OpKind::Interpolate => {
            let (p, g) = knots(s, value)?;
            if let Some(e) = s.at.first() {
                let x = eval_const(e, value)?;
                let y = interpolate(&p, &g, x);
                a.lines.push(if y.is_nan() {
                    Line::text(S::OutsideData)
                } else {
                    Line::approx(y)
                });
            }
            let ends = [p[0][0], p[p.len() - 1][0]].map(|x| fmt_sig(x, 6));
            let [lo, hi] = ends;
            a.notes.push(Msg::with(
                if s.op == OpKind::Spline {
                    S::SplineNote
                } else {
                    S::LinearNote
                },
                [p.len().to_string(), lo, hi],
            ));
        }
        _ => {
            let (d, ends) = distribution(s, value)?;
            if let Some([lo, hi]) = ends {
                let t = |x: f64| fmt_sig(x, 6);
                let m = if lo == hi {
                    Msg::with(S::ProbabilityAt, [t(lo)])
                } else if lo == f64::NEG_INFINITY {
                    Msg::with(S::ProbabilityBelow, [t(hi)])
                } else if hi == f64::INFINITY {
                    Msg::with(S::ProbabilityAbove, [t(lo)])
                } else {
                    Msg::with(S::ProbabilityBetween, [t(lo), t(hi)])
                };
                // Las cifras que garantizan las funciones especiales.
                a.lines
                    .push(Line::approx(rounded(d.between(lo, hi), 12)).label(m));
            }
            for (x, l) in d
                .moments()
                .into_iter()
                .zip([S::MeanLabel, S::DeviationLabel])
            {
                match x {
                    Some(x) => {
                        let e = exact_param(x);
                        a.lines.push(
                            if e.has_real() {
                                Line::approx(x)
                            } else {
                                Line::exact(e)
                            }
                            .label(l),
                        );
                    }
                    None => a.lines.push(Line::text(S::DoesNotExist).label(l)),
                }
            }
        }
    }
    Ok(())
}

/// Primeros elementos de una lista que se escriben.
const SHOWN: usize = 8;

/// `[1, 4, 9, …]`.
pub fn elements(e: &Expr, data: &[Series], value: Value) -> Result<Answer, Msg> {
    let n = length(data);
    let v = columnar(&[e], data, n, value)?.remove(0);
    let mut t: Vec<String> = v
        .iter()
        .take(SHOWN)
        .map(|x| {
            if x.is_nan() {
                "—".into()
            } else {
                fmt_sig(*x, 6)
            }
        })
        .collect();
    if n > SHOWN {
        t.push("…".into());
    }
    let mut a = Answer::default();
    a.lines.push(Line::text(Msg::with(
        S::ListValue,
        [format!("[{}]", t.join(", ")), n.to_string()],
    )));
    Ok(a)
}
