//! Polinomios de una variable con coeficientes racionales: raíces, factores
//! irreducibles y fracciones simples.

use crate::{
    expr::{Expr, Func},
    num::Num,
    simplify::{add, canonical, func, mul, poly_div, pow, tidy_expr},
};

/// Coeficientes de menor a mayor grado, sin ceros al final.
pub type Coefs = Vec<Num>;
pub type C64 = (f64, f64);

/// Grado que se intenta factorizar.
const MAX_DEGREE: usize = 24;

fn trim(mut c: Coefs) -> Option<Coefs> {
    while c.last().is_some_and(|x| x.is_zero()) {
        c.pop();
    }
    c.iter().all(|x| x.is_exact()).then_some(c)
}

pub fn plus(a: &[Num], b: &[Num], k: Num) -> Option<Coefs> {
    let at = |v: &[Num], i: usize| v.get(i).copied().unwrap_or(Num::ZERO);
    trim(
        (0..a.len().max(b.len()))
            .map(|i| at(a, i).add(at(b, i).mul(k)))
            .collect(),
    )
}

pub fn times(a: &[Num], b: &[Num]) -> Option<Coefs> {
    if a.is_empty() || b.is_empty() {
        return Some(Vec::new());
    }
    let mut out = vec![Num::ZERO; a.len() + b.len() - 1];
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            out[i + j] = out[i + j].add(x.mul(*y));
        }
    }
    trim(out)
}

pub fn power(a: &[Num], n: u32) -> Option<Coefs> {
    let mut out = vec![Num::ONE];
    for _ in 0..n {
        out = times(&out, a)?;
        if out.len() > 4 * MAX_DEGREE {
            return None;
        }
    }
    Some(out)
}

pub fn divide(a: &[Num], b: &[Num]) -> Option<(Coefs, Coefs)> {
    let (q, r) = poly_div(a, b)?;
    Some((trim(q)?, trim(r)?))
}

fn monic(p: &[Num]) -> Option<Coefs> {
    let k = p.last()?.recip();
    trim(p.iter().map(|c| c.mul(k)).collect())
}

/// Sin factores comunes módulo un primo grande: entonces tampoco los hay sobre
/// los racionales, y se evita que los coeficientes desborden.
fn coprime(a: &[Num], b: &[Num]) -> bool {
    const P: i128 = 2_147_483_647;
    let red = |v: &[Num]| -> Option<Vec<i128>> {
        let v: Vec<i128> = primitive(v)?.1.iter().map(|x| x.rem_euclid(P)).collect();
        (*v.last()? != 0).then_some(v)
    };
    let (Some(mut a), Some(mut b)) = (red(a), red(b)) else {
        return false;
    };
    let inv = |x: i128| {
        let (mut r, mut b, mut e) = (1, x, P - 2);
        while e > 0 {
            if e % 2 == 1 {
                r = r * b % P;
            }
            b = b * b % P;
            e /= 2;
        }
        r
    };
    while !b.is_empty() {
        let k = b.last().map_or(0, |x| inv(*x));
        while a.len() >= b.len() {
            let q = a.last().map_or(0, |x| x * k % P);
            let from = a.len() - b.len();
            for (i, y) in b.iter().enumerate() {
                a[from + i] = (a[from + i] - q * y).rem_euclid(P);
            }
            while a.last() == Some(&0) {
                a.pop();
            }
        }
        std::mem::swap(&mut a, &mut b);
    }
    a.len() == 1
}

pub fn gcd(a: &[Num], b: &[Num]) -> Option<Coefs> {
    if !a.is_empty() && !b.is_empty() && coprime(a, b) {
        return Some(vec![Num::ONE]);
    }
    let (mut x, mut y) = (a.to_vec(), b.to_vec());
    while !y.is_empty() {
        let r = divide(&x, &y)?.1;
        x = y;
        // Mónico en cada paso: los coeficientes crecen mucho menos.
        y = if r.is_empty() { r } else { monic(&r)? };
    }
    monic(&x)
}

pub fn derivative(p: &[Num]) -> Coefs {
    p.iter()
        .enumerate()
        .skip(1)
        .map(|(i, c)| c.mul(Num::int(i as i64)))
        .collect()
}

pub fn eval(p: &[Num], x: Num) -> Num {
    p.iter().rev().fold(Num::ZERO, |acc, c| acc.mul(x).add(*c))
}

pub fn to_expr(p: &[Num], x: &Expr) -> Expr {
    add(p
        .iter()
        .enumerate()
        .rev()
        .map(|(i, c)| mul(vec![Expr::Num(*c), pow(x.clone(), Expr::int(i as i64))]))
        .collect())
}

/// Cociente de polinomios en `var` equivalente a `e`, sin factores comunes y con
/// denominador mónico.
pub fn ratio(e: &Expr, var: &str) -> Option<(Coefs, Coefs)> {
    let (n, d) = fraction(e, var)?;
    if d.is_empty() || n.len() > 4 * MAX_DEGREE || d.len() > 4 * MAX_DEGREE {
        return None;
    }
    if n.is_empty() {
        return Some((n, vec![Num::ONE]));
    }
    let g = gcd(&n, &d)?;
    let (n, d) = (divide(&n, &g)?.0, divide(&d, &g)?.0);
    let k = d.last()?.recip();
    let scale = |p: Coefs| trim(p.into_iter().map(|c| c.mul(k)).collect());
    Some((scale(n)?, scale(d)?))
}

fn fraction(e: &Expr, var: &str) -> Option<(Coefs, Coefs)> {
    let one = || vec![Num::ONE];
    match e {
        Expr::Num(n) if n.is_exact() => Some((trim(vec![*n])?, one())),
        Expr::Var(v) if &**v == var => Some((vec![Num::ZERO, Num::ONE], one())),
        Expr::Add(v) => {
            let mut acc = (Vec::new(), one());
            for t in v {
                let (n, d) = fraction(t, var)?;
                acc = if d == acc.1 {
                    (plus(&acc.0, &n, Num::ONE)?, d)
                } else {
                    let a = times(&acc.0, &d)?;
                    let b = times(&n, &acc.1)?;
                    (plus(&a, &b, Num::ONE)?, times(&acc.1, &d)?)
                };
                if acc.1.len() > 4 * MAX_DEGREE {
                    return None;
                }
            }
            Some(acc)
        }
        Expr::Mul(v) => {
            let mut acc = (one(), one());
            for t in v {
                let (n, d) = fraction(t, var)?;
                acc = (times(&acc.0, &n)?, times(&acc.1, &d)?);
            }
            Some(acc)
        }
        Expr::Pow(b, x) => {
            let k = x
                .as_int()
                .filter(|k| k.unsigned_abs() <= MAX_DEGREE as u64)?;
            let (n, d) = fraction(b, var)?;
            let m = k.unsigned_abs() as u32;
            let (n, d) = (power(&n, m)?, power(&d, m)?);
            Some(if k < 0 { (d, n) } else { (n, d) })
        }
        _ => None,
    }
}

/// Todas las raíces complejas de un polinomio, por el método de Aberth.
pub fn complex_roots(p: &[f64]) -> Option<Vec<C64>> {
    let mut p: Vec<f64> = p.to_vec();
    while p.last().is_some_and(|c| *c == 0.0) {
        p.pop();
    }
    let zeros = p.iter().take_while(|c| **c == 0.0).count();
    p.drain(..zeros.min(p.len()));
    let mut out = vec![(0.0, 0.0); zeros];
    let n = p.len().checked_sub(1)?;
    if p.iter().any(|c| !c.is_finite()) {
        return None;
    }
    let lead = p[n];
    let p: Vec<f64> = p.iter().map(|c| c / lead).collect();
    let cmul = |a: C64, b: C64| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let cdiv = |a: C64, b: C64| {
        let m = b.0 * b.0 + b.1 * b.1;
        ((a.0 * b.0 + a.1 * b.1) / m, (a.1 * b.0 - a.0 * b.1) / m)
    };
    let value = |z: C64| {
        let (mut f, mut d) = ((0.0, 0.0), (0.0, 0.0));
        for c in p.iter().rev() {
            let t = cmul(d, z);
            d = (t.0 + f.0, t.1 + f.1);
            let t = cmul(f, z);
            f = (t.0 + c, t.1);
        }
        (f, d)
    };
    // Radio de Fujiwara: contiene todas las raíces.
    let bound = (1..=n)
        .map(|k| {
            let c = p[n - k].abs() * if k == n { 0.5 } else { 1.0 };
            2.0 * c.powf(1.0 / k as f64)
        })
        .fold(1e-300, f64::max);
    let mut z: Vec<C64> = (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / n as f64 + 0.4;
            let r = bound * (0.35 + 0.3 * k as f64 / n as f64);
            (r * a.cos(), r * a.sin())
        })
        .collect();
    for _ in 0..400 {
        let mut moved = 0.0f64;
        for i in 0..n {
            let (f, d) = value(z[i]);
            if f == (0.0, 0.0) {
                continue;
            }
            let mut s = (0.0, 0.0);
            for j in 0..n {
                if i != j {
                    let q = cdiv((1.0, 0.0), (z[i].0 - z[j].0, z[i].1 - z[j].1));
                    if q.0.is_finite() && q.1.is_finite() {
                        s = (s.0 + q.0, s.1 + q.1);
                    }
                }
            }
            // w = f / (d − f s)
            let t = cmul(f, s);
            let w = cdiv(f, (d.0 - t.0, d.1 - t.1));
            if w.0.is_finite() && w.1.is_finite() {
                z[i] = (z[i].0 - w.0, z[i].1 - w.1);
                moved = moved.max(w.0.hypot(w.1) / (1e-300 + z[i].0.hypot(z[i].1)));
            }
        }
        if moved < 4e-16 {
            break;
        }
    }
    for r in &mut z {
        // Lo que queda de una parte imaginaria nula es ruido de redondeo.
        let size = r.0.hypot(r.1);
        if r.1.abs() < 1e-13 * size {
            r.1 = 0.0;
        }
        if r.0.abs() < 1e-13 * size {
            r.0 = 0.0;
        }
    }
    out.extend(z);
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)));
    out.iter()
        .all(|r| r.0.is_finite() && r.1.is_finite())
        .then_some(out)
}

fn int_gcd(a: i128, b: i128) -> i128 {
    if b == 0 {
        a.abs()
    } else {
        int_gcd(b, a % b)
    }
}

/// Contenido racional y polinomio primitivo entero, con coeficiente principal
/// positivo.
fn primitive(p: &[Num]) -> Option<(Num, Vec<i128>)> {
    let mut lcm: i128 = 1;
    for c in p {
        let Num::Rat(_, d) = c else { return None };
        let d = i128::from(*d);
        lcm = (lcm / int_gcd(lcm, d)).checked_mul(d)?;
    }
    let mut v = Vec::new();
    for c in p {
        let Num::Rat(n, d) = c else { return None };
        v.push(i128::from(*n).checked_mul(lcm / i128::from(*d))?);
    }
    let mut g = v.iter().fold(0, |g, x| int_gcd(g, *x));
    if *v.last()? < 0 {
        g = -g;
    }
    for x in &mut v {
        *x /= g;
    }
    let c = Num::ratio(g, lcm);
    c.is_exact().then_some((c, v))
}

fn nums(p: &[i128]) -> Option<Coefs> {
    trim(p.iter().map(|x| Num::ratio(*x, 1)).collect())
}

/// Separa un polinomio primitivo sin raíces repetidas en irreducibles: prueba
/// grupos de raíces y comprueba cada factor con una división exacta.
fn split(p: Vec<i128>) -> Option<Vec<Vec<i128>>> {
    let n = p.len() - 1;
    if n <= 1 {
        return Some(vec![p]);
    }
    let f: Vec<f64> = p.iter().map(|x| *x as f64).collect();
    let roots = complex_roots(&f)?;
    let mut groups: Vec<C64> = Vec::new();
    for r in &roots {
        if r.1 >= 0.0 {
            groups.push(*r);
        }
    }
    let real = groups.iter().filter(|r| r.1 == 0.0).count();
    if real + 2 * (groups.len() - real) != n || groups.len() > 20 {
        return None;
    }
    let mut out = Vec::new();
    let mut rest = p;
    let mut size = 1;
    while 2 * size <= groups.len() {
        let mut pick: Vec<usize> = (0..size).collect();
        let mut hit = None;
        'all: loop {
            let lead = *rest.last()? as f64;
            // Primero el término independiente, que descarta casi todo.
            let c0 = pick.iter().fold(lead, |c, i| {
                let r = groups[*i];
                c * if r.1 == 0.0 {
                    -r.0
                } else {
                    r.0 * r.0 + r.1 * r.1
                }
            });
            if c0.abs() < 1e15 && (c0 - c0.round()).abs() < 1e-5 * (1.0 + c0.abs() * 1e-6) {
                let mut q = vec![lead];
                for i in &pick {
                    let r = groups[*i];
                    let g = if r.1 == 0.0 {
                        vec![-r.0, 1.0]
                    } else {
                        vec![r.0 * r.0 + r.1 * r.1, -2.0 * r.0, 1.0]
                    };
                    let mut m = vec![0.0; q.len() + g.len() - 1];
                    for (a, x) in q.iter().enumerate() {
                        for (b, y) in g.iter().enumerate() {
                            m[a + b] += x * y;
                        }
                    }
                    q = m;
                }
                if q.iter()
                    .all(|c| c.abs() < 1e15 && (c - c.round()).abs() < 1e-3)
                {
                    let q: Vec<i128> = q.iter().map(|c| c.round() as i128).collect();
                    let (_, q) = primitive(&nums(&q)?)?;
                    let (d, r) = divide(&nums(&rest)?, &nums(&q)?)?;
                    if r.is_empty() && q.len() > 1 {
                        hit = Some((q, primitive(&d)?.1));
                        break 'all;
                    }
                }
            }
            // Siguiente combinación de `size` grupos.
            let Some(i) = (0..size).rev().find(|i| pick[*i] < groups.len() - size + i) else {
                break;
            };
            pick[i] += 1;
            for j in i + 1..size {
                pick[j] = pick[j - 1] + 1;
            }
        }
        match hit {
            Some((q, d)) => {
                out.push(q);
                rest = d;
                for i in pick.iter().rev() {
                    groups.remove(*i);
                }
            }
            None => size += 1,
        }
    }
    if rest.len() > 1 {
        out.push(rest);
    }
    Some(out)
}

/// Factores irreducibles sobre los racionales con su multiplicidad. El producto
/// por la constante recupera exactamente `p`.
pub fn factor(p: &[Num]) -> Option<(Num, Vec<(Coefs, u32)>)> {
    if p.is_empty() || p.len() > MAX_DEGREE + 1 {
        return None;
    }
    if p.len() == 1 {
        return Some((p[0], Vec::new()));
    }
    let mut out: Vec<(Coefs, u32)> = Vec::new();
    // Yun: separa las raíces según su multiplicidad.
    let d = derivative(p);
    let a = gcd(p, &d)?;
    let mut b = divide(p, &a)?.0;
    let mut c = divide(&d, &a)?.0;
    let mut k = 1;
    while b.len() > 1 {
        let e = plus(&c, &derivative(&b), Num::int(-1))?;
        let g = if e.is_empty() {
            monic(&b)?
        } else {
            gcd(&b, &e)?
        };
        if g.len() > 1 {
            for f in split(primitive(&g)?.1)? {
                out.push((nums(&f)?, k));
            }
        }
        b = divide(&b, &g)?.0;
        c = divide(&e, &g)?.0;
        k += 1;
    }
    out.sort_by(|a, b| {
        // `x` va delante: `x (x + 1)`.
        let key = |f: &(Coefs, u32)| (f.0.len(), f.0.len() != 2 || f.0[0] != Num::ZERO, f.1);
        key(a).cmp(&key(b)).then_with(|| b.0[0].cmp_value(a.0[0]))
    });
    let lead = out.iter().fold(Num::ONE, |l, (f, n)| {
        l.mul(f.last().copied().unwrap_or(Num::ONE).powi(i64::from(*n)))
    });
    let k = p.last()?.mul(lead.recip());
    // El producto debe dar el polinomio de partida.
    let mut back = vec![k];
    for (f, n) in &out {
        back = times(&back, &power(f, *n)?)?;
    }
    (back == p).then_some((k, out))
}

/// Producto de factores irreducibles de una expresión racional en `var`.
pub fn factor_expr(e: &Expr, var: &str) -> Option<Expr> {
    let (n, d) = ratio(&canonical(e), var)?;
    let (kn, fnum) = factor(&n)?;
    let (kd, fden) = factor(&d)?;
    let x = Expr::var(var);
    let mut v = Vec::new();
    let k = kn.mul(kd.recip());
    if !k.is_one() || fnum.is_empty() {
        v.push(Expr::Num(k));
    }
    for (f, n) in fnum {
        v.push(pow(to_expr(&f, &x), Expr::int(i64::from(n))));
    }
    for (f, n) in fden {
        v.push(pow(to_expr(&f, &x), Expr::int(-i64::from(n))));
    }
    Some(if v.len() == 1 {
        v.remove(0)
    } else {
        Expr::Mul(v)
    })
}

/// Una fracción simple: `num / den^n`.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub num: Coefs,
    pub den: Coefs,
    pub n: u32,
}

/// Parte polinómica y fracciones simples de `n/d`.
pub fn partial(n: &[Num], d: &[Num]) -> Option<(Coefs, Vec<Part>)> {
    let (whole, rest) = divide(n, d)?;
    let (k, factors) = factor(d)?;
    if rest.is_empty() {
        return Some((whole, Vec::new()));
    }
    // Incógnitas: los coeficientes de cada numerador. Cada columna es lo que
    // aporta una de ellas al numerador común.
    let size = d.len() - 1;
    let mut cols: Vec<Coefs> = Vec::new();
    let mut slots: Vec<(usize, u32)> = Vec::new();
    for (i, (f, m)) in factors.iter().enumerate() {
        for j in 1..=*m {
            let base = divide(d, &power(f, j)?)?.0;
            for s in 0..f.len() - 1 {
                let mut c = vec![Num::ZERO; s];
                c.extend(&base);
                cols.push(c);
            }
            slots.push((i, j));
        }
    }
    let _ = k;
    let at = |v: &Coefs, i: usize| v.get(i).copied().unwrap_or(Num::ZERO);
    let m: Vec<Vec<Num>> = (0..size)
        .map(|r| {
            let mut row: Vec<Num> = cols.iter().map(|c| at(c, r)).collect();
            row.push(at(&rest, r));
            row
        })
        .collect();
    let x = solve(m)?;
    let mut out = Vec::new();
    let mut p = 0;
    for (i, j) in slots {
        let f = &factors[i].0;
        let num = trim(x[p..p + f.len() - 1].to_vec())?;
        p += f.len() - 1;
        if !num.is_empty() {
            out.push(Part {
                num,
                den: f.clone(),
                n: j,
            });
        }
    }
    Some((whole, out))
}

/// Solución única de un sistema ampliado cuadrado.
fn solve(mut m: Vec<Vec<Num>>) -> Option<Vec<Num>> {
    let n = m.len();
    for c in 0..n {
        let p = (c..n).find(|r| !m[*r][c].is_zero())?;
        m.swap(c, p);
        let k = m[c][c].recip();
        for x in &mut m[c] {
            *x = x.mul(k);
        }
        for r in 0..n {
            let k = m[r][c].neg();
            if r != c && !k.is_zero() {
                for j in c..=n {
                    m[r][j] = m[r][j].add(m[c][j].mul(k));
                    if !m[r][j].is_exact() {
                        return None;
                    }
                }
            }
        }
    }
    Some(m.into_iter().map(|r| r[n]).collect())
}

/// Suma de fracciones simples de una expresión racional en `var`.
pub fn apart(e: &Expr, var: &str) -> Option<Expr> {
    let (n, d) = ratio(&canonical(e), var)?;
    let (whole, parts) = partial(&n, &d)?;
    let x = Expr::var(var);
    let mut t = Vec::new();
    if !whole.is_empty() {
        match to_expr(&whole, &x) {
            Expr::Add(v) => t.extend(v),
            e => t.push(e),
        }
    }
    for p in parts {
        t.push(mul(vec![
            to_expr(&p.num, &x),
            pow(to_expr(&p.den, &x), Expr::int(-i64::from(p.n))),
        ]));
    }
    Some(match t.len() {
        0 => Expr::int(0),
        1 => t.remove(0),
        _ => Expr::Add(t),
    })
}

/// Raíces exactas de un polinomio: las de sus factores de grado 1 y 2 y las que
/// se reducen a ellos con `x = u^k`. Las que no tienen esa forma quedan fuera.
pub struct Exact {
    /// Raíz y multiplicidad. Las complejas usan la unidad `i`.
    pub roots: Vec<(Expr, u32)>,
    /// Se han obtenido todas.
    pub complete: bool,
}

pub fn exact_roots(p: &[Num]) -> Option<Exact> {
    let (_, factors) = factor(p)?;
    let mut roots = Vec::new();
    let mut complete = true;
    for (f, m) in factors {
        match radicals(&f) {
            Some(v) => roots.extend(v.into_iter().map(|r| (r, m))),
            None => complete = false,
        }
    }
    Some(Exact { roots, complete })
}

fn radicals(f: &[Num]) -> Option<Vec<Expr>> {
    match f.len() {
        2 => Some(vec![Expr::Num(f[0].neg().mul(f[1].recip()))]),
        3 => Some(quadratic(f[2], f[1], f[0])),
        n => {
            // Solo potencias múltiplos de k: `a u² + b u + c` con u = x^k.
            let k = (1..n)
                .filter(|i| !f[*i].is_zero())
                .fold(0, |g, i| int_gcd(g, i as i128)) as usize;
            if k < 2 || (n - 1) / k > 2 {
                return None;
            }
            let g: Vec<Num> = f.iter().step_by(k).copied().collect();
            let us = radicals(&g)?;
            let mut out = Vec::new();
            for u in us {
                // Raíces complejas solo de números reales y con k = 2, 3, 4 o 6.
                if u.has_var("i") || !matches!(k, 2 | 3 | 4 | 6) {
                    return None;
                }
                let neg = crate::program::const_interval(&u)?;
                let neg = neg.hi < 0.0;
                let size = if neg { tidy_expr(&u.clone().neg()) } else { u };
                let r = pow(size, Expr::rat(1, k as i64));
                for j in 0..k as i64 {
                    // Ángulo (2j + 1)π/k si es negativo; 2jπ/k si no.
                    let a = Expr::Mul(vec![
                        Expr::rat(2 * j + i64::from(neg), k as i64),
                        Expr::Const(crate::expr::Const::Pi),
                    ]);
                    let a = canonical(&a);
                    let (c, s) = (func(Func::Cos, a.clone()), func(Func::Sin, a));
                    out.push(complex(mul(vec![r.clone(), c]), mul(vec![r.clone(), s])));
                }
            }
            Some(out)
        }
    }
}

fn complex(re: Expr, im: Expr) -> Expr {
    let (re, im) = (tidy_expr(&re), tidy_expr(&im));
    if im.is_zero() {
        return re;
    }
    tidy_expr(&Expr::Add(vec![re, Expr::Mul(vec![im, Expr::var("i")])]))
}

/// Las dos raíces de `a x² + b x + c`, primero la menor o la de `+i`.
pub fn quadratic(a: Num, b: Num, c: Num) -> Vec<Expr> {
    let disc = b.mul(b).add(a.mul(c).mul(Num::int(-4)));
    let half = a.mul(Num::int(2)).recip();
    let mid = Expr::Num(b.neg().mul(half));
    if disc.is_zero() {
        return vec![mid.clone(), mid];
    }
    let size = if half.is_neg() { half.neg() } else { half };
    let mag = if disc.is_neg() { disc.neg() } else { disc };
    let root = Expr::Mul(vec![Expr::Num(size), pow(Expr::Num(mag), Expr::rat(1, 2))]);
    if disc.is_neg() {
        return vec![complex(mid.clone(), root.clone()), complex(mid, root.neg())];
    }
    vec![
        tidy_expr(&mid.clone().sub(root.clone())),
        tidy_expr(&Expr::Add(vec![mid, root])),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parser::parse_expr, print::to_text};

    fn e(s: &str) -> Expr {
        canonical(&parse_expr(s, &Default::default()).unwrap())
    }

    fn show(e: &Expr) -> String {
        to_text(e, false)
    }

    #[test]
    fn factors_over_the_rationals() {
        for (p, want) in [
            ("x^2 - 1", "(x + 1) (x - 1)"),
            ("x^4 - 1", "(x + 1) (x - 1) (x^2 + 1)"),
            ("x^4 + 4", "(x^2 + 2x + 2) (x^2 - 2x + 2)"),
            ("6x^2 + 5x - 6", "(2x + 3) (3x - 2)"),
            ("x^3 - 3x + 2", "(x + 2) (x - 1)^2"),
            ("x^2 + 1", "x^2 + 1"),
            ("2x^2 - 4", "2 (x^2 - 2)"),
            ("x^5 - x^4 - 2x^3 + 2x^2 + x - 1", "(x + 1)^2 (x - 1)^3"),
        ] {
            let f = factor_expr(&e(p), "x").unwrap();
            let same = |a: &Expr, b: &Expr| canonical(&a.clone().sub(b.clone())).is_zero();
            let g = crate::simplify::expand(&canonical(&f));
            assert!(same(&g, &e(p)), "{p}: {}", show(&g));
            let parts = |e: &Expr| match canonical(e) {
                Expr::Mul(v) => v.len(),
                _ => 1,
            };
            assert_eq!(parts(&f), parts(&e(want)), "{p}: {}", show(&f));
        }
        // Doce factores lineales y uno irreducible de grado cuatro.
        let mut p = vec![Num::ONE, Num::ONE, Num::ONE, Num::ONE, Num::ONE];
        for k in 1..=8 {
            p = times(&p, &[Num::int(-k), Num::ONE]).unwrap();
        }
        assert_eq!(factor(&p).unwrap().1.len(), 9);
    }

    #[test]
    fn partial_fractions() {
        for p in [
            "1/(x^2 - 1)",
            "(x^4 + 1)/(x^3 - x)",
            "1/(x^2 (x^2 + 1)^2)",
            "(3x + 5)/((x - 1)^2 (x + 2))",
        ] {
            let a = apart(&e(p), "x").unwrap();
            for x in [0.3, 2.7, -1.9] {
                let v =
                    |e: &Expr| crate::program::eval_const(e, &|n| (n == "x").then_some(x)).unwrap();
                assert!((v(&a) - v(&e(p))).abs() < 1e-11, "{p}: {}", show(&a));
            }
            assert!(matches!(a, Expr::Add(_)), "{p}: {}", show(&a));
        }
    }

    #[test]
    fn roots_by_radicals() {
        let r = |p: &str| {
            let c = crate::simplify::poly_coefs(&e(p), "x").unwrap();
            let r = exact_roots(&c).unwrap();
            assert!(r.complete, "{p}");
            r.roots.iter().map(|r| show(&r.0)).collect::<Vec<_>>()
        };
        assert_eq!(r("x^2 - 2"), ["-sqrt(2)", "sqrt(2)"]);
        assert_eq!(r("x^2 + 1"), ["i", "-i"]);
        assert_eq!(r("x^3 - 8").len(), 3);
        assert_eq!(r("x^4 - 5x^2 + 6").len(), 4);
        assert!(
            !exact_roots(&[
                Num::int(-1),
                Num::int(-1),
                Num::ZERO,
                Num::ZERO,
                Num::ZERO,
                Num::ONE
            ])
            .unwrap()
            .complete
        );
        let z = complex_roots(&[-1.0, 0.0, 0.0, 0.0, 0.0, 1.0]).unwrap();
        assert!(z.iter().all(|z| (z.0.hypot(z.1) - 1.0).abs() < 1e-14));
    }
}
