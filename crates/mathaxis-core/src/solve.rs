//! Soluciones exactas de ecuaciones: polinomios, cambios de variable e inversas
//! de las funciones elementales.

use crate::{
    expr::{Const, Expr, Func},
    integrate::{coefs, collect, replace},
    program::eval_const,
    rational,
    simplify::{add, canonical, expand, func, mul, poly_coefs, pow, tidy_expr, together},
};

/// Soluciones reales exactas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solutions {
    pub roots: Vec<Expr>,
    /// No hay más soluciones reales en ningún sitio.
    pub complete: bool,
    /// Soluciones complejas no reales de un polinomio.
    pub complex: usize,
}

const MAX: usize = 400;

fn int(n: i64) -> Expr {
    Expr::int(n)
}
fn neg(e: Expr) -> Expr {
    mul(vec![int(-1), e])
}
fn number(e: &Expr) -> Option<f64> {
    eval_const(e, &|_| None).ok().filter(|x| x.is_finite())
}

struct Search<'a> {
    x: &'a str,
    region: [f64; 2],
    budget: usize,
}

/// Soluciones de `f = 0`. Los parámetros ya tienen valor. Las funciones
/// periódicas dan las soluciones de `region`.
pub fn zeros(f: &Expr, x: &str, region: [f64; 2]) -> Solutions {
    let mut s = Search {
        x,
        region,
        budget: 60,
    };
    let f = canonical(f);
    let Some(mut r) = s.zeros(&f, 0) else {
        return Solutions::default();
    };
    // Los pasos intermedios pueden añadir soluciones falsas.
    let mut seen: Vec<f64> = Vec::new();
    r.roots.retain(|e| {
        let Some(v) = number(e) else { return false };
        let at = |x0: f64| eval_const(&f, &|n| (n == x).then_some(x0)).unwrap_or(f64::NAN);
        let y = at(v);
        let step = 1e-6 * (1.0 + v.abs());
        let near = [v - step, v + step].map(at);
        let slope = near
            .iter()
            .filter(|y| y.is_finite())
            .fold(1e-9, |m: f64, y| m.max(y.abs()));
        let ok = y.abs() <= 1e-3 * slope || y.abs() < 1e-11 || {
            y.is_finite() && canonical(&tidy_expr(&f.subst1(x, e))).is_zero()
        };
        let new = seen.iter().all(|s| (s - v).abs() > 1e-9 * (1.0 + v.abs()));
        if ok && new {
            seen.push(v);
        }
        ok && new
    });
    r.roots.sort_by(|a, b| {
        let v = |e| number(e).unwrap_or(f64::NAN);
        v(a).total_cmp(&v(b))
    });
    r
}

impl Search<'_> {
    fn none(&self, complete: bool) -> Solutions {
        Solutions {
            complete,
            ..Default::default()
        }
    }

    fn join(&self, v: impl IntoIterator<Item = Solutions>) -> Solutions {
        let mut out = self.none(true);
        for s in v {
            out.roots.extend(s.roots);
            out.complete &= s.complete;
            out.complex += s.complex;
        }
        out
    }

    fn zeros(&mut self, f: &Expr, depth: usize) -> Option<Solutions> {
        let x = self.x;
        self.budget = self.budget.checked_sub(1)?;
        if depth > 8 || f.size() > 600 {
            return None;
        }
        if !f.has_var(x) {
            // Una constante no nula no tiene ceros; la identidad no se lista.
            return (!f.is_zero()).then(|| self.none(true));
        }
        if let Expr::Var(_) = f {
            return Some(Solutions {
                roots: vec![int(0)],
                complete: true,
                complex: 0,
            });
        }
        if let Some(c) = poly_coefs(f, x) {
            return self.polynomial(&c);
        }
        match f {
            Expr::Mul(v) => {
                let mut out = Vec::new();
                for e in v {
                    if e.has_var(x) {
                        out.push(self.zeros(e, depth + 1)?);
                    }
                }
                return Some(self.join(out));
            }
            Expr::Pow(b, n) => {
                if n.has_var(x) {
                    // Una exponencial no se anula.
                    return (!b.has_var(x)).then(|| self.none(true));
                }
                let n = n.as_num()?;
                return if n.is_neg() {
                    Some(self.none(true))
                } else {
                    self.zeros(b, depth + 1)
                };
            }
            Expr::Fn(..) => return self.invert(f, &int(0), depth),
            _ => {}
        }
        // Coeficientes con radicales o constantes.
        if let Some(s) = coefs(f, x).and_then(|c| self.radical(&c)) {
            return Some(s);
        }
        // Un cambio u = g(x) que deje un polinomio en u.
        let mut list = Vec::new();
        collect(f, x, &mut list);
        list.sort_by_key(Expr::size);
        let u = Expr::var("𝑢");
        for g in &list {
            let h = canonical(&expand(&replace(f, g, &u)));
            if h.has_var(x) {
                continue;
            }
            let h = canonical(&together(&h));
            let top = match rational::ratio(&h, "𝑢") {
                Some((n, _)) => rational::exact_roots(&n)
                    .filter(|r| r.complete)
                    .map(|r| r.roots.into_iter().map(|(e, _)| e).collect::<Vec<_>>()),
                None => coefs(&h, "𝑢")
                    .and_then(|c| self.radical(&c))
                    .map(|s| s.roots),
            };
            let Some(top) = top else { continue };
            let mut out = Vec::new();
            for c in top.iter().filter(|c| !c.has_var("i")) {
                out.push(self.invert(g, c, depth)?);
            }
            return Some(self.join(out));
        }
        // Con denominadores o raíces: un solo cociente.
        let t = canonical(&together(f));
        if t != *f {
            return self.zeros(&t, depth + 1);
        }
        None
    }

    fn polynomial(&self, c: &[crate::num::Num]) -> Option<Solutions> {
        let r = rational::exact_roots(c)?;
        let (complex, real): (Vec<_>, Vec<_>) =
            r.roots.into_iter().partition(|(e, _)| e.has_var("i"));
        Some(Solutions {
            roots: real.into_iter().map(|(e, _)| e).collect(),
            complete: r.complete,
            complex: complex.len(),
        })
    }

    /// Primer y segundo grado con coeficientes cualesquiera.
    fn radical(&self, c: &[Expr]) -> Option<Solutions> {
        let mut out = self.none(true);
        match c {
            [b, a] => out.roots = vec![tidy_expr(&neg(b.clone()).mul_by(pow(a.clone(), int(-1))))],
            [c, b, a] => {
                let d = tidy_expr(&add(vec![
                    pow(b.clone(), int(2)),
                    mul(vec![int(-4), a.clone(), c.clone()]),
                ]));
                let v = number(&d)?;
                if v < 0.0 {
                    out.complex = 2;
                    return Some(out);
                }
                let r = pow(d, Expr::rat(1, 2));
                let k = pow(mul(vec![int(2), a.clone()]), int(-1));
                out.roots = [-1, 1]
                    .map(|s| {
                        let top = add(vec![neg(b.clone()), mul(vec![int(s), r.clone()])]);
                        tidy_expr(&expand(&mul(vec![k.clone(), top])))
                    })
                    .to_vec();
            }
            _ => return None,
        }
        Some(out)
    }

    /// Soluciones de `g(x) = c`.
    fn invert(&mut self, g: &Expr, c: &Expr, depth: usize) -> Option<Solutions> {
        let x = self.x;
        let v = number(c)?;
        let pi = || Expr::Const(Const::Pi);
        let e = || Expr::Const(Const::E);
        match g {
            Expr::Fn(f, a) if a.len() == 1 => {
                let u = &a[0];
                let inv = |f: Func| func(f, c.clone());
                let empty = || Some(self.none(true));
                use Func::*;
                let (values, period): (Vec<Expr>, Option<Expr>) = match f {
                    Sin | Cos if v.abs() > 1.0 => return empty(),
                    Sin => (
                        vec![inv(Asin), pi().sub(inv(Asin))],
                        Some(mul(vec![int(2), pi()])),
                    ),
                    Cos => (
                        vec![inv(Acos), neg(inv(Acos))],
                        Some(mul(vec![int(2), pi()])),
                    ),
                    Tan => (vec![inv(Atan)], Some(pi())),
                    Ln => (vec![pow(e(), c.clone())], None),
                    Log => (vec![pow(int(10), c.clone())], None),
                    Log2 => (vec![pow(int(2), c.clone())], None),
                    Asin | Atan if v.abs() > std::f64::consts::FRAC_PI_2 => return empty(),
                    Acos if !(0.0..=std::f64::consts::PI).contains(&v) => return empty(),
                    Asin => (vec![inv(Sin)], None),
                    Acos => (vec![inv(Cos)], None),
                    Atan => (vec![inv(Tan)], None),
                    Sinh => (vec![inv(Asinh)], None),
                    Asinh => (vec![inv(Sinh)], None),
                    Tanh | Erf if v.abs() >= 1.0 => return empty(),
                    Tanh => (vec![inv(Atanh)], None),
                    Atanh => (vec![inv(Tanh)], None),
                    Cosh if v < 1.0 => return empty(),
                    Cosh => (vec![inv(Acosh), neg(inv(Acosh))], None),
                    Abs | Acosh if v < 0.0 => return empty(),
                    Acosh => (vec![inv(Cosh)], None),
                    Abs => (vec![c.clone(), neg(c.clone())], None),
                    _ => return None,
                };
                let mut out = Vec::new();
                match period {
                    None => {
                        for w in values {
                            out.push(self.equal(u, &w, depth)?);
                        }
                        Some(self.join(out))
                    }
                    Some(p) => {
                        let [lo, hi] = self.spread(u)?;
                        let step = number(&p)?;
                        for w in values {
                            let w = tidy_expr(&w);
                            let w0 = number(&w)?;
                            let (a, b) = (((lo - w0) / step).ceil(), ((hi - w0) / step).floor());
                            if !(b - a < 200.0) {
                                return None;
                            }
                            for k in a as i64..=b as i64 {
                                let w = add(vec![w.clone(), mul(vec![int(k), p.clone()])]);
                                out.push(self.equal(u, &tidy_expr(&w), depth)?);
                                if out.len() > MAX {
                                    return None;
                                }
                            }
                        }
                        let mut s = self.join(out);
                        s.complete = false;
                        Some(s)
                    }
                }
            }
            Expr::Pow(b, n) if !n.has_var(x) => {
                let n = n.as_num().filter(|n| n.is_exact())?;
                if v == 0.0 {
                    return if n.is_neg() {
                        Some(self.none(true))
                    } else {
                        self.zeros(b, depth + 1)
                    };
                }
                let r = n.recip();
                let crate::num::Num::Rat(p, q) = n else {
                    return None;
                };
                let root = |c: Expr| pow(c, Expr::Num(r));
                let values = match (p % 2 == 0, q % 2 == 0) {
                    // Exponente par: dos soluciones.
                    (true, _) if v < 0.0 => return Some(self.none(true)),
                    (true, _) => vec![root(c.clone()), neg(root(c.clone()))],
                    (_, true) if v < 0.0 => return Some(self.none(true)),
                    (_, true) => vec![root(c.clone())],
                    _ if v < 0.0 => vec![neg(root(neg(c.clone())))],
                    _ => vec![root(c.clone())],
                };
                let mut out = Vec::new();
                for w in values {
                    out.push(self.equal(b, &tidy_expr(&w), depth)?);
                }
                Some(self.join(out))
            }
            Expr::Pow(b, n) if !b.has_var(x) => {
                let base = number(b)?;
                if v <= 0.0 || base <= 0.0 || base == 1.0 {
                    return Some(self.none(true));
                }
                // log de una potencia de la base: 2^x = 8.
                let l = v.ln() / base.ln();
                for q in 1..=6i64 {
                    let p = (l * q as f64).round();
                    let same = || pow(c.clone(), int(q)) == pow((**b).clone(), int(p as i64));
                    if p.abs() < 64.0 && (p / q as f64 - l).abs() < 1e-12 && same() {
                        return self.equal(n, &Expr::rat(p as i64, q), depth);
                    }
                }
                let w =
                    func(Func::Ln, c.clone()).mul_by(pow(func(Func::Ln, (**b).clone()), int(-1)));
                self.equal(n, &tidy_expr(&w), depth)
            }
            g => self.equal(g, c, depth),
        }
    }

    /// Soluciones de `u(x) = w`.
    fn equal(&mut self, u: &Expr, w: &Expr, depth: usize) -> Option<Solutions> {
        if let Expr::Var(_) = u {
            return Some(Solutions {
                roots: vec![tidy_expr(w)],
                complete: true,
                complex: 0,
            });
        }
        self.zeros(&canonical(&u.clone().sub(w.clone())), depth + 1)
    }

    /// Valores que toma `u` en la región.
    fn spread(&self, u: &Expr) -> Option<[f64; 2]> {
        let [a, b] = self.region;
        let mut r = [f64::INFINITY, f64::NEG_INFINITY];
        for i in 0..=400 {
            let x = a + (b - a) * f64::from(i) / 400.0;
            let y = eval_const(u, &|n| (n == self.x).then_some(x)).ok()?;
            if y.is_finite() {
                r = [r[0].min(y), r[1].max(y)];
            }
        }
        (r[0] <= r[1]).then_some([r[0] - 1e-9, r[1] + 1e-9])
    }
}

impl Expr {
    fn mul_by(self, o: Expr) -> Expr {
        mul(vec![self, o])
    }
}

/// Sistema de dos ecuaciones `f = 0`, `g = 0`: se despeja la incógnita que
/// aparezca sola y se sustituye.
pub fn pair(f: &Expr, g: &Expr, vars: [&str; 2], region: [[f64; 2]; 2]) -> Option<Vec<[Expr; 2]>> {
    for (a, b) in [(f, g), (g, f)] {
        for k in [1, 0] {
            let (own, other) = (vars[k], vars[1 - k]);
            let Some(c) = coefs(a, own).filter(|c| c.len() == 2) else {
                continue;
            };
            if c[1].has_var(other) || !(1..=300).contains(&b.size()) {
                continue;
            }
            // own = −c₀/c₁
            let e = canonical(&neg(c[0].clone()).mul_by(pow(c[1].clone(), int(-1))));
            let h = canonical(&expand(&b.subst1(own, &e)));
            if h.is_zero() {
                return None;
            }
            let s = zeros(&h, other, region[1 - k]);
            if !s.complete {
                continue;
            }
            return Some(
                s.roots
                    .into_iter()
                    .map(|r| {
                        let v = tidy_expr(&expand(&e.subst1(other, &r)));
                        if k == 1 {
                            [r, v]
                        } else {
                            [v, r]
                        }
                    })
                    .collect(),
            );
        }
    }
    None
}

/// Expresiones sencillas que valen `x`: racionales, raíces y múltiplos de π.
pub fn guesses(x: f64, error: f64) -> Vec<Expr> {
    let tol = (8.0 * error).max(1e-10 * (1.0 + x.abs())).min(1e-6);
    let mut out = Vec::new();
    let rational = |y: f64, tol: f64, most: i64| {
        (1..=most).find_map(|d| {
            let n = (y * d as f64).round();
            (n.abs() < 1e6 && (n / d as f64 - y).abs() <= tol).then_some((n as i64, d))
        })
    };
    if let Some((n, d)) = rational(x, tol, 60) {
        out.push(Expr::rat(n, d));
    }
    if let Some((n, d)) = rational(x / std::f64::consts::PI, tol, 24) {
        if n != 0 {
            out.push(mul(vec![Expr::rat(n, d), Expr::Const(Const::Pi)]));
        }
    }
    // p ± √q
    for h in -12i64..=12 {
        let y = x - h as f64 / 2.0;
        if let Some((n, d)) = rational(y * y, 4.0 * tol * (1.0 + y.abs()), 36) {
            if n > 0 {
                let r = pow(Expr::rat(n, d), Expr::rat(1, 2));
                let s = if y < 0.0 { -1 } else { 1 };
                out.push(tidy_expr(&add(vec![Expr::rat(h, 2), mul(vec![int(s), r])])));
            }
        }
        if out.len() > 6 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parser::parse_expr, print::to_text};

    #[test]
    fn equations_are_inverted() {
        for (f, want, complete) in [
            ("x^2 - 2", "-sqrt(2), sqrt(2)", true),
            ("x^3 - 6x^2 + 11x - 6", "1, 2, 3", true),
            ("e^(2x) - 3e^x + 2", "0, ln(2)", true),
            ("ln(x) - 5", "e^5", true),
            ("sin(x) - 1/2", "-7π/6, π/6, 5π/6", false),
            ("cos(2x)", "-5π/4, -3π/4, -π/4, π/4, 3π/4, 5π/4", false),
            ("2^x - 8", "3", true),
            ("sqrt(x + 1) - 3", "8", true),
            ("sqrt(x + 1) + 3", "", true),
            ("|x - 1| - 2", "-1, 3", true),
            ("x + 1/x - 5/2", "1/2, 2", true),
            (
                "x^4 - 5x^2 + 6",
                "-sqrt(3), -sqrt(2), sqrt(2), sqrt(3)",
                true,
            ),
            ("x e^x", "0", true),
            ("x^2 + 1", "", true),
            ("sinh(x) - 1", "asinh(1)", true),
            ("x^2 - pi", "-sqrt(π), sqrt(π)", true),
            ("(x - 1)^(2/3) - 4", "-7, 9", true),
        ] {
            let e = parse_expr(f, &Default::default()).unwrap();
            let s = zeros(&e, "x", [-4.0, 4.0]);
            let t: Vec<String> = s.roots.iter().map(|e| to_text(e, false)).collect();
            assert_eq!((t.join(", ").as_str(), s.complete), (want, complete), "{f}");
        }
        let e = parse_expr("cos(x) - x", &Default::default()).unwrap();
        assert_eq!(zeros(&e, "x", [-4.0, 4.0]), Solutions::default());
    }

    #[test]
    fn a_system_is_solved_by_substitution() {
        let p = |s: &str| parse_expr(s, &Default::default()).unwrap();
        let r = [[-10.0, 10.0]; 2];
        let s = pair(&p("x^2 + y^2 - 25"), &p("x + y - 7"), ["x", "y"], r).unwrap();
        let t: Vec<String> = s.iter().map(|[a, b]| format!("{a},{b}")).collect();
        assert_eq!(t, ["3,4", "4,3"]);
    }
}
