//! Funciones elementales y especiales, y la aritmética que comparten los
//! ejecutores de `f64`, intervalos y números duales.

use crate::expr::{CmpOp, Func};
use std::f64::consts::{LN_2, PI};

/// Operaciones que necesita el intérprete de bytecode.
pub trait Scalar: Copy {
    fn constant(x: f64) -> Self;
    fn add(self, o: Self) -> Self;
    fn sub(self, o: Self) -> Self;
    fn mul(self, o: Self) -> Self;
    fn div(self, o: Self) -> Self;
    fn neg(self) -> Self;
    fn powi(self, n: i32) -> Self;
    /// Potencia de exponente racional reducido `p/q`, con raíces impares reales.
    fn powr(self, p: i32, q: i32) -> Self;
    fn pow(self, o: Self) -> Self;
    fn f1(self, f: Func) -> Self;
    fn f2(self, f: Func, o: Self) -> Self;
    /// 1 si se cumple y 0 si no.
    fn cmp(self, op: CmpOp, o: Self) -> Self;
    fn and(self, o: Self) -> Self;
    fn select(self, yes: Self, no: Self) -> Self;
}

impl Scalar for f64 {
    fn constant(x: f64) -> f64 {
        x
    }
    fn add(self, o: f64) -> f64 {
        self + o
    }
    fn sub(self, o: f64) -> f64 {
        self - o
    }
    fn mul(self, o: f64) -> f64 {
        self * o
    }
    fn div(self, o: f64) -> f64 {
        // Una división por cero no está definida: no se devuelve infinito.
        if o == 0.0 {
            f64::NAN
        } else {
            self / o
        }
    }
    fn neg(self) -> f64 {
        -self
    }
    fn powi(self, n: i32) -> f64 {
        // NaN⁰ sería 1: un valor sin definir no puede volverse válido.
        if self.is_nan() || (n < 0 && self == 0.0) {
            f64::NAN
        } else {
            f64::powi(self, n)
        }
    }
    fn powr(self, p: i32, q: i32) -> f64 {
        powr(self, p, q)
    }
    fn pow(self, o: f64) -> f64 {
        if self.is_nan() || o.is_nan() || (self == 0.0 && o < 0.0) {
            f64::NAN
        } else {
            self.powf(o)
        }
    }
    fn f1(self, f: Func) -> f64 {
        apply1(f, self)
    }
    fn f2(self, f: Func, o: f64) -> f64 {
        apply2(f, self, o)
    }
    fn cmp(self, op: CmpOp, o: f64) -> f64 {
        op.test(self, o) as u8 as f64
    }
    fn and(self, o: f64) -> f64 {
        self * o
    }
    fn select(self, yes: f64, no: f64) -> f64 {
        if self != 0.0 {
            yes
        } else {
            no
        }
    }
}

pub fn powr(x: f64, p: i32, q: i32) -> f64 {
    if x == 0.0 {
        return if p < 0 { f64::NAN } else { 0.0 };
    }
    let root = |a: f64| match q {
        1 => a,
        2 => a.sqrt(),
        3 => a.cbrt(),
        _ => a.powf(1.0 / q as f64),
    };
    let mag = if p.unsigned_abs() <= 8 && q <= 3 {
        f64::powi(root(x.abs()), p)
    } else {
        x.abs().powf(p as f64 / q as f64)
    };
    if x > 0.0 {
        mag
    } else if q % 2 == 0 {
        f64::NAN
    } else if p % 2 == 0 {
        mag
    } else {
        -mag
    }
}

pub fn apply1(f: Func, x: f64) -> f64 {
    match f {
        Func::Sin => x.sin(),
        Func::Cos => x.cos(),
        Func::Tan => x.tan(),
        Func::Asin => x.asin(),
        Func::Acos => x.acos(),
        Func::Atan => x.atan(),
        Func::Sinh => x.sinh(),
        Func::Cosh => x.cosh(),
        Func::Tanh => x.tanh(),
        Func::Asinh => x.asinh(),
        Func::Acosh => x.acosh(),
        Func::Atanh => {
            if x.abs() >= 1.0 {
                f64::NAN
            } else {
                x.atanh()
            }
        }
        Func::Exp => x.exp(),
        Func::Ln => {
            if x <= 0.0 {
                f64::NAN
            } else {
                x.ln()
            }
        }
        Func::Log => {
            if x <= 0.0 {
                f64::NAN
            } else {
                x.log10()
            }
        }
        Func::Log2 => {
            if x <= 0.0 {
                f64::NAN
            } else {
                x.log2()
            }
        }
        Func::Sqrt => x.sqrt(),
        Func::Cbrt => x.cbrt(),
        Func::Abs => x.abs(),
        Func::Sign => {
            if x.is_nan() {
                x
            } else if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        Func::Floor => x.floor(),
        Func::Ceil => x.ceil(),
        Func::Round => x.round(),
        Func::Gamma => gamma(x),
        Func::Factorial => gamma(x + 1.0),
        Func::Erf => erf(x),
        // Con un solo argumento son la identidad.
        Func::Min | Func::Max => x,
        Func::Atan2 | Func::NthRoot | Func::Mod | Func::Clamp | Func::Polygamma => f64::NAN,
    }
}

pub fn apply2(f: Func, a: f64, b: f64) -> f64 {
    match f {
        Func::Atan2 => a.atan2(b),
        // `min` y `max` de Rust descartan los NaN; aquí se propagan.
        Func::Min => {
            if a.is_nan() || b.is_nan() {
                f64::NAN
            } else {
                a.min(b)
            }
        }
        Func::Max => {
            if a.is_nan() || b.is_nan() {
                f64::NAN
            } else {
                a.max(b)
            }
        }
        Func::Mod => {
            if b == 0.0 {
                f64::NAN
            } else {
                a - b * (a / b).floor()
            }
        }
        Func::NthRoot => {
            if a.fract() == 0.0 && a != 0.0 && a.abs() < 1e6 {
                let n = a as i32;
                let r = powr(b, 1, n.abs());
                if n < 0 {
                    r.recip()
                } else {
                    r
                }
            } else if a == 0.0 {
                f64::NAN
            } else {
                b.powf(1.0 / a)
            }
        }
        Func::Polygamma => polygamma(a, b),
        _ => f64::NAN,
    }
}

const LANCZOS: [f64; 9] = [
    0.999_999_999_999_809_9,
    676.520_368_121_885_1,
    -1_259.139_216_722_402_8,
    771.323_428_777_653_1,
    -176.615_029_162_140_6,
    12.507_343_278_686_905,
    -0.138_571_095_265_720_12,
    9.984_369_578_019_572e-6,
    1.505_632_735_149_311_6e-7,
];

pub fn gamma(x: f64) -> f64 {
    if x.is_nan() || (x <= 0.0 && x.fract() == 0.0) {
        return f64::NAN;
    }
    if x.fract() == 0.0 && x <= 171.0 {
        return (2..x as u32).fold(1.0, |a, k| a * k as f64);
    }
    if x < 0.5 {
        return PI / ((PI * x).sin() * gamma(1.0 - x));
    }
    if x > 171.7 {
        return f64::INFINITY;
    }
    let x = x - 1.0;
    let mut a = LANCZOS[0];
    for (i, c) in LANCZOS.iter().enumerate().skip(1) {
        a += c / (x + i as f64);
    }
    let t = x + 7.5;
    // La potencia se parte en dos para no desbordar antes de tiempo.
    let p = t.powf((x + 0.5) / 2.0);
    (2.0 * PI).sqrt() * p * (-t).exp() * p * a
}

pub fn erf(x: f64) -> f64 {
    let a = x.abs();
    if a.is_nan() {
        return x;
    }
    if a > 6.0 {
        return x.signum();
    }
    if a < 2.0 {
        // erf x = 2/√π · e^(−x²) · Σ 2ⁿ x^(2n+1) / (2n+1)!!
        let mut term = x;
        let mut sum = x;
        for n in 1..80 {
            term *= 2.0 * x * x / (2 * n + 1) as f64;
            sum += term;
            if term.abs() < sum.abs() * 1e-17 {
                break;
            }
        }
        return sum * (-x * x).exp() * std::f64::consts::FRAC_2_SQRT_PI;
    }
    // Fracción continua de erfc evaluada de atrás adelante.
    let mut f = 0.0;
    for k in (1..=60).rev() {
        f = k as f64 / 2.0 / (a + f);
    }
    let c = (-a * a).exp() / (PI.sqrt() * (a + f));
    (1.0 - c) * x.signum()
}

/// Derivada `n`-ésima de la función digamma.
pub fn polygamma(n: f64, x: f64) -> f64 {
    if n.fract() != 0.0 || !(0.0..=20.0).contains(&n) || (x <= 0.0 && x.fract() == 0.0) {
        return f64::NAN;
    }
    if !x.is_finite() {
        return f64::NAN;
    }
    if x < -1e4 {
        return f64::NAN;
    }
    let n = n as i32;
    let sign = if n % 2 == 0 { -1.0 } else { 1.0 };
    let fact = |k: i32| (1..=k).fold(1.0, |a, j| a * j as f64);
    let mut x = x;
    let mut acc = 0.0;
    // Recurrencia hasta la zona asintótica.
    while x < 15.0 + n as f64 {
        acc += if n == 0 {
            -1.0 / x
        } else {
            sign * fact(n) / f64::powi(x, n + 1)
        };
        x += 1.0;
    }
    const B: [f64; 8] = [
        1.0 / 6.0,
        -1.0 / 30.0,
        1.0 / 42.0,
        -1.0 / 30.0,
        5.0 / 66.0,
        -691.0 / 2730.0,
        7.0 / 6.0,
        -3617.0 / 510.0,
    ];
    if n == 0 {
        let mut s = x.ln() - 0.5 / x;
        for (k, b) in B.iter().enumerate() {
            let m = 2 * (k as i32 + 1);
            s -= b / (m as f64 * f64::powi(x, m));
        }
        return acc + s;
    }
    let mut s = fact(n - 1) / f64::powi(x, n) + fact(n) / (2.0 * f64::powi(x, n + 1));
    for (k, b) in B.iter().enumerate() {
        let m = 2 * (k as i32 + 1);
        // (m+n−1)! / m!
        let r = (m + 1..=m + n - 1).fold(1.0, |a, j| a * j as f64);
        s += b * r / f64::powi(x, m + n);
    }
    acc + sign * s
}

/// Suma compensada de Neumaier.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sum {
    s: f64,
    c: f64,
}

impl Sum {
    pub fn add(&mut self, x: f64) {
        let t = self.s + x;
        self.c += if self.s.abs() >= x.abs() {
            (self.s - t) + x
        } else {
            (x - t) + self.s
        };
        self.s = t;
    }
    pub fn value(self) -> f64 {
        self.s + self.c
    }
}

impl FromIterator<f64> for Sum {
    fn from_iter<I: IntoIterator<Item = f64>>(it: I) -> Sum {
        let mut s = Sum::default();
        it.into_iter().for_each(|x| s.add(x));
        s
    }
}

/// Valor con su derivada respecto de una variable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dual {
    pub v: f64,
    pub d: f64,
}

impl Dual {
    pub fn var(v: f64) -> Dual {
        Dual { v, d: 1.0 }
    }
    fn chain(v: f64, slope: f64, d: f64) -> Dual {
        // 0·∞ no debe ensuciar una constante.
        Dual {
            v,
            d: if d == 0.0 { 0.0 } else { slope * d },
        }
    }
}

impl Scalar for Dual {
    fn constant(v: f64) -> Dual {
        Dual { v, d: 0.0 }
    }
    fn add(self, o: Dual) -> Dual {
        Dual {
            v: self.v + o.v,
            d: self.d + o.d,
        }
    }
    fn sub(self, o: Dual) -> Dual {
        Dual {
            v: self.v - o.v,
            d: self.d - o.d,
        }
    }
    fn mul(self, o: Dual) -> Dual {
        Dual {
            v: self.v * o.v,
            d: self.d * o.v + self.v * o.d,
        }
    }
    fn div(self, o: Dual) -> Dual {
        let v = Scalar::div(self.v, o.v);
        Dual {
            v,
            d: (self.d - v * o.d) / o.v,
        }
    }
    fn neg(self) -> Dual {
        Dual {
            v: -self.v,
            d: -self.d,
        }
    }
    fn powi(self, n: i32) -> Dual {
        let slope = if n == 0 {
            0.0
        } else {
            n as f64 * f64::powi(self.v, n - 1)
        };
        Dual::chain(Scalar::powi(self.v, n), slope, self.d)
    }
    fn powr(self, p: i32, q: i32) -> Dual {
        let slope = p as f64 / q as f64 * powr(self.v, p - q, q);
        Dual::chain(powr(self.v, p, q), slope, self.d)
    }
    fn pow(self, o: Dual) -> Dual {
        let v = Scalar::pow(self.v, o.v);
        let mut d = 0.0;
        if self.d != 0.0 {
            d += o.v * self.v.powf(o.v - 1.0) * self.d;
        }
        if o.d != 0.0 {
            d += v * self.v.ln() * o.d;
        }
        Dual { v, d }
    }
    fn f1(self, f: Func) -> Dual {
        let x = self.v;
        let y = apply1(f, x);
        let slope = match f {
            Func::Sin => x.cos(),
            Func::Cos => -x.sin(),
            Func::Tan => 1.0 + y * y,
            Func::Asin => 1.0 / (1.0 - x * x).sqrt(),
            Func::Acos => -1.0 / (1.0 - x * x).sqrt(),
            Func::Atan => 1.0 / (1.0 + x * x),
            Func::Sinh => x.cosh(),
            Func::Cosh => x.sinh(),
            Func::Tanh => 1.0 - y * y,
            Func::Asinh => 1.0 / (x * x + 1.0).sqrt(),
            Func::Acosh => 1.0 / (x * x - 1.0).sqrt(),
            Func::Atanh => 1.0 / (1.0 - x * x),
            Func::Exp => y,
            Func::Ln => 1.0 / x,
            Func::Log => 1.0 / (x * std::f64::consts::LN_10),
            Func::Log2 => 1.0 / (x * LN_2),
            Func::Sqrt => 0.5 / y,
            Func::Cbrt => 1.0 / (3.0 * y * y),
            Func::Abs => {
                if x == 0.0 {
                    f64::NAN
                } else {
                    x.signum()
                }
            }
            Func::Sign | Func::Floor | Func::Ceil | Func::Round => 0.0,
            Func::Gamma => y * polygamma(0.0, x),
            Func::Factorial => y * polygamma(0.0, x + 1.0),
            Func::Erf => std::f64::consts::FRAC_2_SQRT_PI * (-x * x).exp(),
            Func::Min | Func::Max => 1.0,
            _ => f64::NAN,
        };
        Dual::chain(y, slope, self.d)
    }
    fn f2(self, f: Func, o: Dual) -> Dual {
        let v = apply2(f, self.v, o.v);
        let d = match f {
            Func::Atan2 => (o.v * self.d - self.v * o.d) / (self.v * self.v + o.v * o.v),
            Func::Min => {
                if self.v <= o.v {
                    self.d
                } else {
                    o.d
                }
            }
            Func::Max => {
                if self.v >= o.v {
                    self.d
                } else {
                    o.d
                }
            }
            Func::Mod => self.d - (self.v / o.v).floor() * o.d,
            Func::NthRoot if self.d == 0.0 => v / (self.v * o.v) * o.d,
            Func::Polygamma if self.d == 0.0 => polygamma(self.v + 1.0, o.v) * o.d,
            _ => f64::NAN,
        };
        Dual { v, d }
    }
    fn cmp(self, op: CmpOp, o: Dual) -> Dual {
        Dual::constant(Scalar::cmp(self.v, op, o.v))
    }
    fn and(self, o: Dual) -> Dual {
        Dual::constant(self.v * o.v)
    }
    fn select(self, yes: Dual, no: Dual) -> Dual {
        if self.v != 0.0 {
            yes
        } else {
            no
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-13 * b.abs().max(1.0), "{a} != {b}");
    }

    #[test]
    fn special_functions() {
        near(gamma(0.5), PI.sqrt());
        near(gamma(5.0), 24.0);
        near(gamma(-1.5), 2.363_271_801_207_355);
        near(gamma(10.5), 1_133_278.388_948_785_4);
        near(erf(0.5), 0.520_499_877_813_046_5);
        near(erf(1.0), 0.842_700_792_949_714_9);
        near(erf(2.5), 0.999_593_047_982_555);
        near(erf(-3.0), -0.999_977_909_503_001_4);
        near(polygamma(0.0, 1.0), -std::f64::consts::EULER_GAMMA);
        near(polygamma(1.0, 1.0), PI * PI / 6.0);
        near(polygamma(2.0, 1.0), -2.404_113_806_319_188_6);
        near(polygamma(0.0, -0.5), 0.036_489_973_978_576_52);
    }

    #[test]
    fn real_odd_roots() {
        near(powr(-8.0, 1, 3), -2.0);
        near(powr(-8.0, 2, 3), 4.0);
        assert!(powr(-1.0, 1, 2).is_nan());
        near(apply2(Func::NthRoot, 5.0, -32.0), -2.0);
        near(apply2(Func::Mod, -1.0, 3.0), 2.0);
    }
}
