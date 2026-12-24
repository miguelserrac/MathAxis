//! Ajuste de modelos por mínimos cuadrados: directo si el modelo es lineal en
//! sus parámetros y Levenberg-Marquardt desde varios comienzos si no lo es.

use crate::Control;
use mathaxis_core::{
    calculus,
    expr::{Expr, Func, Sym},
    model::{columnar, length, Study},
    program::{Bound, Program},
    simplify::canonical,
    strings::{Msg, S},
};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub names: Vec<Sym>,
    pub values: Vec<f64>,
    /// Errores estándar; faltan si los datos no determinan los parámetros o no
    /// quedan grados de libertad.
    pub errors: Option<Vec<f64>>,
    pub r2: Option<f64>,
    /// Desviación típica de los residuos con los grados de libertad que quedan.
    pub deviation: Option<f64>,
    /// Filas usadas y filas incompletas o excluidas.
    pub points: usize,
    pub skipped: usize,
    pub converged: bool,
    /// Hay infinitos valores con el mismo ajuste.
    pub dependent: bool,
}

/// Matriz por columnas.
type Columns = Vec<Vec<f64>>;

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}

/// Mínimos cuadrados por Householder con las columnas escaladas.
struct Solved {
    x: Vec<f64>,
    /// Diagonal de (AᵀA)⁻¹.
    spread: Vec<f64>,
    rank: usize,
}

fn least_squares(a: &Columns, b: &[f64]) -> Option<Solved> {
    let p = a.len();
    let scale: Vec<f64> = a.iter().map(|c| norm(c)).collect();
    if scale.iter().any(|s| !s.is_finite()) || b.iter().any(|x| !x.is_finite()) {
        return None;
    }
    let mut q: Columns = a
        .iter()
        .zip(&scale)
        .map(|(c, s)| {
            c.iter()
                .map(|x| if *s > 0.0 { x / s } else { 0.0 })
                .collect()
        })
        .collect();
    let mut b = b.to_vec();
    let n = b.len();
    let mut r = vec![vec![0.0; p]; p];
    let mut order: Vec<usize> = (0..p).collect();
    let mut rank = 0;
    for k in 0..p.min(n) {
        // Pivote: la columna con más parte independiente.
        let best = (k..p)
            .map(|j| (j, norm(&q[j][k..])))
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        if best.1 < 1e-11 {
            break;
        }
        q.swap(k, best.0);
        order.swap(k, best.0);
        for row in r.iter_mut().take(k) {
            row.swap(k, best.0);
        }
        let mut v = q[k][k..].to_vec();
        let alpha = if v[0] > 0.0 { -best.1 } else { best.1 };
        v[0] -= alpha;
        let vv = dot(&v, &v);
        r[k][k] = alpha;
        let reflect = |c: &mut [f64]| {
            if vv > 0.0 {
                let t = 2.0 * dot(&v, c) / vv;
                c.iter_mut().zip(&v).for_each(|(c, v)| *c -= t * v);
            }
        };
        for j in k + 1..p {
            reflect(&mut q[j][k..]);
            r[k][j] = q[j][k];
        }
        reflect(&mut b[k..]);
        rank += 1;
    }
    // Lo que no se puede determinar queda en cero.
    let mut x = vec![0.0; p];
    let mut spread = vec![f64::INFINITY; p];
    let mut y = vec![0.0; rank];
    for i in (0..rank).rev() {
        let s: f64 = (i + 1..rank).map(|j| r[i][j] * y[j]).sum();
        y[i] = (b[i] - s) / r[i][i];
    }
    // Filas de R⁻¹, para la covarianza.
    let mut inv = vec![vec![0.0; rank]; rank];
    for c in 0..rank {
        for i in (0..=c).rev() {
            let unit = if i == c { 1.0 } else { 0.0 };
            let s: f64 = (i + 1..=c).map(|j| r[i][j] * inv[j][c]).sum();
            inv[i][c] = (unit - s) / r[i][i];
        }
    }
    for i in 0..rank {
        let s = scale[order[i]];
        x[order[i]] = y[i] / s;
        if rank == p {
            spread[order[i]] = dot(&inv[i], &inv[i]) / (s * s);
        }
    }
    Some(Solved { x, spread, rank })
}

/// Modelo con sus derivadas, listo para evaluar en todos los datos.
struct Problem<'a> {
    bound: Bound<'a>,
    /// Columnas de datos, ya sin filas incompletas.
    data: Vec<Vec<f64>>,
    y: Vec<f64>,
    p: usize,
}

impl Problem<'_> {
    fn with_rows(&self, step: usize) -> Problem<'_> {
        let thin = |v: &Vec<f64>| v.iter().step_by(step).copied().collect();
        Problem {
            bound: self.bound.clone(),
            data: self.data.iter().map(thin).collect(),
            y: thin(&self.y),
            p: self.p,
        }
    }

    /// Residuos y derivadas del modelo; `None` si alguno no es finito.
    fn at(&self, c: &[f64]) -> Option<(Vec<f64>, Columns)> {
        let n = self.y.len();
        let fixed: Vec<Vec<f64>> = c.iter().map(|c| vec![*c; n]).collect();
        let coords: Vec<&[f64]> = self
            .data
            .iter()
            .chain(&fixed)
            .map(|c| c.as_slice())
            .collect();
        let mut out = vec![Vec::new(); 1 + self.p];
        self.bound.evaluator().batch(&coords, &mut out);
        let f = out.remove(0);
        let r: Vec<f64> = self.y.iter().zip(&f).map(|(y, f)| y - f).collect();
        let ok = r.iter().chain(out.iter().flatten()).all(|x| x.is_finite());
        ok.then_some((r, out))
    }

    fn cost(&self, c: &[f64]) -> f64 {
        self.at(c).map_or(f64::INFINITY, |(r, _)| dot(&r, &r))
    }
}

/// Levenberg-Marquardt desde `start`; suma de cuadrados y si ha convergido.
fn descend(
    m: &Problem,
    start: &[f64],
    steps: usize,
    ctl: &Control,
) -> Option<(Vec<f64>, f64, bool)> {
    let mut c = start.to_vec();
    let (mut r, mut j) = m.at(&c)?;
    let mut cost = dot(&r, &r);
    let p = m.p;
    let mut widest = vec![0.0f64; p];
    let mut lambda = 1e-3f64;
    let mut growth = 2.0;
    let total = dot(&m.y, &m.y).max(f64::MIN_POSITIVE);
    for _ in 0..steps {
        if ctl.is_cancelled() {
            return None;
        }
        let size = r.len();
        for (w, col) in widest.iter_mut().zip(&j) {
            *w = w.max(norm(col));
        }
        // Ajuste perfecto o residuo perpendicular a todas las derivadas.
        let slope = j
            .iter()
            .map(|c| {
                let k = norm(c) * cost.sqrt();
                if k > 0.0 {
                    (dot(c, &r) / k).abs()
                } else {
                    0.0
                }
            })
            .fold(0.0, f64::max);
        if cost <= 1e-30 * total || slope < 1e-11 {
            return Some((c, cost, true));
        }
        // Mínimos cuadrados con las filas de amortiguamiento debajo.
        let a: Columns = j
            .iter()
            .enumerate()
            .map(|(k, col)| {
                let mut v = col.clone();
                v.resize(size + p, 0.0);
                let w = if widest[k] > 0.0 { widest[k] } else { 1.0 };
                v[size + k] = lambda.sqrt() * w;
                v
            })
            .collect();
        let mut b = r.clone();
        b.resize(size + p, 0.0);
        let step = least_squares(&a, &b)?.x;
        let next: Vec<f64> = c.iter().zip(&step).map(|(c, s)| c + s).collect();
        let small = c
            .iter()
            .zip(&step)
            .all(|(c, s)| s.abs() <= 1e-12 * (c.abs() + 1e-12));
        let trial = m.at(&next);
        let new = trial.as_ref().map_or(f64::INFINITY, |(r, _)| dot(r, r));
        if new < cost {
            let gain = (cost - new) / cost;
            c = next;
            cost = new;
            if let Some((r2, j2)) = trial {
                (r, j) = (r2, j2);
            }
            lambda = (lambda / 5.0).max(1e-15);
            growth = 2.0;
            if small || (gain < 1e-15 && lambda < 1e-6) {
                return Some((c, cost, true));
            }
        } else {
            if small {
                return Some((c, cost, true));
            }
            lambda *= growth;
            growth *= 2.0;
            if lambda > 1e30 {
                return Some((c, cost, slope < 1e-6));
            }
        }
    }
    Some((c, cost, false))
}

/// Parámetros que entran linealmente a la vez.
fn linear_set(second: &[Vec<bool>]) -> Vec<bool> {
    let p = second.len();
    let mut on = vec![false; p];
    for k in 0..p {
        on[k] = second[k][k] && (0..k).all(|j| !on[j] || second[k][j]);
    }
    on
}

/// Valores de partida para un parámetro que no entra linealmente.
fn guesses(data: &[Vec<f64>], waves: bool) -> Vec<f64> {
    let mut out = vec![1.0, -1.0];
    for k in -6..=6 {
        for m in [1.0, 3.0] {
            let x = m * 10f64.powi(k);
            out.extend([x, -x]);
        }
    }
    for c in data {
        let mut v = c.clone();
        v.sort_by(f64::total_cmp);
        let n = v.len();
        let (lo, hi) = (v[0], v[n - 1]);
        let span = hi - lo;
        if span <= 0.0 {
            continue;
        }
        out.extend([0, 1, 2, 3, 4].map(|q| v[(n - 1) * q / 4]));
        for k in [0.3, 1.0, 3.0, 10.0] {
            out.extend([k / span, -k / span, k * span]);
        }
        if waves {
            // Hasta la frecuencia que los datos pueden distinguir.
            let top = (2 * n).min(240);
            out.extend((1..=top).map(|k| std::f64::consts::PI * k as f64 / (2.0 * span)));
        }
    }
    out.retain(|x| x.is_finite());
    out
}

fn has_waves(e: &Expr) -> bool {
    if matches!(e, Expr::Fn(Func::Sin | Func::Cos | Func::Tan, _)) {
        return true;
    }
    let mut found = false;
    e.for_children(&mut |c| found |= has_waves(c));
    found
}

/// Mejores comienzos: los parámetros lineales se despejan para cada valor de
/// los demás.
fn starts(m: &Problem, linear: &[bool], waves: bool, ctl: &Control) -> Vec<Vec<f64>> {
    let thin = m.with_rows(m.y.len().div_ceil(200));
    let free: Vec<usize> = (0..m.p).filter(|k| !linear[*k]).collect();
    let g = guesses(&thin.data, waves);
    let tries = match free.len() {
        1 => g.len(),
        _ => 3000,
    };
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut pick = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % n
    };
    let mut best: Vec<(f64, Vec<f64>)> = Vec::new();
    let mut push = |c: Vec<f64>| {
        let cost = thin.cost(&c);
        if cost.is_finite() && !best.iter().any(|b| b.0 == cost) {
            let at = best.partition_point(|b| b.0 < cost);
            if at < 10 {
                best.insert(at, (cost, c));
                best.truncate(10);
            }
        }
    };
    for t in 0..tries {
        if ctl.is_cancelled() {
            break;
        }
        let mut c = vec![0.0; m.p];
        for f in &free {
            c[*f] = if free.len() == 1 {
                g[t]
            } else if t == 0 {
                1.0
            } else {
                g[pick(g.len())]
            };
        }
        if let Some((r, j)) = thin.at(&c) {
            let keep: Vec<usize> = (0..m.p).filter(|k| linear[*k]).collect();
            let a: Columns = keep.iter().map(|k| j[*k].clone()).collect();
            if !a.is_empty() {
                if let Some(s) = least_squares(&a, &r) {
                    keep.iter().zip(s.x).for_each(|(k, x)| c[*k] = x);
                }
            }
        }
        push(c);
    }
    let mut out: Vec<Vec<f64>> = best.into_iter().map(|b| b.1).collect();
    out.push(vec![1.0; m.p]);
    out
}

/// Ajusta el modelo de una fila `y ~ f`.
pub fn fit(s: &Study, value: &dyn Fn(&str) -> Option<f64>, ctl: &Control) -> Result<Fit, Msg> {
    let [y, f, filter] = &s.f[..] else {
        return Err(S::FitNeedsColumn.into());
    };
    let rows = length(&s.data);
    let mut cols = columnar(&[y, filter], &s.data, rows, value)?;
    let (only, y) = (cols.remove(1), cols.remove(0));
    let used: Vec<_> = s.data.iter().filter(|d| f.has_var(&d.name)).collect();
    let good: Vec<usize> = (0..rows)
        .filter(|r| {
            y[*r].is_finite() && only[*r] == 1.0 && used.iter().all(|d| d.values[*r].is_finite())
        })
        .collect();
    let n = good.len();
    let p = s.vars.len();
    if n < p {
        return Err(Msg::with(S::FitFewData, [p.to_string(), n.to_string()]));
    }
    let take = |v: &[f64]| -> Vec<f64> { good.iter().map(|r| v[*r]).collect() };
    let first: Vec<Expr> = s
        .vars
        .iter()
        .map(|v| calculus::diff(f, v, 1).map(|e| canonical(&e)))
        .collect::<Result<_, _>>()?;
    let second: Vec<Vec<bool>> = first
        .iter()
        .map(|d| {
            s.vars
                .iter()
                .map(|v| {
                    !d.has_var(v) || calculus::diff(d, v, 1).is_ok_and(|e| canonical(&e).is_zero())
                })
                .collect()
        })
        .collect();
    let mut names: Vec<&str> = used.iter().map(|d| &*d.name).collect();
    names.extend(s.vars.iter().map(|v| &**v));
    let all: Vec<&Expr> = std::iter::once(f).chain(&first).collect();
    let prog = Program::new(&all, &names)?;
    let m = Problem {
        bound: prog.bind(value),
        data: used.iter().map(|d| take(&d.values)).collect(),
        y: take(&y),
        p,
    };
    let linear = linear_set(&second);
    let (values, cost, converged) = if linear.iter().all(|l| *l) {
        let zero = vec![0.0; p];
        let (r, j) = m.at(&zero).ok_or(S::FitUndefined)?;
        let mut c = least_squares(&j, &r).ok_or(S::FitUndefined)?.x;
        // Un refinamiento con el residuo recupera las últimas cifras.
        if let Some((r, j)) = m.at(&c) {
            if let Some(s) = least_squares(&j, &r) {
                let d: Vec<f64> = c.iter().zip(&s.x).map(|(a, b)| a + b).collect();
                if m.cost(&d) <= dot(&r, &r) {
                    c = d;
                }
            }
        }
        let cost = m.cost(&c);
        (c, cost, true)
    } else {
        let list = starts(&m, &linear, has_waves(f), ctl);
        let mut best: Option<(Vec<f64>, f64, bool)> = None;
        for (k, c) in list.iter().enumerate() {
            ctl.set_progress(k as f64 / list.len() as f64);
            if let Some(x) = descend(&m, c, 400, ctl) {
                let better = best.as_ref().is_none_or(|b| {
                    x.1 < b.1 * (1.0 - 1e-9) || (x.2 && !b.2 && x.1 <= b.1 * (1.0 + 1e-9))
                });
                if better {
                    best = Some(x);
                }
            }
        }
        if ctl.is_cancelled() {
            return Err(S::Cancelled.into());
        }
        best.ok_or(S::FitUndefined)?
    };
    let (_, j) = m.at(&values).ok_or(S::FitUndefined)?;
    let solved = least_squares(&j, &m.y).ok_or(S::FitUndefined)?;
    let dependent = solved.rank < p;
    let mean = m.y.iter().sum::<f64>() / n as f64;
    let spread: f64 = m.y.iter().map(|y| (y - mean).powi(2)).sum();
    let deviation = (n > p).then(|| (cost / (n - p) as f64).sqrt());
    Ok(Fit {
        names: s.vars.clone(),
        errors: deviation
            .filter(|_| !dependent && converged)
            .map(|d| solved.spread.iter().map(|v| d * v.sqrt()).collect()),
        r2: (spread > 0.0).then_some(1.0 - cost / spread),
        deviation,
        points: n,
        skipped: rows - n,
        converged,
        dependent,
        values,
    })
}

type Done = Arc<Result<Fit, Msg>>;

/// Como [`fit`], pero recuerda los últimos: la respuesta, el dibujo y las demás
/// filas piden el mismo.
pub fn cached(s: &Study, value: &dyn Fn(&str) -> Option<f64>, ctl: &Control) -> Done {
    static LAST: Mutex<Vec<(String, Done)>> = Mutex::new(Vec::new());
    let mut key = format!("{:?}{:?}{:?}", s.f, s.vars, s.data);
    for v in s.f.iter().flat_map(Expr::vars) {
        if let Some(x) = value(&v).filter(|_| !s.vars.contains(&v)) {
            key.push_str(&format!("|{v}={:x}", x.to_bits()));
        }
    }
    let lock = || LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, r)) = lock().iter().find(|(k, _)| *k == key) {
        return r.clone();
    }
    let r = Arc::new(fit(s, value, ctl));
    if !ctl.is_cancelled() {
        let mut l = lock();
        l.insert(0, (key, r.clone()));
        l.truncate(24);
    }
    r
}

/// Valores que dan los ajustes de un modelo a los parámetros de las demás filas.
pub fn values(
    m: &mathaxis_core::Model,
    value: &dyn Fn(&str) -> Option<f64>,
    ctl: &Control,
) -> Vec<(Sym, f64)> {
    let mut out = Vec::new();
    for (i, s) in m.fits() {
        if let Ok(f) = &*cached(s, value, ctl) {
            for (n, x) in f.names.iter().zip(&f.values) {
                if m.fitted_by(n) == Some(i) {
                    out.push((n.clone(), *x));
                }
            }
        }
    }
    out
}
