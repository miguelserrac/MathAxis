//! Números complejos: separa una expresión en parte real y parte imaginaria.
//!
//! El mismo recorrido da el valor exacto, con expresiones, y el programa que
//! ejecutan la CPU y la GPU, con instrucciones.

use crate::{
    expr::{Branch, CmpOp, Cond, Const, Expr, Func, OpKind},
    num::Num,
    program::eval_const,
    simplify::canonical,
    strings::{Msg, S},
};
use std::f64::consts::PI;

/// Unidad imaginaria. No es la letra `i`, que puede ser un parámetro.
pub const UNIT: &str = "𝑖";

type Res<T> = Result<T, Msg>;

/// Operaciones con números reales sobre las que se construyen las complejas.
pub(crate) trait Alg {
    type V: Clone;
    fn num(&mut self, n: Num) -> Res<Self::V>;
    /// Expresión sin partes complejas.
    fn real(&mut self, e: &Expr) -> Res<Self::V>;
    fn add(&mut self, a: &Self::V, b: &Self::V) -> Res<Self::V>;
    fn sub(&mut self, a: &Self::V, b: &Self::V) -> Res<Self::V>;
    fn mul(&mut self, a: &Self::V, b: &Self::V) -> Res<Self::V>;
    fn div(&mut self, a: &Self::V, b: &Self::V) -> Res<Self::V>;
    fn pow(&mut self, a: &Self::V, b: &Self::V) -> Res<Self::V>;
    fn f1(&mut self, f: Func, a: &Self::V) -> Res<Self::V>;
    fn f2(&mut self, f: Func, a: &Self::V, b: &Self::V) -> Res<Self::V>;
    fn select(&mut self, c: &[Test<Self::V>], a: &Self::V, b: &Self::V) -> Res<Self::V>;
    /// Valor de una constante.
    fn known(&self, v: &Self::V) -> Option<f64>;

    fn is_zero(&self, v: &Self::V) -> bool {
        self.known(v) == Some(0.0)
    }
}

pub(crate) type Test<V> = (V, CmpOp, V);
type C<V> = (V, V);

/// Coeficientes de Lanczos con g = 7.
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

struct Ops<'a, A: Alg> {
    a: &'a mut A,
}

impl<A: Alg> Ops<'_, A> {
    fn n(&mut self, x: i64) -> Res<A::V> {
        self.a.num(Num::int(x))
    }

    fn lit(&mut self, x: f64) -> Res<A::V> {
        self.a.num(Num::Real(x))
    }

    fn zero(&mut self) -> Res<C<A::V>> {
        Ok((self.n(0)?, self.n(0)?))
    }

    fn of_real(&mut self, x: A::V) -> Res<C<A::V>> {
        Ok((x, self.n(0)?))
    }

    fn is_real(&self, z: &C<A::V>) -> bool {
        self.a.is_zero(&z.1)
    }

    fn add(&mut self, p: &C<A::V>, q: &C<A::V>) -> Res<C<A::V>> {
        Ok((self.a.add(&p.0, &q.0)?, self.a.add(&p.1, &q.1)?))
    }

    fn sub(&mut self, p: &C<A::V>, q: &C<A::V>) -> Res<C<A::V>> {
        Ok((self.a.sub(&p.0, &q.0)?, self.a.sub(&p.1, &q.1)?))
    }

    fn mul(&mut self, p: &C<A::V>, q: &C<A::V>) -> Res<C<A::V>> {
        if self.is_real(p) {
            return self.scale(&p.0, q);
        }
        if self.is_real(q) {
            return self.scale(&q.0, p);
        }
        let (ac, bd) = (self.a.mul(&p.0, &q.0)?, self.a.mul(&p.1, &q.1)?);
        let (ad, bc) = (self.a.mul(&p.0, &q.1)?, self.a.mul(&p.1, &q.0)?);
        Ok((self.a.sub(&ac, &bd)?, self.a.add(&ad, &bc)?))
    }

    fn scale(&mut self, k: &A::V, z: &C<A::V>) -> Res<C<A::V>> {
        let im = if self.is_real(z) {
            self.n(0)?
        } else {
            self.a.mul(k, &z.1)?
        };
        Ok((self.a.mul(k, &z.0)?, im))
    }

    fn norm2(&mut self, z: &C<A::V>) -> Res<A::V> {
        let (a, b) = (self.a.mul(&z.0, &z.0)?, self.a.mul(&z.1, &z.1)?);
        self.a.add(&a, &b)
    }

    fn modulus(&mut self, z: &C<A::V>) -> Res<A::V> {
        if self.is_real(z) {
            return self.a.f1(Func::Abs, &z.0);
        }
        if self.a.is_zero(&z.0) {
            return self.a.f1(Func::Abs, &z.1);
        }
        let n = self.norm2(z)?;
        self.a.f1(Func::Sqrt, &n)
    }

    fn div(&mut self, p: &C<A::V>, q: &C<A::V>) -> Res<C<A::V>> {
        if self.is_real(q) {
            let im = if self.is_real(p) {
                self.n(0)?
            } else {
                self.a.div(&p.1, &q.0)?
            };
            return Ok((self.a.div(&p.0, &q.0)?, im));
        }
        let n = self.norm2(q)?;
        let c = (q.0.clone(), self.minus(&q.1)?);
        let m = self.mul(p, &c)?;
        Ok((self.a.div(&m.0, &n)?, self.a.div(&m.1, &n)?))
    }

    fn minus(&mut self, x: &A::V) -> Res<A::V> {
        let m = self.n(-1)?;
        self.a.mul(&m, x)
    }

    /// Multiplica por `i`.
    fn turn(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        Ok((self.minus(&z.1)?, z.0.clone()))
    }

    /// Multiplica por `−i`.
    fn back(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        Ok((z.1.clone(), self.minus(&z.0)?))
    }

    fn powi(&mut self, z: &C<A::V>, n: i64) -> Res<C<A::V>> {
        if self.is_real(z) {
            let k = self.n(n)?;
            let x = self.a.pow(&z.0, &k)?;
            return self.of_real(x);
        }
        let mut out: Option<C<A::V>> = None;
        let (mut b, mut k) = (z.clone(), n.unsigned_abs());
        while k > 0 {
            if k & 1 == 1 {
                out = Some(match out {
                    Some(o) => self.mul(&o, &b)?,
                    None => b.clone(),
                });
            }
            k >>= 1;
            if k > 0 {
                b = self.mul(&b, &b)?;
            }
        }
        let one = self.n(1)?;
        let one = self.of_real(one)?;
        let r = out.unwrap_or(one.clone());
        if n < 0 {
            self.div(&one, &r)
        } else {
            Ok(r)
        }
    }

    fn exp(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let m = self.a.f1(Func::Exp, &z.0)?;
        self.around(&m, &z.1)
    }

    /// Número de módulo `m` y argumento `t`.
    fn around(&mut self, m: &A::V, t: &A::V) -> Res<C<A::V>> {
        if self.a.is_zero(t) {
            return self.of_real(m.clone());
        }
        let (c, s) = (self.a.f1(Func::Cos, t)?, self.a.f1(Func::Sin, t)?);
        Ok((self.a.mul(m, &c)?, self.a.mul(m, &s)?))
    }

    fn arg(&mut self, z: &C<A::V>) -> Res<A::V> {
        self.a.f2(Func::Atan2, &z.1, &z.0)
    }

    fn ln(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let m = self.modulus(z)?;
        Ok((self.a.f1(Func::Ln, &m)?, self.arg(z)?))
    }

    /// Raíz principal.
    fn sqrt(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        if let (true, Some(x)) = (self.is_real(z), self.a.known(&z.0)) {
            let m = self.a.f1(Func::Abs, &z.0)?;
            let r = self.a.f1(Func::Sqrt, &m)?;
            let o = self.n(0)?;
            return Ok(if x < 0.0 { (o, r) } else { (r, o) });
        }
        let r = self.modulus(z)?;
        let half = |s: &mut Self, x: &A::V| {
            let two = s.n(2)?;
            let zero = s.n(0)?;
            let h = s.a.div(x, &two)?;
            // El redondeo puede dejar un valor mínimamente negativo.
            let h = match s.a.known(&h) {
                Some(k) if k >= 0.0 => h,
                _ => s.a.f2(Func::Max, &h, &zero)?,
            };
            s.a.f1(Func::Sqrt, &h)
        };
        let (p, q) = (self.a.add(&r, &z.0)?, self.a.sub(&r, &z.0)?);
        let (re, im) = (half(self, &p)?, half(self, &q)?);
        let neg = self.minus(&im)?;
        let zero = self.n(0)?;
        let im = self
            .a
            .select(&[(z.1.clone(), CmpOp::Lt, zero)], &neg, &im)?;
        Ok((re, im))
    }

    fn pow(&mut self, z: &C<A::V>, w: &C<A::V>, n: Option<Num>) -> Res<C<A::V>> {
        match n {
            Some(Num::Rat(p, 1)) if p.abs() <= 4096 => return self.powi(z, p),
            Some(Num::Rat(1, 2)) => return self.sqrt(z),
            Some(Num::Rat(p, 2)) if p.abs() <= 64 => {
                let r = self.sqrt(z)?;
                return self.powi(&r, p);
            }
            _ => {}
        }
        // Una base real positiva no necesita elegir rama.
        if self.is_real(z) && self.a.known(&z.0).is_some_and(|x| x > 0.0) {
            let m = self.a.pow(&z.0, &w.0)?;
            if self.is_real(w) {
                return self.of_real(m);
            }
            let l = self.a.f1(Func::Ln, &z.0)?;
            let t = self.a.mul(&w.1, &l)?;
            return self.around(&m, &t);
        }
        if self.is_real(w) {
            // |z|^w con el argumento multiplicado: el cero no da problemas.
            let m = self.modulus(z)?;
            let m = self.a.pow(&m, &w.0)?;
            let t = self.arg(z)?;
            let t = self.a.mul(&t, &w.0)?;
            return self.around(&m, &t);
        }
        let l = self.ln(z)?;
        let e = self.mul(w, &l)?;
        self.exp(&e)
    }

    fn sin(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let (s, c) = (self.a.f1(Func::Sin, &z.0)?, self.a.f1(Func::Cos, &z.0)?);
        let (sh, ch) = (self.a.f1(Func::Sinh, &z.1)?, self.a.f1(Func::Cosh, &z.1)?);
        Ok((self.a.mul(&s, &ch)?, self.a.mul(&c, &sh)?))
    }

    fn cos(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let (s, c) = (self.a.f1(Func::Sin, &z.0)?, self.a.f1(Func::Cos, &z.0)?);
        let (sh, ch) = (self.a.f1(Func::Sinh, &z.1)?, self.a.f1(Func::Cosh, &z.1)?);
        let im = self.a.mul(&s, &sh)?;
        Ok((self.a.mul(&c, &ch)?, self.minus(&im)?))
    }

    fn tan(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        // `tanh` no se desborda lejos del eje real, y el seno y el coseno sí.
        let (s, c) = (self.a.f1(Func::Sin, &z.0)?, self.a.f1(Func::Cos, &z.0)?);
        let h = self.a.f1(Func::Tanh, &z.1)?;
        let (ch, sh) = (self.a.mul(&c, &h)?, self.a.mul(&s, &h)?);
        let den = (c, self.minus(&sh)?);
        self.div(&(s, ch), &den)
    }

    fn one(&mut self) -> Res<C<A::V>> {
        let one = self.n(1)?;
        self.of_real(one)
    }

    fn half(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let two = self.n(2)?;
        let two = self.of_real(two)?;
        self.div(z, &two)
    }

    /// `ln(z + √(z² + k))`.
    fn asinh(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let one = self.one()?;
        let q = self.mul(z, z)?;
        let q = self.add(&q, &one)?;
        let r = self.sqrt(&q)?;
        let s = self.add(z, &r)?;
        self.ln(&s)
    }

    fn atanh(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let one = self.one()?;
        let (p, q) = (self.add(&one, z)?, self.sub(&one, z)?);
        let (p, q) = (self.ln(&p)?, self.ln(&q)?);
        let d = self.sub(&p, &q)?;
        self.half(&d)
    }

    /// Γ por la aproximación de Lanczos, válida con parte real positiva.
    fn gamma_right(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let one = self.one()?;
        let x = self.sub(z, &one)?;
        let first = self.lit(LANCZOS[0])?;
        let mut acc = self.of_real(first)?;
        for (k, c) in LANCZOS.iter().enumerate().skip(1) {
            let (k, c) = (self.n(k as i64)?, self.lit(*c)?);
            let (k, c) = (self.of_real(k)?, self.of_real(c)?);
            let d = self.add(&x, &k)?;
            let q = self.div(&c, &d)?;
            acc = self.add(&acc, &q)?;
        }
        let (g, h) = (self.lit(7.5)?, self.lit(0.5)?);
        let (g, h) = (self.of_real(g)?, self.of_real(h)?);
        let (t, p) = (self.add(&x, &g)?, self.add(&x, &h)?);
        // t^p e^(−t) con un solo exponente: así no se desborda antes de tiempo.
        let l = self.ln(&t)?;
        let e = self.mul(&p, &l)?;
        let e = self.sub(&e, &t)?;
        let e = self.exp(&e)?;
        let k = self.lit((2.0 * PI).sqrt())?;
        let e = self.scale(&k, &e)?;
        self.mul(&e, &acc)
    }

    fn gamma(&mut self, z: &C<A::V>) -> Res<C<A::V>> {
        let one = self.one()?;
        let (half, pi) = (self.lit(0.5)?, self.lit(PI)?);
        let left = [(z.0.clone(), CmpOp::Lt, half)];
        // Reflexión: Γ(z) = π / (sen πz · Γ(1 − z)).
        let m = self.sub(&one, z)?;
        let x = self.pick(&left, &m, z)?;
        let g = self.gamma_right(&x)?;
        let s = self.scale(&pi, z)?;
        let s = self.sin(&s)?;
        let d = self.mul(&s, &g)?;
        let pi = self.of_real(pi)?;
        let r = self.div(&pi, &d)?;
        self.pick(&left, &r, &g)
    }

    fn pick(&mut self, c: &[Test<A::V>], p: &C<A::V>, q: &C<A::V>) -> Res<C<A::V>> {
        let im = if self.is_real(p) && self.is_real(q) {
            self.n(0)?
        } else {
            self.a.select(c, &p.1, &q.1)?
        };
        Ok((self.a.select(c, &p.0, &q.0)?, im))
    }

    fn function(&mut self, f: Func, v: &[C<A::V>]) -> Res<C<A::V>> {
        let z = &v[0];
        let real = v.iter().all(|z| self.is_real(z));
        // Con argumentos reales solo cambian las que se salen de los reales.
        let known = self.a.known(&z.0);
        let inside = match f {
            Func::Sqrt => known.is_some_and(|x| x >= 0.0),
            Func::Ln | Func::Log | Func::Log2 => known.is_some_and(|x| x > 0.0),
            Func::Asin | Func::Acos | Func::Atanh => known.is_some_and(|x| x.abs() < 1.0),
            Func::Acosh => known.is_some_and(|x| x >= 1.0),
            Func::Cbrt | Func::NthRoot => false,
            _ => true,
        };
        if real && inside {
            let x = match v {
                [z] => self.a.f1(f, &z.0)?,
                [p, q, rest @ ..] => match f {
                    Func::Clamp => {
                        let m = self.a.f2(Func::Max, &p.0, &q.0)?;
                        self.a.f2(Func::Min, &m, &rest[0].0)?
                    }
                    _ => {
                        let mut acc = self.a.f2(f, &p.0, &q.0)?;
                        for r in rest {
                            acc = self.a.f2(f, &acc, &r.0)?;
                        }
                        acc
                    }
                },
                [] => return Err(S::MissingOperand.into()),
            };
            return self.of_real(x);
        }
        match f {
            Func::Sqrt => self.sqrt(z),
            Func::Cbrt => {
                let w = self.a.num(Num::ratio(1, 3))?;
                let w = self.of_real(w)?;
                self.pow(z, &w, None)
            }
            Func::NthRoot => {
                let one = self.one()?;
                let w = self.div(&one, &v[0])?;
                self.pow(&v[1], &w, None)
            }
            Func::Exp => self.exp(z),
            Func::Ln => self.ln(z),
            Func::Log | Func::Log2 => {
                let base = self.n(if f == Func::Log { 10 } else { 2 })?;
                let d = self.a.f1(Func::Ln, &base)?;
                let d = self.of_real(d)?;
                let l = self.ln(z)?;
                self.div(&l, &d)
            }
            Func::Abs => {
                let m = self.modulus(z)?;
                self.of_real(m)
            }
            Func::Sign => {
                let m = self.modulus(z)?;
                let m = self.of_real(m)?;
                self.div(z, &m)
            }
            Func::Sin => self.sin(z),
            Func::Cos => self.cos(z),
            Func::Tan => self.tan(z),
            Func::Sinh => {
                let w = self.turn(z)?;
                let s = self.sin(&w)?;
                self.back(&s)
            }
            Func::Cosh => {
                let w = self.turn(z)?;
                self.cos(&w)
            }
            Func::Tanh => {
                let w = self.turn(z)?;
                let s = self.tan(&w)?;
                self.back(&s)
            }
            Func::Asinh => self.asinh(z),
            Func::Asin => {
                let w = self.turn(z)?;
                let s = self.asinh(&w)?;
                self.back(&s)
            }
            Func::Acos => {
                let s = self.function(Func::Asin, v)?;
                let q = self.a.real(&Expr::Const(Const::Pi))?;
                let q = self.of_real(q)?;
                let q = self.half(&q)?;
                self.sub(&q, &s)
            }
            Func::Atanh => self.atanh(z),
            Func::Atan => {
                let w = self.turn(z)?;
                let s = self.atanh(&w)?;
                self.back(&s)
            }
            Func::Acosh => {
                let one = self.one()?;
                let (p, q) = (self.add(z, &one)?, self.sub(z, &one)?);
                let (p, q) = (self.sqrt(&p)?, self.sqrt(&q)?);
                let r = self.mul(&p, &q)?;
                let s = self.add(z, &r)?;
                self.ln(&s)
            }
            Func::Gamma => self.gamma(z),
            Func::Factorial => {
                let one = self.one()?;
                let w = self.add(z, &one)?;
                self.gamma(&w)
            }
            f => Err(Msg::with(S::ComplexReal, [f.name().to_owned()])),
        }
    }

    fn split(&mut self, e: &Expr) -> Res<C<A::V>> {
        if !e.any(&|x| {
            matches!(x, Expr::Op(..)) || matches!(x, Expr::Var(v) if matches!(&**v, UNIT | "z"))
        }) && !leaves_reals(e)
        {
            let x = self.a.real(e)?;
            return self.of_real(x);
        }
        match e {
            Expr::Var(v) if &**v == UNIT => Ok((self.n(0)?, self.n(1)?)),
            Expr::Var(v) if &**v == "z" => {
                Ok((self.a.real(&Expr::var("x"))?, self.a.real(&Expr::var("y"))?))
            }
            Expr::Num(_) | Expr::Const(_) | Expr::Var(_) => {
                let x = self.a.real(e)?;
                self.of_real(x)
            }
            Expr::Add(v) => {
                let mut acc: Option<C<A::V>> = None;
                for t in v {
                    let t = self.split(t)?;
                    acc = Some(match acc {
                        Some(a) => self.add(&a, &t)?,
                        None => t,
                    });
                }
                acc.map_or_else(|| self.zero(), Ok)
            }
            Expr::Mul(v) => {
                let (mut num, mut den): (Option<C<A::V>>, Option<C<A::V>>) = (None, None);
                for f in v {
                    let below = match f {
                        Expr::Pow(b, x) => x.as_num().filter(|n| n.is_neg()).map(|n| (b, n.neg())),
                        _ => None,
                    };
                    let slot = if below.is_some() { &mut den } else { &mut num };
                    let t = match below {
                        Some((b, n)) => {
                            let b = self.split(b)?;
                            let w = self.a.num(n)?;
                            let w = self.of_real(w)?;
                            self.pow(&b, &w, Some(n))?
                        }
                        None => self.split(f)?,
                    };
                    *slot = Some(match slot.take() {
                        Some(a) => self.mul(&a, &t)?,
                        None => t,
                    });
                }
                let n = match num {
                    Some(n) => n,
                    None => self.one()?,
                };
                match den {
                    Some(d) => self.div(&n, &d),
                    None => Ok(n),
                }
            }
            Expr::Pow(b, x) => {
                let w = self.split(x)?;
                if **b == Expr::Const(Const::E) {
                    return self.exp(&w);
                }
                let z = self.split(b)?;
                let n = canonical(x)
                    .as_num()
                    .filter(|_| !x.any(&|e| *e == Expr::var(UNIT)));
                self.pow(&z, &w, n)
            }
            Expr::Fn(f, v) => {
                let v: Vec<_> = v.iter().map(|e| self.split(e)).collect::<Res<_>>()?;
                self.function(*f, &v)
            }
            Expr::Op(o, v) if o.is_complex() && v.len() == 1 => {
                let z = self.split(&v[0])?;
                match o {
                    OpKind::Re => self.of_real(z.0),
                    OpKind::Im => self.of_real(z.1),
                    OpKind::Conj => Ok((z.0, self.minus(&z.1)?)),
                    _ => {
                        let t = self.arg(&z)?;
                        self.of_real(t)
                    }
                }
            }
            Expr::Piecewise(br, other) => {
                let mut acc = match other {
                    Some(o) => self.split(o)?,
                    None => {
                        let x = self.lit(f64::NAN)?;
                        (x.clone(), x)
                    }
                };
                for b in br.iter().rev() {
                    let mut c = Vec::new();
                    for k in &b.conds {
                        let (l, r) = (self.split(&k.lhs)?, self.split(&k.rhs)?);
                        if !self.is_real(&l) || !self.is_real(&r) {
                            return Err(S::ComplexOrder.into());
                        }
                        c.push((l.0, k.op, r.0));
                    }
                    let v = self.split(&b.value)?;
                    acc = self.pick(&c, &v, &acc)?;
                }
                Ok(acc)
            }
            Expr::Op(o, _) => Err(Msg::with(S::OpNotNumeric, [o.name().to_owned()])),
            Expr::Call(f, _) | Expr::Prime(f, ..) => {
                Err(Msg::with(S::UnknownFunction, [f.to_string()]))
            }
            Expr::Tuple(_) => Err(S::VectorNotNumber.into()),
            Expr::Matrix(_) => Err(S::MatrixNotNumber.into()),
        }
    }
}

/// Algo de la expresión puede salirse de los números reales aunque sus datos
/// sean reales: una raíz, un logaritmo, una potencia fraccionaria.
fn leaves_reals(e: &Expr) -> bool {
    e.any(&|x| match x {
        Expr::Fn(f, _) => matches!(
            f,
            Func::Sqrt
                | Func::Cbrt
                | Func::NthRoot
                | Func::Ln
                | Func::Log
                | Func::Log2
                | Func::Asin
                | Func::Acos
                | Func::Acosh
                | Func::Atanh
        ),
        Expr::Pow(b, x) => **b != Expr::Const(Const::E) && x.as_int().is_none(),
        _ => false,
    })
}

pub(crate) fn split_with<A: Alg>(a: &mut A, e: &Expr) -> Res<(A::V, A::V)> {
    Ops { a }.split(e)
}

/// Cuentas con expresiones exactas.
struct Symbolic;

impl Alg for Symbolic {
    type V = Expr;

    fn num(&mut self, n: Num) -> Res<Expr> {
        Ok(Expr::Num(n))
    }
    fn real(&mut self, e: &Expr) -> Res<Expr> {
        small(e.clone())
    }
    fn add(&mut self, a: &Expr, b: &Expr) -> Res<Expr> {
        small(Expr::Add(vec![a.clone(), b.clone()]))
    }
    fn sub(&mut self, a: &Expr, b: &Expr) -> Res<Expr> {
        small(a.clone().sub(b.clone()))
    }
    fn mul(&mut self, a: &Expr, b: &Expr) -> Res<Expr> {
        small(Expr::Mul(vec![a.clone(), b.clone()]))
    }
    fn div(&mut self, a: &Expr, b: &Expr) -> Res<Expr> {
        small(Expr::Mul(vec![a.clone(), b.clone().recip()]))
    }
    fn pow(&mut self, a: &Expr, b: &Expr) -> Res<Expr> {
        small(a.clone().pow(b.clone()))
    }
    fn f1(&mut self, f: Func, a: &Expr) -> Res<Expr> {
        small(Expr::func(f, a.clone()))
    }
    fn f2(&mut self, f: Func, a: &Expr, b: &Expr) -> Res<Expr> {
        if f == Func::Atan2 {
            let exact = |e: &Expr| !e.any(&|x| matches!(x, Expr::Num(n) if !n.is_exact()));
            let sure = exact(a) && exact(b);
            if let Some(t) = angle(self.known(a), self.known(b)).filter(|_| sure) {
                return Ok(t);
            }
        }
        small(Expr::Fn(f, vec![a.clone(), b.clone()]))
    }
    fn select(&mut self, c: &[Test<Expr>], a: &Expr, b: &Expr) -> Res<Expr> {
        let known: Option<Vec<bool>> = c
            .iter()
            .map(|(l, o, r)| Some(holds(*o, self.known(l)?, self.known(r)?)))
            .collect();
        if let Some(k) = known {
            return Ok(if k.iter().all(|x| *x) { a } else { b }.clone());
        }
        Ok(Expr::Piecewise(
            vec![Branch {
                conds: c
                    .iter()
                    .map(|(l, o, r)| Cond {
                        lhs: l.clone(),
                        op: *o,
                        rhs: r.clone(),
                    })
                    .collect(),
                value: a.clone(),
            }],
            Some(Box::new(b.clone())),
        ))
    }
    fn known(&self, v: &Expr) -> Option<f64> {
        eval_const(v, &|_| None).ok()
    }
}

fn holds(o: CmpOp, a: f64, b: f64) -> bool {
    match o {
        CmpOp::Lt => a < b,
        CmpOp::Le => a <= b,
        CmpOp::Gt => a > b,
        CmpOp::Ge => a >= b,
        CmpOp::Eq => a == b,
        CmpOp::Ne => a != b,
    }
}

/// Argumentos que son múltiplos sencillos de π.
fn angle(y: Option<f64>, x: Option<f64>) -> Option<Expr> {
    let (y, x) = (y?, x?);
    if x == 0.0 && y == 0.0 {
        return None;
    }
    let t = y.atan2(x) / PI;
    [1i64, 2, 3, 4, 5, 6, 8, 10, 12].iter().find_map(|d| {
        let n = (t * *d as f64).round();
        ((t - n / *d as f64).abs() < 1e-15 * 4.0).then(|| {
            canonical(&Expr::Mul(vec![
                Expr::Num(Num::ratio(n as i128, i128::from(*d))),
                Expr::Const(Const::Pi),
            ]))
        })
    })
}

/// Tamaño a partir del cual una expresión exacta deja de leerse.
const LONG: usize = 4000;

fn small(e: Expr) -> Res<Expr> {
    if e.size() > LONG {
        return Err(S::TooComplex.into());
    }
    Ok(canonical(&e))
}

/// Partes real e imaginaria de una expresión en `z`, `x`, `y` y la unidad
/// imaginaria.
pub fn split(e: &Expr) -> Res<(Expr, Expr)> {
    split_with(&mut Symbolic, e)
}

/// Módulo exacto.
pub fn modulus(re: &Expr, im: &Expr) -> Res<Expr> {
    let mut a = Symbolic;
    Ops { a: &mut a }.modulus(&(re.clone(), im.clone()))
}

/// Argumento, si es un múltiplo sencillo de π.
pub fn argument(re: &Expr, im: &Expr) -> Option<Expr> {
    match Symbolic.f2(Func::Atan2, im, re).ok()? {
        Expr::Fn(..) => None,
        e => Some(e),
    }
}

/// `a + b i` a partir de sus partes.
pub fn join(re: &Expr, im: &Expr) -> Expr {
    let i = Expr::var("i");
    let zero = |e: &Expr| e.as_num().is_some_and(|n| n.is_zero());
    let part = match im.as_num().and_then(|n| n.as_int()) {
        Some(1) => i,
        Some(-1) => i.neg(),
        _ => Expr::Mul(vec![im.clone(), i]),
    };
    match (zero(re), zero(im)) {
        (_, true) => re.clone(),
        (true, _) => part,
        _ => Expr::Add(vec![re.clone(), part]),
    }
}
