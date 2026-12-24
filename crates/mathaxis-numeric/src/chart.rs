//! Histogramas y distribuciones de probabilidad.

use mathaxis_core::expr::OpKind;
use std::f64::consts::PI;

// -------------------------------------------------------------- histogramas

#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    pub from: f64,
    pub width: f64,
    pub counts: Vec<usize>,
    pub total: usize,
}

pub const MAX_BINS: i64 = 1000;

/// Intervalos iguales entre el menor y el mayor. Sin número, la regla de
/// Freedman-Diaconis con anchura redondeada.
pub fn histogram(data: &[f64], bins: Option<usize>) -> Option<Histogram> {
    let mut v: Vec<f64> = data.iter().copied().filter(|x| x.is_finite()).collect();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let (lo, hi) = (*v.first()?, *v.last()?);
    let span = hi - lo;
    let (from, width, count) = match bins {
        _ if span == 0.0 => (lo - 0.5, 1.0, 1),
        Some(k) => (lo, span / k as f64, k),
        None => {
            let quartile = |q: f64| {
                let p = q * (n - 1) as f64;
                let i = p.floor() as usize;
                v[i] + (v[(i + 1).min(n - 1)] - v[i]) * p.fract()
            };
            let iqr = quartile(0.75) - quartile(0.25);
            let ideal = 2.0 * iqr / (n as f64).cbrt();
            let sturges = span / ((n as f64).log2() + 1.0);
            let w = if ideal > 0.0 { ideal } else { sturges };
            let w = w.max(span / 200.0);
            let w = mathaxis_geometry::ticks::nice_step(span, (span / w).max(1.0));
            let from = (lo / w).floor() * w;
            let k = ((hi - from) / w).floor() as usize + 1;
            (from, w, k)
        }
    };
    let mut counts = vec![0; count];
    for x in &v {
        let i = ((x - from) / width).floor() as usize;
        counts[i.min(count - 1)] += 1;
    }
    Some(Histogram {
        from,
        width,
        counts,
        total: n,
    })
}

// ----------------------------------------------------------- distribuciones

/// Distribución con sus parámetros ya comprobados.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dist {
    Normal(f64, f64),
    Binomial(f64, f64),
    Poisson(f64),
    Student(f64),
    ChiSquare(f64),
}

const COF: [f64; 14] = [
    57.156_235_665_862_92,
    -59.597_960_355_475_49,
    14.136_097_974_741_746,
    -0.491_913_816_097_620_2,
    0.339_946_499_848_118_9e-4,
    0.465_236_289_270_485_8e-4,
    -0.983_744_753_048_795_6e-4,
    0.158_088_703_224_912_5e-3,
    -0.210_264_441_724_104_9e-3,
    0.217_439_618_115_212_64e-3,
    -0.164_318_106_536_763_9e-3,
    0.844_182_239_838_527_4e-4,
    -0.261_908_384_015_814_1e-4,
    0.368_991_826_595_316_3e-5,
];

/// Logaritmo de Γ para `x > 0`.
pub fn ln_gamma(x: f64) -> f64 {
    let t = x + 5.242_187_5;
    let mut s = 0.999_999_999_999_997_1;
    for (i, c) in COF.iter().enumerate() {
        s += c / (x + 1.0 + i as f64);
    }
    (x + 0.5) * t.ln() - t + (2.506_628_274_631_000_5 * s / x).ln()
}

/// Gamma incompleta regularizada inferior y superior.
fn gamma_pq(a: f64, x: f64) -> [f64; 2] {
    if x <= 0.0 {
        return [0.0, 1.0];
    }
    let front = (a * x.ln() - x - ln_gamma(a)).exp();
    if x < a + 1.0 {
        let (mut term, mut sum, mut k) = (1.0 / a, 1.0 / a, a);
        for _ in 0..100_000 {
            k += 1.0;
            term *= x / k;
            sum += term;
            if term < sum * 1e-17 {
                break;
            }
        }
        let p = (sum * front).min(1.0);
        [p, 1.0 - p]
    } else {
        let tiny = 1e-300;
        let mut b = x + 1.0 - a;
        let (mut c, mut d) = (1.0 / tiny, 1.0 / b);
        let mut h = d;
        for i in 1..100_000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = 1.0 / nonzero(an * d + b, tiny);
            c = nonzero(b + an / c, tiny);
            h *= d * c;
            if (d * c - 1.0).abs() < 1e-16 {
                break;
            }
        }
        let q = (front * h).min(1.0);
        [1.0 - q, q]
    }
}

fn nonzero(x: f64, tiny: f64) -> f64 {
    if x.abs() < tiny {
        tiny
    } else {
        x
    }
}

/// Beta incompleta regularizada.
fn beta(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let front = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (-x).ln_1p()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * fraction(a, b, x) / a
    } else {
        1.0 - front * fraction(b, a, 1.0 - x) / b
    }
}

/// Fracción continua de la beta incompleta.
fn fraction(a: f64, b: f64, x: f64) -> f64 {
    let tiny = 1e-300;
    let mut c = 1.0;
    let mut d = 1.0 / nonzero(1.0 - (a + b) * x / (a + 1.0), tiny);
    let mut h = d;
    for m in 1..100_000 {
        let m = m as f64;
        let mut turn = |k: f64| {
            d = 1.0 / nonzero(1.0 + k * d, tiny);
            c = nonzero(1.0 + k / c, tiny);
            h *= d * c;
            d * c
        };
        turn(m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m)));
        let last = turn(-(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0)));
        if (last - 1.0).abs() < 1e-16 {
            break;
        }
    }
    h
}

/// Cola superior de la normal típica, precisa también muy lejos.
fn normal_tail(z: f64) -> f64 {
    let [_, q] = gamma_pq(0.5, z * z / 2.0);
    if z >= 0.0 {
        q / 2.0
    } else {
        1.0 - q / 2.0
    }
}

impl Dist {
    /// `None` si algún parámetro no es válido.
    pub fn new(op: OpKind, a: &[f64]) -> Option<Dist> {
        let whole = |x: f64| x >= 0.0 && x.fract() == 0.0 && x <= 1e6;
        Some(match (op, a) {
            (OpKind::Normal, [m, s, ..]) if m.is_finite() && *s > 0.0 && s.is_finite() => {
                Dist::Normal(*m, *s)
            }
            (OpKind::Binomial, [n, p, ..]) if whole(*n) && *n >= 1.0 && (0.0..=1.0).contains(p) => {
                Dist::Binomial(*n, *p)
            }
            (OpKind::Poisson, [l, ..]) if *l > 0.0 && *l <= 1e6 => Dist::Poisson(*l),
            (OpKind::Student, [v, ..]) if *v > 0.0 && *v <= 1e6 => Dist::Student(*v),
            (OpKind::ChiSquare, [v, ..]) if *v > 0.0 && *v <= 1e6 => Dist::ChiSquare(*v),
            _ => return None,
        })
    }

    pub fn is_discrete(self) -> bool {
        matches!(self, Dist::Binomial(..) | Dist::Poisson(_))
    }

    /// Densidad, o probabilidad de un valor entero si es discreta.
    pub fn density(self, x: f64) -> f64 {
        match self {
            Dist::Normal(m, s) => {
                let z = (x - m) / s;
                (-z * z / 2.0).exp() / (s * (2.0 * PI).sqrt())
            }
            Dist::Binomial(n, p) => {
                if x < 0.0 || x > n || x.fract() != 0.0 {
                    return 0.0;
                }
                if p == 0.0 || p == 1.0 {
                    return f64::from(u8::from(x == n * p));
                }
                let c = ln_gamma(n + 1.0) - ln_gamma(x + 1.0) - ln_gamma(n - x + 1.0);
                (c + x * p.ln() + (n - x) * (-p).ln_1p()).exp()
            }
            Dist::Poisson(l) => {
                if x < 0.0 || x.fract() != 0.0 {
                    return 0.0;
                }
                (x * l.ln() - l - ln_gamma(x + 1.0)).exp()
            }
            Dist::Student(v) => (ln_gamma((v + 1.0) / 2.0)
                - ln_gamma(v / 2.0)
                - (v * PI).ln() / 2.0
                - (v + 1.0) / 2.0 * (x * x / v).ln_1p())
            .exp(),
            Dist::ChiSquare(v) => {
                if x < 0.0 {
                    return 0.0;
                }
                let k = v / 2.0;
                if x == 0.0 {
                    return if k > 1.0 {
                        0.0
                    } else if k == 1.0 {
                        0.5
                    } else {
                        f64::INFINITY
                    };
                }
                ((k - 1.0) * x.ln() - x / 2.0 - k * 2f64.ln() - ln_gamma(k)).exp()
            }
        }
    }

    /// P(X ≤ x) y P(X > x).
    pub fn split(self, x: f64) -> [f64; 2] {
        if x == f64::INFINITY {
            return [1.0, 0.0];
        }
        if x == f64::NEG_INFINITY {
            return [0.0, 1.0];
        }
        match self {
            Dist::Normal(m, s) => {
                let z = (x - m) / s;
                [normal_tail(-z), normal_tail(z)]
            }
            Dist::Binomial(n, p) => {
                let k = x.floor();
                if k < 0.0 {
                    [0.0, 1.0]
                } else if k >= n {
                    [1.0, 0.0]
                } else {
                    [beta(n - k, k + 1.0, 1.0 - p), beta(k + 1.0, n - k, p)]
                }
            }
            Dist::Poisson(l) => {
                if x < 0.0 {
                    return [0.0, 1.0];
                }
                let [p, q] = gamma_pq(x.floor() + 1.0, l);
                [q, p]
            }
            Dist::Student(v) => {
                let tail = beta(v / 2.0, 0.5, v / (v + x * x)) / 2.0;
                if x >= 0.0 {
                    [1.0 - tail, tail]
                } else {
                    [tail, 1.0 - tail]
                }
            }
            Dist::ChiSquare(v) => gamma_pq(v / 2.0, x / 2.0),
        }
    }

    /// P(a ≤ X ≤ b), restando por la cola donde no se pierden cifras.
    pub fn between(self, a: f64, b: f64) -> f64 {
        if b < a {
            return 0.0;
        }
        let below = if self.is_discrete() {
            a.ceil() - 1.0
        } else {
            a
        };
        let ([p, q], [r, s]) = (self.split(below), self.split(b));
        (if p > 0.5 { q - s } else { r - p }).max(0.0)
    }

    /// Media y desviación típica, si existen.
    pub fn moments(self) -> [Option<f64>; 2] {
        match self {
            Dist::Normal(m, s) => [Some(m), Some(s)],
            Dist::Binomial(n, p) => [Some(n * p), Some((n * p * (1.0 - p)).sqrt())],
            Dist::Poisson(l) => [Some(l), Some(l.sqrt())],
            Dist::Student(v) => [
                (v > 1.0).then_some(0.0),
                (v > 2.0).then(|| (v / (v - 2.0)).sqrt()),
            ],
            Dist::ChiSquare(v) => [Some(v), Some((2.0 * v).sqrt())],
        }
    }

    /// Intervalo fuera del cual la densidad no se aprecia.
    pub fn window(self) -> [f64; 2] {
        match self {
            Dist::Normal(m, s) => [m - 6.0 * s, m + 6.0 * s],
            Dist::Student(v) => {
                let r = if v > 5.0 { 6.0 } else { 12.0 };
                [-r, r]
            }
            Dist::ChiSquare(v) => [0.0, v + 8.0 * (2.0 * v).sqrt() + 4.0],
            Dist::Binomial(n, p) => {
                let (m, s) = (n * p, (n * p * (1.0 - p)).sqrt());
                [
                    (m - 6.0 * s - 1.0).max(0.0).floor(),
                    (m + 6.0 * s + 1.0).min(n).ceil(),
                ]
            }
            Dist::Poisson(l) => {
                let s = l.sqrt();
                [
                    (l - 6.0 * s - 1.0).max(0.0).floor(),
                    (l + 7.0 * s + 2.0).ceil(),
                ]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probabilities_match_tables() {
        let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-13 * b.abs().max(1e-3), "{a} {b}");
        let z = Dist::Normal(0.0, 1.0);
        close(z.between(-1.0, 1.0), 0.682_689_492_137_085_9);
        close(z.between(-1.96, 1.96), 0.950_004_209_703_558_7);
        // Cola lejana con todas sus cifras.
        let far = z.between(8.0, f64::INFINITY);
        assert!(
            (far / 6.220_960_574_271_785e-16 - 1.0).abs() < 1e-10,
            "{far}"
        );
        // t con 1 grado es Cauchy y con 2 tiene forma cerrada.
        close(Dist::Student(1.0).between(-1.0, 1.0), 0.5);
        close(
            Dist::Student(2.0).split(1.0)[0],
            0.5 + 1.0 / (2.0 * 3f64.sqrt()),
        );
        // χ² con 2 grados es exponencial.
        close(Dist::ChiSquare(2.0).split(3.0)[1], (-1.5f64).exp());
        close(Dist::Binomial(10.0, 0.5).between(4.0, 6.0), 672.0 / 1024.0);
        close(Dist::Binomial(10.0, 0.5).between(0.0, 10.0), 1.0);
        close(Dist::Poisson(3.0).between(0.0, 2.0), 8.5 * (-3f64).exp());
        close(Dist::Poisson(3.0).density(2.0), 4.5 * (-3f64).exp());
        assert_eq!(Dist::new(OpKind::Normal, &[0.0, 0.0]), None);
        assert_eq!(Dist::new(OpKind::Binomial, &[2.5, 0.5]), None);
    }

    #[test]
    fn densities_add_up_to_their_probability() {
        for d in [
            Dist::Normal(2.0, 0.5),
            Dist::Student(4.0),
            Dist::ChiSquare(5.0),
        ] {
            let (a, b, n) = (0.7, 2.9, 2000);
            let h = (b - a) / n as f64;
            let s: f64 = (0..n)
                .map(|i| d.density(a + h * (i as f64 + 0.5)) * h)
                .sum();
            assert!((s - d.between(a, b)).abs() < 1e-6, "{d:?}");
        }
        for d in [Dist::Binomial(37.0, 0.3), Dist::Poisson(12.5)] {
            let s: f64 = (3..=15).map(|k| d.density(k as f64)).sum();
            assert!((s - d.between(3.0, 15.0)).abs() < 1e-12, "{d:?}");
        }
    }

    #[test]
    fn histograms_count_everything_once() {
        let v: Vec<f64> = (0..100).map(|k| (k % 10) as f64).collect();
        let h = histogram(&v, Some(3)).unwrap();
        assert_eq!(h.counts, [30, 30, 40]);
        let h = histogram(&v, None).unwrap();
        assert_eq!(h.counts.iter().sum::<usize>(), 100);
        assert!(h.from <= 0.0 && h.from + h.width * h.counts.len() as f64 > 9.0);
        assert_eq!(histogram(&[2.0, 2.0], None).unwrap().counts, [2]);
        assert_eq!(histogram(&[f64::NAN], None), None);
    }
}
