//! Intersección de un rayo con las superficies, para trazar en el espacio.

use crate::mesh::{cross, dot, sub, Mesh, P3};
use mathaxis_core::program::Bound;

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub from: P3,
    pub dir: P3,
}

impl Ray {
    pub fn at(&self, t: f64) -> P3 {
        std::array::from_fn(|k| self.from[k] + self.dir[k] * t)
    }

    /// Tramo del rayo dentro de la caja.
    pub fn clip(&self, b: &[[f64; 2]; 3]) -> Option<(f64, f64)> {
        let (mut lo, mut hi) = (0.0f64, f64::INFINITY);
        for k in 0..3 {
            if self.dir[k] == 0.0 {
                if self.from[k] < b[k][0] || self.from[k] > b[k][1] {
                    return None;
                }
                continue;
            }
            let (a, c) = (
                (b[k][0] - self.from[k]) / self.dir[k],
                (b[k][1] - self.from[k]) / self.dir[k],
            );
            lo = lo.max(a.min(c));
            hi = hi.min(a.max(c));
        }
        (lo < hi).then_some((lo, hi))
    }
}

/// Primer triángulo que toca el rayo dentro de `[lo, hi]`.
pub fn mesh(m: &Mesh, r: &Ray, (lo, hi): (f64, f64), keep: &dyn Fn(&P3) -> bool) -> Option<f64> {
    let mut best: Option<f64> = None;
    for t in &m.triangles {
        let [a, b, c] = t.map(|i| m.points[i as usize]);
        let (e1, e2) = (sub(b, a), sub(c, a));
        let p = cross(r.dir, e2);
        let det = dot(e1, p);
        if det == 0.0 {
            continue;
        }
        let s = sub(r.from, a);
        let u = dot(s, p) / det;
        if !(-1e-9..=1.0 + 1e-9).contains(&u) {
            continue;
        }
        let q = cross(s, e1);
        let v = dot(r.dir, q) / det;
        if v < -1e-9 || u + v > 1.0 + 1e-9 {
            continue;
        }
        let d = dot(e2, q) / det;
        if d >= lo && d <= hi && best.is_none_or(|b| d < b) && keep(&r.at(d)) {
            best = Some(d);
        }
    }
    best
}

/// Primer cruce de `f = 0` a lo largo del rayo.
pub fn implicit(
    f: &Bound,
    r: &Ray,
    (lo, hi): (f64, f64),
    keep: &dyn Fn(&P3) -> bool,
) -> Option<f64> {
    let mut ev = f.evaluator();
    let n = 800;
    let t = |i: usize| lo + (hi - lo) * i as f64 / n as f64;
    let mut prev = ev.at(&r.at(t(0)));
    for i in 1..=n {
        let v = ev.at(&r.at(t(i)));
        if prev.is_finite() && v.is_finite() && (prev < 0.0) != (v < 0.0) {
            let (mut a, mut b) = (t(i - 1), t(i));
            for _ in 0..60 {
                let m = 0.5 * (a + b);
                if (ev.at(&r.at(m)) < 0.0) == (prev < 0.0) {
                    a = m;
                } else {
                    b = m;
                }
            }
            let x = 0.5 * (a + b);
            // En un polo el valor no se acerca a cero.
            if ev.at(&r.at(x)).abs() <= prev.abs().max(v.abs()) * 1.01 && keep(&r.at(x)) {
                return Some(x);
            }
        }
        prev = v;
    }
    None
}
