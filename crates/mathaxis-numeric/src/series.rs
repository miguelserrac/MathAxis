//! Sumas y productos numéricos, también con infinitos términos, y coeficientes
//! de Fourier.

use crate::{
    quad::{self, Status},
    Control,
};
use mathaxis_core::{
    calculus,
    expr::{Const, Expr, Sym},
    parser::Range,
    program::Program,
    strings::Msg,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Total {
    pub value: f64,
    pub error: f64,
}

/// Suma compensada.
#[derive(Default)]
struct Kahan {
    s: f64,
    c: f64,
}

impl Kahan {
    fn add(&mut self, x: f64) {
        let t = self.s + x;
        self.c += if self.s.abs() >= x.abs() {
            (self.s - t) + x
        } else {
            (x - t) + self.s
        };
        self.s = t;
    }
    fn value(&self) -> f64 {
        self.s + self.c
    }
}

/// Términos que se suman uno a uno como máximo.
pub const MAX_TERMS: i64 = 20_000_000;

type Value<'a> = &'a dyn Fn(&str) -> Option<f64>;

/// Suma o producto de `a` a `b`.
pub fn finite(
    f: &Expr,
    n: &str,
    [a, b]: [i64; 2],
    product: bool,
    value: Value,
    ctl: &Control,
) -> Result<Option<Total>, Msg> {
    let p = Program::one(f, &[n])?;
    let bound = p.bind(value);
    let mut ev = bound.evaluator();
    let mut size = 0.0f64;
    let (mut s, mut z) = (Kahan::default(), 1.0);
    for (i, k) in (a..=b).enumerate() {
        if i % 65_536 == 0 && ctl.is_cancelled() {
            return Ok(None);
        }
        let x = ev.at(&[k as f64]);
        if product {
            z *= x;
        } else {
            s.add(x);
            size = size.max(x.abs());
        }
    }
    let v = if product { z } else { s.value() };
    let terms = (b - a + 1).max(1) as f64;
    let error = if product {
        v.abs() * terms * f64::EPSILON
    } else {
        4.0 * f64::EPSILON * (v.abs() + size)
    };
    Ok(Some(Total { value: v, error }))
}

/// Suma de infinitos términos de una serie que converge.
pub fn infinite(
    f: &Expr,
    n: &Sym,
    a: i64,
    value: Value,
    ctl: &Control,
) -> Result<Option<Total>, Msg> {
    let p = Program::one(f, &[n])?;
    let bound = p.bind(value);
    let mut ev = bound.evaluator();
    let mut at = |x: f64| ev.at(&[x]);
    // Convergencia rápida: basta con sumar.
    let mut s = Kahan::default();
    let mut still = 0;
    for k in 0..4000 {
        let x = at((a + k) as f64);
        if !x.is_finite() {
            return Ok(None);
        }
        s.add(x);
        still = if x.abs() <= 1e-18 * (1e-280 + s.value().abs()) {
            still + 1
        } else {
            0
        };
        if still >= 8 {
            let v = s.value();
            return Ok(Some(Total {
                value: v,
                error: 4.0 * f64::EPSILON * v.abs(),
            }));
        }
    }
    let first: Vec<f64> = (0..60).map(|k| at((a + 20 + k) as f64)).collect();
    if first.windows(2).all(|w| w[0] * w[1] < 0.0) {
        // Cohen, Rodríguez Villegas y Zagier para series alternadas.
        let start = a + 20;
        let mut head = Kahan::default();
        for k in a..start {
            head.add(at(k as f64));
        }
        let sign = first[0].signum();
        let mut tail = |m: i32| {
            let d = (3.0 + 8f64.sqrt()).powi(m);
            let d = 0.5 * (d + 1.0 / d);
            let (mut b, mut c, mut s) = (-1.0, -d, 0.0);
            for k in 0..m {
                c = b - c;
                s += c * at((start + i64::from(k)) as f64).abs();
                let (k, m) = (f64::from(k), f64::from(m));
                b *= (k + m) * (k - m) / ((k + 0.5) * (k + 1.0));
            }
            sign * s / d
        };
        let (p, q) = (tail(20), tail(28));
        let v = head.value() + q;
        return Ok(Some(Total {
            value: v,
            error: (p - q).abs() + 4.0 * f64::EPSILON * v.abs(),
        }));
    }
    // Euler-Maclaurin para términos suaves.
    let cut = a.max(1) + 60;
    let x = cut as f64;
    let smooth = (0..20).all(|k| at(x + 0.37 * f64::from(k)).is_finite());
    if !smooth {
        return Ok(None);
    }
    let mut head = Kahan::default();
    for k in a..cut {
        head.add(at(k as f64));
    }
    let over = [Range {
        var: n.clone(),
        lo: Expr::int(cut),
        hi: Expr::Const(Const::Inf),
    }];
    let q = quad::integrate(f, &over, value, ctl)?;
    if !matches!(q.status, Status::Converged | Status::Loose) {
        return Ok(None);
    }
    let mut last = 0.0;
    head.add(q.value);
    head.add(0.5 * at(x));
    for (k, c) in [
        (1, -1.0 / 12.0),
        (3, 1.0 / 720.0),
        (5, -1.0 / 30_240.0),
        (7, 1.0 / 1_209_600.0),
    ] {
        let d = Program::one(&calculus::diff(f, n, k)?, &[n])?;
        let b = d.bind(value);
        last = c * b.evaluator().at(&[x]);
        head.add(last);
    }
    let v = head.value();
    Ok(v.is_finite().then(|| Total {
        value: v,
        error: q.error + last.abs() + 4.0 * f64::EPSILON * v.abs(),
    }))
}

/// Coeficientes `(aₖ, bₖ)` de `f` en `[-l, l]` para `k = 0..=n`, por muestreo.
/// Precisos para dibujar; en un salto el error es del orden del paso.
pub fn fourier(f: &mut dyn FnMut(f64) -> f64, l: f64, n: usize) -> Vec<[f64; 2]> {
    let m = 4096.max(32 * n);
    let y: Vec<f64> = (0..m)
        .map(|i| {
            let v = f(l * (2.0 * (i as f64 + 0.5) / m as f64 - 1.0));
            if v.is_finite() {
                v
            } else {
                0.0
            }
        })
        .collect();
    (0..=n)
        .map(|k| {
            let w = std::f64::consts::PI * k as f64;
            let mut c = [0.0; 2];
            for (i, y) in y.iter().enumerate() {
                let t = w * (2.0 * (i as f64 + 0.5) / m as f64 - 1.0);
                c[0] += y * t.cos();
                c[1] += y * t.sin();
            }
            c.map(|x| 2.0 * x / m as f64)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mathaxis_core::{expr::sym, parser::parse_expr};

    #[test]
    fn infinite_sums_are_accurate() {
        let pi = std::f64::consts::PI;
        for (f, a, want) in [
            ("1/n^2", 1, 1.644_934_066_848_226_4),
            ("1/n^3", 1, 1.202_056_903_159_594_2),
            ("1/n^1.1", 1, 10.584_448_464_950_81),
            ("(-1)^n/(2n+1)", 0, pi / 4.0),
            ("(-1)^(n+1)/n", 1, std::f64::consts::LN_2),
            ("1/n!", 0, std::f64::consts::E),
            ("0.9^n", 0, 10.0),
            ("(-1)^n/sqrt(n+1)", 0, 0.604_898_643_421_630_4),
            ("1/(n^2+1)", 0, 0.5 + 0.5 * pi / pi.tanh()),
        ] {
            let e = parse_expr(f, &Default::default()).unwrap();
            let t = infinite(&e, &sym("n"), a, &|_| None, &Control::default())
                .unwrap()
                .unwrap();
            assert!((t.value - want).abs() < 1e-11 * want.abs(), "{f}: {t:?}");
            assert!((t.value - want).abs() <= t.error + 1e-14, "{f}: {t:?}");
        }
    }
}
