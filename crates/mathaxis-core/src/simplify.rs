//! Simplificación automática. Toda transformación conserva el valor; si el
//! resultado está definido en más puntos que el original, se devuelve la
//! condición que falta.

use crate::{
    expr::{Branch, CmpOp, Cond, Const, Expr, Func},
    interval::Interval,
    num::Num,
    print::to_text,
    program::const_interval,
};
use std::cmp::Ordering;

/// Resultado de simplificar, con las restricciones que deben conservarse.
#[derive(Clone, Debug, PartialEq)]
pub struct Simplified {
    pub expr: Expr,
    pub conds: Vec<Cond>,
}

impl Simplified {
    /// Expresión única, con las restricciones entre llaves.
    pub fn into_expr(self) -> Expr {
        if self.conds.is_empty() {
            self.expr
        } else {
            Expr::Piecewise(
                vec![Branch {
                    conds: self.conds,
                    value: self.expr,
                }],
                None,
            )
        }
    }
}

// --- Orden canónico ---------------------------------------------------------

fn rank(e: &Expr) -> u8 {
    match e {
        Expr::Num(_) => 0,
        Expr::Const(_) => 1,
        Expr::Var(_) => 2,
        Expr::Pow(b, _) => rank(b).max(1),
        Expr::Add(_) => 4,
        Expr::Mul(_) => 5,
        Expr::Fn(..) => 6,
        _ => 7,
    }
}

/// Las coordenadas van detrás de los parámetros: `a x`, no `x a`.
fn var_key(v: &str) -> (bool, &str) {
    (
        matches!(v, "x" | "y" | "z" | "t" | "r" | "θ" | "φ" | "ρ" | "u" | "v"),
        v,
    )
}

fn base_exp(e: &Expr) -> (&Expr, Option<&Expr>) {
    match e {
        Expr::Pow(b, x) => (b, Some(x)),
        _ => (e, None),
    }
}

pub fn compare(a: &Expr, b: &Expr) -> Ordering {
    let r = rank(a).cmp(&rank(b));
    if r != Ordering::Equal {
        return r;
    }
    let list = |x: &[Expr], y: &[Expr]| {
        for (p, q) in x.iter().zip(y) {
            let o = compare(p, q);
            if o != Ordering::Equal {
                return o;
            }
        }
        x.len().cmp(&y.len())
    };
    match (a, b) {
        (Expr::Num(x), Expr::Num(y)) => x.cmp_value(*y),
        (Expr::Const(x), Expr::Const(y)) => x.cmp(y),
        (Expr::Var(x), Expr::Var(y)) => var_key(x).cmp(&var_key(y)),
        (Expr::Add(x), Expr::Add(y)) | (Expr::Mul(x), Expr::Mul(y)) => list(x, y),
        (Expr::Fn(f, x), Expr::Fn(g, y)) => f.cmp(g).then_with(|| list(x, y)),
        (Expr::Pow(..), _) | (_, Expr::Pow(..)) => {
            let ((x, p), (y, q)) = (base_exp(a), base_exp(b));
            let one = Expr::int(1);
            compare(x, y).then_with(|| compare(p.unwrap_or(&one), q.unwrap_or(&one)))
        }
        _ if a == b => Ordering::Equal,
        _ => to_text(a, false).cmp(&to_text(b, false)),
    }
}

// --- Constructores ----------------------------------------------------------

/// Coeficiente numérico y resto de un término.
pub(crate) fn split_coef(e: Expr) -> (Num, Expr) {
    match e {
        Expr::Num(n) => (n, Expr::int(1)),
        Expr::Mul(mut v) => match v.first() {
            Some(Expr::Num(n)) => {
                let n = *n;
                v.remove(0);
                (
                    n,
                    if v.len() == 1 {
                        v.remove(0)
                    } else {
                        Expr::Mul(v)
                    },
                )
            }
            _ => (Num::ONE, Expr::Mul(v)),
        },
        e => (Num::ONE, e),
    }
}

fn with_coef(c: Num, e: Expr) -> Expr {
    if c.is_one() {
        return e;
    }
    match e {
        Expr::Num(n) => Expr::Num(n.mul(c)),
        Expr::Mul(mut v) => {
            v.insert(0, Expr::Num(c));
            Expr::Mul(v)
        }
        e => Expr::Mul(vec![Expr::Num(c), e]),
    }
}

/// `sin(u)^2` o `cos(u)^2` dentro de un término: función, argumento y resto.
fn squared_trig(e: &Expr) -> Vec<(Func, Expr, Expr)> {
    let factors: &[Expr] = match e {
        Expr::Mul(v) => v,
        e => std::slice::from_ref(e),
    };
    let mut out = Vec::new();
    for (i, f) in factors.iter().enumerate() {
        if let Expr::Pow(b, x) = f {
            if let (Expr::Fn(k @ (Func::Sin | Func::Cos), a), Some(2)) = (&**b, x.as_int()) {
                let mut rest = factors.to_vec();
                rest.remove(i);
                out.push((*k, a[0].clone(), raw_mul(rest)));
            }
        }
    }
    out
}

fn raw_mul(mut v: Vec<Expr>) -> Expr {
    match v.len() {
        0 => Expr::int(1),
        1 => v.remove(0),
        _ => Expr::Mul(v),
    }
}

pub fn add(terms: Vec<Expr>) -> Expr {
    let mut num = Num::ZERO;
    let mut parts: Vec<(Expr, Num)> = Vec::new();
    let mut stack: Vec<Expr> = terms.into_iter().rev().collect();
    while let Some(t) = stack.pop() {
        match t {
            Expr::Add(v) => stack.extend(v.into_iter().rev()),
            Expr::Num(n) => num = num.add(n),
            t => {
                let (c, r) = split_coef(t);
                match parts.iter_mut().find(|p| p.0 == r) {
                    Some(p) => p.1 = p.1.add(c),
                    None => parts.push((r, c)),
                }
            }
        }
    }
    parts.retain(|p| !p.1.is_zero());
    // sin² u + cos² u = 1, con cualquier factor común.
    'again: loop {
        for i in 0..parts.len() {
            for (f, u, rest) in squared_trig(&parts[i].0) {
                for j in 0..parts.len() {
                    if i == j || parts[i].1 != parts[j].1 {
                        continue;
                    }
                    let hit = squared_trig(&parts[j].0)
                        .into_iter()
                        .any(|(g, w, r)| g != f && w == u && r == rest);
                    if hit {
                        let c = parts[i].1;
                        let (a, b) = (i.max(j), i.min(j));
                        parts.remove(a);
                        parts.remove(b);
                        match rest {
                            Expr::Num(n) => num = num.add(n.mul(c)),
                            r => match parts.iter_mut().find(|p| p.0 == r) {
                                Some(p) => p.1 = p.1.add(c),
                                None => parts.push((r, c)),
                            },
                        }
                        parts.retain(|p| !p.1.is_zero());
                        continue 'again;
                    }
                }
            }
        }
        break;
    }
    parts.sort_by(|a, b| compare(&a.0, &b.0));
    let mut out: Vec<Expr> = parts.into_iter().map(|(e, c)| with_coef(c, e)).collect();
    if !num.is_zero() {
        out.push(Expr::Num(num));
    }
    match out.len() {
        0 => Expr::int(0),
        1 => out.remove(0),
        _ => Expr::Add(out),
    }
}

pub fn mul(factors: Vec<Expr>) -> Expr {
    let mut coef = Num::ONE;
    let mut parts: Vec<(Expr, Expr)> = Vec::new();
    let mut stack: Vec<Expr> = factors.into_iter().rev().collect();
    let mut rounds = 0;
    loop {
        while let Some(f) = stack.pop() {
            match f {
                Expr::Mul(v) => stack.extend(v.into_iter().rev()),
                Expr::Num(n) => coef = coef.mul(n),
                f => {
                    let (b, x) = match f {
                        Expr::Pow(b, x) => (*b, *x),
                        f => (f, Expr::int(1)),
                    };
                    match parts.iter_mut().find(|p| p.0 == b) {
                        Some(p) => {
                            let old = std::mem::replace(&mut p.1, Expr::int(0));
                            p.1 = add(vec![old, x]);
                        }
                        None => parts.push((b, x)),
                    }
                }
            }
        }
        rounds += 1;
        // Al sumar exponentes puede aparecer un producto o un número nuevo.
        let mut again = false;
        let mut kept = Vec::with_capacity(parts.len());
        for (b, x) in parts.drain(..) {
            match pow(b, x) {
                e @ (Expr::Num(_) | Expr::Mul(_)) => {
                    stack.push(e);
                    again = true;
                }
                Expr::Pow(b, x) => kept.push((*b, *x)),
                e => kept.push((e, Expr::int(1))),
            }
        }
        parts = kept;
        if !again || rounds > 6 {
            // Las bases iguales tras simplificar también se agrupan.
            break;
        }
    }
    if coef.is_zero() {
        return Expr::int(0);
    }
    let mut out: Vec<Expr> = stack;
    out.extend(parts.into_iter().map(|(b, x)| {
        if x.is_one() {
            b
        } else {
            Expr::Pow(Box::new(b), Box::new(x))
        }
    }));
    out.sort_by(compare);
    if out.is_empty() {
        return Expr::Num(coef);
    }
    if !coef.is_one() {
        // Un número por una suma simple se reparte solo si es −1.
        if out.len() == 1 && coef == Num::int(-1) {
            if let Expr::Add(v) = &out[0] {
                return add(v
                    .iter()
                    .map(|t| {
                        let (c, r) = split_coef(t.clone());
                        with_coef(c.neg(), r)
                    })
                    .collect());
            }
        }
        out.insert(0, Expr::Num(coef));
    }
    raw_mul(out)
}

/// La expresión nunca es negativa donde está definida.
pub fn is_nonneg(e: &Expr) -> bool {
    match e {
        Expr::Num(n) => !n.is_neg(),
        Expr::Const(_) => true,
        Expr::Pow(b, x) => {
            is_nonneg(b)
                || match x.as_num() {
                    Some(Num::Rat(p, q)) => p % 2 == 0 || q % 2 == 0,
                    _ => false,
                }
        }
        Expr::Mul(v) | Expr::Add(v) => v.iter().all(is_nonneg),
        Expr::Fn(Func::Abs | Func::Cosh | Func::Exp | Func::Sqrt | Func::Acosh | Func::Acos, _) => {
            true
        }
        _ => false,
    }
}

fn is_pos(e: &Expr) -> bool {
    match e {
        Expr::Num(n) => n.to_f64() > 0.0,
        Expr::Const(_) => true,
        Expr::Pow(b, _) => is_pos(b),
        Expr::Fn(Func::Exp | Func::Cosh, _) => true,
        Expr::Mul(v) => v.iter().all(is_pos),
        Expr::Add(v) => v.iter().all(is_nonneg) && v.iter().any(is_pos),
        _ => false,
    }
}

/// Raíz de un entero: factor extraído y resto bajo el radical.
fn radical(n: i64, p: i64, q: i64) -> Option<(Num, i64)> {
    // n^(p/q) con 0 < p/q < 1.
    if n <= 1 || n > 1_000_000_000_000 {
        return None;
    }
    let mut out = Num::ONE;
    let mut rest = 1i64;
    let mut m = n;
    let mut d = 2;
    while d * d <= m && d < 100_000 {
        let mut k = 0;
        while m % d == 0 {
            m /= d;
            k += 1;
        }
        // d^(k p / q): parte entera fuera, resto dentro.
        let t = k * p;
        out = out.mul(Num::int(d).powi(t / q));
        let inside = t % q;
        if inside > 0 {
            if inside % p != 0 {
                return None;
            }
            rest = rest.checked_mul(d.checked_pow((inside / p) as u32)?)?;
        }
        d += 1;
    }
    if m > 1 {
        rest = rest.checked_mul(m)?;
    }
    Some((out, rest))
}

pub fn pow(b: Expr, x: Expr) -> Expr {
    if x.is_zero() {
        return Expr::int(1);
    }
    if x.is_one() {
        return b;
    }
    if b.is_one() && !matches!(x, Expr::Const(Const::Inf)) {
        return Expr::int(1);
    }
    let raw = |b: Expr, x: Expr| Expr::Pow(Box::new(b), Box::new(x));
    let rat = match x.as_num() {
        Some(Num::Rat(p, q)) => Some((p, q)),
        _ => None,
    };
    if let (Expr::Num(n), Some(e)) = (&b, x.as_num()) {
        if n.is_zero() {
            return if e.is_neg() { raw(b, x) } else { Expr::int(0) };
        }
        match (n, e) {
            (_, Num::Rat(p, 1)) => {
                let r = n.powi(p);
                if r.is_exact() || !n.is_exact() {
                    return Expr::Num(r);
                }
                return raw(b, x);
            }
            (Num::Rat(a, d), Num::Rat(p, q)) if *a > 0 || q % 2 == 1 => {
                // a^(p/q) = a^k · a^(r/q), con 0 ≤ r < q.
                let k = p.div_euclid(q);
                let r = p.rem_euclid(q);
                let sign = if *a < 0 && r % 2 == 1 { -1 } else { 1 };
                let whole = n.powi(k);
                let up = radical(a.abs(), r, q);
                let up = if a.abs() == 1 {
                    Some((Num::ONE, 1))
                } else {
                    up
                };
                // Denominador racionalizado: d^(-r/q) = d^((q-r)/q) / d.
                let down = if *d == 1 {
                    Some((Num::ONE, 1))
                } else {
                    radical(*d, q - r, q).map(|(o, s)| (o.mul(Num::Rat(1, *d)), s))
                };
                if let (Some((o1, s1)), Some((o2, s2))) = (up, down) {
                    let c = whole.mul(o1).mul(o2).mul(Num::int(sign));
                    let mut v = Vec::new();
                    if s1 != 1 {
                        v.push(raw(Expr::int(s1), Expr::rat(r, q)));
                    }
                    if s2 != 1 {
                        let e2 = Expr::rat(q - r, q);
                        if v.len() == 1 && r * 2 == q {
                            if let Some(m) = s1.checked_mul(s2) {
                                v = vec![raw(Expr::int(m), Expr::rat(r, q))];
                            } else {
                                v.push(raw(Expr::int(s2), e2));
                            }
                        } else {
                            v.push(raw(Expr::int(s2), e2));
                        }
                    }
                    if c.is_exact() {
                        if v.is_empty() {
                            return Expr::Num(c);
                        }
                        if !c.is_one() {
                            v.insert(0, Expr::Num(c));
                        }
                        return raw_mul(v);
                    }
                }
                return raw(b, x);
            }
            (Num::Real(a), e) if *a > 0.0 => return Expr::Num(Num::Real(a.powf(e.to_f64()))),
            (Num::Rat(..), Num::Real(e)) if !n.is_neg() => {
                return Expr::Num(Num::Real(n.to_f64().powf(e)))
            }
            _ => return raw(b, x),
        }
    }
    match b {
        Expr::Pow(bb, inner) => {
            let ir = match inner.as_num() {
                Some(Num::Rat(p, q)) => Some((p, q)),
                _ => None,
            };
            if let (Some((p, q)), Some((r, s))) = (ir, rat) {
                let e = Num::ratio(p as i128 * r as i128, q as i128 * s as i128);
                if s == 1 || p % 2 != 0 || is_nonneg(&bb) {
                    return pow(*bb, Expr::Num(e));
                }
                // (b^par)^(r/s) = |b|^(par·r/s)
                return pow(func(Func::Abs, *bb), Expr::Num(e));
            }
            if rat.is_some_and(|(_, q)| q == 1) || is_pos(&bb) {
                return pow(*bb, mul(vec![*inner, x]));
            }
            raw(Expr::Pow(bb, inner), x)
        }
        Expr::Mul(v) => match rat {
            Some((_, 1)) => mul(v.into_iter().map(|f| pow(f, x.clone())).collect()),
            Some(_) if v.iter().all(is_nonneg) => {
                mul(v.into_iter().map(|f| pow(f, x.clone())).collect())
            }
            Some(_) => {
                let (out, inside): (Vec<Expr>, Vec<Expr>) = v.into_iter().partition(is_pos);
                // Un coeficiente negativo deja fuera su valor absoluto.
                let mut out = out;
                let inside: Vec<Expr> = inside
                    .into_iter()
                    .map(|f| match f {
                        Expr::Num(n) if n.is_neg() && n != Num::int(-1) => {
                            out.push(Expr::Num(n.neg()));
                            Expr::int(-1)
                        }
                        f => f,
                    })
                    .collect();
                if out.is_empty() {
                    return raw(raw_mul(inside), x);
                }
                let inner = pow(raw_mul(inside), x.clone());
                let mut w: Vec<Expr> = out.into_iter().map(|f| pow(f, x.clone())).collect();
                w.push(inner);
                mul(w)
            }
            None => raw(Expr::Mul(v), x),
        },
        Expr::Const(Const::E) => {
            // e^(c ln u) = u^c
            let (c, r) = split_coef(x.clone());
            if let Expr::Fn(Func::Ln, a) = r {
                return pow(a[0].clone(), Expr::Num(c));
            }
            raw(b, x)
        }
        Expr::Fn(Func::Abs, a) if rat.is_some_and(|(p, _)| p % 2 == 0) => pow(a[0].clone(), x),
        b => raw(b, x),
    }
}

/// Múltiplo racional de π contenido en `e`.
fn pi_multiple(e: &Expr) -> Option<Num> {
    match e {
        Expr::Num(n) if n.is_zero() => Some(Num::ZERO),
        Expr::Const(Const::Pi) => Some(Num::ONE),
        Expr::Const(Const::Tau) => Some(Num::int(2)),
        Expr::Mul(v) => match &v[..] {
            [Expr::Num(n), c] if n.is_exact() => pi_multiple(c).map(|m| m.mul(*n)),
            _ => None,
        },
        _ => None,
    }
}

/// Seno exacto de `m·π` con denominador 1, 2, 3, 4 o 6.
fn sin_exact(m: Num) -> Option<Expr> {
    let Num::Rat(p, q) = m else { return None };
    if !matches!(q, 1 | 2 | 3 | 4 | 6) {
        return None;
    }
    // Doceavos de vuelta: k·π/12 con k en [0, 24).
    let k = (p * (12 / q)).rem_euclid(24);
    let (k, sign) = if k >= 12 { (k - 12, -1) } else { (k, 1) };
    let k = if k > 6 { 12 - k } else { k };
    let half = Expr::rat(1, 2);
    let root = |n| mul(vec![half.clone(), pow(Expr::int(n), Expr::rat(1, 2))]);
    let v = match k {
        0 => Expr::int(0),
        2 => half.clone(),
        3 => root(2),
        4 => root(3),
        6 => Expr::int(1),
        _ => return None,
    };
    Some(mul(vec![Expr::int(sign), v]))
}

/// Extrae un signo menos común: `f(-u)`.
fn negated(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Num(n) if n.is_neg() => Some(Expr::Num(n.neg())),
        Expr::Mul(v) => match v.first() {
            Some(Expr::Num(n)) if n.is_neg() => Some(mul(vec![Expr::int(-1), e.clone()])),
            _ => None,
        },
        Expr::Add(v) if v.iter().all(|t| negated(t).is_some()) => {
            Some(mul(vec![Expr::int(-1), e.clone()]))
        }
        _ => None,
    }
}

pub fn func(f: Func, x: Expr) -> Expr {
    func_n(f, vec![x])
}

pub fn func_n(f: Func, mut v: Vec<Expr>) -> Expr {
    use Func::*;
    let raw = |f, v| Expr::Fn(f, v);
    let neg = |e| mul(vec![Expr::int(-1), e]);
    match f {
        Exp => return pow(Expr::Const(Const::E), v.remove(0)),
        Sqrt => return pow(v.remove(0), Expr::rat(1, 2)),
        Cbrt => return pow(v.remove(0), Expr::rat(1, 3)),
        NthRoot => {
            if let Some(n) = v[0].as_int().filter(|n| *n != 0) {
                return pow(v.remove(1), Expr::rat(1, n));
            }
            return raw(f, v);
        }
        Clamp => {
            if let (Some(a), Some(b), Some(c)) = (v[0].as_num(), v[1].as_num(), v[2].as_num()) {
                if a.is_exact() && b.is_exact() && c.is_exact() {
                    let m = if a.cmp_value(b).is_lt() { b } else { a };
                    return Expr::Num(if m.cmp_value(c).is_gt() { c } else { m });
                }
            }
            return raw(f, v);
        }
        Min | Max => {
            if v.len() == 1 {
                return v.remove(0);
            }
            let mut best: Option<Num> = None;
            let mut rest: Vec<Expr> = Vec::new();
            for e in v {
                match e.as_num() {
                    Some(n) => {
                        best = Some(match best {
                            Some(b) if (f == Min) == b.cmp_value(n).is_lt() => b,
                            _ => n,
                        })
                    }
                    None if rest.contains(&e) => {}
                    None => rest.push(e),
                }
            }
            if let Some(b) = best {
                if rest.is_empty() {
                    return Expr::Num(b);
                }
                rest.push(Expr::Num(b));
            }
            return if rest.len() == 1 {
                rest.remove(0)
            } else {
                raw(f, rest)
            };
        }
        _ => {}
    }
    if v.len() != 1 {
        if let (Mod, Some(Num::Rat(a, b)), Some(Num::Rat(c, d))) = (f, v[0].as_num(), v[1].as_num())
        {
            if c != 0 {
                let (n, m) = (a as i128 * d as i128, c as i128 * b as i128);
                // `mod` toma el signo del divisor.
                let r = if m > 0 {
                    n.rem_euclid(m)
                } else {
                    -(-n).rem_euclid(-m)
                };
                return Expr::Num(Num::ratio(r, b as i128 * d as i128));
            }
        }
        return raw(f, v);
    }
    let x = v.remove(0);
    if let Some(n) = x.as_num() {
        if n.is_zero() {
            match f {
                Sin | Tan | Asin | Atan | Sinh | Tanh | Asinh | Atanh | Abs | Sign | Floor
                | Ceil | Round | Erf => return Expr::int(0),
                Cos | Cosh | Factorial => return Expr::int(1),
                Acos => return mul(vec![Expr::rat(1, 2), Expr::Const(Const::Pi)]),
                _ => {}
            }
        }
        if n.is_one() {
            match f {
                Ln | Log | Log2 | Acos | Acosh => return Expr::int(0),
                Asin => return mul(vec![Expr::rat(1, 2), Expr::Const(Const::Pi)]),
                Atan => return mul(vec![Expr::rat(1, 4), Expr::Const(Const::Pi)]),
                Gamma | Factorial => return Expr::int(1),
                _ => {}
            }
        }
        if let Num::Rat(p, q) = n {
            match f {
                Floor => return Expr::int(p.div_euclid(q)),
                Ceil => return Expr::int(-(-p).div_euclid(q)),
                Factorial if q == 1 && (0..=20).contains(&p) => {
                    return Expr::int((1..=p).product());
                }
                Gamma if q == 1 && (1..=21).contains(&p) => return Expr::int((1..p).product()),
                Log | Log2 if p > 0 => {
                    let b = if f == Log { 10 } else { 2 };
                    for k in -40i64..=62 {
                        if Num::int(b).powi(k) == n {
                            return Expr::int(k);
                        }
                    }
                }
                Asin | Acos if q == 2 && p == 1 => {
                    let d = if f == Asin { 6 } else { 3 };
                    return mul(vec![Expr::rat(1, d), Expr::Const(Const::Pi)]);
                }
                _ => {}
            }
        }
        match f {
            Abs => return Expr::Num(if n.is_neg() { n.neg() } else { n }),
            Sign => return Expr::int(if n.is_neg() { -1 } else { 1 }),
            _ => {}
        }
        if let Num::Real(r) = n {
            // Un argumento ya aproximado no gana nada quedándose sin evaluar.
            let y = crate::scalar::apply1(f, r);
            if y.is_finite() {
                return Expr::Num(Num::Real(y));
            }
        }
    }
    if let Some(e) = angle_exact(f, &x) {
        return e;
    }
    if let Some(m) = pi_multiple(&x) {
        let half = Num::Rat(1, 2);
        match f {
            Sin => {
                if let Some(e) = sin_exact(m) {
                    return e;
                }
            }
            Cos => {
                if let Some(e) = sin_exact(m.add(half)) {
                    return e;
                }
            }
            Tan => {
                if let (Some(s), Some(c)) = (sin_exact(m), sin_exact(m.add(half))) {
                    if !c.is_zero() {
                        return mul(vec![s, pow(c, Expr::int(-1))]);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(u) = negated(&x) {
        match f {
            Sin | Tan | Asin | Atan | Sinh | Tanh | Asinh | Atanh | Erf | Sign => {
                return neg(func(f, u))
            }
            Cos | Cosh | Abs => return func(f, u),
            _ => {}
        }
    }
    match (f, x) {
        (Ln, Expr::Const(Const::E)) => Expr::int(1),
        (Ln, Expr::Pow(b, e)) if *b == Expr::Const(Const::E) => *e,
        (Abs, x) if is_nonneg(&x) => x,
        (Abs, Expr::Mul(v)) => {
            let (out, inside): (Vec<Expr>, Vec<Expr>) = v
                .into_iter()
                .partition(|e| is_nonneg(e) || e.as_num().is_some());
            let mut w: Vec<Expr> = out.into_iter().map(|e| func(Abs, e)).collect();
            match inside.len() {
                0 => {}
                _ => w.push(raw(Abs, vec![raw_mul(inside)])),
            }
            mul(w)
        }
        (Abs, Expr::Pow(b, e)) if e.as_int().is_some() => pow(func(Abs, *b), *e),
        (Floor | Ceil | Round, x @ Expr::Fn(Floor | Ceil | Round | Sign, _)) => x,
        (Sin, Expr::Fn(Asin, mut a))
        | (Cos, Expr::Fn(Acos, mut a))
        | (Tan, Expr::Fn(Atan, mut a)) => a.remove(0),
        (f, x) => raw(f, vec![x]),
    }
}

/// Arco cuyo seno, coseno o tangente es exactamente `x`: `acos(√2/2) = π/4`.
fn angle_exact(f: Func, x: &Expr) -> Option<Expr> {
    let direct = match f {
        Func::Asin => Func::Sin,
        Func::Acos => Func::Cos,
        Func::Atan => Func::Tan,
        _ => return None,
    };
    // Los valores notables son números con una raíz como mucho.
    if x.size() > 12 || matches!(x, Expr::Num(Num::Real(_))) {
        return None;
    }
    let y = crate::scalar::apply1(f, crate::program::eval_const(x, &|_| None).ok()?);
    let k = (y / std::f64::consts::PI * 12.0).round();
    if !y.is_finite() || (y - k * std::f64::consts::PI / 12.0).abs() > 1e-12 {
        return None;
    }
    let arc = mul(vec![
        Expr::Num(Num::ratio(k as i128, 12)),
        Expr::Const(Const::Pi),
    ]);
    let back = func(direct, arc.clone());
    let same = back == *x || add(vec![back, x.clone().neg()]).is_zero();
    same.then_some(arc)
}

/// Forma canónica, de las hojas a la raíz.
pub fn canonical(e: &Expr) -> Expr {
    match e {
        Expr::Num(_) | Expr::Const(_) | Expr::Var(_) => e.clone(),
        Expr::Add(v) => add(v.iter().map(canonical).collect()),
        Expr::Mul(v) => mul(v.iter().map(canonical).collect()),
        Expr::Pow(b, x) => pow(canonical(b), canonical(x)),
        Expr::Fn(f, v) => func_n(*f, v.iter().map(canonical).collect()),
        Expr::Piecewise(br, other) => {
            let mut out: Vec<Branch> = Vec::new();
            for b in br {
                let conds: Vec<Cond> = b
                    .conds
                    .iter()
                    .map(|c| Cond {
                        lhs: canonical(&c.lhs),
                        op: c.op,
                        rhs: canonical(&c.rhs),
                    })
                    .collect();
                let known: Vec<Option<bool>> = conds.iter().map(decide).collect();
                if known.contains(&Some(false)) {
                    continue;
                }
                if known.iter().all(|k| *k == Some(true)) {
                    let value = canonical(&b.value);
                    if out.is_empty() {
                        return value;
                    }
                    return Expr::Piecewise(out, Some(Box::new(value)));
                }
                out.push(Branch {
                    conds,
                    value: canonical(&b.value),
                });
            }
            let other = other.as_ref().map(|o| Box::new(canonical(o)));
            match other {
                Some(o) if out.is_empty() => *o,
                Some(o)
                    if out
                        .iter()
                        .all(|b| b.value == *o && !conds_restrict(&b.conds)) =>
                {
                    *o
                }
                other => Expr::Piecewise(out, other),
            }
        }
        _ => e.map(&mut canonical),
    }
}

/// Alguna condición puede quedar indefinida.
fn conds_restrict(c: &[Cond]) -> bool {
    c.iter()
        .any(|c| !domain(&c.lhs).is_empty() || !domain(&c.rhs).is_empty())
}

/// Valor de una condición que no depende de las variables.
fn decide(c: &Cond) -> Option<bool> {
    let d = canonical(&c.lhs.clone().sub(c.rhs.clone()));
    let i = const_interval(&d)?;
    if !i.cont {
        return None;
    }
    i.compare(c.op, Interval::point(0.0))
}

// --- Dominio natural --------------------------------------------------------

/// Condiciones para que la expresión esté definida.
pub fn domain(e: &Expr) -> Vec<Cond> {
    let mut out = Vec::new();
    collect_domain(e, &mut out);
    out
}

fn push_cond(out: &mut Vec<Cond>, lhs: Expr, op: CmpOp, rhs: Expr) {
    let c = tidy(Cond { lhs, op, rhs });
    let Some(c) = c else { return };
    let implied = |a: &Cond, b: &Cond| {
        a.lhs == b.lhs
            && a.rhs == b.rhs
            && (a.op == b.op
                || matches!(
                    (a.op, b.op),
                    (CmpOp::Gt, CmpOp::Ge | CmpOp::Ne) | (CmpOp::Lt, CmpOp::Le | CmpOp::Ne)
                ))
    };
    if out.iter().any(|a| implied(a, &c)) {
        return;
    }
    out.retain(|b| !implied(&c, b));
    // x ≥ 0 y x ≠ 0 equivalen a x > 0.
    if let Some(i) = out.iter().position(|b| {
        b.lhs == c.lhs
            && b.rhs == c.rhs
            && matches!(
                (b.op, c.op),
                (CmpOp::Ge | CmpOp::Le, CmpOp::Ne) | (CmpOp::Ne, CmpOp::Ge | CmpOp::Le)
            )
    }) {
        let op = if matches!((out[i].op, c.op), (CmpOp::Ge, _) | (_, CmpOp::Ge)) {
            CmpOp::Gt
        } else {
            CmpOp::Lt
        };
        out[i].op = op;
        return;
    }
    out.push(c);
}

/// Escribe la condición con la variable despejada si es lineal; `None` si
/// siempre se cumple.
fn tidy(c: Cond) -> Option<Cond> {
    let d = canonical(&c.lhs.clone().sub(c.rhs.clone()));
    if decide(&Cond {
        lhs: d.clone(),
        op: c.op,
        rhs: Expr::int(0),
    }) == Some(true)
    {
        return None;
    }
    // d = k·u + b, con u no numérico.
    let (rest, b) = match &d {
        Expr::Add(v) => match v.last().and_then(Expr::as_num) {
            Some(n) => (add(v[..v.len() - 1].to_vec()), n),
            None => (d.clone(), Num::ZERO),
        },
        d => (d.clone(), Num::ZERO),
    };
    let (k, u) = split_coef(rest);
    if k.is_zero() || u.is_one() {
        return Some(Cond {
            lhs: d,
            op: c.op,
            rhs: Expr::int(0),
        });
    }
    let op = if k.is_neg() { c.op.flip() } else { c.op };
    let mut rhs = b.neg().mul(k.recip());
    let mut u = u;
    // u^n ≠ 0 equivale a u ≠ 0; un producto no nulo se deja tal cual.
    if op == CmpOp::Ne && rhs.is_zero() {
        while let Expr::Pow(base, e) = &u {
            if !e.as_num().is_some_and(|n| !n.is_neg()) {
                break;
            }
            u = (**base).clone();
        }
        if !matches!(u, Expr::Var(_)) {
            if let Expr::Add(_) = u {
                return tidy_again(u);
            }
        }
        if let Expr::Fn(Func::Abs, a) = u {
            return tidy(Cond {
                lhs: a[0].clone(),
                op,
                rhs: Expr::int(0),
            });
        }
    }
    if !rhs.is_exact() {
        rhs = Num::from_f64(rhs.to_f64());
    }
    Some(Cond {
        lhs: u,
        op,
        rhs: Expr::Num(rhs),
    })
}

fn tidy_again(u: Expr) -> Option<Cond> {
    let linear = matches!(&u, Expr::Add(v) if v.last().and_then(Expr::as_num).is_some());
    if linear {
        tidy(Cond {
            lhs: u,
            op: CmpOp::Ne,
            rhs: Expr::int(0),
        })
    } else {
        Some(Cond {
            lhs: u,
            op: CmpOp::Ne,
            rhs: Expr::int(0),
        })
    }
}

fn collect_domain(e: &Expr, out: &mut Vec<Cond>) {
    let zero = || Expr::int(0);
    match e {
        Expr::Piecewise(br, other) => {
            // Dentro de una rama el dominio depende de su condición: solo se
            // conserva el de una restricción simple.
            if br.len() == 1 && other.is_none() {
                for c in &br[0].conds {
                    push_cond(out, c.lhs.clone(), c.op, c.rhs.clone());
                }
                collect_domain(&br[0].value, out);
            }
            return;
        }
        Expr::Pow(b, x) => match canonical(x).as_num() {
            Some(Num::Rat(p, q)) => {
                if q % 2 == 0 {
                    let op = if p < 0 { CmpOp::Gt } else { CmpOp::Ge };
                    push_cond(out, (**b).clone(), op, zero());
                } else if p < 0 {
                    // Un producto es distinto de cero si lo es cada factor.
                    match &**b {
                        Expr::Mul(v) => {
                            for f in v {
                                push_cond(out, f.clone(), CmpOp::Ne, zero());
                            }
                        }
                        b => push_cond(out, b.clone(), CmpOp::Ne, zero()),
                    }
                }
            }
            _ if is_pos(b) => {}
            _ => push_cond(out, (**b).clone(), CmpOp::Gt, zero()),
        },
        Expr::Fn(f, v) => {
            let x = || v[0].clone();
            match f {
                Func::Ln | Func::Log | Func::Log2 => push_cond(out, x(), CmpOp::Gt, zero()),
                Func::Sqrt => push_cond(out, x(), CmpOp::Ge, zero()),
                Func::Asin | Func::Acos => {
                    push_cond(out, x(), CmpOp::Ge, Expr::int(-1));
                    push_cond(out, x(), CmpOp::Le, Expr::int(1));
                }
                Func::Acosh => push_cond(out, x(), CmpOp::Ge, Expr::int(1)),
                Func::Atanh => {
                    push_cond(out, x(), CmpOp::Gt, Expr::int(-1));
                    push_cond(out, x(), CmpOp::Lt, Expr::int(1));
                }
                Func::Tan => {
                    push_cond(out, Expr::func(Func::Cos, x()), CmpOp::Ne, zero());
                }
                Func::Mod => push_cond(out, v[1].clone(), CmpOp::Ne, zero()),
                Func::NthRoot => {
                    if let Some(n) = v[0].as_int() {
                        if n % 2 == 0 {
                            push_cond(out, v[1].clone(), CmpOp::Ge, zero());
                        }
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
    e.for_children(&mut |c| collect_domain(c, out));
}

// --- Polinomios -------------------------------------------------------------

/// Reparte productos sobre sumas y desarrolla potencias enteras pequeñas.
pub fn expand(e: &Expr) -> Expr {
    fn terms(e: Expr) -> Vec<Expr> {
        match e {
            Expr::Add(v) => v,
            e => vec![e],
        }
    }
    fn product(a: Vec<Expr>, b: &[Expr]) -> Option<Vec<Expr>> {
        if a.len() * b.len() > 256 {
            return None;
        }
        let v = a
            .iter()
            .flat_map(|x| b.iter().map(|y| mul(vec![x.clone(), y.clone()])))
            .collect();
        Some(terms(add(v)))
    }
    match e {
        Expr::Mul(v) => {
            let v: Vec<Expr> = v.iter().map(expand).collect();
            let mut acc = vec![Expr::int(1)];
            for f in &v {
                match product(acc, &terms(f.clone())) {
                    Some(t) => acc = t,
                    None => return mul(v),
                }
            }
            add(acc)
        }
        Expr::Pow(b, x) => {
            let b = expand(b);
            if let (Expr::Add(t), Some(n @ 2..=8)) = (&b, x.as_int()) {
                let mut acc = vec![Expr::int(1)];
                for _ in 0..n {
                    match product(acc, t) {
                        Some(r) => acc = r,
                        None => return pow(b, (**x).clone()),
                    }
                }
                return add(acc);
            }
            pow(b, expand(x))
        }
        Expr::Num(_) | Expr::Const(_) | Expr::Var(_) => e.clone(),
        Expr::Add(v) => add(v.iter().map(expand).collect()),
        Expr::Fn(f, v) => func_n(*f, v.iter().map(expand).collect()),
        _ => e.clone(),
    }
}

/// Numerador y denominador de un término.
fn fraction(e: &Expr) -> (Expr, Vec<(Expr, i64)>) {
    let factors: &[Expr] = match e {
        Expr::Mul(v) => v,
        e => std::slice::from_ref(e),
    };
    let mut num = Vec::new();
    let mut den = Vec::new();
    for f in factors {
        match f {
            Expr::Pow(b, x) if x.as_int().is_some_and(|n| n < 0) => {
                den.push(((**b).clone(), -x.as_int().unwrap_or(-1)));
            }
            f => num.push(f.clone()),
        }
    }
    (raw_mul(num), den)
}

/// Reúne una suma en una sola fracción y cancela factores polinómicos.
pub fn together(e: &Expr) -> Expr {
    let e = match e {
        Expr::Num(_) | Expr::Const(_) | Expr::Var(_) => return e.clone(),
        Expr::Piecewise(..) => return e.clone(),
        e => e.map(&mut together),
    };
    let e = canonical(&e);
    let terms: Vec<Expr> = match &e {
        Expr::Add(v) => v.clone(),
        e => vec![e.clone()],
    };
    let parts: Vec<_> = terms.iter().map(fraction).collect();
    let mut common: Vec<(Expr, i64)> = Vec::new();
    for (_, d) in &parts {
        for (b, n) in d {
            match common.iter_mut().find(|c| c.0 == *b) {
                Some(c) => c.1 = c.1.max(*n),
                None => common.push((b.clone(), *n)),
            }
        }
    }
    if common.is_empty() {
        return e;
    }
    let num = add(parts
        .iter()
        .map(|(n, d)| {
            let mut v = vec![n.clone()];
            for (b, k) in &common {
                let have = d.iter().find(|x| x.0 == *b).map_or(0, |x| x.1);
                v.push(pow(b.clone(), Expr::int(k - have)));
            }
            expand(&mul(v))
        })
        .collect());
    let mut num = num;
    let mut den: Vec<Expr> = Vec::new();
    for (b, mut k) in common {
        while k > 0 {
            match divide(&num, &b) {
                Some(q) => {
                    num = q;
                    k -= 1;
                }
                None => break,
            }
        }
        if k > 0 {
            den.push(pow(b, Expr::int(k)));
        }
    }
    // Máximo común divisor de lo que quede, si ambos son polinomios.
    if den.len() == 1 {
        if let Some((n, d)) = cancel(&num, &den[0]) {
            num = n;
            den = vec![d];
        }
    }
    let mut v = vec![num];
    v.extend(den.into_iter().map(|d| pow(d, Expr::int(-1))));
    mul(v)
}

/// Coeficientes racionales de un polinomio en una variable, de menor a mayor grado.
pub fn poly_coefs(e: &Expr, var: &str) -> Option<Vec<Num>> {
    let e = expand(e);
    let terms: Vec<Expr> = match e {
        Expr::Add(v) => v,
        e => vec![e],
    };
    let mut out: Vec<Num> = Vec::new();
    for t in terms {
        let (c, r) = split_coef(t);
        let deg = match &r {
            r if r.is_one() => 0,
            Expr::Var(v) if &**v == var => 1,
            Expr::Pow(b, x) if matches!(&**b, Expr::Var(v) if &**v == var) => {
                x.as_int().filter(|n| (0..=24).contains(n))?
            }
            _ => return None,
        } as usize;
        if !c.is_exact() {
            return None;
        }
        if out.len() <= deg {
            out.resize(deg + 1, Num::ZERO);
        }
        out[deg] = out[deg].add(c);
    }
    while out.last().is_some_and(|c| c.is_zero()) {
        out.pop();
    }
    Some(out)
}

pub fn from_coefs(c: &[Num], var: &str) -> Expr {
    add(c
        .iter()
        .enumerate()
        .rev()
        .map(|(i, c)| {
            mul(vec![
                Expr::Num(*c),
                pow(Expr::var(var), Expr::int(i as i64)),
            ])
        })
        .collect())
}

pub(crate) fn poly_div(a: &[Num], b: &[Num]) -> Option<(Vec<Num>, Vec<Num>)> {
    let lead = b.last()?.recip();
    let mut r = a.to_vec();
    if a.len() < b.len() {
        return Some((Vec::new(), r));
    }
    let mut q = vec![Num::ZERO; a.len() - b.len() + 1];
    for i in (0..q.len()).rev() {
        let c = r[i + b.len() - 1].mul(lead);
        if !c.is_exact() {
            return None;
        }
        q[i] = c;
        for (j, y) in b.iter().enumerate() {
            r[i + j] = r[i + j].add(c.mul(*y).neg());
            if !r[i + j].is_exact() {
                return None;
            }
        }
    }
    while r.last().is_some_and(|c| c.is_zero()) {
        r.pop();
    }
    Some((q, r))
}

fn only_var(a: &Expr, b: &Expr) -> Option<String> {
    let mut v = a.vars();
    v.extend(b.vars());
    match v.len() {
        1 => v.first().map(|s| s.to_string()),
        _ => None,
    }
}

/// Cociente exacto de polinomios en una variable.
fn divide(a: &Expr, b: &Expr) -> Option<Expr> {
    if a == b {
        return Some(Expr::int(1));
    }
    let v = only_var(a, b)?;
    let (p, q) = (poly_coefs(a, &v)?, poly_coefs(b, &v)?);
    if q.len() < 2 || p.len() < q.len() {
        return None;
    }
    let (d, r) = poly_div(&p, &q)?;
    r.is_empty().then(|| from_coefs(&d, &v))
}

fn cancel(a: &Expr, b: &Expr) -> Option<(Expr, Expr)> {
    let v = only_var(a, b)?;
    let (p, q) = (poly_coefs(a, &v)?, poly_coefs(b, &v)?);
    if p.len() < 2 || q.len() < 2 {
        return None;
    }
    let (mut x, mut y) = (p.clone(), q.clone());
    while !y.is_empty() {
        let (_, r) = poly_div(&x, &y)?;
        x = y;
        y = r;
    }
    if x.len() < 2 {
        return None;
    }
    // Normalizado a coeficiente principal 1.
    let lead = x.last()?.recip();
    for c in &mut x {
        *c = c.mul(lead);
    }
    let (n, _) = poly_div(&p, &x)?;
    let (d, _) = poly_div(&q, &x)?;
    Some((from_coefs(&n, &v), from_coefs(&d, &v)))
}

// --- Presentación -----------------------------------------------------------

/// Grado total aproximado, para ordenar los términos de una suma.
fn degree(e: &Expr) -> f64 {
    match e {
        Expr::Var(v) if var_key(v).0 => 1.0,
        Expr::Mul(v) => v.iter().map(degree).sum(),
        Expr::Pow(b, x) => degree(b) * x.as_num().map_or(1.0, Num::to_f64),
        _ => 0.0,
    }
}

/// Ordena las sumas de mayor a menor grado.
pub fn display_order(e: &Expr) -> Expr {
    let e = e.map(&mut display_order);
    match e {
        Expr::Add(mut v) => {
            v.sort_by(|a, b| {
                let n = |e: &Expr| e.as_num().is_some();
                n(a).cmp(&n(b)).then(degree(b).total_cmp(&degree(a)))
            });
            // Un primer término negativo queda mejor después de uno positivo.
            let neg = |e: &Expr| match e {
                Expr::Num(n) => n.is_neg(),
                Expr::Mul(v) => v[0].as_num().is_some_and(Num::is_neg),
                _ => false,
            };
            if v.len() == 2 && neg(&v[0]) && !neg(&v[1]) {
                v.swap(0, 1);
            }
            Expr::Add(v)
        }
        e => e,
    }
}

/// Simplifica conservando valor y dominio.
pub fn simplify(e: &Expr) -> Simplified {
    let base = canonical(e);
    let mut best = base.clone();
    if base.size() < 400 {
        let cost = |e: &Expr| to_text(e, false).chars().count();
        let mut best_cost = cost(&base);
        for c in [expand(&base), together(&base)] {
            let n = cost(&c);
            if n < best_cost {
                best = c;
                best_cost = n;
            }
        }
    }
    let have = domain(&best);
    let mut conds = have.clone();
    for c in domain(e) {
        push_cond(&mut conds, c.lhs, c.op, c.rhs);
    }
    conds.retain(|c| !have.contains(c));
    Simplified {
        expr: display_order(&best),
        conds,
    }
}

/// Simplificación sin condiciones, para resultados intermedios.
pub fn tidy_expr(e: &Expr) -> Expr {
    simplify(e).expr
}
