//! Raíces, extremos e intersecciones de funciones de una variable.
//!
//! El intervalo se descarta por trozos con aritmética de intervalos, de modo
//! que una raíz no se pierde entre dos muestras. Las que quedan se afinan con
//! Brent y Newton.

use crate::control::Control;
use mathaxis_core::{
    calculus,
    expr::Expr,
    interval::Interval,
    program::{Bound, Evaluator, Program},
    strings::Msg,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Root {
    pub x: f64,
    /// Cota del error de `x`.
    pub error: f64,
    /// La función toca el cero sin cruzarlo (multiplicidad par).
    pub touches: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roots {
    pub roots: Vec<Root>,
    /// Se alcanzó el límite de búsqueda: podría haber más.
    pub partial: bool,
    /// La función es nula en todo el intervalo.
    pub identically_zero: bool,
}

pub const MAX_ROOTS: usize = 500;

/// Método de Brent en `[a, b]` con cambio de signo.
pub fn brent(f: &mut dyn FnMut(f64) -> f64, mut a: f64, mut b: f64) -> (f64, f64) {
    let (mut fa, mut fb) = (f(a), f(b));
    if fa == 0.0 {
        return (a, 0.0);
    }
    if fb == 0.0 {
        return (b, 0.0);
    }
    let (mut c, mut fc) = (a, fa);
    let mut d = b - a;
    let mut e = d;
    for _ in 0..200 {
        if (fb > 0.0) == (fc > 0.0) {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            a = b;
            b = c;
            c = a;
            fa = fb;
            fb = fc;
            fc = fa;
        }
        let tol = 2.0 * f64::EPSILON * b.abs() + 1e-300;
        let m = 0.5 * (c - b);
        if m.abs() <= tol || fb == 0.0 {
            return (b, m.abs().max(f64::EPSILON * b.abs()));
        }
        if e.abs() >= tol && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (mut p, mut q) = if a == c {
                (2.0 * m * s, 1.0 - s)
            } else {
                let (q, r) = (fa / fc, fb / fc);
                (
                    s * (2.0 * m * q * (q - r) - (b - a) * (r - 1.0)),
                    (q - 1.0) * (r - 1.0) * (s - 1.0),
                )
            };
            if p > 0.0 {
                q = -q;
            }
            p = p.abs();
            if 2.0 * p < (3.0 * m * q - (tol * q).abs()).min((e * q).abs()) {
                e = d;
                d = p / q;
            } else {
                d = m;
                e = m;
            }
        } else {
            d = m;
            e = m;
        }
        a = b;
        fa = fb;
        b += if d.abs() > tol { d } else { tol.copysign(m) };
        fb = f(b);
    }
    (b, (c - b).abs())
}

/// Función con su derivada, cuando existe.
pub struct Curve1 {
    f: Program,
    d: Option<Program>,
    params: Vec<f64>,
    dparams: Vec<f64>,
}

impl Curve1 {
    pub fn new(f: &Expr, var: &str, value: &dyn Fn(&str) -> Option<f64>) -> Result<Curve1, Msg> {
        let p = Program::one(f, &[var])?;
        let d = calculus::diff(f, var, 1)
            .ok()
            .and_then(|e| Program::one(&e, &[var]).ok());
        let params = p.bind(value).params;
        let dparams = d.as_ref().map(|d| d.bind(value).params).unwrap_or_default();
        Ok(Curve1 {
            f: p,
            d,
            params,
            dparams,
        })
    }

    fn bound(&self) -> Bound<'_> {
        Bound {
            prog: &self.f,
            params: self.params.clone(),
        }
    }

    fn slope(&self) -> Option<Bound<'_>> {
        self.d.as_ref().map(|prog| Bound {
            prog,
            params: self.dparams.clone(),
        })
    }

    pub fn eval(&self, x: f64) -> f64 {
        self.bound().evaluator().at(&[x])
    }
}

/// Tamaño típico de la función, para juzgar qué es «casi cero».
fn typical(ev: &mut Evaluator, a: f64, b: f64) -> f64 {
    let mut v: Vec<f64> = (0..=64)
        .map(|k| ev.at(&[a + (b - a) * k as f64 / 64.0]).abs())
        .filter(|y| y.is_finite())
        .collect();
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(1.0).max(1e-300)
}

struct Finder<'a> {
    f: Bound<'a>,
    d: Option<Bound<'a>>,
    ev: Evaluator<'a>,
    dev: Option<Evaluator<'a>>,
    size: f64,
    out: Roots,
}

impl Finder<'_> {
    fn at(&mut self, x: f64) -> f64 {
        self.ev.at(&[x])
    }

    /// Un cruce de signo es raíz solo si la función se acerca a cero en él.
    fn cross(&mut self, l: f64, r: f64) {
        let ev = &mut self.ev;
        let (mut x, mut e) = brent(&mut |x| ev.at(&[x]), l, r);
        // Un paso de Newton mejora la última cifra.
        if let Some(dev) = &mut self.dev {
            let (y, d) = (self.ev.at(&[x]), dev.at(&[x]));
            let n = x - y / d;
            if n.is_finite() && (n - x).abs() <= 1e-9 * (1.0 + x.abs()) && n >= l && n <= r {
                let z = self.ev.at(&[n]);
                if z.abs() < y.abs() {
                    x = n;
                }
                e = ((n - x).abs() + (y.abs().min(z.abs()) + f64::EPSILON * self.size) / d.abs())
                    .max(2.0 * f64::EPSILON * x.abs());
            }
        }
        let y = self.at(x);
        let (u, v) = (self.at(l).abs(), self.at(r).abs());
        let near = y == 0.0 || (y.abs() <= 1e-6 * self.size && y.abs() <= u.max(v));
        let steep = {
            // En un polo el valor crece al acercarse.
            let h = 1e-7 * (1.0 + x.abs());
            y.abs() > self.at(x - h).abs().min(self.at(x + h).abs())
        };
        if near && !steep {
            self.push(x, e, false);
        }
    }

    /// Error de un punto donde la función da cero justo: el redondeo entre la
    /// pendiente. Con pendiente casi nula puede haber muchos.
    fn slack(&mut self, x: f64) -> f64 {
        let d = self.dev.as_mut().map_or(f64::NAN, |d| d.at(&[x]).abs());
        let e = f64::EPSILON * self.size.min(1.0) / d;
        if e.is_finite() {
            e.min(1e-6 * (1.0 + x.abs()))
        } else {
            1e-6 * (1.0 + x.abs())
        }
    }

    fn push(&mut self, x: f64, error: f64, touches: bool) {
        let x = if x == 0.0 { 0.0 } else { x };
        self.out.roots.push(Root {
            x,
            error: error.max(f64::EPSILON * x.abs()),
            touches,
        });
    }

    fn run(&mut self, a: f64, b: f64, ctl: &Control) {
        let mut stack = vec![(a, b)];
        let mut left: Vec<(f64, f64)> = Vec::new();
        let mut budget = 60_000;
        let min = (b - a) * 1e-10;
        while let Some((l, r)) = stack.pop() {
            if budget == 0 || self.out.roots.len() >= MAX_ROOTS || left.len() > 20_000 {
                self.out.partial = true;
                break;
            }
            if budget % 512 == 0 && ctl.is_cancelled() {
                self.out.partial = true;
                break;
            }
            budget -= 1;
            let x = [Interval::new(l, r)];
            let y = self.f.interval(&x)[0];
            if y.is_empty() || !y.has_zero() {
                continue;
            }
            if y.lo == 0.0 && y.hi == 0.0 && r > l {
                if (l, r) == (a, b) {
                    self.out.identically_zero = true;
                    return;
                }
                left.push((l, r));
                continue;
            }
            if y.cont && r > l {
                let s = self.d.as_ref().map(|d| d.interval(&x)[0]);
                if s.is_some_and(|s| s.cont && !s.is_empty() && !s.has_zero()) {
                    // Monótona: como mucho una raíz.
                    let (u, v) = (self.at(l), self.at(r));
                    if u == 0.0 {
                        let e = self.slack(l);
                        self.push(l, e, false);
                    } else if v == 0.0 {
                        let e = self.slack(r);
                        self.push(r, e, false);
                    } else if (u > 0.0) != (v > 0.0) {
                        self.cross(l, r);
                    }
                    continue;
                }
            }
            let m = 0.5 * (l + r);
            if r - l <= min || m <= l || m >= r {
                left.push((l, r));
                continue;
            }
            stack.push((m, r));
            stack.push((l, m));
        }
        self.leftovers(left, a, b);
    }

    /// Zonas mínimas que no se pudieron descartar: raíces múltiples, bordes
    /// del dominio, polos o saltos.
    fn leftovers(&mut self, mut left: Vec<(f64, f64)>, a: f64, b: f64) {
        left.sort_by(|p, q| p.0.total_cmp(&q.0));
        let gap = (b - a) * 1e-7;
        let mut zones: Vec<(f64, f64)> = Vec::new();
        for (l, r) in left {
            match zones.last_mut() {
                Some(z) if l - z.1 <= gap => z.1 = r,
                _ => zones.push((l, r)),
            }
        }
        for (l, r) in zones {
            let w = ((r - l) * 0.5).max(1e-9 * (b - a));
            let (l, r) = ((l - w).max(a), (r + w).min(b));
            let (u, v) = (self.at(l), self.at(r));
            if u.is_finite() && v.is_finite() && u != 0.0 && v != 0.0 && (u > 0.0) != (v > 0.0) {
                self.cross(l, r);
                continue;
            }
            // Mínimo de |f|: primero con la derivada, después por muestreo.
            let mut best = (f64::INFINITY, l);
            let mut consider = |x: f64, y: f64| {
                if y.abs() < best.0 {
                    best = (y.abs(), x);
                }
            };
            for k in 0..=200 {
                let x = l + (r - l) * k as f64 / 200.0;
                consider(x, self.ev.at(&[x]));
            }
            let nice = {
                let k = 10f64.powi(9);
                (0.5 * (l + r) * k).round() / k
            };
            for x in [nice, a, b] {
                if x >= l && x <= r {
                    consider(x, self.ev.at(&[x]));
                }
            }
            if let Some(d) = &mut self.dev {
                let (p, q) = (d.at(&[l]), d.at(&[r]));
                if p.is_finite() && q.is_finite() && (p > 0.0) != (q > 0.0) {
                    let (x, _) = brent(&mut |x| d.at(&[x]), l, r);
                    let y = self.ev.at(&[x]);
                    if y.abs() <= best.0 * 1.000001 + 1e-15 * self.size {
                        best = (y.abs(), x);
                    }
                }
            }
            let (y, x) = best;
            if !y.is_finite() {
                continue;
            }
            let h = 4e-16 * (x.abs() + 1e-300);
            let iv = self.f.interval(&[Interval::new(x - h, x + h)])[0];
            let edge = u.is_nan() || v.is_nan() || x == a || x == b;
            let limit = if edge { 1e-7 } else { 1e-12 };
            // Error de redondeo de la propia evaluación.
            let noise = if iv.cont { (iv.hi - iv.lo).abs() } else { 0.0 };
            if y == 0.0 || (iv.has_zero() && y <= limit * self.size + noise.min(1e-9 * self.size)) {
                let exact = self.at(nice) == 0.0;
                let x = if exact { nice } else { x };
                self.push(x, if exact { 0.0 } else { 1e-8 * (1.0 + x.abs()) }, !edge);
            }
        }
    }
}

/// Todas las raíces en `[a, b]`, ordenadas.
pub fn roots(c: &Curve1, a: f64, b: f64, ctl: &Control) -> Roots {
    let (a, b) = (a.min(b), a.max(b));
    if !(a.is_finite() && b.is_finite()) || a == b {
        return Roots::default();
    }
    let f = c.bound();
    let mut ev = f.evaluator();
    let size = typical(&mut ev, a, b);
    let d = c.slope();
    let dev = d.as_ref().map(|d| d.evaluator());
    let mut s = Finder {
        f,
        d,
        ev,
        dev,
        size,
        out: Roots::default(),
    };
    s.run(a, b, ctl);
    let mut r = s.out;
    r.roots.sort_by(|p, q| p.x.total_cmp(&q.x));
    let tol = 1e-9 * (b - a);
    r.roots.dedup_by(|q, p| {
        let same = q.x - p.x <= tol.max(p.error + q.error);
        if same && q.error < p.error {
            *p = *q;
        }
        same
    });
    r
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtremumKind {
    Max,
    Min,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extremum {
    pub x: f64,
    pub y: f64,
    pub error: f64,
    pub kind: ExtremumKind,
    /// La derivada no existe en el punto.
    pub corner: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extrema {
    pub points: Vec<Extremum>,
    pub partial: bool,
    pub constant: bool,
}

/// Extremos locales interiores de `f` en `[a, b]`.
pub fn extrema(
    f: &Expr,
    var: &str,
    a: f64,
    b: f64,
    value: &dyn Fn(&str) -> Option<f64>,
    ctl: &Control,
) -> Result<Extrema, Msg> {
    let (a, b) = (a.min(b), a.max(b));
    let c = Curve1::new(f, var, value)?;
    let d = calculus::diff(f, var, 1)?;
    let dc = Curve1::new(&d, var, value)?;
    let r = roots(&dc, a, b, ctl);
    let mut out = Extrema {
        partial: r.partial,
        constant: r.identically_zero,
        points: Vec::new(),
    };
    let bound = c.bound();
    let mut ev = bound.evaluator();
    let db = dc.bound();
    let mut dev = db.evaluator();
    let mut spots: Vec<(f64, f64, bool)> = r.roots.iter().map(|r| (r.x, r.error, false)).collect();
    // Picos: la derivada cambia de signo con un salto.
    let n = 4000;
    let mut prev: Option<(f64, f64)> = None;
    for k in 0..=n {
        let x = a + (b - a) * (k as f64 + 0.137) / (n as f64 + 0.274);
        let s = dev.at(&[x]);
        if !s.is_finite() || s == 0.0 {
            prev = None;
            continue;
        }
        if let Some((px, ps)) = prev {
            if (ps > 0.0) != (s > 0.0) && !spots.iter().any(|q| q.0 >= px && q.0 <= x) {
                let (mut l, mut r) = (px, x);
                for _ in 0..80 {
                    let m = 0.5 * (l + r);
                    if m <= l || m >= r {
                        break;
                    }
                    let v = dev.at(&[m]);
                    if v == 0.0 || !v.is_finite() {
                        l = m;
                        r = m;
                        break;
                    }
                    if (v > 0.0) == (ps > 0.0) {
                        l = m;
                    } else {
                        r = m;
                    }
                }
                let k = 1e12;
                let near = ((0.5 * (l + r)) * k).round() / k;
                let x = if (near - l).abs() <= 1e-11 {
                    near
                } else {
                    0.5 * (l + r)
                };
                spots.push((x, r - l, true));
            }
        }
        prev = Some((x, s));
    }
    spots.sort_by(|p, q| p.0.total_cmp(&q.0));
    for i in 0..spots.len() {
        let (x, error, corner) = spots[i];
        if x <= a || x >= b {
            continue;
        }
        let y = ev.at(&[x]);
        if !y.is_finite() {
            continue;
        }
        // Se compara con puntos a medio camino de los demás candidatos.
        let l = if i > 0 { spots[i - 1].0 } else { a };
        let r = spots.get(i + 1).map_or(b, |s| s.0);
        let h = (0.4 * (x - l).min(r - x)).min(1e-3 * (b - a));
        let (sl, sr) = (dev.at(&[x - h]), dev.at(&[x + h]));
        let (yl, yr) = (ev.at(&[x - h]), ev.at(&[x + h]));
        if !(yl.is_finite() && yr.is_finite()) {
            continue;
        }
        // Un salto o un polo no es un extremo.
        if corner {
            let t = 1e-9 * (1.0 + x.abs());
            let jump = (ev.at(&[x - t]) - y).abs().max((ev.at(&[x + t]) - y).abs());
            if !(jump <= 1e-3 * ((yl - y).abs() + (yr - y).abs()) + 1e-12 * y.abs()) {
                continue;
            }
        }
        let kind = if sl > 0.0 && sr < 0.0 && yl <= y && yr <= y {
            ExtremumKind::Max
        } else if sl < 0.0 && sr > 0.0 && yl >= y && yr >= y {
            ExtremumKind::Min
        } else {
            continue;
        };
        out.points.push(Extremum {
            x,
            y,
            error,
            kind,
            corner,
        });
    }
    Ok(out)
}
