//! Coeficientes: racionales exactos mientras no desborden y `f64` después.

/// Número de una expresión.
#[derive(Clone, Copy, Debug)]
pub enum Num {
    /// Racional irreducible con denominador positivo.
    Rat(i64, i64),
    Real(f64),
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

impl PartialEq for Num {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Num::Rat(a, b), Num::Rat(c, d)) => a == c && b == d,
            (Num::Real(a), Num::Real(b)) => a.to_bits() == b.to_bits(),
            _ => false,
        }
    }
}

impl Num {
    pub const ZERO: Num = Num::Rat(0, 1);
    pub const ONE: Num = Num::Rat(1, 1);

    pub const fn int(n: i64) -> Num {
        Num::Rat(n, 1)
    }

    /// Fracción reducida; si no cabe en 64 bits pasa a `f64`.
    pub fn ratio(n: i128, d: i128) -> Num {
        if d == 0 {
            return Num::Real(n as f64 / 0.0);
        }
        let g = gcd(n, d).max(1);
        let s = if d < 0 { -1 } else { 1 };
        let (p, q) = (s * n / g, s * d / g);
        match (i64::try_from(p), i64::try_from(q)) {
            (Ok(p), Ok(q)) => Num::Rat(p, q),
            _ => Num::Real(p as f64 / q as f64),
        }
    }

    /// Racional si `x` es un entero representable; si no, `f64`.
    pub fn from_f64(x: f64) -> Num {
        if x.fract() == 0.0 && x.abs() < 9e15 {
            Num::int(x as i64)
        } else {
            Num::Real(x)
        }
    }

    pub fn to_f64(self) -> f64 {
        match self {
            Num::Rat(n, 1) => n as f64,
            Num::Rat(n, d) => n as f64 / d as f64,
            Num::Real(x) => x,
        }
    }

    pub fn is_zero(self) -> bool {
        self.to_f64() == 0.0
    }
    pub fn is_one(self) -> bool {
        self == Num::ONE
    }
    pub fn is_exact(self) -> bool {
        matches!(self, Num::Rat(..))
    }
    pub fn is_neg(self) -> bool {
        self.to_f64() < 0.0
    }
    pub fn as_int(self) -> Option<i64> {
        match self {
            Num::Rat(n, 1) => Some(n),
            _ => None,
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn add(self, o: Num) -> Num {
        match (self, o) {
            (Num::Rat(a, b), Num::Rat(c, d)) => {
                let (a, b, c, d) = (a as i128, b as i128, c as i128, d as i128);
                match (a * d).checked_add(c * b) {
                    Some(n) => Num::ratio(n, b * d),
                    None => Num::Real(self.to_f64() + o.to_f64()),
                }
            }
            _ => Num::Real(self.to_f64() + o.to_f64()),
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, o: Num) -> Num {
        match (self, o) {
            (Num::Rat(a, b), Num::Rat(c, d)) => {
                Num::ratio(a as i128 * c as i128, b as i128 * d as i128)
            }
            _ => Num::Real(self.to_f64() * o.to_f64()),
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn neg(self) -> Num {
        match self {
            Num::Rat(a, b) => Num::ratio(-(a as i128), b as i128),
            Num::Real(x) => Num::Real(-x),
        }
    }

    pub fn recip(self) -> Num {
        match self {
            Num::Rat(a, b) => Num::ratio(b as i128, a as i128),
            Num::Real(x) => Num::Real(1.0 / x),
        }
    }

    /// Potencia entera; exacta si cabe.
    pub fn powi(self, n: i64) -> Num {
        if let Num::Rat(..) = self {
            if n.unsigned_abs() <= 4096 {
                let base = if n < 0 { self.recip() } else { self };
                let mut acc = Num::ONE;
                for _ in 0..n.unsigned_abs() {
                    acc = acc.mul(base);
                    if !acc.is_exact() {
                        return Num::Real(self.to_f64().powf(n as f64));
                    }
                    if acc == Num::ONE && base == Num::ONE || acc.is_zero() {
                        break;
                    }
                }
                return acc;
            }
        }
        Num::Real(self.to_f64().powf(n as f64))
    }

    pub fn cmp_value(self, o: Num) -> std::cmp::Ordering {
        if let (Num::Rat(a, b), Num::Rat(c, d)) = (self, o) {
            return (a as i128 * d as i128).cmp(&(c as i128 * b as i128));
        }
        self.to_f64().total_cmp(&o.to_f64())
    }
}

/// Lee un literal decimal como racional exacto si cabe.
pub fn parse_decimal(s: &str) -> Option<Num> {
    let real: f64 = s.parse().ok()?;
    if !real.is_finite() {
        return None;
    }
    let (mant, exp) = match s.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i32>().ok()?),
        None => (s, 0),
    };
    let (int, frac) = mant.split_once('.').unwrap_or((mant, ""));
    let digits: String = format!("{int}{frac}");
    let digits = digits.trim_start_matches('0');
    let scale = exp - frac.len() as i32;
    if digits.len() > 17 || !(-17..=17).contains(&scale) {
        return Some(Num::Real(real));
    }
    let n: i128 = if digits.is_empty() {
        0
    } else {
        digits.parse().ok()?
    };
    let p = 10i128.pow(scale.unsigned_abs());
    let q = if scale >= 0 {
        Num::ratio(n * p, 1)
    } else {
        Num::ratio(n, p)
    };
    Some(q)
}

/// Número `f64` con las cifras justas para leerlo de vuelta sin pérdida.
pub fn fmt_real(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let a = x.abs();
    if (1e-5..1e15).contains(&a) {
        return format!("{x}");
    }
    format!("{x:e}")
}

/// Número redondeado a `n` cifras significativas, sin ceros sobrantes.
pub fn fmt_sig(x: f64, n: usize) -> String {
    if x.is_nan() {
        return "—".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "∞" } else { "-∞" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    let n = n.max(1);
    let e = format!("{:.*e}", n - 1, x);
    let (m, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s.to_owned()
        }
    };
    if exp < -5 || exp >= n.max(6) as i32 {
        return format!("{}e{exp}", trim(m));
    }
    let dec = (n as i32 - 1 - exp).max(0) as usize;
    trim(&format!("{x:.dec$}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_arithmetic_and_overflow() {
        let a = Num::ratio(1, 3).add(Num::ratio(1, 6));
        assert_eq!(a, Num::Rat(1, 2));
        assert_eq!(parse_decimal("0.1"), Some(Num::Rat(1, 10)));
        assert_eq!(parse_decimal(".5"), Some(Num::Rat(1, 2)));
        assert_eq!(parse_decimal("1e-3"), Some(Num::Rat(1, 1000)));
        assert!(!Num::int(i64::MAX).add(Num::ONE).is_exact());
        assert_eq!(Num::int(2).powi(-3), Num::Rat(1, 8));
        assert!(!Num::int(i64::MIN).neg().is_exact());
    }

    #[test]
    fn significant_digits() {
        assert_eq!(fmt_sig(1.2622064, 4), "1.262");
        assert_eq!(fmt_sig(1234567.0, 4), "1.235e6");
        assert_eq!(fmt_sig(0.5, 10), "0.5");
        assert_eq!(fmt_sig(1e-9, 3), "1e-9");
        assert_eq!(fmt_sig(100.0, 3), "100");
    }
}
