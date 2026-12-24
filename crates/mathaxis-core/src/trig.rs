//! `sen² + cos² = 1` en expresiones largas, como las que salen de la longitud
//! de una curva o del área de una superficie.

use crate::{
    expr::{Expr, Func},
    num::Num,
    simplify::{add, canonical, expand, func, mul, pow, tidy_expr},
};

/// Expresión equivalente más corta, si la hay.
pub fn pythagoras(e: &Expr) -> Expr {
    let mut e = canonical(&expand(e));
    if e.size() > 1500 {
        return e;
    }
    for u in arguments(&e) {
        e = shorter(&e, &u);
    }
    let out = tidy_expr(&e);
    half_angle(&out).unwrap_or(out)
}

/// Argumentos de los senos y cosenos.
fn arguments(e: &Expr) -> Vec<Expr> {
    fn walk(e: &Expr, out: &mut Vec<Expr>) {
        if let Expr::Fn(Func::Sin | Func::Cos, a) = e {
            if !out.contains(&a[0]) {
                out.push(a[0].clone());
            }
        }
        e.for_children(&mut |c| walk(c, out));
    }
    let mut v = Vec::new();
    walk(e, &mut v);
    v
}

fn terms(e: &Expr) -> Vec<Expr> {
    match e {
        Expr::Add(v) => v.clone(),
        e => vec![e.clone()],
    }
}

/// Exponente entero de `base` en un producto, y lo que queda.
fn split(t: &Expr, base: &Expr) -> (i64, Vec<Expr>) {
    let v = match t {
        Expr::Mul(v) => v.clone(),
        t => vec![t.clone()],
    };
    let mut n = 0;
    let mut rest = Vec::new();
    for f in v {
        match &f {
            f if f == base => n += 1,
            Expr::Pow(b, k) if **b == *base && k.as_int().is_some_and(|k| k > 0) => {
                n += k.as_int().unwrap_or(0);
            }
            _ => rest.push(f),
        }
    }
    (n, rest)
}

fn shorter(e: &Expr, u: &Expr) -> Expr {
    let t = terms(e);
    let (s, c) = (func(Func::Sin, u.clone()), func(Func::Cos, u.clone()));
    // Factor común de senos y cosenos.
    let least = |b: &Expr| t.iter().map(|t| split(t, b).0).min().unwrap_or(0);
    let (p, q) = (least(&s), least(&c));
    let common = mul(vec![
        pow(s.clone(), Expr::int(p)),
        pow(c.clone(), Expr::int(q)),
    ]);
    let inner: Vec<Expr> = t
        .iter()
        .map(|t| {
            let (a, rest) = split(t, &s);
            let (b, mut rest) = split(&mul(rest), &c);
            rest.push(pow(s.clone(), Expr::int(a - p)));
            rest.push(pow(c.clone(), Expr::int(b - q)));
            mul(rest)
        })
        .collect();
    let plain = canonical(&add(inner));
    let swap = |from: &Expr, to: &Expr| {
        let other = add(vec![
            Expr::int(1),
            mul(vec![Expr::int(-1), pow(to.clone(), Expr::int(2))]),
        ]);
        let v = terms(&plain)
            .iter()
            .map(|t| {
                let (n, mut rest) = split(t, from);
                rest.push(pow(from.clone(), Expr::int(n % 2)));
                rest.push(pow(other.clone(), Expr::int(n / 2)));
                expand(&mul(rest))
            })
            .collect();
        canonical(&expand(&add(v)))
    };
    let best = [swap(&c, &s), swap(&s, &c)]
        .into_iter()
        .chain([plain.clone()])
        .min_by_key(Expr::size)
        .unwrap_or(plain);
    canonical(&mul(vec![common, best]))
}

/// `a − a cos u = 2a sen²(u/2)` y `a + a cos u = 2a cos²(u/2)`.
fn half_angle(e: &Expr) -> Option<Expr> {
    let Expr::Add(v) = e else { return None };
    let [p, q] = &v[..] else { return None };
    let (a, b) = if p.as_num().is_some() { (p, q) } else { (q, p) };
    let k: Num = a.as_num()?;
    let us = arguments(b);
    let [u] = &us[..] else { return None };
    let c = func(Func::Cos, u.clone());
    let same = |s: i64| canonical(&mul(vec![Expr::int(s), Expr::Num(k), c.clone()])) == *b;
    let f = if same(-1) {
        Func::Sin
    } else if same(1) {
        Func::Cos
    } else {
        return None;
    };
    let half = canonical(&mul(vec![Expr::rat(1, 2), u.clone()]));
    Some(mul(vec![
        Expr::int(2),
        Expr::Num(k),
        pow(func(f, half), Expr::int(2)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_expr;

    #[test]
    fn sums_of_squares_collapse() {
        for (e, want) in [
            ("cos(u)^2 sin(u)^2 + sin(u)^4", "sin(u)^2"),
            (
                "9cos(t)^4 sin(t)^2 + 9sin(t)^4 cos(t)^2",
                "9sin(t)^2 cos(t)^2",
            ),
            ("(1 - cos(t))^2 + sin(t)^2", "4sin(t/2)^2"),
            (
                "(cos(u) cos(v))^2 + (cos(u) sin(v))^2 + sin(u)^2 + x",
                "x + 1",
            ),
            ("sin(u) + cos(u)", "sin(u) + cos(u)"),
        ] {
            let e = parse_expr(e, &Default::default()).unwrap();
            assert_eq!(pythagoras(&e).to_string(), want, "{e}");
        }
    }
}
