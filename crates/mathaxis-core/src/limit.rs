//! Límites: serie de Laurent cuando existe; si no, álgebra de límites con
//! L'Hôpital. Cada resultado se contrasta con valores cercanos.

use crate::{
    calculus::{self, derive},
    expr::{CmpOp, Const, Expr, Func},
    program::{const_interval, eval_const},
    simplify::{add, canonical, func, mul, pow, tidy_expr},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Both,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Limit {
    Value(Expr),
    /// `true` si es +∞.
    Infinite(bool),
    /// Los límites laterales son distintos.
    Sides(Box<Limit>, Box<Limit>),
    /// Oscila entre valores acotados sin acercarse a ninguno.
    Oscillates,
    Unknown,
}

/// Comportamiento cuando `h → 0⁺`.
#[derive(Clone, Debug, PartialEq)]
enum L {
    Fin(Expr),
    Inf(bool),
    /// Acotado, sin límite.
    Wave,
}

const H: &str = "h_{0}";
const DEPTH: usize = 12;

/// Límite de `f` cuando `x → a`; `a` puede ser `±∞`.
pub fn limit(f: &Expr, x: &str, a: &Expr, side: Side) -> Limit {
    let f = canonical(f);
    let a = canonical(a);
    let h = Expr::var(H);
    let far = crate::parser::is_inf(&a);
    let run = |at: Expr| -> Limit {
        let g = canonical(&without_abs(&canonical(&f.subst1(x, &at))));
        let mut budget = 600;
        match go(&g, 0, &mut budget) {
            Some(L::Fin(e)) => {
                let e = tidy_expr(&e);
                if plausible(&g, &e) {
                    Limit::Value(e)
                } else {
                    Limit::Unknown
                }
            }
            Some(L::Inf(up)) => Limit::Infinite(up),
            Some(L::Wave) => Limit::Oscillates,
            None => Limit::Unknown,
        }
    };
    if far {
        let up = matches!(a, Expr::Const(Const::Inf));
        return run(mul(vec![
            Expr::int(if up { 1 } else { -1 }),
            pow(h, Expr::int(-1)),
        ]));
    }
    let right = || run(add(vec![a.clone(), h.clone()]));
    let left = || run(add(vec![a.clone(), mul(vec![Expr::int(-1), h.clone()])]));
    match side {
        Side::Right => right(),
        Side::Left => left(),
        Side::Both => {
            let (l, r) = (left(), right());
            let same = match (&l, &r) {
                (Limit::Value(p), Limit::Value(q)) => {
                    p == q || tidy_expr(&p.clone().sub(q.clone())).is_zero()
                }
                (p, q) => p == q,
            };
            if same {
                r
            } else if l == Limit::Unknown || r == Limit::Unknown {
                Limit::Unknown
            } else {
                Limit::Sides(Box::new(l), Box::new(r))
            }
        }
    }
}

fn at(e: &Expr, h: f64) -> Option<f64> {
    eval_const(e, &|n| (n == H).then_some(h)).ok()
}

/// La función se acerca al valor propuesto. Con parámetros no se comprueba.
fn plausible(g: &Expr, v: &Expr) -> bool {
    if g.vars().iter().any(|n| &**n != H) {
        return true;
    }
    let Ok(v) = eval_const(v, &|_| None) else {
        return false;
    };
    let gap: Vec<f64> = [1e-2, 1e-3, 1e-4, 1e-5, 1e-6]
        .into_iter()
        .filter_map(|h| at(g, h))
        .filter(|y| y.is_finite())
        .map(|y| (y - v).abs() / (1.0 + v.abs()))
        .collect();
    let (Some(first), Some(best)) = (gap.first(), gap.iter().copied().reduce(f64::min)) else {
        // Fuera de su dominio a este lado.
        return false;
    };
    best < 1e-2 || best < 0.9 * first
}

/// A un lado del punto, cada valor absoluto es su argumento con un signo fijo.
fn without_abs(e: &Expr) -> Expr {
    let e = e.map(&mut without_abs);
    match &e {
        Expr::Fn(Func::Abs, a) if a[0].has_var(H) => match sign_near(&a[0]) {
            Some(true) => a[0].clone(),
            Some(false) => mul(vec![Expr::int(-1), a[0].clone()]),
            None => e,
        },
        _ => e,
    }
}

/// Signo de `e` cerca de `h = 0⁺`.
fn sign_near(e: &Expr) -> Option<bool> {
    if let Some(i) = const_interval(e) {
        if i.lo > 0.0 {
            return Some(true);
        }
        if i.hi < 0.0 {
            return Some(false);
        }
    }
    if crate::simplify::is_nonneg(e) {
        return Some(true);
    }
    if let Expr::Pow(b, _) = e {
        if sign_near(b) == Some(true) {
            return Some(true);
        }
    }
    if let Expr::Mul(v) = e {
        // Factor a factor: un producto diminuto puede perder el signo.
        let mut up = true;
        for t in v {
            up ^= !sign_near(t)?;
        }
        return Some(up);
    }
    let v: Vec<f64> = [1e-3, 1e-4, 1e-5, 1e-6]
        .into_iter()
        .filter_map(|h| at(e, h))
        .filter(|y| !y.is_nan() && *y != 0.0)
        .collect();
    if v.len() < 2 {
        return None;
    }
    if v.iter().all(|y| *y > 0.0) {
        Some(true)
    } else if v.iter().all(|y| *y < 0.0) {
        Some(false)
    } else {
        None
    }
}

fn recip(e: Expr) -> Expr {
    pow(e, Expr::int(-1))
}

fn go(e: &Expr, depth: usize, budget: &mut usize) -> Option<L> {
    *budget = budget.checked_sub(1)?;
    if !e.has_var(H) {
        if crate::parser::is_inf(e) {
            return Some(L::Inf(matches!(e, Expr::Const(_))));
        }
        return Some(L::Fin(e.clone()));
    }
    if depth > DEPTH || e.size() > 3000 {
        return None;
    }
    if let Ok((val, c)) = calculus::leading(e, H) {
        return match val {
            0 => Some(L::Fin(c)),
            v if v > 0 => Some(L::Fin(Expr::int(0))),
            _ => Some(L::Inf(sign_near(&c)?)),
        };
    }
    let next = |e: &Expr, b: &mut usize| go(e, depth + 1, b);
    match e {
        Expr::Var(_) => Some(L::Fin(Expr::int(0))),
        Expr::Add(v) => sum(v, depth, budget),
        Expr::Mul(v) => product(v, depth, budget),
        Expr::Pow(b, x) => {
            if !x.has_var(H) {
                let n = x.as_num();
                return match next(b, budget)? {
                    L::Fin(c) if !tidy_expr(&c).is_zero() => finite(pow(c, (**x).clone())),
                    L::Fin(_) => {
                        // Base que tiende a cero.
                        let up = match n {
                            Some(n) => !n.is_neg(),
                            None => sign_near(x)?,
                        };
                        if up {
                            Some(L::Fin(Expr::int(0)))
                        } else {
                            let s = sign_near(b)?;
                            let even = n.and_then(|n| n.as_int()).is_some_and(|n| n % 2 == 0);
                            Some(L::Inf(s || even))
                        }
                    }
                    L::Inf(s) => {
                        let up = match n {
                            Some(n) => !n.is_neg(),
                            None => sign_near(x)?,
                        };
                        if !up {
                            return Some(L::Fin(Expr::int(0)));
                        }
                        let even = n.and_then(|n| n.as_int()).is_some_and(|n| n % 2 == 0);
                        if s || even {
                            Some(L::Inf(true))
                        } else {
                            Some(L::Inf(sign_near(e)?))
                        }
                    }
                    L::Wave => None,
                };
            }
            // b^x = e^(x ln b)
            let p = if **b == Expr::Const(Const::E) {
                (**x).clone()
            } else {
                mul(vec![(**x).clone(), func(Func::Ln, (**b).clone())])
            };
            match next(&p, budget)? {
                L::Fin(c) => finite(pow(Expr::Const(Const::E), c)),
                L::Inf(true) => Some(L::Inf(true)),
                L::Inf(false) => Some(L::Fin(Expr::int(0))),
                L::Wave => Some(L::Wave),
            }
        }
        Expr::Fn(Func::Ln, a) if matches!(&a[0], Expr::Add(_)) => {
            let u = go(&a[0], depth + 1, budget)?;
            if matches!(u, L::Inf(true)) {
                if let Some((d, rest)) = dominant(&a[0], depth, budget) {
                    let l = add(vec![log_size(&d), func(Func::Ln, rest)]);
                    return go(&l, depth + 1, budget);
                }
            }
            function(Func::Ln, &a[0], u)
        }
        Expr::Fn(f, a) if a.len() == 1 => {
            let u = next(&a[0], budget)?;
            function(*f, &a[0], u)
        }
        Expr::Fn(f @ (Func::Min | Func::Max), a) => {
            // Gana el mismo argumento en todo un entorno.
            let mut best = a[0].clone();
            for b in &a[1..] {
                let less = sign_near(&b.clone().sub(best.clone()))?;
                if less == (*f == Func::Max) {
                    best = b.clone();
                }
            }
            next(&best, budget)
        }
        Expr::Piecewise(br, other) => {
            for b in br {
                let all: Option<Vec<bool>> = b
                    .conds
                    .iter()
                    .map(|c| {
                        let d = canonical(&c.lhs.clone().sub(c.rhs.clone()));
                        if d.is_zero() {
                            return Some(c.op.test(0.0, 0.0));
                        }
                        let s = sign_near(&d)?;
                        Some(match c.op {
                            CmpOp::Lt | CmpOp::Le => !s,
                            CmpOp::Gt | CmpOp::Ge => s,
                            CmpOp::Eq => false,
                            CmpOp::Ne => true,
                        })
                    })
                    .collect();
                if all?.iter().all(|x| *x) {
                    return next(&b.value, budget);
                }
            }
            next(other.as_ref()?, budget)
        }
        _ => None,
    }
}

fn finite(e: Expr) -> Option<L> {
    let e = tidy_expr(&e);
    if e.vars().is_empty() {
        let v = eval_const(&e, &|_| None).ok()?;
        if !v.is_finite() {
            return None;
        }
    }
    Some(L::Fin(e))
}

fn function(f: Func, inner: &Expr, u: L) -> Option<L> {
    use Func::*;
    let pi2 = |k: i64| mul(vec![Expr::rat(k, 2), Expr::Const(Const::Pi)]);
    let one = |up: bool| Expr::int(if up { 1 } else { -1 });
    match u {
        L::Inf(up) => Some(match f {
            Sin | Cos => L::Wave,
            Ln | Log | Log2 if up => L::Inf(true),
            Atan => L::Fin(pi2(if up { 1 } else { -1 })),
            Tanh | Erf | Sign => L::Fin(one(up)),
            Sinh | Asinh | Floor | Ceil | Round => L::Inf(up),
            Cosh | Abs => L::Inf(true),
            Acosh | Gamma | Factorial if up => L::Inf(true),
            _ => return None,
        }),
        L::Wave => match f {
            Sin | Cos | Atan | Tanh | Erf | Abs => Some(L::Wave),
            _ => None,
        },
        L::Fin(c) => {
            let c = tidy_expr(&c);
            match f {
                Ln | Log | Log2 if c.is_zero() => sign_near(inner)?.then_some(L::Inf(false)),
                Floor | Ceil | Round | Sign => {
                    // Constantes a trozos: basta el valor a este lado.
                    let v: Vec<f64> = [1e-4, 1e-5, 1e-6]
                        .into_iter()
                        .filter_map(|h| at(&func(f, inner.clone()), h))
                        .collect();
                    (v.len() == 3 && v[0] == v[1] && v[1] == v[2] && v[0].abs() < 1e15)
                        .then(|| L::Fin(Expr::int(v[0] as i64)))
                }
                Tan | Gamma | Factorial => {
                    let v = func(f, c);
                    match finite(v.clone()) {
                        Some(L::Fin(e))
                            if e.vars().is_empty()
                                && eval_const(&e, &|_| None).is_ok_and(|v| v.abs() > 1e12) =>
                        {
                            Some(L::Inf(sign_near(&func(f, inner.clone()))?))
                        }
                        Some(e) => Some(e),
                        None => Some(L::Inf(sign_near(&func(f, inner.clone()))?)),
                    }
                }
                Atanh if c.is_one() => Some(L::Inf(true)),
                _ => finite(func(f, c)),
            }
        }
    }
}

fn sum(v: &[Expr], depth: usize, budget: &mut usize) -> Option<L> {
    let l: Vec<L> = v
        .iter()
        .map(|t| go(t, depth + 1, budget))
        .collect::<Option<_>>()?;
    let ups = l.iter().filter(|x| **x == L::Inf(true)).count();
    let downs = l.iter().filter(|x| **x == L::Inf(false)).count();
    if ups > 0 && downs > 0 {
        let split: Vec<Option<Expr>> = v
            .iter()
            .map(|t| match t {
                Expr::Fn(Func::Ln, a) => dominant(&a[0], depth, budget)
                    .map(|(d, rest)| add(vec![log_size(&d), func(Func::Ln, rest)])),
                _ => None,
            })
            .collect();
        if split.iter().any(Option::is_some) {
            let e = add(split
                .into_iter()
                .zip(v)
                .map(|(s, t)| s.unwrap_or_else(|| t.clone()))
                .collect());
            return go(&tidy_expr(&e), depth + 1, budget);
        }
        let e = add(v.to_vec());
        let open = canonical(&crate::simplify::expand(&split_logs(&e)));
        if open != canonical(&crate::simplify::expand(&e)) {
            return go(&open, depth + 1, budget);
        }
        // a + r = a (1 + r/a), con a infinito.
        let i = l.iter().position(|x| matches!(x, L::Inf(_)))?;
        let a = v[i].clone();
        let rest = add(v
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, t)| t.clone())
            .collect());
        let q = tidy_expr(&mul(vec![rest.clone(), recip(a.clone())]));
        let up = l[i] == L::Inf(true);
        return match go(&q, depth + 1, budget)? {
            L::Fin(c) => {
                let k = tidy_expr(&add(vec![Expr::int(1), c]));
                if k.is_zero() {
                    let n = add(vec![Expr::int(1), q]);
                    hopital(&n, &recip(a), depth, budget)
                } else {
                    Some(L::Inf(sign_near(&k)? == up))
                }
            }
            L::Inf(s) => Some(L::Inf(s == up)),
            L::Wave => None,
        };
    }
    if ups > 0 {
        return Some(L::Inf(true));
    }
    if downs > 0 {
        return Some(L::Inf(false));
    }
    let mut waves = 0;
    let mut t = Vec::new();
    for x in l {
        match x {
            L::Fin(e) => t.push(e),
            _ => waves += 1,
        }
    }
    match waves {
        0 => finite(add(t)),
        1 => Some(L::Wave),
        // Dos oscilaciones podrían compensarse.
        _ => None,
    }
}

fn product(v: &[Expr], depth: usize, budget: &mut usize) -> Option<L> {
    let mut split = false;
    let mut w = Vec::new();
    for t in v {
        let (b, n) = match t {
            Expr::Pow(b, n) if !n.has_var(H) => ((**b).clone(), (**n).clone()),
            t => (t.clone(), Expr::int(1)),
        };
        match dominant(&b, depth, budget) {
            Some((d, rest)) => {
                split = true;
                w.push(pow(d, n.clone()));
                w.push(pow(rest, n));
            }
            None => w.push(t.clone()),
        }
    }
    if split {
        let e = join(&mul(w));
        return go(&e, depth + 1, budget);
    }
    // Un logaritmo de una suma de exponenciales es un producto ya resuelto.
    if let Some(i) = v.iter().position(
        |t| matches!(t, Expr::Fn(Func::Ln, a) if matches!(&a[0], Expr::Add(t) if t.iter().any(exponential))),
    ) {
        if let Expr::Fn(_, a) = &v[i] {
            if let Some((d, rest)) = dominant(&a[0], depth, budget) {
                let mut w = v.to_vec();
                w[i] = add(vec![log_size(&d), func(Func::Ln, rest)]);
                let e = crate::simplify::expand(&mul(w));
                return go(&e, depth + 1, budget);
            }
        }
    }
    let l: Vec<L> = v
        .iter()
        .map(|t| go(t, depth + 1, budget))
        .collect::<Option<_>>()?;
    let zero = |x: &L| matches!(x, L::Fin(e) if tidy_expr(e).is_zero());
    let zeros = l.iter().filter(|x| zero(x)).count();
    let infs = l.iter().filter(|x| matches!(x, L::Inf(_))).count();
    let waves = l.iter().filter(|x| **x == L::Wave).count();
    if zeros > 0 && infs == 0 {
        return Some(L::Fin(Expr::int(0)));
    }
    if waves == 1 && infs > 0 {
        // Acotado por algo que tiende a cero.
        let rest = mul(v
            .iter()
            .zip(&l)
            .filter(|(_, x)| **x != L::Wave)
            .map(|(e, _)| e.clone())
            .collect());
        return match go(&rest, depth + 1, budget)? {
            L::Fin(c) if tidy_expr(&c).is_zero() => Some(L::Fin(c)),
            L::Fin(_) => Some(L::Wave),
            _ => None,
        };
    }
    if waves > 0 {
        return (infs == 0 && waves == 1).then_some(L::Wave);
    }
    if zeros == 0 && infs == 0 {
        return finite(mul(l
            .into_iter()
            .map(|x| match x {
                L::Fin(e) => e,
                _ => Expr::int(0),
            })
            .collect()));
    }
    if zeros == 0 {
        let mut up = true;
        for x in &l {
            up ^= match x {
                L::Inf(s) => !s,
                L::Fin(e) => !sign_near(e)?,
                L::Wave => return None,
            };
        }
        return Some(L::Inf(up));
    }
    // Con exponenciales decide el logaritmo del producto.
    let power = |e: &Expr| matches!(e, Expr::Pow(_, x) if x.has_var(H));
    if v.iter().any(power) {
        let mut up = true;
        for t in v {
            up ^= !sign_near(t)?;
        }
        let size = tidy_expr(&add(v.iter().map(log_size).collect()));
        return match go(&size, depth + 1, budget)? {
            L::Inf(true) => Some(L::Inf(up)),
            L::Inf(false) => Some(L::Fin(Expr::int(0))),
            L::Fin(c) => finite(mul(vec![
                Expr::int(if up { 1 } else { -1 }),
                pow(Expr::Const(Const::E), c),
            ])),
            L::Wave => None,
        };
    }
    // El cociente tal como está escrito.
    let below = |e: &Expr| matches!(e, Expr::Pow(_, n) if n.as_num().is_some_and(|n| n.is_neg()));
    let part = |want: bool| {
        mul(v
            .iter()
            .filter(|e| below(e) == want)
            .map(|e| if want { recip(e.clone()) } else { e.clone() })
            .collect())
    };
    let (n, d) = (part(false), part(true));
    if d.has_var(H) && n.has_var(H) {
        let kind = |e: &Expr, b: &mut usize| match go(e, depth + 1, b) {
            Some(L::Fin(c)) if tidy_expr(&c).is_zero() => 1,
            Some(L::Inf(_)) => 2,
            _ => 0,
        };
        let k = kind(&n, budget);
        if k > 0 && k == kind(&d, budget) {
            if let Some(l) = hopital(&n, &d, depth, budget) {
                return Some(l);
            }
        }
    }
    // 0·∞: primero como cociente de lo que tiende a cero y lo que crece.
    let pick = |want: &dyn Fn(&L) -> bool| {
        mul(v
            .iter()
            .zip(&l)
            .filter(|(_, x)| want(x))
            .map(|(e, _)| e.clone())
            .collect())
    };
    let small = pick(&zero);
    let big = pick(&|x| matches!(x, L::Inf(_)));
    let rest = pick(&|x| !zero(x) && !matches!(x, L::Inf(_)));
    let logs_below = small.any(&|e| {
        matches!(e, Expr::Pow(b, x) if x.as_num().is_some_and(|n| n.is_neg())
            && matches!(&**b, Expr::Fn(Func::Ln, _)))
    });
    if logs_below {
        // Se estudia el inverso, con el logaritmo en el numerador.
        let e = mul(v.to_vec());
        return match go(&recip(e.clone()), depth + 1, budget)? {
            L::Fin(c) if tidy_expr(&c).is_zero() => Some(L::Inf(sign_near(&e)?)),
            L::Fin(c) => finite(recip(c)),
            L::Inf(_) => Some(L::Fin(Expr::int(0))),
            L::Wave => None,
        };
    }
    // Un logaritmo se deriva mejor en el numerador.
    let logs = big.any(&|e| matches!(e, Expr::Fn(Func::Ln, _)));
    let first = if logs {
        hopital(&big, &recip(small.clone()), depth, budget)
            .or_else(|| hopital(&small, &recip(big.clone()), depth, budget))
    } else {
        hopital(&small, &recip(big.clone()), depth, budget)
            .or_else(|| hopital(&big, &recip(small), depth, budget))
    };
    let Some(first) = first else {
        let open = crate::simplify::expand(&mul(v.to_vec()));
        return matches!(open, Expr::Add(_))
            .then(|| go(&open, depth + 1, budget))
            .flatten();
    };
    let k = go(&rest, depth + 1, budget)?;
    match (first, k) {
        (L::Fin(a), L::Fin(b)) => finite(mul(vec![a, b])),
        (L::Inf(s), L::Fin(b)) => Some(L::Inf(s == sign_near(&b)?)),
        _ => None,
    }
}

/// `ln u = v ln h + ln(u/h^v)`, con el segundo sumando finito: así se cancelan
/// los logaritmos que crecen a la par.
fn split_logs(e: &Expr) -> Expr {
    let e = e.map(&mut split_logs);
    let Expr::Fn(Func::Ln, a) = &e else { return e };
    match calculus::leading(&a[0], H) {
        Ok((v, c)) if v != 0 && sign_near(&c) == Some(true) => {
            let h = Expr::var(H);
            let v = i64::from(v);
            let rest = mul(vec![a[0].clone(), pow(h.clone(), Expr::int(-v))]);
            Expr::Add(vec![
                mul(vec![Expr::int(v), func(Func::Ln, h)]),
                func(Func::Ln, canonical(&crate::simplify::expand(&rest))),
            ])
        }
        _ => e,
    }
}

fn exponential(e: &Expr) -> bool {
    match e {
        Expr::Pow(_, x) if x.has_var(H) => true,
        Expr::Mul(v) => v.iter().any(exponential),
        _ => false,
    }
}

/// Saca factor común el término que domina una suma con exponenciales.
fn dominant(e: &Expr, depth: usize, budget: &mut usize) -> Option<(Expr, Expr)> {
    let Expr::Add(v) = e else { return None };
    if !v.iter().any(exponential) || v.len() > 6 {
        return None;
    }
    for (i, d) in v.iter().enumerate() {
        let mut rest = vec![Expr::int(1)];
        let ok = v.iter().enumerate().filter(|(j, _)| *j != i).all(|(_, t)| {
            let q = join(&mul(vec![t.clone(), recip(d.clone())]));
            let fine = matches!(go(&q, depth + 1, budget), Some(L::Fin(_)));
            rest.push(q);
            fine
        });
        if ok && !d.has_var(H) {
            return None;
        }
        if ok {
            return Some((d.clone(), Expr::Add(rest)));
        }
    }
    None
}

/// `2^(1/h) · 3^(-1/h) = (2/3)^(1/h)`, y lo mismo con cualquier exponente común.
fn join(e: &Expr) -> Expr {
    let e = canonical(e);
    let Expr::Mul(v) = &e else { return e };
    let mut out: Vec<Expr> = Vec::new();
    let mut size = Vec::new();
    for t in v {
        match t {
            Expr::Pow(b, x) if x.has_var(H) && !b.has_var(H) => {
                size.push(mul(vec![(**x).clone(), func(Func::Ln, (**b).clone())]));
            }
            t => out.push(t.clone()),
        }
    }
    if size.len() > 1 {
        out.push(pow(Expr::Const(Const::E), tidy_expr(&add(size))));
        return mul(out);
    }
    e
}

/// `ln |e|`, con productos y potencias desarrollados.
fn log_size(e: &Expr) -> Expr {
    match e {
        Expr::Mul(v) => add(v.iter().map(log_size).collect()),
        Expr::Pow(b, x) if **b == Expr::Const(Const::E) => (**x).clone(),
        Expr::Pow(b, x) => mul(vec![(**x).clone(), log_size(b)]),
        e if sign_near(e) == Some(true) => func(Func::Ln, e.clone()),
        e => func(Func::Ln, func(Func::Abs, e.clone())),
    }
}

/// `n/d` con ambos hacia cero o hacia infinito: el límite de `n'/d'`.
fn hopital(n: &Expr, d: &Expr, depth: usize, budget: &mut usize) -> Option<L> {
    let (dn, dd) = (derive(n, H).ok()?, derive(d, H).ok()?);
    let q = tidy_expr(&mul(vec![dn, recip(dd)]));
    if q.size() > 4 * (n.size() + d.size()) + 40 {
        return None;
    }
    match go(&q, depth + 1, budget)? {
        // Que `n'/d'` oscile no dice nada de `n/d`.
        L::Wave => None,
        l => Some(l),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parser::parse_expr, print::to_text};

    fn show(l: &Limit) -> String {
        match l {
            Limit::Value(e) => to_text(e, false),
            Limit::Infinite(true) => "inf".into(),
            Limit::Infinite(false) => "-inf".into(),
            Limit::Sides(a, b) => format!("{} | {}", show(a), show(b)),
            Limit::Oscillates => "~".into(),
            Limit::Unknown => "?".into(),
        }
    }

    #[test]
    fn known_limits() {
        for (f, a, want) in [
            ("sin(x)/x", "0", "1"),
            ("(1 + 1/x)^x", "inf", "e"),
            ("(1 + a/x)^x", "inf", "e^a"),
            ("(1 - cos(x))/x^2", "0", "1/2"),
            ("(x^2 - 1)/(x - 1)", "1", "2"),
            ("(3x^2 + 1)/(2x^2 - x)", "inf", "3/2"),
            ("x^10/e^x", "inf", "0"),
            ("ln(x)/x", "inf", "0"),
            ("x ln(x)", "0", "?"),
            ("1/x", "0", "-inf | inf"),
            ("1/x^2", "0", "inf"),
            ("|x|/x", "0", "-1 | 1"),
            ("sin(x)", "inf", "~"),
            ("sin(1/x)", "0", "~"),
            ("x sin(1/x)", "0", "0"),
            ("sin(x)/x", "inf", "0"),
            ("atan(x)", "inf", "π/2"),
            ("atan(x)", "-inf", "-π/2"),
            ("sqrt(x^2 + x) - x", "inf", "1/2"),
            ("x^(1/x)", "inf", "1"),
            ("(2^x + 3^x)^(1/x)", "inf", "3"),
            ("e^(1/x)", "0", "0 | inf"),
            ("floor(x)", "2", "1 | 2"),
            ("tan(x)", "pi/2", "inf | -inf"),
            ("x - ln(x)", "inf", "inf"),
            ("(e^x - 1 - x)/x^2", "0", "1/2"),
            ("(x + sin(x))/x", "inf", "1"),
            ("ln(2^x + 3^x) - x ln(3)", "inf", "0"),
            ("ln(ln(x))/ln(x)", "inf", "0"),
            ("x^2 sin(1/x)/sin(x)", "0", "0"),
            ("cos(x)^(1/x^2)", "0", "1/sqrt(e)"),
            ("e^(-1/x^2)/x^3", "0", "0"),
            ("ln(x)^3/sqrt(x)", "inf", "0"),
            ("e^x/x", "-inf", "0"),
        ] {
            let p = |s: &str| parse_expr(s, &Default::default()).unwrap();
            let l = limit(&p(f), "x", &p(a), Side::Both);
            assert_eq!(show(&l), want, "{f} en {a}");
        }
        let p = |s: &str| parse_expr(s, &Default::default()).unwrap();
        let l = limit(&p("x ln(x)"), "x", &p("0"), Side::Right);
        assert_eq!(show(&l), "0");
        let l = limit(&p("x^x"), "x", &p("0"), Side::Right);
        assert_eq!(show(&l), "1");
    }
}
