//! Puntos de equilibrio y su clasificación por linealización.

use crate::{
    control::Control,
    linalg::{self, C64},
};
use mathaxis_core::{calculus, model::OdeSystem, program::Program, strings::Msg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stability {
    StableNode,
    UnstableNode,
    StableFocus,
    UnstableFocus,
    Saddle,
    /// Autovalores imaginarios puros: la linealización no decide.
    Center,
    /// Algún autovalor nulo: la linealización no decide.
    Degenerate,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Equilibrium {
    pub at: Vec<f64>,
    pub eigenvalues: Vec<C64>,
    pub vectors: Vec<Vec<C64>>,
    pub stability: Stability,
}

pub fn classify(values: &[C64]) -> Stability {
    let size = values
        .iter()
        .map(|v| v.0.hypot(v.1))
        .fold(0.0, f64::max)
        .max(1e-300);
    let zero = |x: f64| x.abs() <= 1e-9 * size;
    if values.iter().any(|v| zero(v.0) && zero(v.1)) {
        return Stability::Degenerate;
    }
    let pos = values.iter().any(|v| v.0 > 0.0 && !zero(v.0));
    let neg = values.iter().any(|v| v.0 < 0.0 && !zero(v.0));
    if pos && neg {
        return Stability::Saddle;
    }
    if values.iter().any(|v| zero(v.0)) {
        // Con otra dirección inestable el punto es inestable sin duda.
        return if pos {
            Stability::UnstableFocus
        } else {
            Stability::Center
        };
    }
    let spin = values.iter().any(|v| !zero(v.1));
    match (pos, spin) {
        (true, true) => Stability::UnstableFocus,
        (true, false) => Stability::UnstableNode,
        (false, true) => Stability::StableFocus,
        (false, false) => Stability::StableNode,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Equilibria {
    pub points: Vec<Equilibrium>,
    /// El sistema depende del tiempo: no tiene equilibrios fijos.
    pub autonomous: bool,
}

/// Busca los equilibrios dentro de `region` con Newton desde una malla.
pub fn equilibria(
    s: &OdeSystem,
    region: &[[f64; 2]],
    value: &dyn Fn(&str) -> Option<f64>,
    ctl: &Control,
) -> Result<Equilibria, Msg> {
    let n = s.states.len();
    let names: Vec<&str> = s.states.iter().map(|v| &**v).collect();
    let autonomous = !s.rhs.iter().any(|e| e.has_var("t"));
    if !autonomous {
        return Ok(Equilibria {
            points: Vec::new(),
            autonomous,
        });
    }
    let jac = calculus::jacobian(&s.rhs, &names)?;
    let mut all: Vec<_> = s.rhs.iter().collect();
    all.extend(jac.iter().flatten());
    let prog = Program::new(&all, &names)?;
    let b = prog.bind(value);
    let mut ev = b.evaluator();
    let mut out = vec![0.0; n + n * n];
    // Semillas: malla en 2D y 3D; puntos de una sucesión de Halton en más.
    let per: usize = match n {
        1 => 201,
        2 => 25,
        3 => 9,
        _ => 0,
    };
    let count = if per > 0 { per.pow(n as u32) } else { 1500 };
    let mut found: Vec<Vec<f64>> = Vec::new();
    let size: f64 = region.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
    for i in 0..count {
        if i % 64 == 0 && ctl.is_cancelled() {
            break;
        }
        let mut x: Vec<f64> = (0..n)
            .map(|k| {
                let u = if per > 0 {
                    (i / per.pow(k as u32) % per) as f64 / (per - 1) as f64
                } else {
                    halton(i as u32 + 1, PRIMES[k % PRIMES.len()])
                };
                region[k][0] + (region[k][1] - region[k][0]) * u
            })
            .collect();
        let mut ok = false;
        for _ in 0..40 {
            ev.eval(&x, &mut out);
            if out.iter().any(|v| !v.is_finite()) {
                break;
            }
            let f: Vec<f64> = out[..n].to_vec();
            if f.iter().all(|v| *v == 0.0) {
                ok = true;
                break;
            }
            let mut j: Vec<Vec<f64>> = (0..n)
                .map(|r| out[n + r * n..n + (r + 1) * n].to_vec())
                .collect();
            let Some(d) = gauss(&mut j, f) else { break };
            let step = d.iter().map(|v| v.abs()).fold(0.0, f64::max);
            // Paso limitado: Newton puro puede saltar muy lejos.
            let k = (0.5 * size / step).min(1.0);
            x.iter_mut().zip(&d).for_each(|(x, d)| *x -= k * d);
            if step <= 1e-14 * (1.0 + x.iter().map(|v| v.abs()).fold(0.0, f64::max)) {
                ok = true;
                break;
            }
        }
        if !ok {
            continue;
        }
        let inside = x
            .iter()
            .zip(region)
            .all(|(x, r)| *x >= r[0] - 1e-9 * size && *x <= r[1] + 1e-9 * size);
        if inside
            && !found
                .iter()
                .any(|p| p.iter().zip(&x).all(|(a, b)| (a - b).abs() <= 1e-7 * size))
        {
            found.push(x);
        }
        if found.len() >= 100 {
            break;
        }
    }
    found.sort_by(|p, q| {
        p.iter()
            .zip(q)
            .map(|(a, b)| a.total_cmp(b))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut points = Vec::new();
    for mut x in found {
        for v in &mut x {
            // Un cero con ruido de redondeo es cero.
            if v.abs() < 1e-14 * size {
                *v = 0.0;
            }
        }
        ev.eval(&x, &mut out);
        let j: Vec<Vec<f64>> = (0..n)
            .map(|r| out[n + r * n..n + (r + 1) * n].to_vec())
            .collect();
        let Some(e) = linalg::eigen(&j) else { continue };
        points.push(Equilibrium {
            at: x,
            stability: classify(&e.values),
            eigenvalues: e.values,
            vectors: e.vectors,
        });
    }
    Ok(Equilibria { points, autonomous })
}

const PRIMES: [u32; 8] = [2, 3, 5, 7, 11, 13, 17, 19];

fn halton(mut i: u32, base: u32) -> f64 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= base as f64;
        r += f * (i % base) as f64;
        i /= base;
    }
    r
}

/// Resuelve un sistema pequeño por eliminación con pivote; `None` si es singular.
fn gauss(a: &mut [Vec<f64>], mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|i, j| a[*i][c].abs().total_cmp(&a[*j][c].abs()))?;
        if a[p][c].abs() < 1e-300 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let k = a[r][c] / a[c][c];
            for j in c..n {
                a[r][j] -= k * a[c][j];
            }
            b[r] -= k * b[c];
        }
    }
    for c in (0..n).rev() {
        for j in c + 1..n {
            b[c] -= a[c][j] * b[j];
        }
        b[c] /= a[c][c];
    }
    Some(b)
}
