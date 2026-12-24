//! Todas las soluciones de un sistema no lineal en una región: subdivisión con
//! aritmética de intervalos, que descarta lo que no puede contener ninguna, y
//! Newton en lo que queda.

use crate::{linalg, Control};
use mathaxis_core::{
    calculus,
    expr::{Expr, Sym},
    interval::Interval,
    program::{Bound, Evaluator, Program},
    strings::Msg,
};
use std::collections::VecDeque;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub points: Vec<Point>,
    /// La búsqueda no llegó a cubrir toda la región.
    pub partial: bool,
    /// Demasiadas soluciones juntas: seguramente forman una curva.
    pub crowded: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub at: Vec<f64>,
    pub error: f64,
}

/// Cajas que se examinan como máximo y soluciones que se guardan.
const MAX_BOXES: usize = 120_000;
const MAX_POINTS: usize = 200;

struct Solver<'a> {
    f: Bound<'a>,
    d: Bound<'a>,
    ev: Evaluator<'a>,
    dv: Evaluator<'a>,
    /// Ecuaciones e incógnitas.
    m: usize,
    n: usize,
    scale: f64,
}

/// Soluciones de `f = 0` en `region`. Puede haber más ecuaciones que
/// incógnitas.
pub fn solve(
    f: &[Expr],
    vars: &[Sym],
    region: &[[f64; 2]],
    value: &dyn Fn(&str) -> Option<f64>,
    ctl: &Control,
) -> Result<Found, Msg> {
    let names: Vec<&str> = vars.iter().map(|v| &**v).collect();
    let mut d = Vec::new();
    for e in f {
        for v in &names {
            d.push(calculus::diff(e, v, 1)?);
        }
    }
    let p = Program::new(&f.iter().collect::<Vec<_>>(), &names)?;
    let q = Program::new(&d.iter().collect::<Vec<_>>(), &names)?;
    let (fb, db) = (p.bind(value), q.bind(value));
    let (ev, dv) = (fb.evaluator(), db.evaluator());
    let scale = region.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
    let mut s = Solver {
        f: fb,
        d: db,
        ev,
        dv,
        m: f.len(),
        n: vars.len(),
        scale,
    };
    Ok(s.run(region, ctl))
}

impl Solver<'_> {
    fn run(&mut self, region: &[[f64; 2]], ctl: &Control) -> Found {
        let mut out = Found::default();
        let mut queue: VecDeque<(Vec<[f64; 2]>, u32)> = VecDeque::new();
        // Un reparto inicial descentrado: las soluciones suelen estar en ceros
        // y enteros, que así no caen en el borde de dos cajas.
        queue.push_back((region.to_vec(), 0));
        let depth = if self.n == 3 { 24 } else { 30 };
        let mut count = 0;
        while let Some((b, k)) = queue.pop_front() {
            count += 1;
            if count > MAX_BOXES || (count % 256 == 0 && ctl.is_cancelled()) {
                out.partial = true;
                break;
            }
            let x: Vec<Interval> = b.iter().map(|r| Interval::new(r[0], r[1])).collect();
            let y = self.f.interval(&x);
            if y.iter().any(|y| y.is_empty() || !y.has_zero()) {
                continue;
            }
            let mid: Vec<f64> = b.iter().map(|r| 0.5 * (r[0] + r[1])).collect();
            if let Some(p) = self.newton(&mid) {
                let inside =
                    p.at.iter().zip(region).all(|(x, r)| {
                        *x >= r[0] - 1e-9 * self.scale && *x <= r[1] + 1e-9 * self.scale
                    });
                let near = |q: &Point| {
                    let d = (p.at.iter().zip(&q.at)).fold(0.0f64, |m, (a, b)| m.max((a - b).abs()));
                    d <= (1e-7 * self.scale).max(4.0 * (p.error + q.error))
                };
                if inside && !out.points.iter().any(near) {
                    out.points.push(p);
                    if out.points.len() > MAX_POINTS {
                        out.crowded = true;
                        out.partial = true;
                        break;
                    }
                }
            }
            if self.unique(&x, &mid) {
                continue;
            }
            if k >= depth {
                continue;
            }
            // Se parte por el lado más largo, algo fuera del centro.
            let i = (0..b.len())
                .max_by(|i, j| (b[*i][1] - b[*i][0]).total_cmp(&(b[*j][1] - b[*j][0])))
                .unwrap_or(0);
            let c = b[i][0] + 0.4871 * (b[i][1] - b[i][0]);
            for side in [[b[i][0], c], [c, b[i][1]]] {
                let mut q = b.clone();
                q[i] = side;
                queue.push_back((q, k + 1));
            }
        }
        out.points.sort_by(|a, b| {
            a.at.iter()
                .zip(&b.at)
                .map(|(x, y)| {
                    if (x - y).abs() < 1e-9 * self.scale {
                        std::cmp::Ordering::Equal
                    } else {
                        x.total_cmp(y)
                    }
                })
                .find(|o| o.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }

    /// En la caja hay como mucho una solución: la jacobiana, multiplicada por
    /// la inversa en el centro, no se aleja de la identidad.
    fn unique(&mut self, x: &[Interval], mid: &[f64]) -> bool {
        if self.m != self.n {
            return false;
        }
        let n = self.n;
        let mut j = vec![0.0; n * n];
        self.dv.eval(mid, &mut j);
        let rows: linalg::Dense = j.chunks(n).map(<[f64]>::to_vec).collect();
        let Some(inv) = linalg::inverse(&rows).filter(linalg::finite) else {
            return false;
        };
        let j = self.d.interval(x);
        if j.iter()
            .any(|i| i.is_empty() || !i.lo.is_finite() || !i.hi.is_finite())
        {
            return false;
        }
        (0..n).all(|r| {
            let row: f64 = (0..n)
                .map(|c| {
                    let (mut lo, mut hi) = (0.0, 0.0);
                    for (k, y) in inv[r].iter().enumerate() {
                        let v = j[k * n + c];
                        let (a, b) = (y * v.lo, y * v.hi);
                        lo += a.min(b);
                        hi += a.max(b);
                    }
                    let id = f64::from(r == c);
                    (lo - id).abs().max((hi - id).abs())
                })
                .sum();
            row < 0.9
        })
    }

    /// Gauss-Newton con paso amortiguado.
    fn newton(&mut self, from: &[f64]) -> Option<Point> {
        let (m, n) = (self.m, self.n);
        let mut x = from.to_vec();
        let mut y = vec![0.0; m];
        let mut j = vec![0.0; m * n];
        self.ev.eval(&x, &mut y);
        let size = |y: &[f64]| y.iter().map(|v| v * v).sum::<f64>().sqrt();
        let mut r = size(&y);
        if !r.is_finite() {
            return None;
        }
        let mut last = f64::INFINITY;
        for _ in 0..60 {
            self.dv.eval(&x, &mut j);
            if j.iter().any(|v| !v.is_finite()) {
                return None;
            }
            let step = least(&j, &y, m, n)?;
            let long = size(&step);
            if long > 2.0 * self.scale {
                return None;
            }
            let mut t = 1.0;
            let mut moved = false;
            for _ in 0..12 {
                let q: Vec<f64> = x.iter().zip(&step).map(|(x, s)| x - t * s).collect();
                self.ev.eval(&q, &mut y);
                let s = size(&y);
                if s.is_finite() && (s < r || s == 0.0) {
                    (x, r, moved) = (q, s, true);
                    break;
                }
                t *= 0.5;
            }
            last = long * t;
            if !moved || r == 0.0 || last < 1e-16 * self.scale {
                break;
            }
        }
        // Residuo pequeño frente a lo que cambia la función alrededor.
        self.dv.eval(&x, &mut j);
        self.ev.eval(&x, &mut y);
        let slope = j.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let reach = x.iter().fold(self.scale * 1e-3, |m, v| m.max(v.abs()));
        let eps = 1e-12 * (1.0 + slope * reach);
        if size(&y) > eps {
            return None;
        }
        // Lo que mueve la solución un residuo del tamaño del redondeo: mucho si
        // la jacobiana es casi singular.
        let noise = 1e-15 * (1.0 + slope * reach);
        let mut error = last.max(1e-15 * reach);
        for k in 0..m {
            let mut r = vec![0.0; m];
            r[k] = noise;
            error = error.max(least(&j, &r, m, n).map_or(f64::INFINITY, |s| size(&s)));
        }
        Some(Point {
            error: error.min(1e-6 * self.scale),
            at: x,
        })
    }
}

/// Paso de mínimos cuadrados por las ecuaciones normales, con una pizca de
/// regularización si la jacobiana no tiene rango completo.
fn least(j: &[f64], y: &[f64], m: usize, n: usize) -> Option<Vec<f64>> {
    let big = j.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    if big == 0.0 {
        return None;
    }
    if m == n {
        let rows: linalg::Dense = j.chunks(n).map(<[f64]>::to_vec).collect();
        if let Some(s) = small_solve(rows, y.to_vec(), 1e-13 * big) {
            return Some(s);
        }
    }
    let mut a = vec![vec![0.0; n]; n];
    let mut b = vec![0.0; n];
    for k in 0..m {
        for r in 0..n {
            b[r] += j[k * n + r] * y[k];
            for c in 0..n {
                a[r][c] += j[k * n + r] * j[k * n + c];
            }
        }
    }
    for (r, row) in a.iter_mut().enumerate() {
        row[r] += 1e-14 * big * big;
    }
    small_solve(a, b, 0.0)
}

fn small_solve(mut a: linalg::Dense, mut b: Vec<f64>, tiny: f64) -> Option<Vec<f64>> {
    let n = b.len();
    for k in 0..n {
        let p = (k..n).max_by(|i, j| a[*i][k].abs().total_cmp(&a[*j][k].abs()))?;
        if a[p][k].abs() <= tiny {
            return None;
        }
        a.swap(p, k);
        b.swap(p, k);
        for i in k + 1..n {
            let f = a[i][k] / a[k][k];
            for c in k..n {
                a[i][c] -= f * a[k][c];
            }
            b[i] -= f * b[k];
        }
    }
    for k in (0..n).rev() {
        for c in k + 1..n {
            b[k] -= a[k][c] * b[c];
        }
        b[k] /= a[k][k];
    }
    b.iter().all(|x| x.is_finite()).then_some(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mathaxis_core::{expr::sym, parser::parse_expr};

    fn run(f: &[&str], vars: &[&str], r: f64) -> Found {
        let f: Vec<Expr> = f
            .iter()
            .map(|s| parse_expr(s, &Default::default()).unwrap())
            .collect();
        let v: Vec<Sym> = vars.iter().map(|v| sym(v)).collect();
        let region = vec![[-r, r]; v.len()];
        solve(&f, &v, &region, &|_| None, &Control::default()).unwrap()
    }

    #[test]
    fn every_solution_in_the_region_is_found() {
        let s = run(&["x^2 + y^2 - 4", "x y - 1"], &["x", "y"], 10.0);
        assert_eq!(s.points.len(), 4);
        assert!(!s.partial);
        let s = run(&["sin(x) - y", "cos(y) - x"], &["x", "y"], 10.0);
        assert_eq!(s.points.len(), 1, "{s:?}");
        let s = run(&["sin(x)", "sin(y)"], &["x", "y"], 10.0);
        assert_eq!(s.points.len(), 49);
        // Himmelblau: 9 puntos críticos.
        let s = run(
            &[
                "4x (x^2 + y - 11) + 2(x + y^2 - 7)",
                "2(x^2 + y - 11) + 4y (x + y^2 - 7)",
            ],
            &["x", "y"],
            10.0,
        );
        assert_eq!(s.points.len(), 9);
        let s = run(
            &["x^2 + y^2 + z^2 - 3", "x + y + z - 1", "x y z + 1"],
            &["x", "y", "z"],
            10.0,
        );
        assert_eq!(s.points.len(), 3, "{s:?}");
        // Tangentes: una raíz doble.
        let s = run(&["x^2 + y^2 - 1", "y - 1"], &["x", "y"], 10.0);
        assert_eq!(s.points.len(), 1, "{s:?}");
        let s = run(&["x^2 + y^2 + 1", "y - 1"], &["x", "y"], 10.0);
        assert!(s.points.is_empty() && !s.partial);
    }
}
