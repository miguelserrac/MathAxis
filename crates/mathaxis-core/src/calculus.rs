//! Derivación simbólica y series de Taylor.

use crate::{
    expr::{Branch, CmpOp, Cond, Const, Expr, Func, Sym},
    num::Num,
    simplify::{add, canonical, func, mul, pow, simplify, tidy_expr},
    strings::{Msg, S},
};

/// Nodos que puede alcanzar un resultado simbólico.
const MAX_NODES: usize = 20_000;

/// Derivada sin simplificar del todo.
pub fn derive(e: &Expr, v: &str) -> Result<Expr, Msg> {
    let mut budget = MAX_NODES;
    d(e, v, &mut budget)
}

/// Derivada de orden `n`, simplificada. Conserva las restricciones de dominio
/// que la derivada por sí sola perdería.
pub fn diff(e: &Expr, v: &str, n: u32) -> Result<Expr, Msg> {
    let mut acc = canonical(e);
    for _ in 0..n {
        acc = tidy_expr(&derive(&acc, v)?);
        if acc.size() > MAX_NODES {
            return Err(S::TooComplex.into());
        }
    }
    Ok(acc)
}

fn square(e: Expr) -> Expr {
    pow(e, Expr::int(2))
}

fn d(e: &Expr, v: &str, budget: &mut usize) -> Result<Expr, Msg> {
    *budget = budget
        .checked_sub(1)
        .ok_or_else(|| Msg::from(S::TooComplex))?;
    if !e.has_var(v) {
        return Ok(Expr::int(0));
    }
    let one = || Expr::int(1);
    Ok(match e {
        Expr::Num(_) | Expr::Const(_) => Expr::int(0),
        Expr::Var(_) => one(),
        Expr::Add(t) => add(t
            .iter()
            .map(|t| d(t, v, budget))
            .collect::<Result<_, _>>()?),
        Expr::Mul(f) => {
            let mut terms = Vec::new();
            for i in 0..f.len() {
                if !f[i].has_var(v) {
                    continue;
                }
                let mut p = f.clone();
                p[i] = d(&f[i], v, budget)?;
                terms.push(mul(p));
            }
            add(terms)
        }
        Expr::Pow(b, x) => {
            let (vb, vx) = (b.has_var(v), x.has_var(v));
            if !vx {
                let less = add(vec![(**x).clone(), Expr::int(-1)]);
                mul(vec![
                    (**x).clone(),
                    pow((**b).clone(), less),
                    d(b, v, budget)?,
                ])
            } else if !vb {
                mul(vec![
                    e.clone(),
                    func(Func::Ln, (**b).clone()),
                    d(x, v, budget)?,
                ])
            } else {
                // (b^x)' = b^x (x' ln b + x b'/b)
                let db = d(b, v, budget)?;
                let dx = d(x, v, budget)?;
                mul(vec![
                    e.clone(),
                    add(vec![
                        mul(vec![dx, func(Func::Ln, (**b).clone())]),
                        mul(vec![(**x).clone(), db, pow((**b).clone(), Expr::int(-1))]),
                    ]),
                ])
            }
        }
        Expr::Fn(f, a) => return d_func(*f, a, v, budget),
        Expr::Piecewise(br, other) => {
            let mut out = Vec::new();
            for b in br {
                out.push(Branch {
                    conds: b.conds.clone(),
                    value: d(&b.value, v, budget)?,
                });
            }
            let other = match other {
                Some(o) => Some(Box::new(d(o, v, budget)?)),
                None => None,
            };
            Expr::Piecewise(out, other)
        }
        Expr::Tuple(t) => Expr::Tuple(
            t.iter()
                .map(|t| d(t, v, budget))
                .collect::<Result<_, _>>()?,
        ),
        Expr::Matrix(rows) => {
            let mut out = Vec::new();
            for r in rows {
                out.push(
                    r.iter()
                        .map(|t| d(t, v, budget))
                        .collect::<Result<_, _>>()?,
                );
            }
            Expr::Matrix(out)
        }
        Expr::Call(f, _) | Expr::Prime(f, ..) => {
            return Err(Msg::with(S::UnknownFunction, [f.to_string()]))
        }
        Expr::Op(o, _) => return Err(Msg::with(S::OpNotNumeric, [o.name().to_owned()])),
    })
}

/// `0` restringido a los puntos donde la función escalonada es derivable.
fn flat(conds: Vec<Cond>) -> Expr {
    Expr::Piecewise(
        vec![Branch {
            conds,
            value: Expr::int(0),
        }],
        None,
    )
}

fn d_func(f: Func, a: &[Expr], v: &str, budget: &mut usize) -> Result<Expr, Msg> {
    use Func::*;
    let u = a[0].clone();
    let sq = || square(u.clone());
    let one = || Expr::int(1);
    let minus = |e: Expr| mul(vec![Expr::int(-1), e]);
    let recip = |e: Expr| pow(e, Expr::int(-1));
    let ne0 = |e: Expr| Cond {
        lhs: e,
        op: CmpOp::Ne,
        rhs: Expr::int(0),
    };
    let half = |n| Expr::rat(n, 2);
    let slope = match f {
        Sin => func(Cos, u),
        Cos => minus(func(Sin, u)),
        Tan => add(vec![one(), square(func(Tan, u))]),
        Asin => pow(add(vec![one(), minus(sq())]), half(-1)),
        Acos => minus(pow(add(vec![one(), minus(sq())]), half(-1))),
        Atan => recip(add(vec![one(), sq()])),
        Sinh => func(Cosh, u),
        Cosh => func(Sinh, u),
        Tanh => add(vec![one(), minus(square(func(Tanh, u)))]),
        Asinh => pow(add(vec![one(), sq()]), half(-1)),
        // Para u > 1; en ese dominio (u−1)(u+1) = u²−1.
        Acosh => pow(add(vec![sq(), Expr::int(-1)]), half(-1)),
        Atanh => recip(add(vec![one(), minus(sq())])),
        Exp => func(Exp, u),
        Ln => recip(u),
        Log => recip(mul(vec![u, func(Ln, Expr::int(10))])),
        Log2 => recip(mul(vec![u, func(Ln, Expr::int(2))])),
        Sqrt => return d(&pow(u, half(1)), v, budget),
        Cbrt => return d(&pow(u, Expr::rat(1, 3)), v, budget),
        NthRoot => {
            if a[0].has_var(v) {
                return Err(Msg::with(S::NotDifferentiable, [f.name().to_owned()]));
            }
            let e = pow(a[1].clone(), recip(u));
            return d(&e, v, budget);
        }
        Abs => mul(vec![u.clone(), recip(func(Abs, u))]),
        Sign => return Ok(flat(vec![ne0(u)])),
        Floor | Ceil => return Ok(flat(vec![ne0(Expr::Fn(Mod, vec![u, one()]))])),
        Round => {
            let s = add(vec![u, Expr::rat(1, 2)]);
            return Ok(flat(vec![ne0(Expr::Fn(Mod, vec![s, one()]))]));
        }
        Gamma => mul(vec![
            func(Gamma, u.clone()),
            Expr::Fn(Polygamma, vec![Expr::int(0), u]),
        ]),
        Factorial => mul(vec![
            func(Factorial, u.clone()),
            Expr::Fn(Polygamma, vec![Expr::int(0), add(vec![u, one()])]),
        ]),
        Erf => mul(vec![
            Expr::int(2),
            pow(Expr::Const(Const::Pi), half(-1)),
            func(Exp, minus(sq())),
        ]),
        Polygamma => {
            let n = u
                .as_int()
                .filter(|n| (0..20).contains(n))
                .ok_or_else(|| Msg::with(S::NotDifferentiable, [f.name().to_owned()]))?;
            let inner = d(&a[1], v, budget)?;
            return Ok(mul(vec![
                Expr::Fn(Polygamma, vec![Expr::int(n + 1), a[1].clone()]),
                inner,
            ]));
        }
        Atan2 => {
            let (y, x) = (a[0].clone(), a[1].clone());
            let (dy, dx) = (d(&y, v, budget)?, d(&x, v, budget)?);
            let den = add(vec![square(x.clone()), square(y.clone())]);
            return Ok(mul(vec![
                add(vec![mul(vec![x, dy]), minus(mul(vec![y, dx]))]),
                recip(den),
            ]));
        }
        Mod => {
            let (x, m) = (a[0].clone(), a[1].clone());
            let (dx, dm) = (d(&x, v, budget)?, d(&m, v, budget)?);
            let q = func(Floor, mul(vec![x, recip(m)]));
            return Ok(add(vec![dx, minus(mul(vec![q, dm]))]));
        }
        Min | Max => {
            let op = if f == Min { CmpOp::Lt } else { CmpOp::Gt };
            let mut acc = a[0].clone();
            let mut dacc = d(&a[0], v, budget)?;
            for b in &a[1..] {
                let db = d(b, v, budget)?;
                dacc = Expr::Piecewise(
                    vec![
                        Branch {
                            conds: vec![Cond {
                                lhs: acc.clone(),
                                op,
                                rhs: b.clone(),
                            }],
                            value: dacc,
                        },
                        Branch {
                            conds: vec![Cond {
                                lhs: b.clone(),
                                op,
                                rhs: acc.clone(),
                            }],
                            value: db,
                        },
                    ],
                    None,
                );
                acc = Expr::Fn(f, vec![acc, b.clone()]);
            }
            return Ok(dacc);
        }
        Clamp => {
            let inner = Expr::Fn(Max, vec![a[0].clone(), a[1].clone()]);
            return d_func(Min, &[inner, a[2].clone()], v, budget);
        }
    };
    let inner = d(&a[0], v, budget)?;
    Ok(mul(vec![slope, inner]))
}

pub fn gradient(e: &Expr, vars: &[&str]) -> Result<Vec<Expr>, Msg> {
    vars.iter().map(|v| diff(e, v, 1)).collect()
}

pub fn jacobian(f: &[Expr], vars: &[&str]) -> Result<Vec<Vec<Expr>>, Msg> {
    f.iter().map(|e| gradient(e, vars)).collect()
}

// --- Series -----------------------------------------------------------------

/// Serie de Laurent truncada: `Σ c[k] h^(val+k)`.
#[derive(Clone, Debug)]
struct Series {
    val: i32,
    c: Vec<Expr>,
}

struct Expander<'a> {
    var: &'a str,
    at: &'a Expr,
    /// Términos que se conservan.
    n: usize,
    budget: usize,
}

type Ser = Result<Series, Msg>;

fn tidy(e: Expr) -> Expr {
    // El resultado solo depende del punto de desarrollo: basta la forma canónica.
    let e = canonical(&e);
    if e.size() > 6 {
        tidy_expr(&e)
    } else {
        e
    }
}

/// Signo de un coeficiente que no depende de variables.
fn sign_of(e: &Expr) -> Option<f64> {
    let i = crate::program::const_interval(e)?;
    if i.lo > 0.0 {
        Some(1.0)
    } else if i.hi < 0.0 {
        Some(-1.0)
    } else {
        None
    }
}

impl Expander<'_> {
    fn spend(&mut self, n: usize) -> Result<(), Msg> {
        self.budget = self
            .budget
            .checked_sub(n)
            .ok_or_else(|| Msg::from(S::TooComplex))?;
        Ok(())
    }

    fn constant(&self, e: Expr) -> Series {
        let mut c = vec![Expr::int(0); self.n];
        c[0] = e;
        Series { val: 0, c }
    }

    fn trim(&self, mut s: Series) -> Series {
        while s.c.first().is_some_and(Expr::is_zero) && s.c.len() > 1 {
            s.c.remove(0);
            s.val += 1;
        }
        s
    }

    fn add(&mut self, a: Series, b: Series) -> Ser {
        // Conserva solo los órdenes que ambas conocen.
        let val = a.val.min(b.val);
        let end = (a.val + a.c.len() as i32).min(b.val + b.c.len() as i32);
        let get = |s: &Series, k: i32| {
            usize::try_from(k - s.val)
                .ok()
                .and_then(|i| s.c.get(i).cloned())
                .unwrap_or(Expr::int(0))
        };
        let mut c = Vec::new();
        for k in val..end.max(val + 1) {
            let t = tidy(Expr::Add(vec![get(&a, k), get(&b, k)]));
            self.spend(t.size())?;
            c.push(t);
        }
        Ok(Series { val, c })
    }

    fn scale(&mut self, a: Series, k: &Expr) -> Ser {
        self.spend(a.c.len())?;
        Ok(Series {
            val: a.val,
            c: a.c
                .into_iter()
                .map(|e| tidy(Expr::Mul(vec![k.clone(), e])))
                .collect(),
        })
    }

    fn mul(&mut self, a: &Series, b: &Series) -> Ser {
        let n = a.c.len().min(b.c.len());
        let mut c = Vec::with_capacity(n);
        for k in 0..n {
            let t = (0..=k)
                .filter(|i| !a.c[*i].is_zero() && !b.c[k - i].is_zero())
                .map(|i| Expr::Mul(vec![a.c[i].clone(), b.c[k - i].clone()]))
                .collect();
            let t = tidy(Expr::Add(t));
            self.spend(t.size() + k)?;
            c.push(t);
        }
        Ok(Series {
            val: a.val + b.val,
            c,
        })
    }

    /// Potencia de exponente racional por la recurrencia de Miller.
    fn powr(&mut self, a: Series, r: Num) -> Ser {
        let a = self.trim(a);
        if a.c[0].is_zero() {
            return Err(S::SeriesPrecision.into());
        }
        let shift = Num::int(a.val as i64).mul(r);
        let val = shift.as_int().ok_or_else(|| Msg::from(S::NotAnalytic))? as i32;
        if let Num::Rat(_, q) = r {
            if q % 2 == 0 && sign_of(&a.c[0]) == Some(-1.0) {
                return Err(S::OutsideDomain.into());
            }
        }
        let lead = a.c[0].clone();
        let inv = pow(lead.clone(), Expr::int(-1));
        let mut c = vec![tidy(pow(lead, Expr::Num(r)))];
        for k in 1..a.c.len() {
            let mut t = Vec::new();
            for i in 1..=k {
                if a.c[i].is_zero() {
                    continue;
                }
                // (r·i − (k−i)) a_i c_{k−i} / (k a_0)
                let w = r
                    .mul(Num::int(i as i64))
                    .add(Num::int(i as i64 - k as i64))
                    .mul(Num::Rat(1, k as i64));
                t.push(Expr::Mul(vec![
                    Expr::Num(w),
                    a.c[i].clone(),
                    c[k - i].clone(),
                    inv.clone(),
                ]));
            }
            let t = tidy(Expr::Add(t));
            self.spend(t.size() + k)?;
            c.push(t);
        }
        Ok(Series { val, c })
    }

    fn deriv(&self, a: &Series) -> Series {
        let mut c: Vec<Expr> =
            a.c.iter()
                .enumerate()
                .map(|(i, e)| {
                    tidy(Expr::Mul(vec![
                        Expr::int(a.val as i64 + i as i64),
                        e.clone(),
                    ]))
                })
                .collect();
        let mut val = a.val - 1;
        if a.val == 0 {
            // El término constante desaparece.
            c.remove(0);
            c.push(Expr::int(0));
            val = 0;
        }
        Series { val, c }
    }

    /// Integral con término constante `c0`.
    fn integ(&self, a: &Series, c0: Expr) -> Ser {
        if a.val < 0 {
            return Err(S::NotAnalytic.into());
        }
        let mut c = vec![Expr::int(0); self.n];
        c[0] = c0;
        for (i, e) in a.c.iter().enumerate() {
            let k = a.val as usize + i + 1;
            if k < c.len() {
                c[k] = tidy(Expr::Mul(vec![Expr::rat(1, k as i64), e.clone()]));
            }
        }
        Ok(Series { val: 0, c })
    }

    /// Serie sin parte singular, alineada en grado cero.
    fn regular(&self, a: Series) -> Ser {
        let a = self.trim(a);
        if a.val < 0 {
            return Err(S::EssentialSingularity.into());
        }
        let mut c = vec![Expr::int(0); a.val as usize];
        c.extend(a.c);
        c.truncate(self.n);
        while c.len() < self.n {
            c.push(Expr::int(0));
        }
        Ok(Series { val: 0, c })
    }

    fn expand(&mut self, e: &Expr) -> Ser {
        if !e.has_var(self.var) {
            return Ok(self.constant(canonical(e)));
        }
        match e {
            Expr::Var(_) => {
                let mut s = self.constant(self.at.clone());
                if s.c.len() > 1 {
                    s.c[1] = Expr::int(1);
                }
                Ok(s)
            }
            Expr::Add(v) => {
                let mut acc = self.expand(&v[0])?;
                for t in &v[1..] {
                    let s = self.expand(t)?;
                    acc = self.add(acc, s)?;
                }
                Ok(acc)
            }
            Expr::Mul(v) => {
                let mut acc: Option<Series> = None;
                for t in v {
                    let s = self.expand(t)?;
                    let s = self.trim(s);
                    acc = Some(match acc {
                        Some(a) => self.mul(&a, &s)?,
                        None => s,
                    });
                }
                Ok(acc.unwrap_or_else(|| self.constant(Expr::int(1))))
            }
            Expr::Pow(b, x) => {
                if let Some(r) = x.as_num().filter(|n| n.is_exact()) {
                    let s = self.expand(b)?;
                    if let Some(k) = r.as_int().filter(|k| (1..=3).contains(k)) {
                        let s = self.trim(s);
                        let mut acc = s.clone();
                        for _ in 1..k {
                            acc = self.mul(&acc, &s)?;
                        }
                        return Ok(acc);
                    }
                    return self.powr(s, r);
                }
                if **b == Expr::Const(Const::E) {
                    let s = self.expand(x)?;
                    return self.exp(s);
                }
                // b^x = e^(x ln b)
                let l = self.expand(&Expr::func(Func::Ln, (**b).clone()))?;
                let x = self.expand(x)?;
                let p = self.mul(&x, &l)?;
                self.exp(p)
            }
            Expr::Fn(f, a) => self.func(*f, a),
            Expr::Piecewise(br, other) => {
                // Solo si el punto cae con claridad dentro de una rama.
                for b in br {
                    let mut all = true;
                    for c in &b.conds {
                        let at = |e: &Expr| e.subst1(self.var, self.at);
                        let gap = at(&c.lhs).sub(at(&c.rhs));
                        let s =
                            sign_of(&canonical(&gap)).ok_or_else(|| Msg::from(S::NotAnalytic))?;
                        all &= c.op.test(s, 0.0);
                    }
                    if all {
                        return self.expand(&b.value);
                    }
                }
                match other {
                    Some(o) => self.expand(o),
                    None => Err(S::OutsideDomain.into()),
                }
            }
            _ => Err(S::NotAnalytic.into()),
        }
    }

    fn exp(&mut self, s: Series) -> Ser {
        let s = self.regular(s)?;
        let mut c = vec![tidy(func(Func::Exp, s.c[0].clone()))];
        for k in 1..s.c.len() {
            let t = (1..=k)
                .filter(|i| !s.c[*i].is_zero())
                .map(|i| {
                    Expr::Mul(vec![
                        Expr::rat(i as i64, k as i64),
                        s.c[i].clone(),
                        c[k - i].clone(),
                    ])
                })
                .collect();
            let t = tidy(Expr::Add(t));
            self.spend(t.size() + k)?;
            c.push(t);
        }
        Ok(Series { val: 0, c })
    }

    /// Seno y coseno, o sus versiones hiperbólicas, a la vez.
    fn sincos(&mut self, s: Series, hyper: bool) -> Result<(Series, Series), Msg> {
        let s = self.regular(s)?;
        let (f, g) = if hyper {
            (Func::Sinh, Func::Cosh)
        } else {
            (Func::Sin, Func::Cos)
        };
        let mut a = vec![func(f, s.c[0].clone())];
        let mut b = vec![func(g, s.c[0].clone())];
        for k in 1..s.c.len() {
            let sum = |other: &[Expr], sign: i64| {
                let t = (1..=k)
                    .filter(|i| !s.c[*i].is_zero())
                    .map(|i| {
                        Expr::Mul(vec![
                            Expr::rat(sign * i as i64, k as i64),
                            s.c[i].clone(),
                            other[k - i].clone(),
                        ])
                    })
                    .collect();
                tidy(Expr::Add(t))
            };
            let na = sum(&b, 1);
            let nb = sum(&a, if hyper { 1 } else { -1 });
            self.spend(na.size() + nb.size() + k)?;
            a.push(na);
            b.push(nb);
        }
        Ok((Series { val: 0, c: a }, Series { val: 0, c: b }))
    }

    fn func(&mut self, f: Func, a: &[Expr]) -> Ser {
        use Func::*;
        let x = &a[0];
        let minus1 = Num::int(-1);
        match f {
            Exp => {
                let s = self.expand(x)?;
                self.exp(s)
            }
            Sin | Cos | Sinh | Cosh => {
                let s = self.expand(x)?;
                let (p, q) = self.sincos(s, matches!(f, Sinh | Cosh))?;
                Ok(if matches!(f, Sin | Sinh) { p } else { q })
            }
            Tan | Tanh => {
                let s = self.expand(x)?;
                let (p, q) = self.sincos(s, f == Tanh)?;
                let q = self.powr(q, minus1)?;
                let p = self.trim(p);
                self.mul(&p, &q)
            }
            Sqrt => {
                let s = self.expand(x)?;
                self.powr(s, Num::Rat(1, 2))
            }
            Cbrt => {
                let s = self.expand(x)?;
                self.powr(s, Num::Rat(1, 3))
            }
            NthRoot => match a[0].as_int().filter(|n| *n != 0) {
                Some(n) => {
                    let s = self.expand(&a[1])?;
                    self.powr(s, Num::ratio(1, n as i128))
                }
                None => Err(S::NotAnalytic.into()),
            },
            Ln | Log | Log2 => {
                let s = self.expand(x)?;
                let s = self.trim(s);
                if s.val != 0 {
                    return Err(S::NotAnalytic.into());
                }
                if sign_of(&s.c[0]) == Some(-1.0) {
                    return Err(S::OutsideDomain.into());
                }
                let c0 = func(Ln, s.c[0].clone());
                let ds = self.deriv(&s);
                let inv = self.powr(s, minus1)?;
                let q = self.mul(&ds, &inv)?;
                let r = self.integ(&q, tidy(c0))?;
                match f {
                    Ln => Ok(r),
                    _ => {
                        let b = Expr::int(if f == Log { 10 } else { 2 });
                        let k = pow(func(Ln, b), Expr::int(-1));
                        self.scale(r, &k)
                    }
                }
            }
            Asin | Acos | Atan | Asinh | Acosh | Atanh | Erf => {
                // f(u) = f(u0) + ∫ f'(u) u' dh
                let s = self.expand(x)?;
                let s = self.regular(s)?;
                let ds = self.deriv(&s);
                let c0 = tidy(func(f, s.c[0].clone()));
                let slope = if f == Erf {
                    let q = self.mul(&s, &s)?;
                    let q = self.scale(q, &Expr::int(-1))?;
                    let e = self.exp(q)?;
                    let k = mul(vec![
                        Expr::int(2),
                        pow(Expr::Const(Const::Pi), Expr::rat(-1, 2)),
                    ]);
                    self.scale(e, &k)?
                } else {
                    let q = self.mul(&s, &s)?;
                    let (sq, unit, r) = match f {
                        Asin | Acos => (-1, 1, Num::Rat(-1, 2)),
                        Atan => (1, 1, minus1),
                        Asinh => (1, 1, Num::Rat(-1, 2)),
                        Acosh => (1, -1, Num::Rat(-1, 2)),
                        _ => (-1, 1, minus1),
                    };
                    let q = self.scale(q, &Expr::int(sq))?;
                    let u = self.constant(Expr::int(unit));
                    let q = self.add(q, u)?;
                    let q = self.powr(q, r)?;
                    if f == Acos {
                        self.scale(q, &Expr::int(-1))?
                    } else {
                        q
                    }
                };
                let p = self.mul(&slope, &ds)?;
                self.integ(&p, c0)
            }
            Abs => {
                let s = self.expand(x)?;
                let s = self.trim(s);
                if s.val != 0 {
                    return Err(S::NotAnalytic.into());
                }
                match sign_of(&s.c[0]) {
                    Some(k) => self.scale(s, &Expr::int(k as i64)),
                    None => Err(S::NotAnalytic.into()),
                }
            }
            Gamma | Factorial => self.by_derivatives(f, x),
            Atan2 => {
                let q = Expr::func(Atan, Expr::Mul(vec![a[0].clone(), a[1].clone().recip()]));
                let mut s = self.expand(&q)?;
                let at = |e: &Expr| e.subst1(self.var, self.at);
                s.c[0] = canonical(&Expr::Fn(Atan2, vec![at(&a[0]), at(&a[1])]));
                Ok(s)
            }
            _ => Err(Msg::with(S::NoSeries, [f.name().to_owned()])),
        }
    }

    /// Composición por derivadas sucesivas, para funciones sin recurrencia.
    fn by_derivatives(&mut self, f: Func, x: &Expr) -> Ser {
        let s = self.expand(x)?;
        let s = self.regular(s)?;
        let w = Expr::var("w");
        let mut g = func(f, w);
        let mut inner = s.clone();
        inner.c[0] = Expr::int(0);
        let mut acc = self.constant(tidy(g.subst1("w", &s.c[0])));
        let mut power = self.constant(Expr::int(1));
        let mut fact = Num::ONE;
        for k in 1..self.n {
            g = derive(&g, "w")?;
            self.spend(g.size())?;
            fact = fact.mul(Num::ratio(1, k as i128));
            power = self.mul(&power, &inner)?;
            let c = tidy(Expr::Mul(vec![Expr::Num(fact), g.subst1("w", &s.c[0])]));
            let t = self.scale(power.clone(), &c)?;
            acc = self.add(acc, t)?;
        }
        Ok(acc)
    }
}

/// Orden máximo de un desarrollo.
pub const MAX_TAYLOR: i64 = 30;

/// Coeficientes del polinomio de Taylor de grado `n` en `at`, exactos.
pub fn taylor_coefs(e: &Expr, var: &str, at: &Expr, n: usize) -> Result<Vec<Expr>, Msg> {
    let e = canonical(e);
    // Términos de más para compensar los que se cancelan en un cociente.
    for extra in [3usize, 9] {
        let mut x = Expander {
            var,
            at,
            n: n + 1 + extra,
            budget: 200_000,
        };
        let s = match x.expand(&e) {
            Err(m) if m.id == S::SeriesPrecision && extra < 9 => continue,
            r => r?,
        };
        let s = x.trim(s);
        if s.val < 0 {
            return Err(Msg::with(S::PoleAt, [at.to_string()]));
        }
        let mut c = vec![Expr::int(0); s.val as usize];
        c.extend(s.c);
        if c.len() <= n {
            if extra < 9 {
                continue;
            }
            return Err(S::SeriesPrecision.into());
        }
        c.truncate(n + 1);
        return Ok(c.iter().map(|e| simplify(e).expr).collect());
    }
    Err(S::SeriesPrecision.into())
}

/// Primer término no nulo, `c h^k`, del desarrollo de Laurent en cero.
pub fn leading(e: &Expr, var: &str) -> Result<(i32, Expr), Msg> {
    let zero = Expr::int(0);
    for n in [4usize, 12] {
        let mut x = Expander {
            var,
            at: &zero,
            n,
            budget: 40_000,
        };
        let s = match x.expand(e) {
            Err(m) if m.id == S::SeriesPrecision && n == 4 => continue,
            r => r?,
        };
        let s = x.trim(s);
        if !s.c[0].is_zero() {
            return Ok((s.val, simplify(&s.c[0]).expr));
        }
    }
    Err(S::SeriesPrecision.into())
}

/// Polinomio de Taylor en potencias de `(x − a)`, de menor a mayor grado.
pub fn taylor(e: &Expr, var: &Sym, at: &Expr, n: usize) -> Result<Expr, Msg> {
    let c = taylor_coefs(e, var, at, n)?;
    let h = if at.is_zero() {
        Expr::Var(var.clone())
    } else {
        add(vec![
            Expr::Var(var.clone()),
            mul(vec![Expr::int(-1), at.clone()]),
        ])
    };
    let t: Vec<Expr> = c
        .into_iter()
        .enumerate()
        .filter(|(_, c)| !c.is_zero())
        .map(|(k, c)| mul(vec![c, pow(h.clone(), Expr::int(k as i64))]))
        .collect();
    Ok(match t.len() {
        0 => Expr::int(0),
        1 => t.into_iter().next().unwrap_or(Expr::int(0)),
        _ => Expr::Add(t),
    })
}
