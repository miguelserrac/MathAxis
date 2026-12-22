//! Aritmética de intervalos con seguimiento de la continuidad.

use crate::{
    expr::{CmpOp, Func},
    scalar::{apply1, polygamma, Scalar},
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Cota de los valores de una expresión en una región.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub lo: f64,
    pub hi: f64,
    /// Definida y continua en toda la región con seguridad.
    pub cont: bool,
}

const ALL: Interval = Interval {
    lo: f64::NEG_INFINITY,
    hi: f64::INFINITY,
    cont: false,
};
const EMPTY: Interval = Interval {
    lo: f64::INFINITY,
    hi: f64::NEG_INFINITY,
    cont: false,
};

impl Interval {
    pub fn new(a: f64, b: f64) -> Interval {
        Interval {
            lo: a.min(b),
            hi: a.max(b),
            cont: true,
        }
    }
    pub fn point(x: f64) -> Interval {
        if x.is_nan() {
            EMPTY
        } else {
            Interval::new(x, x)
        }
    }
    pub fn is_empty(self) -> bool {
        self.lo > self.hi || self.lo.is_nan() || self.hi.is_nan()
    }
    pub fn contains(self, x: f64) -> bool {
        self.lo <= x && x <= self.hi
    }
    pub fn has_zero(self) -> bool {
        self.contains(0.0)
    }

    /// Redondeo hacia fuera de unas pocas unidades.
    fn wide(lo: f64, hi: f64, cont: bool) -> Interval {
        if lo.is_nan() || hi.is_nan() {
            return Interval { cont, ..ALL };
        }
        let pad = |x: f64| {
            if x == 0.0 || !x.is_finite() {
                0.0
            } else {
                x.abs() * 4e-16 + f64::MIN_POSITIVE
            }
        };
        Interval {
            lo: lo - pad(lo),
            hi: hi + pad(hi),
            cont,
        }
    }

    fn mono(self, f: impl Fn(f64) -> f64, cont: bool) -> Interval {
        let (a, b) = (f(self.lo), f(self.hi));
        Interval::wide(a.min(b), a.max(b), cont && self.cont)
    }

    /// Recorta al dominio `[lo, hi]`.
    fn clip(self, lo: f64, hi: f64) -> Interval {
        Interval {
            lo: self.lo.max(lo),
            hi: self.hi.min(hi),
            cont: self.cont && self.lo >= lo && self.hi <= hi,
        }
    }

    fn hull(self, o: Interval) -> Interval {
        Interval {
            lo: self.lo.min(o.lo),
            hi: self.hi.max(o.hi),
            cont: self.cont && o.cont,
        }
    }

    /// Resultado de comparar todos los valores; `None` si depende del punto.
    pub fn compare(self, op: CmpOp, o: Interval) -> Option<bool> {
        if self.is_empty() || o.is_empty() {
            return Some(false);
        }
        match op {
            CmpOp::Lt if self.hi < o.lo => Some(true),
            CmpOp::Lt if self.lo >= o.hi => Some(false),
            CmpOp::Le if self.hi <= o.lo => Some(true),
            CmpOp::Le if self.lo > o.hi => Some(false),
            CmpOp::Gt | CmpOp::Ge => o.compare(op.flip(), self),
            CmpOp::Eq | CmpOp::Ne => {
                if self.hi < o.lo || self.lo > o.hi {
                    Some(op == CmpOp::Ne)
                } else if self.lo == self.hi && o.lo == o.hi && self.lo == o.lo {
                    Some(op == CmpOp::Eq)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn sin(self) -> Interval {
        if self.hi - self.lo >= TAU || !self.lo.is_finite() || !self.hi.is_finite() {
            return Interval {
                lo: -1.0,
                hi: 1.0,
                cont: self.cont,
            };
        }
        let (a, b) = (self.lo.sin(), self.hi.sin());
        let mut r = Interval::wide(a.min(b), a.max(b), self.cont);
        // ¿Hay un máximo π/2 + 2kπ o un mínimo −π/2 + 2kπ dentro?
        let inside = |x: f64| ((self.lo - x) / TAU).ceil() * TAU + x <= self.hi;
        if inside(FRAC_PI_2) {
            r.hi = 1.0;
        }
        if inside(-FRAC_PI_2) {
            r.lo = -1.0;
        }
        r.lo = r.lo.max(-1.0);
        r.hi = r.hi.min(1.0);
        r
    }
}

impl Scalar for Interval {
    fn constant(x: f64) -> Interval {
        Interval::point(x)
    }
    fn add(self, o: Interval) -> Interval {
        if self.is_empty() || o.is_empty() {
            return EMPTY;
        }
        Interval::wide(self.lo + o.lo, self.hi + o.hi, self.cont && o.cont)
    }
    fn sub(self, o: Interval) -> Interval {
        self.add(o.neg())
    }
    fn mul(self, o: Interval) -> Interval {
        if self.is_empty() || o.is_empty() {
            return EMPTY;
        }
        let p = |a: f64, b: f64| if a == 0.0 || b == 0.0 { 0.0 } else { a * b };
        let v = [
            p(self.lo, o.lo),
            p(self.lo, o.hi),
            p(self.hi, o.lo),
            p(self.hi, o.hi),
        ];
        Interval::wide(
            v.into_iter().fold(f64::INFINITY, f64::min),
            v.into_iter().fold(f64::NEG_INFINITY, f64::max),
            self.cont && o.cont,
        )
    }
    fn div(self, o: Interval) -> Interval {
        if self.is_empty() || o.is_empty() || (o.lo == 0.0 && o.hi == 0.0) {
            return EMPTY;
        }
        if !o.has_zero() {
            return self.mul(o.mono(|x| 1.0 / x, true));
        }
        // El divisor toca el cero en un extremo: el cociente conserva el signo.
        let inv = if o.lo == 0.0 {
            Interval {
                lo: 1.0 / o.hi,
                hi: f64::INFINITY,
                cont: false,
            }
        } else if o.hi == 0.0 {
            Interval {
                lo: f64::NEG_INFINITY,
                hi: 1.0 / o.lo,
                cont: false,
            }
        } else {
            return ALL;
        };
        Interval {
            cont: false,
            ..self.mul(inv)
        }
    }
    fn neg(self) -> Interval {
        Interval {
            lo: -self.hi,
            hi: -self.lo,
            cont: self.cont,
        }
    }
    fn powi(self, n: i32) -> Interval {
        if self.is_empty() {
            return EMPTY;
        }
        if n == 0 {
            return Interval {
                cont: self.cont,
                ..Interval::point(1.0)
            };
        }
        if n < 0 {
            return Interval::point(1.0).div(self.powi(-n));
        }
        if n % 2 == 1 {
            return self.mono(|x| x.powi(n), true);
        }
        let (a, b) = (self.lo.abs(), self.hi.abs());
        let lo = if self.has_zero() { 0.0 } else { a.min(b) };
        Interval::wide(lo.powi(n), a.max(b).powi(n), self.cont)
    }
    fn powr(self, p: i32, q: i32) -> Interval {
        if self.is_empty() {
            return EMPTY;
        }
        if p < 0 {
            return Interval::point(1.0).div(self.powr(-p, q));
        }
        let r = p as f64 / q as f64;
        if q % 2 == 0 {
            let c = self.clip(0.0, f64::INFINITY);
            if c.is_empty() {
                return EMPTY;
            }
            return c.mono(|x| x.powf(r), true);
        }
        let f = |x: f64| x.abs().powf(r);
        if p % 2 == 0 {
            let (a, b) = (f(self.lo), f(self.hi));
            let lo = if self.has_zero() { 0.0 } else { a.min(b) };
            Interval::wide(lo, a.max(b), self.cont)
        } else {
            self.mono(|x| f(x).copysign(x), true)
        }
    }
    fn pow(self, o: Interval) -> Interval {
        if self.is_empty() || o.is_empty() {
            return EMPTY;
        }
        let b = self.clip(0.0, f64::INFINITY);
        if o.lo == o.hi && o.lo.fract() == 0.0 && o.lo.abs() < 1e6 {
            return self.powi(o.lo as i32);
        }
        if self.lo < 0.0 && o.lo.ceil() <= o.hi {
            // Una base negativa tiene valor en los exponentes enteros.
            let a = Interval::new(0.0, self.lo.abs().max(self.hi.abs()));
            let m = a.pow(o);
            return Interval {
                lo: -m.hi,
                hi: m.hi,
                cont: false,
            };
        }
        if b.is_empty() {
            return EMPTY;
        }
        // exp(o · ln b)
        let l = Interval {
            lo: b.lo.ln(),
            hi: b.hi.ln(),
            cont: b.cont && b.lo > 0.0,
        };
        o.mul(l).f1(Func::Exp)
    }
    fn f1(self, f: Func) -> Interval {
        if self.is_empty() {
            return EMPTY;
        }
        let x = self;
        let m = |i: Interval| {
            if i.is_empty() {
                EMPTY
            } else {
                i.mono(|x| apply1(f, x), true)
            }
        };
        match f {
            Func::Sin => x.sin(),
            Func::Cos => Interval::wide(x.lo + FRAC_PI_2, x.hi + FRAC_PI_2, x.cont).sin(),
            Func::Tan => {
                // Asíntotas en π/2 + kπ.
                let k = ((x.lo - FRAC_PI_2) / PI).ceil();
                if x.hi - x.lo >= PI || k * PI + FRAC_PI_2 <= x.hi || !x.lo.is_finite() {
                    ALL
                } else {
                    m(x)
                }
            }
            Func::Asin => m(x.clip(-1.0, 1.0)),
            Func::Acos => m(x.clip(-1.0, 1.0)),
            Func::Acosh => m(x.clip(1.0, f64::INFINITY)),
            Func::Sqrt => m(x.clip(0.0, f64::INFINITY)),
            Func::Atan
            | Func::Sinh
            | Func::Tanh
            | Func::Asinh
            | Func::Exp
            | Func::Cbrt
            | Func::Erf
            | Func::Min
            | Func::Max => m(x),
            Func::Cosh => {
                let (a, b) = (x.lo.cosh(), x.hi.cosh());
                let lo = if x.has_zero() { 1.0 } else { a.min(b) };
                Interval::wide(lo, a.max(b), x.cont)
            }
            Func::Atanh => {
                let c = x.clip(-1.0, 1.0);
                if c.is_empty() {
                    return EMPTY;
                }
                Interval::wide(
                    c.lo.atanh(),
                    c.hi.atanh(),
                    x.cont && x.lo > -1.0 && x.hi < 1.0,
                )
            }
            Func::Ln | Func::Log | Func::Log2 => {
                let c = x.clip(0.0, f64::INFINITY);
                if c.is_empty() || c.hi == 0.0 {
                    return EMPTY;
                }
                let g = |v: f64| match f {
                    Func::Ln => v.ln(),
                    Func::Log => v.log10(),
                    _ => v.log2(),
                };
                Interval::wide(g(c.lo), g(c.hi), x.cont && x.lo > 0.0)
            }
            Func::Abs => {
                let (a, b) = (x.lo.abs(), x.hi.abs());
                Interval {
                    lo: if x.has_zero() { 0.0 } else { a.min(b) },
                    hi: a.max(b),
                    cont: x.cont,
                }
            }
            Func::Sign => Interval {
                lo: apply1(f, x.lo),
                hi: apply1(f, x.hi),
                cont: x.cont && (!x.has_zero() || x.lo == x.hi),
            },
            Func::Floor | Func::Ceil | Func::Round => {
                let (a, b) = (apply1(f, x.lo), apply1(f, x.hi));
                Interval {
                    lo: a,
                    hi: b,
                    cont: x.cont && a == b,
                }
            }
            Func::Gamma | Func::Factorial => {
                let s = if f == Func::Gamma { 0.0 } else { 1.0 };
                let (a, b) = (x.lo + s, x.hi + s);
                if a == b {
                    return Interval {
                        cont: x.cont,
                        ..Interval::point(apply1(f, x.lo))
                    };
                }
                const MIN_AT: f64 = 1.461_632_144_968_362_3;
                if a <= 0.0 {
                    return ALL;
                }
                let (u, v) = (apply1(f, x.lo), apply1(f, x.hi));
                let lo = if a <= MIN_AT && MIN_AT <= b {
                    0.885_603_194_410_888_7
                } else {
                    u.min(v)
                };
                Interval::wide(lo, u.max(v), x.cont)
            }
            _ => ALL,
        }
    }
    fn f2(self, f: Func, o: Interval) -> Interval {
        if self.is_empty() || o.is_empty() {
            return EMPTY;
        }
        let cont = self.cont && o.cont;
        match f {
            Func::Min => Interval {
                lo: self.lo.min(o.lo),
                hi: self.hi.min(o.hi),
                cont,
            },
            Func::Max => Interval {
                lo: self.lo.max(o.lo),
                hi: self.hi.max(o.hi),
                cont,
            },
            Func::Atan2 => {
                // Corte en el semieje x negativo.
                if o.lo <= 0.0 && self.has_zero() {
                    return Interval {
                        lo: -PI,
                        hi: PI,
                        cont: false,
                    };
                }
                let v = [
                    self.lo.atan2(o.lo),
                    self.lo.atan2(o.hi),
                    self.hi.atan2(o.lo),
                    self.hi.atan2(o.hi),
                ];
                let mut r = Interval::wide(
                    v.into_iter().fold(f64::INFINITY, f64::min),
                    v.into_iter().fold(f64::NEG_INFINITY, f64::max),
                    cont,
                );
                if o.has_zero() {
                    let q = FRAC_PI_2.copysign(self.lo);
                    r.lo = r.lo.min(q);
                    r.hi = r.hi.max(q);
                }
                r
            }
            Func::Mod => {
                if o.lo == o.hi && o.lo != 0.0 {
                    let m = o.lo;
                    let k = (self.lo / m).floor();
                    if k == (self.hi / m).floor() {
                        return Interval::wide(self.lo - m * k, self.hi - m * k, cont);
                    }
                }
                Interval {
                    lo: o.lo.min(0.0),
                    hi: o.hi.max(0.0),
                    cont: false,
                }
            }
            Func::NthRoot => {
                if self.lo == self.hi && self.lo.fract() == 0.0 && self.lo != 0.0 {
                    let n = self.lo as i32;
                    let r = o.powr(1, n.abs());
                    return if n < 0 {
                        Interval::point(1.0).div(r)
                    } else {
                        r
                    };
                }
                ALL
            }
            Func::Polygamma => {
                if self.lo == self.hi && o.lo > 0.0 {
                    // Monótona en los positivos para cada orden.
                    return o.mono(|x| polygamma(self.lo, x), true);
                }
                ALL
            }
            _ => ALL,
        }
    }
    fn cmp(self, op: CmpOp, o: Interval) -> Interval {
        let cont = self.cont && o.cont;
        match self.compare(op, o) {
            Some(b) => Interval {
                cont,
                ..Interval::point(b as u8 as f64)
            },
            None => Interval {
                lo: 0.0,
                hi: 1.0,
                cont,
            },
        }
    }
    fn and(self, o: Interval) -> Interval {
        Interval {
            lo: self.lo.min(o.lo),
            hi: self.hi.min(o.hi),
            cont: self.cont && o.cont,
        }
    }
    fn select(self, yes: Interval, no: Interval) -> Interval {
        let keep = |i: Interval| Interval {
            cont: i.cont && self.cont,
            ..i
        };
        if self.lo > 0.5 {
            keep(yes)
        } else if self.hi < 0.5 {
            keep(no)
        } else if yes.is_empty() {
            Interval { cont: false, ..no }
        } else if no.is_empty() {
            Interval { cont: false, ..yes }
        } else {
            Interval {
                cont: false,
                ..yes.hull(no)
            }
        }
    }
}
