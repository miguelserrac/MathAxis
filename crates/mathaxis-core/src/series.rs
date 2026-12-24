//! Sumatorios y productorios: desarrollo finito, criterios de convergencia y
//! sumas infinitas con forma cerrada.

use crate::{
    expr::{Const, Expr, Func},
    integrate,
    limit::{limit, Limit, Side},
    num::Num,
    program::eval_const,
    rational,
    simplify::{add, canonical, expand, func, mul, pow, tidy_expr},
    strings::{Msg, S},
};

/// Términos que se escriben uno a uno.
pub const MAX_TERMS: i64 = 400;

fn int(n: i64) -> Expr {
    Expr::int(n)
}
fn inv(e: Expr) -> Expr {
    pow(e, int(-1))
}

/// Suma o producto de los términos de `a` a `b`. Un vacío vale 0 o 1.
pub fn finite(f: &Expr, n: &str, a: i64, b: i64, product: bool) -> Expr {
    let t: Vec<Expr> = (a..=b).map(|k| canonical(&f.subst1(n, &int(k)))).collect();
    if product {
        mul(t)
    } else {
        add(t)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Converges(Msg),
    Diverges(Msg),
    Unknown,
}

/// `(n + k)!` en función de `n!`, para poder simplificar cocientes.
fn shift_factorials(e: &Expr, n: &str) -> Expr {
    let e = e.map(&mut |c| shift_factorials(c, n));
    let Expr::Fn(f @ (Func::Factorial | Func::Gamma), a) = &e else {
        return e;
    };
    // Argumento `c n + k`: se lleva al mismo resto entre 0 y c−1.
    let Some(c) = crate::simplify::poly_coefs(&a[0], n).filter(|c| c.len() == 2) else {
        return e;
    };
    let (Some(k), Some(m)) = (c[0].as_int(), c[1].as_int()) else {
        return e;
    };
    if !(1..=6).contains(&m) || k.abs() > 40 {
        return e;
    }
    let base = mul(vec![int(m), Expr::var(n)]);
    let at = |j: i64| add(vec![base.clone(), int(j)]);
    let own = func(*f, base.clone());
    // Γ(u + 1) = u Γ(u) y (u + 1)! = (u + 1) u!
    let first = if *f == Func::Factorial { 1 } else { 0 };
    if k >= 0 {
        mul((0..k).map(|j| at(j + first)).chain([own]).collect())
    } else {
        mul((k..0).map(|j| inv(at(j + first))).chain([own]).collect())
    }
}

/// `(-1)^n`, también escrito `cos(π n)`, separado del resto.
fn alternating(f: &Expr, n: &str) -> Option<Expr> {
    let v = match f {
        Expr::Mul(v) => v.clone(),
        e => vec![e.clone()],
    };
    let sign = |e: &Expr| match e {
        Expr::Pow(b, x) if b.as_int() == Some(-1) => {
            crate::simplify::poly_coefs(x, n).is_some_and(|c| {
                c.len() == 2 && c[1].as_int().is_some_and(|k| k % 2 != 0) && c[0].as_int().is_some()
            })
        }
        Expr::Fn(Func::Cos, a) => {
            let pi = mul(vec![Expr::Const(Const::Pi), Expr::var(n)]);
            a[0] == pi
        }
        _ => false,
    };
    let i = v.iter().position(sign)?;
    let start = eval_const(&v[i], &|s| (s == n).then_some(0.0)).ok()?;
    let mut rest: Vec<Expr> = v;
    rest.remove(i);
    rest.push(int(if start < 0.0 { -1 } else { 1 }));
    Some(mul(rest))
}

/// ¿Converge la serie de término general `f`? Los parámetros ya tienen valor.
pub fn verdict(f: &Expr, n: &str, from: i64) -> Verdict {
    let f = canonical(f);
    if !f.has_var(n) {
        return if f.is_zero() {
            Verdict::Converges(S::TermZero.into())
        } else {
            Verdict::Diverges(Msg::with(S::TermTest, [tidy_expr(&f).to_string()]))
        };
    }
    let inf = Expr::Const(Const::Inf);
    let to = |e: &Expr| limit(e, n, &inf, Side::Both);
    let alternates = alternating(&f, n);
    let size = match &alternates {
        Some(g) => g.clone(),
        None => f.clone(),
    };
    match to(&size) {
        Limit::Value(v) if v.is_zero() => {}
        Limit::Value(v) if alternates.is_none() => {
            return Verdict::Diverges(Msg::with(S::TermTest, [v.to_string()]))
        }
        Limit::Value(_) | Limit::Infinite(_) | Limit::Oscillates => {
            return Verdict::Diverges(S::TermNotZero.into())
        }
        _ => {}
    }
    // Cociente.
    let next = size.subst1(n, &add(vec![Expr::var(n), int(1)]));
    let q = mul(vec![
        shift_factorials(&canonical(&next), n),
        inv(shift_factorials(&size, n)),
    ]);
    let q = func(Func::Abs, crate::simplify::simplify(&canonical(&q)).expr);
    match to(&q) {
        Limit::Value(l) => {
            if let Ok(x) = eval_const(&l, &|_| None) {
                if x < 1.0 - 1e-12 {
                    return Verdict::Converges(Msg::with(S::RatioTest, [l.to_string()]));
                }
                if x > 1.0 + 1e-12 {
                    return Verdict::Diverges(Msg::with(S::RatioTest, [l.to_string()]));
                }
            }
        }
        Limit::Infinite(_) => {
            return Verdict::Diverges(Msg::with(S::RatioTest, ["∞".to_owned()]));
        }
        _ => {}
    }
    // Comparación con 1/n^p.
    let l = mul(vec![
        int(-1),
        func(Func::Ln, func(Func::Abs, size.clone())),
        inv(func(Func::Ln, Expr::var(n))),
    ]);
    let p = match to(&l) {
        Limit::Value(p) => eval_const(&p, &|_| None).ok().map(|x| (p, x)),
        Limit::Infinite(true) => return Verdict::Converges(S::FastTerms.into()),
        _ => None,
    };
    if let Some((p, x)) = &p {
        if *x > 1.0 + 1e-12 {
            return Verdict::Converges(Msg::with(S::PowerTest, [p.to_string()]));
        }
    }
    if let Some(g) = &alternates {
        // Leibniz: decrece hacia cero en valor absoluto.
        let at = |k: i64| eval_const(g, &|s| (s == n).then_some(k as f64)).unwrap_or(f64::NAN);
        let start = from + 20;
        let falls = (0..400).all(|k| at(start + k).abs() >= at(start + k + 1).abs());
        let far = (0..20).all(|k| at(1000 << k).abs() >= at(2000 << k).abs());
        if falls && far && matches!(to(g), Limit::Value(v) if v.is_zero()) {
            return Verdict::Converges(S::Leibniz.into());
        }
    }
    let same_sign = {
        let at = |k: i64| eval_const(&f, &|s| (s == n).then_some(k as f64)).unwrap_or(f64::NAN);
        let s: Vec<f64> = (0..200).map(|k| at(from + 10 + k)).collect();
        s.iter().all(|x| *x > 0.0) || s.iter().all(|x| *x < 0.0)
    };
    if same_sign && alternates.is_none() {
        if let Some((p, x)) = &p {
            if *x < 1.0 - 1e-12 {
                return Verdict::Diverges(Msg::with(S::PowerTest, [p.to_string()]));
            }
        }
        // Integral de Cauchy.
        if let Some(big) = integrate::cached(&size, &crate::expr::sym(n)) {
            match to(&big.expr) {
                Limit::Value(_) => return Verdict::Converges(S::IntegralTest.into()),
                Limit::Infinite(_) => return Verdict::Diverges(S::IntegralTest.into()),
                _ => {}
            }
        }
    }
    Verdict::Unknown
}

/// Números de Bernoulli de índice par `B_{2k}`.
const BERNOULLI: [(i64, i64); 8] = [
    (1, 6),
    (-1, 30),
    (1, 42),
    (-1, 30),
    (5, 66),
    (-691, 2730),
    (7, 6),
    (-3617, 510),
];

/// ζ(2k) = |B_{2k}| (2π)^{2k} / (2 (2k)!)
fn zeta(p: i64) -> Option<Expr> {
    if p < 2 || p % 2 != 0 {
        return None;
    }
    let (a, b) = *BERNOULLI.get((p / 2 - 1) as usize)?;
    let mut c = Num::ratio(a.abs().into(), (2 * b).into());
    for k in 1..=p {
        c = c.mul(Num::ratio(2, k.into()));
    }
    c.is_exact()
        .then(|| mul(vec![Expr::Num(c), pow(Expr::Const(Const::Pi), int(p))]))
}

/// Suma infinita exacta desde `a`, si se reconoce. Debe contrastarse con el
/// valor numérico.
pub fn infinite(f: &Expr, n: &str, a: i64) -> Option<Expr> {
    let f = canonical(f);
    if f.is_zero() {
        return Some(int(0));
    }
    // Σ (r₁/(n+a₁) + r₂/(n+a₂) + …) y potencias pares.
    if let Some(e) = rational_series(&f, n, a) {
        return Some(e);
    }
    let v = match expand(&f) {
        Expr::Add(v) => v,
        e => vec![e],
    };
    let parts: Option<Vec<Expr>> = v.iter().map(|t| one(t, n, a)).collect();
    parts.map(|p| tidy_expr(&add(p)))
}

fn one(t: &Expr, n: &str, a: i64) -> Option<Expr> {
    let (free, own): (Vec<Expr>, Vec<Expr>) = match t {
        Expr::Mul(v) => v.clone(),
        e => vec![e.clone()],
    }
    .into_iter()
    .partition(|e| !e.has_var(n));
    let g = mul(own);
    if let Some(e) = rational_series(&g, n, a) {
        return Some(mul([free, vec![e]].concat()));
    }
    let e = geometric(&g, n, a)
        .or_else(|| exponential(&g, n, a))
        .or_else(|| signed(&g, n, a))?;
    Some(mul([free, vec![e]].concat()))
}

/// Base `r` de `c · r^n` con `c` incluida, y lo que no es exponencial.
fn split_power(g: &Expr, n: &str) -> Option<(Expr, Expr, Vec<Expr>)> {
    let v = match g {
        Expr::Mul(v) => v.clone(),
        e => vec![e.clone()],
    };
    let (mut base, mut lead, mut rest) = (Vec::new(), Vec::new(), Vec::new());
    for e in v {
        match &e {
            Expr::Pow(b, x) if !b.has_var(n) => {
                let d = canonical(&crate::calculus::derive(x, n).ok()?);
                if d.has_var(n) {
                    return None;
                }
                let zero = canonical(&x.subst1(n, &int(0)));
                base.push(pow((**b).clone(), d));
                lead.push(pow((**b).clone(), zero));
            }
            _ => rest.push(e),
        }
    }
    (!base.is_empty()).then(|| (tidy_expr(&mul(base)), mul(lead), rest))
}

/// Σ P(n) rⁿ con `|r| < 1` y `P` de grado menor o igual que 2.
fn geometric(g: &Expr, n: &str, a: i64) -> Option<Expr> {
    let (r, lead, rest) = split_power(g, n)?;
    if eval_const(&r, &|_| None).ok()?.abs() >= 1.0 {
        return None;
    }
    let p = crate::simplify::poly_coefs(&mul(rest), n).filter(|p| p.len() <= 3)?;
    let d = add(vec![int(1), mul(vec![int(-1), r.clone()])]);
    // Sumas completas desde 0, y se quitan los primeros términos.
    let whole = [
        inv(d.clone()),
        mul(vec![r.clone(), pow(d.clone(), int(-2))]),
        mul(vec![
            r.clone(),
            add(vec![int(1), r.clone()]),
            pow(d, int(-3)),
        ]),
    ];
    let sum = add(p
        .iter()
        .zip(whole)
        .map(|(c, w)| mul(vec![Expr::Num(*c), w]))
        .collect());
    let term = mul(vec![
        rational::to_expr(&p, &Expr::var(n)),
        pow(r, Expr::var(n)),
    ]);
    Some(mul(vec![lead, from_zero(sum, &term, n, a)?]))
}

/// Pasa de una suma desde 0 a una desde `a`.
fn from_zero(sum: Expr, term: &Expr, n: &str, a: i64) -> Option<Expr> {
    if a.abs() > 60 {
        return None;
    }
    Some(match a {
        0 => sum,
        a if a > 0 => sum.sub(finite(term, n, 0, a - 1, false)),
        a => Expr::Add(vec![sum, finite(term, n, a, -1, false)]),
    })
}

/// Σ xⁿ/n! y sus partes par e impar.
fn exponential(g: &Expr, n: &str, a: i64) -> Option<Expr> {
    let v = match g {
        Expr::Mul(v) => v.clone(),
        e => vec![e.clone()],
    };
    let i = v.iter().position(|e| {
        matches!(e, Expr::Pow(b, x) if x.as_int() == Some(-1)
            && matches!(&**b, Expr::Fn(Func::Factorial, _)))
    })?;
    let Expr::Pow(b, _) = &v[i] else { return None };
    let Expr::Fn(_, u) = &**b else { return None };
    let c = crate::simplify::poly_coefs(&u[0], n).filter(|c| c.len() == 2)?;
    let (k, m) = (c[0].as_int()?, c[1].as_int()?);
    let mut rest = v.clone();
    rest.remove(i);
    let (r, lead) = if rest.is_empty() {
        (int(1), int(1))
    } else {
        let (r, lead, extra) = split_power(&mul(rest), n)?;
        if !extra.is_empty() {
            return None;
        }
        (r, lead)
    };
    let neg = eval_const(&r, &|_| None).ok()? < 0.0;
    let size = if neg {
        mul(vec![int(-1), r.clone()])
    } else {
        r.clone()
    };
    let whole = match (m, k) {
        (1, 0) => pow(Expr::Const(Const::E), r.clone()),
        (2, 0) => func(
            if neg { Func::Cos } else { Func::Cosh },
            pow(size, Expr::rat(1, 2)),
        ),
        (2, 1) => {
            let s = pow(size, Expr::rat(1, 2));
            mul(vec![
                func(if neg { Func::Sin } else { Func::Sinh }, s.clone()),
                inv(s),
            ])
        }
        _ => return None,
    };
    let term = mul(vec![pow(r, Expr::var(n)), v[i].clone()]);
    if a < 0 {
        return None;
    }
    Some(mul(vec![lead, from_zero(whole, &term, n, a)?]))
}

/// Σ (−1)ⁿ/nᵖ y Σ (−1)ⁿ/(2n+1).
fn signed(g: &Expr, n: &str, a: i64) -> Option<Expr> {
    let h = alternating(g, n)?;
    let (num, den) = rational::ratio(&h, n)?;
    if num.len() != 1 || a.abs() > 60 {
        return None;
    }
    let fac = rational::factor(&den)?;
    let [(q, p)] = &fac.1[..] else { return None };
    if q.len() != 2 {
        return None;
    }
    let p = i64::from(*p);
    let k = Expr::Num(num[0].mul(fac.0.recip()));
    let scale = q[1];
    let shift = q[0].mul(scale.recip());
    let k = mul(vec![k, pow(Expr::Num(scale), int(-p))]);
    let term = |shift: i64| {
        // (−1)^m / m^p
        let m = add(vec![Expr::var(n), int(shift)]);
        mul(vec![pow(int(-1), Expr::var(n)), pow(m, int(-p))])
    };
    if let Some(s) = shift.as_int() {
        // m = n + s ≥ 1
        let first = a + s;
        if first < 1 {
            return None;
        }
        let whole = if p == 1 {
            mul(vec![int(-1), func(Func::Ln, int(2))])
        } else {
            // Σ (−1)^m/m^p = −(1 − 2^{1−p}) ζ(p)
            mul(vec![add(vec![pow(int(2), int(1 - p)), int(-1)]), zeta(p)?])
        };
        let rest = finite(&term(0), n, 1, first - 1, false);
        let flip = int(if s % 2 == 0 { 1 } else { -1 });
        return Some(mul(vec![k, flip, whole.sub(rest)]));
    }
    // (−1)ⁿ/(n + 1/2 + j): Leibniz.
    let j = shift.add(Num::ratio(-1, 2)).as_int()?;
    if p != 1 || a + j < 0 {
        return None;
    }
    let half = |m: Expr| {
        mul(vec![
            pow(int(-1), Expr::var(n)),
            inv(add(vec![m, Expr::rat(1, 2)])),
        ])
    };
    let whole = mul(vec![Expr::rat(1, 2), Expr::Const(Const::Pi)]);
    let rest = finite(&half(Expr::var(n)), n, 0, a + j - 1, false);
    let flip = int(if j % 2 == 0 { 1 } else { -1 });
    Some(mul(vec![k, flip, whole.sub(rest)]))
}

/// Series racionales: fracciones simples con polos enteros o semienteros.
fn rational_series(f: &Expr, n: &str, a: i64) -> Option<Expr> {
    let (num, den) = rational::ratio(f, n)?;
    if den.len() < num.len() + 2 {
        return None;
    }
    let (whole, parts) = rational::partial(&num, &den)?;
    if !whole.is_empty() {
        return None;
    }
    // Coeficiente, desplazamiento y potencia de cada polo.
    let mut poles: Vec<(Num, Num, i64)> = Vec::new();
    for p in &parts {
        if p.den.len() != 2 || p.num.len() != 1 {
            return None;
        }
        let lead = p.den[1];
        let mut c = p.num[0];
        for _ in 0..p.n {
            c = c.mul(lead.recip());
        }
        poles.push((c, p.den[0].mul(lead.recip()), i64::from(p.n)));
    }
    let mut out = Vec::new();
    let mut simple = Vec::new();
    for (c, s, p) in poles {
        if p == 1 {
            simple.push((c, s));
            continue;
        }
        let first = Num::int(a).add(s);
        let whole = match first {
            Num::Rat(m, 1) if (1..=60).contains(&m) => {
                let rest = finite(&pow(Expr::var(n), int(-p)), n, 1, m - 1, false);
                zeta(p)?.sub(rest)
            }
            Num::Rat(m, 2) if (1..=60).contains(&m) => {
                // Σ 1/(k+1/2)^p = (2^p − 1) ζ(p)
                let k = add(vec![Expr::var(n), Expr::rat(1, 2)]);
                let rest = finite(&pow(k, int(-p)), n, 0, (m - 1) / 2 - 1, false);
                mul(vec![int((1 << p) - 1), zeta(p)?]).sub(rest)
            }
            _ => return None,
        };
        out.push(mul(vec![Expr::Num(c), whole]));
    }
    if !simple.is_empty() {
        // Telescópica: los residuos suman cero en cada clase de enteros.
        let total = simple.iter().fold(Num::ZERO, |t, x| t.add(x.0));
        if !total.is_zero() {
            return None;
        }
        let digamma = |s: Num| -> Option<Expr> {
            // −ψ(a+s) salvo la constante común: H y ln 2 para semienteros.
            let first = Num::int(a).add(s);
            match first {
                Num::Rat(m, 1) if (1..=200).contains(&m) => {
                    Some(finite(&inv(Expr::var(n)), n, 1, m - 1, false))
                }
                Num::Rat(m, 2) if (1..=200).contains(&m) => {
                    let k = add(vec![Expr::var(n), Expr::rat(1, 2)]);
                    let h = finite(&inv(k), n, 0, (m - 1) / 2 - 1, false);
                    Some(add(vec![h, mul(vec![int(-2), func(Func::Ln, int(2))])]))
                }
                _ => None,
            }
        };
        for (c, s) in simple {
            out.push(mul(vec![Expr::Num(c.neg()), digamma(s)?]));
        }
    }
    Some(tidy_expr(&add(out)))
}

/// Producto infinito de un cociente de factores `n + a` con `a` entero.
pub fn product_limit(f: &Expr, n: &str, a: i64) -> Option<Expr> {
    // Π Π(n+aᵢ)/Π(n+bⱼ) = Π Γ(a+bⱼ)/Π Γ(a+aᵢ) si Σaᵢ = Σbⱼ.
    let (num, den) = rational::ratio(f, n)?;
    if num.len() != den.len() || num.last() != den.last() {
        return None;
    }
    let shifts = |p: &[Num]| -> Option<Vec<i64>> {
        let (_, f) = rational::factor(p)?;
        let mut v = Vec::new();
        for (q, m) in f {
            if q.len() != 2 {
                return None;
            }
            let s = q[0].mul(q[1].recip()).as_int()?;
            v.extend(std::iter::repeat_n(s, m as usize));
        }
        Some(v)
    };
    let (up, down) = (shifts(&num)?, shifts(&den)?);
    if up.iter().sum::<i64>() != down.iter().sum::<i64>() {
        return None;
    }
    let gamma = |s: i64| {
        (1..=20)
            .contains(&(a + s))
            .then(|| func(Func::Factorial, int(a + s - 1)))
    };
    let mut v = Vec::new();
    for s in down {
        v.push(gamma(s)?);
    }
    for s in up {
        v.push(inv(gamma(s)?));
    }
    Some(canonical(&mul(v)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parser::parse_expr, print::to_text};

    fn p(s: &str) -> Expr {
        parse_expr(s, &Default::default()).unwrap()
    }

    #[test]
    fn closed_forms() {
        for (f, a, want) in [
            ("1/n^2", 1, "π^2/6"),
            ("1/n^4", 1, "π^4/90"),
            ("1/(n (n + 1))", 1, "1"),
            ("1/(n (n + 2))", 1, "3/4"),
            ("(1/2)^n", 0, "2"),
            ("n/2^n", 0, "2"),
            ("n^2/3^n", 1, "3/2"),
            ("1/n!", 0, "e"),
            ("2^n/n!", 1, "e^2 - 1"),
            ("(-1)^n/(2n + 1)", 0, "π/4"),
            ("(-1)^(n+1)/n", 1, "ln(2)"),
            ("(-1)^n/n^2", 1, "-π^2/12"),
            ("1/(2n + 1)^2", 0, "π^2/8"),
            ("1/(4n^2 - 1)", 1, "1/2"),
            ("(-1)^n/(2n)!", 0, "cos(1)"),
            ("3/10^n + 1/2^n", 1, "4/3"),
        ] {
            let e = infinite(&p(f), "n", a).unwrap_or_else(|| panic!("{f}"));
            assert_eq!(to_text(&e, false), want, "{f}");
        }
        assert_eq!(infinite(&p("1/n^3"), "n", 1), None);
        assert_eq!(
            product_limit(&p("1 - 1/n^2"), "n", 2),
            Some(Expr::rat(1, 2))
        );
    }

    #[test]
    fn verdicts() {
        let v = |s: &str| verdict(&p(s), "n", 1);
        for s in [
            "1/n^2",
            "1/n!",
            "n^3/2^n",
            "(-1)^n/n",
            "(-1)^n/sqrt(n)",
            "1/((n+1) ln(n+1)^2)",
            "sqrt(n)/(n^2+1)",
            "n!/n^n",
            "e^(-n)",
            "(-1)^n/n^2",
            "(n!)^2/(2n)!",
        ] {
            assert!(matches!(v(s), Verdict::Converges(_)), "{s}: {:?}", v(s));
        }
        for s in [
            "1/n",
            "1/sqrt(n)",
            "n/(n+1)",
            "2^n/n^5",
            "(-1)^n",
            "1/((n+1) ln(n+1))",
            "n!/3^n",
            "sin(n)",
            "1/ln(n+1)",
        ] {
            assert!(matches!(v(s), Verdict::Diverges(_)), "{s}: {:?}", v(s));
        }
    }
}
