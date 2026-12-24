//! Exponentes de Lyapunov: ritmo al que se separan dos soluciones vecinas.
//!
//! La solución se sigue con el integrador elegido y, junto a ella, una base de
//! desplazamientos pequeños que cumple la ecuación variacional. En cada paso
//! esa base avanza con un método de Magnus de orden 4, exacto si la jacobiana
//! es constante, y se vuelve a ortogonalizar.

use crate::{
    answer::study::expm,
    control::Control,
    maps::{with_param, Sweep},
    ode::{drive, Flow, Stop},
};
use mathaxis_core::{
    calculus,
    document::Simulation,
    expr::Expr,
    program::{Bound, Program},
    strings::{Msg, S},
};
use rayon::prelude::*;

/// Partes en las que se divide la media para estimar su error.
const PARTS: usize = 12;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exponents {
    /// De mayor a menor.
    pub values: Vec<f64>,
    /// Error estándar de cada uno, por la variación entre tramos.
    pub errors: Vec<f64>,
    /// Tiempo (o iteraciones) promediado.
    pub time: f64,
}

/// Lo que dice el mayor exponente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Chaos,
    /// Ciclo o movimiento cuasiperiódico: ni se acerca ni se aleja.
    Neutral,
    Settles,
}

impl Exponents {
    pub fn motion(&self) -> Motion {
        let Some(l) = self.values.first() else {
            return Motion::Neutral;
        };
        let size = self.values.iter().fold(0.0f64, |a, x| a.max(x.abs()));
        // Un exponente nulo se acerca a cero como 1/T.
        let wide = (4.0 * self.errors[0])
            .max(12.0 / self.time)
            .max(1e-4 * size.min(1e3));
        if *l > wide {
            Motion::Chaos
        } else if *l < -wide {
            Motion::Settles
        } else {
            Motion::Neutral
        }
    }

    /// Dimensión de Kaplan y Yorke del atractor, si es extraño.
    pub fn dimension(&self) -> Option<f64> {
        if self.motion() != Motion::Chaos {
            return None;
        }
        let mut sum = 0.0;
        for (k, l) in self.values.iter().enumerate() {
            if sum + l < 0.0 {
                return Some(k as f64 + sum / l.abs());
            }
            sum += l;
        }
        None
    }
}

/// Trabajo que se dedica a cada solución, en pasos.
#[derive(Clone, Copy, Debug)]
pub struct Effort {
    pub skip: usize,
    pub steps: usize,
    /// Exponentes que se calculan, desde el mayor.
    pub count: usize,
}

impl Effort {
    pub const FULL: Effort = Effort {
        skip: 5_000,
        steps: 500_000,
        count: usize::MAX,
    };
    pub const SWEEP: Effort = Effort {
        skip: 1_500,
        steps: 7_500,
        count: 1,
    };
}

struct Mean {
    parts: Vec<(Vec<f64>, f64)>,
}

impl Mean {
    fn finish(self, n: usize) -> Exponents {
        let time: f64 = self.parts.iter().map(|p| p.1).sum();
        let mut all: Vec<(f64, f64)> = (0..n)
            .map(|k| {
                let mean = self.parts.iter().map(|p| p.0[k]).sum::<f64>() / time;
                // Media ponderada por la duración de cada tramo.
                let m = self.parts.len() as f64;
                let var = self
                    .parts
                    .iter()
                    .map(|(s, t)| (t / time) * (s[k] / t - mean).powi(2))
                    .sum::<f64>();
                (mean, (var / (m - 1.0).max(1.0)).sqrt())
            })
            .collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        Exponents {
            values: all.iter().map(|x| x.0).collect(),
            errors: all.iter().map(|x| x.1).collect(),
            time,
        }
    }
}

type Square = Vec<Vec<f64>>;

fn times(a: &Square, b: &Square) -> Square {
    let n = b[0].len();
    a.iter()
        .map(|r| {
            (0..n)
                .map(|k| r.iter().zip(b).map(|(x, row)| x * row[k]).sum())
                .collect()
        })
        .collect()
}

/// Ortogonaliza las filas de `q` y devuelve cuánto ha crecido cada una.
fn grow(q: &mut Square) -> Vec<f64> {
    let mut out = Vec::with_capacity(q.len());
    for i in 0..q.len() {
        // Dos pasadas mantienen la ortogonalidad con direcciones casi paralelas.
        for _ in 0..2 {
            for j in 0..i {
                let d: f64 = q[i].iter().zip(&q[j]).map(|(a, b)| a * b).sum();
                let other = q[j].clone();
                q[i].iter_mut().zip(other).for_each(|(a, b)| *a -= d * b);
            }
        }
        let r = q[i].iter().map(|x| x * x).sum::<f64>().sqrt();
        out.push(r.max(1e-300).ln());
        if r > 1e-300 {
            q[i].iter_mut().for_each(|x| *x /= r);
        }
    }
    out
}

/// Exponentes de un sistema continuo a partir de `y0`.
pub fn exponents(
    b: &Flow,
    t0: f64,
    y0: &[f64],
    cfg: &Simulation,
    effort: Effort,
    ctl: &Control,
) -> Result<Exponents, Msg> {
    let n = y0.len();
    let jac = b.sys.jacobian().ok_or(S::NoJacobian)?;
    let jac = jac.bind(&|p| b.param(p));
    let mut ev = jac.evaluator();
    let mut at = vec![0.0; n + 1];
    let mut flat = vec![0.0; n * n];
    let count = effort.count.min(n);
    let mut q: Square = (0..count)
        .map(|i| (0..n).map(|k| f64::from(u8::from(i == k))).collect())
        .collect();
    let mut m = Mean { parts: Vec::new() };
    let (mut sum, mut from) = (vec![0.0; count], 0.0);
    let (mut k, mut lost) = (0usize, false);
    let part = effort.steps / PARTS;
    let rep = drive(b, t0, y0, t0 + 1e9, cfg, ctl, &mut |s| {
        k += 1;
        let h = s.t1 - s.t0;
        let mut j = |t: f64| -> Square {
            for (i, x) in at[..n].iter_mut().enumerate() {
                *x = s.at(t, i);
            }
            at[n] = t;
            ev.eval(&at, &mut flat);
            flat.chunks(n).map(<[f64]>::to_vec).collect()
        };
        let (a, c, d) = (j(s.t0), j(s.t0 + 0.5 * h), j(s.t1));
        let (ad, da) = (times(&a, &d), times(&d, &a));
        // Ω = h/6 (A₀ + 4A½ + A₁) + h²/12 [A₁, A₀], traspuesta para mover filas.
        let mut w: Square = (0..n)
            .map(|r| {
                (0..n)
                    .map(|i| {
                        h / 6.0 * (a[i][r] + 4.0 * c[i][r] + d[i][r])
                            + h * h / 12.0 * (da[i][r] - ad[i][r])
                    })
                    .collect()
            })
            .collect();
        if w.iter().flatten().any(|x| !x.is_finite()) {
            lost = true;
            return false;
        }
        // Un paso muy largo se parte para que ninguna dirección se anule.
        let size: f64 = w
            .iter()
            .map(|r| r.iter().map(|x| x.abs()).sum())
            .fold(0.0, f64::max);
        let pieces = (size / 40.0).ceil().max(1.0);
        w.iter_mut().flatten().for_each(|x| *x /= pieces);
        // Un paso así de largo solo se da en un equilibrio, donde todas las partes
        // crecen igual: basta con unas cuantas.
        let done = pieces.min(50.0);
        let e = expm(&w);
        for _ in 0..done as usize {
            q = times(&q, &e);
            let g = grow(&mut q);
            sum.iter_mut()
                .zip(g)
                .for_each(|(s, g)| *s += g * pieces / done);
        }
        if k == effort.skip {
            sum.fill(0.0);
            from = s.t1;
        } else if k > effort.skip && (k - effort.skip).is_multiple_of(part) {
            m.parts.push((std::mem::take(&mut sum), s.t1 - from));
            (sum, from) = (vec![0.0; count], s.t1);
            ctl.set_progress(k as f64 / (effort.skip + effort.steps) as f64);
        }
        k < effort.skip + effort.steps
    });
    if ctl.is_cancelled() {
        return Err(S::Cancelled.into());
    }
    if lost || matches!(rep.stop, Stop::Diverged | Stop::Undefined | Stop::MinStep) {
        return Err(S::LyapunovLost.into());
    }
    // En un equilibrio el paso crece tanto que basta con lo recorrido.
    if m.parts.is_empty() {
        m.parts.push((sum, (rep.t - from).max(f64::MIN_POSITIVE)));
    }
    Ok(m.finish(count))
}

/// Exponente de un mapa de una variable.
pub fn map_exponent(
    f: &Bound,
    d: &Bound,
    x0: f64,
    skip: usize,
    count: usize,
) -> Result<Exponents, Msg> {
    let (mut ev, mut dv) = (f.evaluator(), d.evaluator());
    let mut x = x0;
    let step = |ev: &mut mathaxis_core::program::Evaluator, x: f64| {
        let y = ev.at(&[x]);
        if y.is_finite() && y.abs() < 1e12 {
            Ok(y)
        } else {
            Err(Msg::from(S::LyapunovLost))
        }
    };
    for _ in 0..skip {
        x = step(&mut ev, x)?;
    }
    let part = (count / PARTS).max(1);
    let mut m = Mean { parts: Vec::new() };
    for _ in 0..PARTS {
        let mut s = 0.0;
        for _ in 0..part {
            s += dv.at(&[x]).abs().max(1e-300).ln();
            x = step(&mut ev, x)?;
        }
        m.parts.push((vec![s], part as f64));
    }
    Ok(m.finish(1))
}

/// Derivada de un mapa, compilada.
pub fn map_derivative(var: &str, rhs: &Expr) -> Result<Program, Msg> {
    Program::one(&calculus::diff(rhs, var, 1)?, &[var])
}

/// Mayor exponente por cada valor de un parámetro; `None` donde la solución se
/// pierde.
pub type Curve = Vec<(f64, Option<f64>)>;

fn collect(sweep: &Sweep, ctl: &Control, one: impl Fn(f64) -> Option<f64> + Sync) -> Curve {
    let done = std::sync::atomic::AtomicUsize::new(0);
    (0..sweep.count)
        .into_par_iter()
        .filter_map(|i| {
            if ctl.is_cancelled() {
                return None;
            }
            let p = sweep.at(i);
            let v = one(p);
            let k = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            ctl.set_progress(k as f64 / sweep.count as f64);
            Some((p, v))
        })
        .collect()
}

pub fn map_sweep(f: &Bound, d: &Bound, param: &str, s: &Sweep, x0: f64, ctl: &Control) -> Curve {
    collect(s, ctl, |p| {
        let (f, d) = (with_param(f, param, p), with_param(d, param, p));
        let e = map_exponent(&f, &d, x0, 600, 2400).ok()?;
        Some(e.values[0])
    })
}

pub fn ode_sweep(
    b: &Flow,
    param: &str,
    s: &Sweep,
    (t0, y0): (f64, &[f64]),
    cfg: &Simulation,
    ctl: &Control,
) -> Curve {
    collect(s, ctl, |p| {
        let e = exponents(&b.with_param(param, p), t0, y0, cfg, Effort::SWEEP, ctl).ok()?;
        Some(e.values[0])
    })
}
