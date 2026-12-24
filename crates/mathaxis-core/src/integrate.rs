//! Primitivas por reglas: tabla, sustitución, partes, fracciones simples y
//! trigonometría. Una primitiva solo se da por buena si al derivarla se recupera
//! el integrando.

use crate::{
    calculus::derive,
    expr::{sym, Const, Expr, Func, Sym},
    limit::{limit, Limit, Side},
    num::Num,
    parser::{is_inf, Range},
    program::{const_interval, eval_const},
    rational::{self, partial, ratio, Coefs},
    simplify::{
        add, canonical, display_order, expand, func, mul, poly_coefs, pow, tidy_expr, together,
    },
    steps::Step,
    strings::S,
};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    pub expr: Expr,
    pub steps: Vec<Step>,
    /// Con algunos valores de los parámetros la fórmula no está definida.
    pub partial: bool,
}

struct Search {
    x: Sym,
    budget: usize,
    depth: usize,
    steps: Vec<Step>,
    /// Integrandos en curso, para no dar vueltas.
    open: Vec<(Sym, Expr)>,
}

const MAX_DEPTH: usize = 14;

fn int(n: i64) -> Expr {
    Expr::int(n)
}
fn half() -> Expr {
    Expr::rat(1, 2)
}
fn sq(e: Expr) -> Expr {
    pow(e, int(2))
}
fn inv(e: Expr) -> Expr {
    pow(e, int(-1))
}
fn sqrt(e: Expr) -> Expr {
    pow(e, half())
}
fn exp(e: Expr) -> Expr {
    pow(Expr::Const(Const::E), e)
}
fn ln_abs(e: Expr) -> Expr {
    func(Func::Ln, func(Func::Abs, e))
}
fn minus(e: Expr) -> Expr {
    mul(vec![int(-1), e])
}

fn sign(e: &Expr) -> Option<bool> {
    let i = const_interval(e)?;
    if i.lo > 0.0 {
        Some(true)
    } else if i.hi < 0.0 {
        Some(false)
    } else {
        None
    }
}

/// Coeficientes en `x`, posiblemente con parámetros, de menor a mayor grado.
pub(crate) fn coefs(e: &Expr, x: &str) -> Option<Vec<Expr>> {
    if !e.has_var(x) {
        return Some(vec![e.clone()]);
    }
    let terms = match expand(e) {
        Expr::Add(v) => v,
        e => vec![e],
    };
    let mut out: Vec<Vec<Expr>> = Vec::new();
    for t in terms {
        let f = match t {
            Expr::Mul(v) => v,
            t => vec![t],
        };
        let (mut k, mut c) = (0usize, Vec::new());
        for f in f {
            match &f {
                f if !f.has_var(x) => c.push(f.clone()),
                Expr::Var(_) => k += 1,
                Expr::Pow(b, n) if matches!(&**b, Expr::Var(_)) => {
                    k += usize::try_from(n.as_int()?).ok().filter(|n| *n <= 24)?;
                }
                _ => return None,
            }
        }
        if out.len() <= k {
            out.resize(k + 1, Vec::new());
        }
        out[k].push(mul(c));
    }
    let mut out: Vec<Expr> = out.into_iter().map(|t| tidy_expr(&add(t))).collect();
    while out.len() > 1 && out.last().is_some_and(Expr::is_zero) {
        out.pop();
    }
    Some(out)
}

/// `a x + b` con `a` no nulo.
fn linear(e: &Expr, x: &str) -> Option<(Expr, Expr)> {
    let c = coefs(e, x)?;
    (c.len() == 2).then(|| (c[1].clone(), c[0].clone()))
}

/// `a x² + b x + c` con `a` no nulo.
fn quadratic(e: &Expr, x: &str) -> Option<(Expr, Expr, Expr)> {
    let c = coefs(e, x)?;
    (c.len() == 3).then(|| (c[2].clone(), c[1].clone(), c[0].clone()))
}

fn factors(e: &Expr) -> Vec<Expr> {
    match e {
        Expr::Mul(v) => v.clone(),
        e => vec![e.clone()],
    }
}

/// Cambia cada aparición de `g` por `u`, también dentro de sus potencias.
pub(crate) fn replace(e: &Expr, g: &Expr, u: &Expr) -> Expr {
    if e == g {
        return u.clone();
    }
    if let Expr::Pow(b, n) = e {
        if let Expr::Pow(gb, gn) = g {
            // g = b^m, e = b^n: e = u^(n/m).
            if gb == b {
                let q = tidy_expr(&mul(vec![(**n).clone(), inv((**gn).clone())]));
                let exact = q.as_int().is_some()
                    || **gb == Expr::Const(Const::E) && q.as_num().is_some_and(Num::is_exact);
                if exact {
                    return pow(u.clone(), q);
                }
                if **gb == Expr::Const(Const::E) {
                    // e^(k w + c) = u^k e^c
                    if let Expr::Add(t) = &**n {
                        let parts: Vec<Expr> = t
                            .iter()
                            .map(|t| exp(t.clone()))
                            .map(|p| replace(&p, g, u))
                            .collect();
                        return mul(parts);
                    }
                }
            }
        }
    }
    match e {
        Expr::Num(_) | Expr::Const(_) | Expr::Var(_) => e.clone(),
        e => canonical(&e.map(&mut |c| replace(c, g, u))),
    }
}

pub(crate) fn collect(e: &Expr, x: &str, out: &mut Vec<Expr>) {
    let mut push = |g: &Expr| {
        let trivial = matches!(g, Expr::Var(_)) || !g.has_var(x);
        if !trivial && !out.contains(g) {
            out.push(g.clone());
        }
    };
    match e {
        Expr::Fn(_, a) => {
            push(e);
            a.iter().for_each(&mut push);
        }
        Expr::Pow(b, n) => {
            push(e);
            push(b);
            push(n);
        }
        _ => {}
    }
    e.for_children(&mut |c| collect(c, x, out));
}

impl Search {
    fn x(&self) -> Expr {
        Expr::Var(self.x.clone())
    }

    /// Aplica una regla y anota el paso, que precede a los que necesita.
    fn rule(
        &mut self,
        rule: S,
        f: &Expr,
        with: Option<(Expr, Expr)>,
        go: impl FnOnce(&mut Self) -> Option<Expr>,
    ) -> Option<Expr> {
        let at = self.steps.len();
        self.steps.push(Step {
            depth: self.depth,
            rule: rule.into(),
            from: Some(f.clone()),
            to: int(0),
            with,
        });
        self.depth += 1;
        let r = go(self);
        self.depth -= 1;
        match &r {
            Some(e) => self.steps[at].to = display_order(e),
            None => self.steps.truncate(at),
        }
        r
    }

    fn go(&mut self, f: &Expr) -> Option<Expr> {
        let f = canonical(f);
        self.budget = self.budget.checked_sub(f.size())?;
        let key = (self.x.clone(), f.clone());
        if self.open.len() > MAX_DEPTH || self.open.contains(&key) {
            return None;
        }
        self.open.push(key);
        let r = self.attempt(&f);
        self.open.pop();
        r.filter(|e| e.size() < 2000)
    }

    fn attempt(&mut self, f: &Expr) -> Option<Expr> {
        let x = self.x.clone();
        if !f.has_var(&x) {
            let to = mul(vec![f.clone(), self.x()]);
            return self.rule(S::RuleConstant, f, None, |_| Some(to));
        }
        let (free, own): (Vec<Expr>, Vec<Expr>) =
            factors(f).into_iter().partition(|e| !e.has_var(&x));
        if !free.is_empty() {
            let rest = mul(own);
            let k = mul(free);
            return self.rule(S::RuleFactor, f, None, |s| Some(mul(vec![k, s.go(&rest)?])));
        }
        if let Expr::Add(v) = f {
            let sum = self.rule(S::RuleSum, f, None, |s| {
                let t: Option<Vec<Expr>> = v.iter().map(|t| s.go(t)).collect();
                Some(add(t?))
            });
            if sum.is_some() {
                return sum;
            }
        }
        if let Some((rule, to)) = self.table(f) {
            return self.rule(rule, f, None, |_| Some(to));
        }
        if let Some(e) = self.fractions(f) {
            return Some(e);
        }
        if let Some(e) = self.trigonometric(f) {
            return Some(e);
        }
        if let Some(e) = self.substitute(f) {
            return Some(e);
        }
        if let Some(e) = self.over_root(f) {
            return Some(e);
        }
        if let Some(e) = self.parts(f) {
            return Some(e);
        }
        for g in [expand(f), canonical(&together(f))] {
            if g != *f && g.size() < 400 {
                let e = self.rule(S::RuleRewrite, f, Some((f.clone(), g.clone())), |s| {
                    s.go(&g)
                });
                if e.is_some() {
                    return e;
                }
            }
        }
        self.half_angle(f)
    }

    // --- Tabla -------------------------------------------------------------

    fn table(&self, f: &Expr) -> Option<(S, Expr)> {
        let x = &*self.x;
        let vx = self.x();
        let over = |a: &Expr, e: Expr| mul(vec![inv(a.clone()), e]);
        match f {
            Expr::Var(_) => Some((S::RulePower, mul(vec![half(), sq(vx)]))),
            Expr::Pow(b, n) if !n.has_var(x) => {
                if let Some((a, _)) = linear(b, x) {
                    if n.as_int() == Some(-1) {
                        return Some((S::RuleLog, over(&a, ln_abs((**b).clone()))));
                    }
                    let m = add(vec![(**n).clone(), int(1)]);
                    let e = pow((**b).clone(), m.clone());
                    return Some((S::RulePower, mul(vec![inv(a), inv(m), e])));
                }
                if let Expr::Fn(g, u) = &**b {
                    let (a, _) = linear(&u[0], x)?;
                    let u = u[0].clone();
                    let quarter = mul(vec![Expr::rat(1, 4), Expr::Const(Const::Pi)]);
                    let turn = |s: Expr| func(Func::Tan, s);
                    let e = match (g, n.as_int()?) {
                        (Func::Cos, -2) => turn(u),
                        (Func::Sin, -2) => minus(inv(turn(u))),
                        (Func::Tan, 2) => add(vec![turn(u.clone()), minus(u)]),
                        (Func::Sin, -1) => ln_abs(turn(mul(vec![half(), u]))),
                        (Func::Cos, -1) => ln_abs(turn(add(vec![mul(vec![half(), u]), quarter]))),
                        (Func::Tan, -1) => ln_abs(func(Func::Sin, u)),
                        (Func::Cosh, -2) => func(Func::Tanh, u),
                        (Func::Sinh, -2) => minus(inv(func(Func::Tanh, u))),
                        (Func::Tanh, 2) => add(vec![u.clone(), minus(func(Func::Tanh, u))]),
                        _ => return None,
                    };
                    return Some((S::RuleTable, over(&a, e)));
                }
                let q = quadratic(b, x)?;
                let (rule, e) = match n.as_num()? {
                    Num::Rat(-1, 1) => (S::RuleTable, self.over_quadratic(&q)?),
                    Num::Rat(-1, 2) => (S::RuleTable, self.over_sqrt(&q)?),
                    Num::Rat(1, 2) => {
                        // ∫√q = (2ax+b)/(4a) √q + (4ac−b²)/(8a) ∫1/√q
                        let (a, b1, c) = &q;
                        let slope = add(vec![mul(vec![int(2), a.clone(), vx]), b1.clone()]);
                        let d = delta(&q);
                        let _ = c;
                        let first = mul(vec![Expr::rat(1, 4), inv(a.clone()), slope, f.clone()]);
                        let rest = mul(vec![
                            Expr::rat(1, 8),
                            inv(a.clone()),
                            d,
                            self.over_sqrt(&q)?,
                        ]);
                        (S::RuleRoot, add(vec![first, rest]))
                    }
                    _ => return None,
                };
                Some((rule, e))
            }
            Expr::Pow(b, u) if !b.has_var(x) => {
                if let Some((a, _)) = linear(u, x) {
                    let k = func(Func::Ln, (**b).clone());
                    return Some((S::RuleExp, mul(vec![f.clone(), inv(a), inv(k)])));
                }
                // e^(−a x² + b x + c): campana de Gauss.
                let (a, b1, c) = quadratic(u, x)?;
                if **b != Expr::Const(Const::E) || sign(&a) == Some(true) {
                    return None;
                }
                let a = tidy_expr(&minus(a));
                let r = sqrt(a.clone());
                let shift = add(vec![
                    mul(vec![sq(b1.clone()), inv(a.clone()), Expr::rat(1, 4)]),
                    c,
                ]);
                let arg = add(vec![
                    mul(vec![r.clone(), vx]),
                    mul(vec![Expr::rat(-1, 2), b1, inv(r.clone())]),
                ]);
                let e = mul(vec![
                    half(),
                    sqrt(Expr::Const(Const::Pi)),
                    inv(r),
                    exp(tidy_expr(&shift)),
                    func(Func::Erf, tidy_expr(&arg)),
                ]);
                Some((S::RuleGauss, e))
            }
            Expr::Fn(g, u) if u.len() == 1 => {
                let (a, _) = linear(&u[0], x)?;
                let u = u[0].clone();
                let own = |g| func(g, u.clone());
                let u2 = || sq(u.clone());
                let one = || int(1);
                let with_u = |e: Expr| add(vec![mul(vec![u.clone(), f.clone()]), e]);
                let log = |b: i64| {
                    let l = add(vec![
                        mul(vec![u.clone(), ln_abs(u.clone())]),
                        minus(u.clone()),
                    ]);
                    // El logaritmo ya exige un argumento positivo.
                    let l = l.map(&mut |e| strip_abs(e));
                    mul(vec![l, inv(func(Func::Ln, int(b)))])
                };
                let (rule, e) = match g {
                    Func::Sin => (S::RuleTable, minus(own(Func::Cos))),
                    Func::Cos => (S::RuleTable, own(Func::Sin)),
                    Func::Tan => (S::RuleTable, minus(ln_abs(own(Func::Cos)))),
                    Func::Sinh => (S::RuleTable, own(Func::Cosh)),
                    Func::Cosh => (S::RuleTable, own(Func::Sinh)),
                    Func::Tanh => (S::RuleTable, func(Func::Ln, own(Func::Cosh))),
                    Func::Ln => (
                        S::RuleParts,
                        add(vec![mul(vec![u.clone(), f.clone()]), minus(u.clone())]),
                    ),
                    Func::Log => (S::RuleParts, log(10)),
                    Func::Log2 => (S::RuleParts, log(2)),
                    Func::Asin => (S::RuleParts, with_u(sqrt(add(vec![one(), minus(u2())])))),
                    Func::Acos => (
                        S::RuleParts,
                        with_u(minus(sqrt(add(vec![one(), minus(u2())])))),
                    ),
                    Func::Atan => (
                        S::RuleParts,
                        with_u(mul(vec![
                            Expr::rat(-1, 2),
                            func(Func::Ln, add(vec![one(), u2()])),
                        ])),
                    ),
                    Func::Asinh => (S::RuleParts, with_u(minus(sqrt(add(vec![one(), u2()]))))),
                    Func::Acosh => (S::RuleParts, with_u(minus(sqrt(add(vec![u2(), int(-1)]))))),
                    Func::Atanh => (
                        S::RuleParts,
                        with_u(mul(vec![
                            half(),
                            func(Func::Ln, add(vec![one(), minus(u2())])),
                        ])),
                    ),
                    Func::Erf => (
                        S::RuleParts,
                        with_u(mul(vec![
                            pow(Expr::Const(Const::Pi), Expr::rat(-1, 2)),
                            exp(minus(u2())),
                        ])),
                    ),
                    Func::Abs => (S::RuleTable, mul(vec![half(), u.clone(), f.clone()])),
                    Func::Sign => (S::RuleTable, own(Func::Abs)),
                    _ => return None,
                };
                Some((rule, mul(vec![inv(a), e])))
            }
            Expr::Mul(v) if v.len() == 2 => {
                // e^(ax+b) sin(cx+d)
                let (e, g) = match (&v[0], &v[1]) {
                    (e @ Expr::Pow(b, _), g @ Expr::Fn(..)) if **b == Expr::Const(Const::E) => {
                        (e, g)
                    }
                    _ => return None,
                };
                let (Expr::Pow(_, p), Expr::Fn(k @ (Func::Sin | Func::Cos), u)) = (e, g) else {
                    return None;
                };
                let (a, _) = linear(p, x)?;
                let (c, _) = linear(&u[0], x)?;
                let (s, o) = (func(Func::Sin, u[0].clone()), func(Func::Cos, u[0].clone()));
                let body = if *k == Func::Sin {
                    add(vec![
                        mul(vec![a.clone(), s]),
                        minus(mul(vec![c.clone(), o])),
                    ])
                } else {
                    add(vec![mul(vec![a.clone(), o]), mul(vec![c.clone(), s])])
                };
                let d = tidy_expr(&add(vec![sq(a), sq(c)]));
                Some((S::RuleCyclic, mul(vec![inv(d), e.clone(), body])))
            }
            _ => None,
        }
    }

    /// ∫ dx / (a x² + b x + c)
    fn over_quadratic(&self, q: &(Expr, Expr, Expr)) -> Option<Expr> {
        let d = delta(q);
        let slope = tidy_expr(&add(vec![
            mul(vec![int(2), q.0.clone(), self.x()]),
            q.1.clone(),
        ]));
        if d.is_zero() {
            return Some(mul(vec![int(-2), inv(slope)]));
        }
        if sign(&d) == Some(false) || negative_square(&d) {
            let s = tidy_expr(&sqrt(minus(d)));
            // Ambos con coeficiente principal 1: solo cambia la constante.
            let k = inv(mul(vec![int(2), q.0.clone()]));
            let side =
                |s: Expr| tidy_expr(&expand(&mul(vec![k.clone(), add(vec![slope.clone(), s])])));
            let (up, down) = (side(minus(s.clone())), side(s.clone()));
            return Some(mul(vec![inv(s), ln_abs(mul(vec![up, inv(down)]))]));
        }
        let s = tidy_expr(&sqrt(d));
        let arg = tidy_expr(&expand(&mul(vec![slope, inv(s.clone())])));
        Some(mul(vec![int(2), inv(s), func(Func::Atan, arg)]))
    }

    /// ∫ dx / √(a x² + b x + c)
    fn over_sqrt(&self, q: &(Expr, Expr, Expr)) -> Option<Expr> {
        let (a, b, c) = q;
        let slope = tidy_expr(&add(vec![
            mul(vec![int(2), a.clone(), self.x()]),
            b.clone(),
        ]));
        let d = delta(q);
        if sign(a) == Some(false) || negative_square(a) {
            let r = tidy_expr(&sqrt(minus(d)));
            let arg = tidy_expr(&expand(&mul(vec![slope, inv(r)])));
            let k = inv(sqrt(minus(a.clone())));
            return Some(minus(mul(vec![k, func(Func::Asin, arg)])));
        }
        let ra = sqrt(a.clone());
        if sign(&d) == Some(true) {
            let arg = tidy_expr(&expand(&mul(vec![slope, inv(sqrt(d))])));
            return Some(mul(vec![inv(ra), func(Func::Asinh, arg)]));
        }
        let root = sqrt(add(vec![
            mul(vec![a.clone(), sq(self.x())]),
            mul(vec![b.clone(), self.x()]),
            c.clone(),
        ]));
        let arg = add(vec![mul(vec![int(2), ra.clone(), root]), slope]);
        Some(mul(vec![inv(ra), ln_abs(arg)]))
    }

    // --- Funciones racionales ------------------------------------------------

    fn fractions(&mut self, f: &Expr) -> Option<Expr> {
        let x = self.x.clone();
        let (n, d) = ratio(f, &x)?;
        if d.len() < 2 {
            let g = rational::to_expr(&n, &self.x());
            return (g != *f)
                .then(|| {
                    self.rule(S::RuleRewrite, f, Some((f.clone(), g.clone())), |s| {
                        s.go(&g)
                    })
                })
                .flatten();
        }
        let (whole, parts) = partial(&n, &d)?;
        let v = self.x();
        let mut out = Vec::new();
        if !whole.is_empty() {
            out.push(rational::to_expr(&whole, &v));
        }
        for p in &parts {
            out.push(mul(vec![
                rational::to_expr(&p.num, &v),
                pow(rational::to_expr(&p.den, &v), int(-i64::from(p.n))),
            ]));
        }
        let single = whole.is_empty() && parts.len() == 1;
        let shown = Expr::Add(out);
        let rule = if single {
            S::RuleRational
        } else {
            S::RuleFractions
        };
        let with = (!single).then(|| (f.clone(), shown));
        self.rule(rule, f, with, |s| {
            let mut t = Vec::new();
            for (i, c) in whole.iter().enumerate() {
                let k = i as i64 + 1;
                t.push(mul(vec![
                    Expr::Num(*c),
                    Expr::rat(1, k),
                    pow(s.x(), int(k)),
                ]));
            }
            for p in &parts {
                let from = mul(vec![
                    rational::to_expr(&p.num, &v),
                    pow(rational::to_expr(&p.den, &v), int(-i64::from(p.n))),
                ]);
                let e = s.simple(&p.num, &p.den, p.n)?;
                if !single {
                    s.rule(S::RuleRational, &from, None, |_| Some(e.clone()));
                }
                t.push(e);
            }
            Some(add(t))
        })
    }

    /// ∫ num / den^n con `den` irreducible.
    fn simple(&self, num: &Coefs, den: &Coefs, n: u32) -> Option<Expr> {
        let x = self.x();
        let m = i64::from(n);
        let at = |c: &Coefs, i: usize| c.get(i).copied().unwrap_or(Num::ZERO);
        let e = rational::to_expr(den, &x);
        if den.len() == 2 {
            let k = Expr::Num(num[0].mul(den[1].recip()));
            return Some(if n == 1 {
                mul(vec![k, ln_abs(e)])
            } else {
                mul(vec![k, Expr::rat(-1, m - 1), pow(e, int(1 - m))])
            });
        }
        if den.len() == 3 {
            // p x + q = p/(2a) · den' + r
            let (a, b, c) = (den[2], den[1], den[0]);
            let half = at(num, 1).mul(a.mul(Num::int(2)).recip());
            let r = at(num, 0).add(half.mul(b).neg());
            let first = if n == 1 {
                mul(vec![Expr::Num(half), ln_abs(e.clone())])
            } else {
                mul(vec![
                    Expr::Num(half),
                    Expr::rat(-1, m - 1),
                    pow(e.clone(), int(1 - m)),
                ])
            };
            let q = (Expr::Num(a), Expr::Num(b), Expr::Num(c));
            let d = a.mul(c).mul(Num::int(4)).add(b.mul(b).neg());
            let slope = add(vec![
                mul(vec![Expr::Num(a.mul(Num::int(2))), x.clone()]),
                Expr::Num(b),
            ]);
            let mut acc = self.over_quadratic(&q)?;
            for k in 2..=m {
                let w = d.mul(Num::int(k - 1)).recip();
                acc = add(vec![
                    mul(vec![
                        Expr::Num(w),
                        slope.clone(),
                        pow(e.clone(), int(1 - k)),
                    ]),
                    mul(vec![
                        Expr::Num(w.mul(a).mul(Num::int(2 * (2 * k - 3)))),
                        acc,
                    ]),
                ]);
            }
            return Some(add(vec![first, mul(vec![Expr::Num(r), acc])]));
        }
        if n != 1 {
            return None;
        }
        // k · den'/den
        let dd = rational::derivative(den);
        if num.len() == dd.len() {
            let k = num.last()?.mul(dd.last()?.recip());
            if rational::plus(num, &dd, k.neg())?.is_empty() {
                return Some(mul(vec![Expr::Num(k), ln_abs(e)]));
            }
        }
        // x⁴ + p x² + q, factorizado con radicales.
        if den.len() != 5 || !den[1].is_zero() || !den[3].is_zero() {
            return None;
        }
        let lead = den[4].recip();
        let (p, q) = (den[2].mul(lead), den[0].mul(lead));
        let c: Vec<Expr> = (0..4).map(|i| Expr::Num(at(num, i).mul(lead))).collect();
        let half_e = half();
        let quad = |up1: Expr, up0: Expr, b: Expr, c: Expr| -> Option<Expr> {
            // ∫ (up1 x + up0)/(x² + b x + c)
            let den = add(vec![
                sq(x.clone()),
                mul(vec![b.clone(), x.clone()]),
                c.clone(),
            ]);
            let r = tidy_expr(&add(vec![
                up0,
                minus(mul(vec![half_e.clone(), up1.clone(), b.clone()])),
            ]));
            let k = tidy_expr(&mul(vec![half_e.clone(), up1]));
            let atan = self.over_quadratic(&(int(1), b, c))?;
            Some(add(vec![mul(vec![k, ln_abs(den)]), mul(vec![r, atan])]))
        };
        let s = tidy_expr(&sqrt(Expr::Num(q)));
        let gap = tidy_expr(&add(vec![mul(vec![int(2), s.clone()]), Expr::Num(p.neg())]));
        if !q.is_neg() && sign(&gap) == Some(true) {
            let r = tidy_expr(&sqrt(gap));
            let sum0 = mul(vec![c[0].clone(), inv(s.clone())]);
            let d1 = mul(vec![
                add(vec![c[2].clone(), minus(sum0.clone())]),
                inv(r.clone()),
            ]);
            let d0 = mul(vec![
                add(vec![
                    c[1].clone(),
                    minus(mul(vec![s.clone(), c[3].clone()])),
                ]),
                inv(r.clone()),
            ]);
            let mid = |a: &Expr, b: &Expr, k: i64| {
                tidy_expr(&mul(vec![
                    half_e.clone(),
                    add(vec![a.clone(), mul(vec![int(k), b.clone()])]),
                ]))
            };
            let first = quad(
                mid(&c[3], &d1, -1),
                mid(&sum0, &d0, -1),
                r.clone(),
                s.clone(),
            )?;
            let other = quad(mid(&c[3], &d1, 1), mid(&sum0, &d0, 1), minus(r), s)?;
            return Some(add(vec![first, other]));
        }
        // Raíces reales en x²: (x² − u)(x² − v).
        let us = rational::quadratic(Num::ONE, p, q);
        let (u, v) = (us[0].clone(), us[1].clone());
        if u.has_var("i") {
            return None;
        }
        let w = tidy_expr(&inv(add(vec![u.clone(), minus(v.clone())])));
        let piece = |u: &Expr, k: i64| {
            let up1 = add(vec![mul(vec![c[3].clone(), u.clone()]), c[1].clone()]);
            let up0 = add(vec![mul(vec![c[2].clone(), u.clone()]), c[0].clone()]);
            let k = mul(vec![int(k), w.clone()]);
            quad(
                tidy_expr(&mul(vec![k.clone(), up1])),
                tidy_expr(&mul(vec![k, up0])),
                int(0),
                tidy_expr(&minus(u.clone())),
            )
        };
        Some(add(vec![piece(&u, 1)?, piece(&v, -1)?]))
    }

    // --- Raíces de polinomios de segundo grado --------------------------------

    /// ∫ P(x) q^(±1/2) dx = Q(x) √q + k ∫ dx/√q
    fn over_root(&mut self, f: &Expr) -> Option<Expr> {
        let x = self.x.clone();
        let mut poly = Vec::new();
        let mut root = None;
        for g in factors(f) {
            match &g {
                Expr::Pow(b, n) if matches!(n.as_num(), Some(Num::Rat(p, 2)) if p.abs() < 8) => {
                    if root.replace(((**b).clone(), n.as_num()?)).is_some() {
                        return None;
                    }
                }
                _ => poly.push(g),
            }
        }
        let (q, n) = root?;
        let qc = poly_coefs(&q, &x).filter(|c| c.len() == 3)?;
        let mut p = poly_coefs(&mul(poly), &x)?;
        // Todo sobre √q: P q^((n+1)/2).
        let Num::Rat(up, _) = n else { return None };
        if up < -1 || p.is_empty() {
            return None;
        }
        p = rational::times(&p, &rational::power(&qc, ((up + 1) / 2) as u32)?)?;
        if p.len() < 2 {
            return None;
        }
        // Q' q + Q q'/2 + k = P, de mayor a menor grado.
        let deg = p.len() - 1;
        let at = |c: &[Num], i: usize| c.get(i).copied().unwrap_or(Num::ZERO);
        let mut big = vec![Num::ZERO; deg];
        let mut rest = p.clone();
        rest.resize(deg + 1, Num::ZERO);
        for j in (0..deg).rev() {
            // x^j aporta a x^(j+1): (j + 1) a.
            let lead = qc[2].mul(Num::int(j as i64 + 1));
            let c = rest[j + 1].mul(lead.recip());
            big[j] = c;
            let jn = Num::int(j as i64);
            rest[j + 1] = Num::ZERO;
            let b = qc[1].mul(jn.add(Num::ratio(1, 2))).mul(c);
            rest[j] = rest[j].add(b.neg());
            if j > 0 {
                rest[j - 1] = rest[j - 1].add(qc[0].mul(jn).mul(c).neg());
            }
        }
        let k = at(&rest, 0);
        if big.iter().chain([&k]).any(|c| !c.is_exact()) {
            return None;
        }
        let v = self.x();
        let base = rational::to_expr(&qc, &v);
        let first = mul(vec![rational::to_expr(&big, &v), sqrt(base)]);
        let q = (Expr::Num(qc[2]), Expr::Num(qc[1]), Expr::Num(qc[0]));
        let tail = if k.is_zero() {
            int(0)
        } else {
            mul(vec![Expr::Num(k), self.over_sqrt(&q)?])
        };
        let to = add(vec![first, tail]);
        self.rule(S::RuleRoot, f, None, |_| Some(to))
    }

    // --- Sustitución ----------------------------------------------------------

    fn substitute(&mut self, f: &Expr) -> Option<Expr> {
        let x = self.x.clone();
        let mut list = Vec::new();
        collect(f, &x, &mut list);
        list.retain(|g| g != f || matches!(g, Expr::Pow(..)));
        list.sort_by_key(|g| std::cmp::Reverse(g.size()));
        // Las raíces primero: `u = √(a x + b)` deja una función racional.
        let mut roots: Vec<Expr> = Vec::new();
        for g in &list {
            if let Expr::Pow(b, n) = g {
                if let Some(Num::Rat(_, q @ 2..)) = n.as_num() {
                    let r = pow((**b).clone(), Expr::rat(1, q));
                    if b.has_var(&x) && !roots.contains(&r) && r != *f {
                        roots.push(r);
                    }
                }
            }
        }
        list.retain(|g| !roots.contains(g));
        roots.append(&mut list);
        let mut list = roots;
        list.truncate(14);
        let name = ["u", "w", "s", "p", "q"]
            .into_iter()
            .find(|n| **n != *x && !f.has_var(n) && !self.open.iter().any(|o| &*o.0 == *n))?;
        let u = Expr::var(name);
        for g in list {
            let Ok(dg) = derive(&g, &x) else { continue };
            let dg = tidy_expr(&dg);
            if dg.is_zero() || dg.size() > 120 {
                continue;
            }
            let h = mul(vec![f.clone(), inv(dg)]);
            let mut h = replace(&canonical(&h), &g, &u);
            if h.has_var(&x) {
                h = replace(
                    &tidy_expr(&mul(vec![f.clone(), inv(tidy_expr(&derive(&g, &x).ok()?))])),
                    &g,
                    &u,
                );
            }
            if h.has_var(&x) {
                let Some(back) = self.solve_for(&g, &u) else {
                    continue;
                };
                h = back(&h);
                if h.has_var(&x) {
                    continue;
                }
            }
            let h = tidy_expr(&h);
            // El cambio tiene que simplificar algo.
            if h.size() > 2 * f.size() + 6 {
                continue;
            }
            let r = self.rule(S::RuleSubstitution, f, Some((u.clone(), g.clone())), |s| {
                let old = std::mem::replace(&mut s.x, sym(name));
                let r = s.go(&h);
                s.x = old;
                Some(canonical(&r?.subst1(name, &g)))
            });
            if r.is_some() {
                return r;
            }
        }
        None
    }

    /// Cómo escribir lo que quede de `x` en función de `u = g(x)`.
    #[allow(clippy::type_complexity)]
    fn solve_for(&self, g: &Expr, u: &Expr) -> Option<Box<dyn Fn(&Expr) -> Expr>> {
        let x = self.x.clone();
        if let Expr::Fn(Func::Ln, a) = g {
            let (a, b) = linear(&a[0], &x)?;
            let e = mul(vec![inv(a), add(vec![exp(u.clone()), minus(b)])]);
            return Some(Box::new(move |h| canonical(&h.subst1(&x, &e))));
        }
        let (base, n) = match g {
            Expr::Pow(b, n) if matches!(n.as_num(), Some(Num::Rat(1, k)) if k > 1) => {
                ((**b).clone(), n.as_num()?.recip())
            }
            g => (g.clone(), Num::ONE),
        };
        let value = pow(u.clone(), Expr::Num(n));
        if let Some((a, b)) = linear(&base, &x) {
            let e = mul(vec![inv(a), add(vec![value, minus(b)])]);
            return Some(Box::new(move |h| canonical(&h.subst1(&x, &e))));
        }
        let (a, b, c) = quadratic(&base, &x)?;
        if !b.is_zero() {
            return None;
        }
        // Solo potencias pares: x² = (value − c)/a.
        let e = mul(vec![inv(a), add(vec![value, minus(c)])]);
        Some(Box::new(move |h| {
            fn even(h: &Expr, x: &str, e: &Expr) -> Expr {
                match h {
                    Expr::Pow(b, n)
                        if matches!(&**b, Expr::Var(v) if &**v == x)
                            && n.as_int().is_some_and(|n| n % 2 == 0) =>
                    {
                        pow(e.clone(), Expr::int(n.as_int().unwrap_or(0) / 2))
                    }
                    h => h.map(&mut |c| even(c, x, e)),
                }
            }
            canonical(&even(h, &x, &e))
        }))
    }

    // --- Partes ----------------------------------------------------------------

    fn parts(&mut self, f: &Expr) -> Option<Expr> {
        let x = self.x.clone();
        let v = factors(f);
        let hard = |e: &Expr| {
            let base = match e {
                Expr::Pow(b, n) if n.as_int().is_some_and(|n| n > 0) => b,
                e => e,
            };
            matches!(
                base,
                Expr::Fn(
                    Func::Ln
                        | Func::Log
                        | Func::Log2
                        | Func::Asin
                        | Func::Acos
                        | Func::Atan
                        | Func::Asinh
                        | Func::Acosh
                        | Func::Atanh
                        | Func::Erf,
                    _
                )
            )
        };
        let easy = |e: &Expr| match e {
            Expr::Pow(b, _) if **b == Expr::Const(Const::E) || !b.has_var(&x) => true,
            Expr::Fn(g, _) => matches!(
                g,
                Func::Sin | Func::Cos | Func::Sinh | Func::Cosh | Func::Tan | Func::Tanh
            ),
            Expr::Pow(b, _) => matches!(&**b, Expr::Fn(..)),
            _ => false,
        };
        let (mut first, mut rest): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(hard);
        if first.is_empty() {
            (rest, first) = v.iter().cloned().partition(easy);
            if first.is_empty() || rest.is_empty() {
                return None;
            }
            // Solo polinomios bajan de grado al derivar.
            coefs(&mul(first.clone()), &x)?;
        }
        let (a, b) = (mul(first), mul(rest));
        let da = tidy_expr(&derive(&a, &x).ok()?);
        self.rule(S::RuleParts, f, Some((a.clone(), b.clone())), |s| {
            let v = s.go(&b)?;
            let left = s.go(&tidy_expr(&mul(vec![v.clone(), da])))?;
            Some(add(vec![mul(vec![a, v]), minus(left)]))
        })
    }

    // --- Trigonometría ----------------------------------------------------------

    fn trigonometric(&mut self, f: &Expr) -> Option<Expr> {
        let x = self.x.clone();
        // Factores: potencias enteras de senos, cosenos y tangentes.
        let mut list: Vec<(Func, Expr, i64)> = Vec::new();
        for g in factors(f) {
            let (b, n) = match &g {
                Expr::Pow(b, n) => ((**b).clone(), n.as_int()?),
                g => (g.clone(), 1),
            };
            match b {
                Expr::Fn(k @ (Func::Sin | Func::Cos | Func::Tan), u) => {
                    list.push((k, u[0].clone(), n))
                }
                _ => return None,
            }
        }
        let u = list[0].1.clone();
        let (a, _) = linear(&u, &x)?;
        if list.iter().any(|l| l.1 != u) {
            return self.product_to_sum(f, &list);
        }
        let (mut m, mut n) = (0, 0);
        for (k, _, e) in &list {
            match k {
                Func::Sin => m += e,
                Func::Cos => n += e,
                _ => {
                    m += e;
                    n -= e;
                }
            }
        }
        if m > 0 && n < 0 && m + n <= 0 && (m + n) % 2 == 0 && !(m == -n && m > 2) {
            // tan^m sec^k con k par: la diferencial es sec².
            let t = func(Func::Tan, u.clone());
            if m + n == 0 {
                let to = mul(vec![inv(a), add(vec![t, minus(u)])]);
                return self.rule(S::RuleTable, f, None, |_| Some(to));
            }
            let name = if &*x == "u" { "w" } else { "u" };
            let w = Expr::var(name);
            let body = mul(vec![
                pow(w.clone(), int(m)),
                pow(add(vec![int(1), sq(w.clone())]), int(-(m + n) / 2 - 1)),
            ]);
            return self.rule(S::RuleSubstitution, f, Some((w, t.clone())), |z| {
                let old = std::mem::replace(&mut z.x, sym(name));
                let r = z.go(&expand(&body));
                z.x = old;
                Some(mul(vec![inv(a), r?.subst1(name, &t)]))
            });
        }
        let (s, c) = (func(Func::Sin, u.clone()), func(Func::Cos, u.clone()));
        let t = func(Func::Tan, u.clone());
        if m == -n && m > 2 {
            // tanⁿ = tanⁿ⁻² (sec² − 1)
            return self.rule(S::RuleReduction, f, None, |z| {
                let r = z.go(&pow(t.clone(), int(m - 2)))?;
                Some(add(vec![
                    mul(vec![inv(a), Expr::rat(1, m - 1), pow(t, int(m - 1))]),
                    minus(r),
                ]))
            });
        }
        if m.abs() + n.abs() > 24 {
            return None;
        }
        let odd = |k: i64| k > 0 && k % 2 == 1;
        if (odd(m) || odd(n)) && !(m == 1 && n == 0 || m == 0 && n == 1) {
            // Con el factor impar se forma la diferencial del otro.
            let (up, stay, g, k) = if odd(m) {
                (m, n, c, minus(inv(a)))
            } else {
                (n, m, s, inv(a))
            };
            let name = if &*x == "u" { "w" } else { "u" };
            let w = Expr::var(name);
            let body = mul(vec![
                pow(add(vec![int(1), minus(sq(w.clone()))]), int((up - 1) / 2)),
                pow(w.clone(), int(stay)),
            ]);
            return self.rule(S::RuleSubstitution, f, Some((w, g.clone())), |z| {
                let old = std::mem::replace(&mut z.x, sym(name));
                let r = z.go(&expand(&body));
                z.x = old;
                Some(mul(vec![k, r?.subst1(name, &g)]))
            });
        }
        if m >= 0 && n >= 0 && m + n >= 2 {
            // sin² = (1 − cos 2u)/2, cos² = (1 + cos 2u)/2
            let c2 = func(Func::Cos, canonical(&expand(&mul(vec![int(2), u.clone()]))));
            let part = |k: i64, e: i64| {
                pow(
                    mul(vec![
                        half(),
                        add(vec![int(1), mul(vec![int(k), c2.clone()])]),
                    ]),
                    int(e / 2),
                )
            };
            let g = expand(&mul(vec![part(-1, m), part(1, n)]));
            return self.rule(S::RuleHalfAngle, f, Some((f.clone(), g.clone())), |z| {
                z.go(&g)
            });
        }
        if m == 0 && n < -2 {
            // secᵏ, con k = −n.
            let k = -n;
            return self.rule(S::RuleReduction, f, None, |z| {
                let r = z.go(&pow(c.clone(), int(2 - k)))?;
                Some(add(vec![
                    mul(vec![inv(a), Expr::rat(1, k - 1), s, pow(c, int(1 - k))]),
                    mul(vec![Expr::rat(k - 2, k - 1), r]),
                ]))
            });
        }
        if n == 0 && m < -2 {
            let k = -m;
            return self.rule(S::RuleReduction, f, None, |z| {
                let r = z.go(&pow(s.clone(), int(2 - k)))?;
                Some(add(vec![
                    mul(vec![inv(a), Expr::rat(-1, k - 1), c, pow(s, int(1 - k))]),
                    mul(vec![Expr::rat(k - 2, k - 1), r]),
                ]))
            });
        }
        None
    }

    fn product_to_sum(&mut self, f: &Expr, list: &[(Func, Expr, i64)]) -> Option<Expr> {
        let [(f1, u, 1), (f2, v, 1)] = list else {
            return None;
        };
        let cos = |k: i64| {
            func(
                Func::Cos,
                tidy_expr(&add(vec![u.clone(), mul(vec![int(k), v.clone()])])),
            )
        };
        let sin = |k: i64| {
            func(
                Func::Sin,
                tidy_expr(&add(vec![u.clone(), mul(vec![int(k), v.clone()])])),
            )
        };
        let g = match (f1, f2) {
            (Func::Sin, Func::Sin) => add(vec![cos(-1), minus(cos(1))]),
            (Func::Cos, Func::Cos) => add(vec![cos(-1), cos(1)]),
            (Func::Sin, Func::Cos) => add(vec![sin(1), sin(-1)]),
            (Func::Cos, Func::Sin) => add(vec![sin(1), minus(sin(-1))]),
            _ => return None,
        };
        let g = expand(&mul(vec![half(), g]));
        self.rule(S::RuleProductSum, f, Some((f.clone(), g.clone())), |z| {
            z.go(&g)
        })
    }

    /// `t = tan(u/2)` convierte cualquier cociente de senos y cosenos en racional.
    fn half_angle(&mut self, f: &Expr) -> Option<Expr> {
        let x = self.x.clone();
        let mut args: Vec<Expr> = Vec::new();
        fn scan(e: &Expr, x: &str, out: &mut Vec<Expr>) {
            if let Expr::Fn(Func::Sin | Func::Cos | Func::Tan, a) = e {
                if a[0].has_var(x) && !out.contains(&a[0]) {
                    out.push(a[0].clone());
                }
            }
            e.for_children(&mut |c| scan(c, x, out));
        }
        scan(f, &x, &mut args);
        let [u] = &args[..] else { return None };
        let (a, _) = linear(u, &x)?;
        let name = if &*x == "t" { "w" } else { "t" };
        if f.has_var(name) {
            return None;
        }
        let t = Expr::var(name);
        let one = add(vec![int(1), sq(t.clone())]);
        let s = mul(vec![int(2), t.clone(), inv(one.clone())]);
        let c = mul(vec![
            add(vec![int(1), minus(sq(t.clone()))]),
            inv(one.clone()),
        ]);
        let mut g = replace(f, &func(Func::Sin, u.clone()), &s);
        g = replace(&g, &func(Func::Cos, u.clone()), &c);
        g = replace(&g, &func(Func::Tan, u.clone()), &mul(vec![s, inv(c)]));
        if g.has_var(&x) {
            return None;
        }
        let g = mul(vec![g, int(2), inv(one), inv(a)]);
        ratio(&g, name)?;
        let back = func(Func::Tan, canonical(&expand(&mul(vec![half(), u.clone()]))));
        self.rule(S::RuleHalfTangent, f, Some((t, back.clone())), |z| {
            let old = std::mem::replace(&mut z.x, sym(name));
            let r = z.go(&tidy_expr(&g));
            z.x = old;
            Some(canonical(&r?.subst1(name, &back)))
        })
    }
}

/// 4ac − b²
fn delta((a, b, c): &(Expr, Expr, Expr)) -> Expr {
    tidy_expr(&add(vec![
        mul(vec![int(4), a.clone(), c.clone()]),
        minus(sq(b.clone())),
    ]))
}

/// `−k a²` con `k > 0`: negativo sea cual sea el parámetro.
fn negative_square(e: &Expr) -> bool {
    let m = minus(e.clone());
    crate::simplify::is_nonneg(&m) && !e.vars().is_empty()
}

fn strip_abs(e: &Expr) -> Expr {
    match e {
        Expr::Fn(Func::Abs, a) => a[0].clone(),
        e => e.map(&mut strip_abs),
    }
}

/// Quita valores absolutos de trinomios que nunca cambian de signo y saca los
/// factores numéricos de los denominadores.
fn polish(e: &Expr, x: &str) -> Expr {
    let e = e.map(&mut |c| polish(c, x));
    match &e {
        Expr::Fn(Func::Abs, a) => {
            let Some(q) = quadratic(&a[0], x) else {
                return e;
            };
            match (sign(&delta(&q)), sign(&q.0)) {
                (Some(true), Some(true)) => a[0].clone(),
                _ => e,
            }
        }
        Expr::Pow(b, n) if n.as_int().is_some_and(|n| n < 0) => {
            let Expr::Add(t) = &**b else { return e };
            let g = t.iter().try_fold(0, |g, t| match factors(t)[0] {
                Expr::Num(Num::Rat(p, 1)) => Some(gcd(g, p)),
                _ => None,
            });
            match g {
                Some(g) if g > 1 => {
                    let k = Expr::rat(1, g);
                    let b = add(t.iter().map(|t| mul(vec![k.clone(), t.clone()])).collect());
                    mul(vec![pow(int(g), (**n).clone()), pow(b, (**n).clone())])
                }
                _ => e,
            }
        }
        _ => e,
    }
}

/// Saca fuera los factores comunes a todos los términos: `x eˣ − eˣ = (x−1) eˣ`.
fn factor_out(e: &Expr) -> Expr {
    let Expr::Add(v) = e else { return e.clone() };
    let first = factors(&v[0]);
    let mut common: Vec<Expr> = Vec::new();
    for f in first {
        let special = !matches!(f, Expr::Num(_) | Expr::Var(_) | Expr::Const(_));
        if special && v.iter().all(|t| factors(t).contains(&f)) {
            common.push(f);
        }
    }
    if common.is_empty() {
        return e.clone();
    }
    let k = mul(common);
    let rest: Vec<Expr> = v
        .iter()
        .map(|t| mul(vec![t.clone(), inv(k.clone())]))
        .collect();
    let rest = display_order(&add(rest));
    let mut out = vec![rest];
    out.extend(factors(&k));
    // Un denominador numérico común también sale.
    if let Expr::Add(t) = &out[0] {
        let den = t.iter().fold(1i64, |d, t| match factors(t)[0] {
            Expr::Num(Num::Rat(_, q)) => d / gcd(d, q) * q,
            _ => d,
        });
        if den > 1 {
            let up = add(t.iter().map(|t| mul(vec![int(den), t.clone()])).collect());
            out[0] = display_order(&up);
            out.insert(0, Expr::rat(1, den));
        }
    }
    Expr::Mul(out)
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 {
        a.abs()
    } else {
        gcd(b, a % b)
    }
}

/// Comprueba que la derivada de `big` es `f`: primero con álgebra y, si no
/// basta, en muchos puntos y con varios valores de los parámetros.
fn verify(big: &Expr, f: &Expr, x: &str) -> Option<bool> {
    let d = derive(big, x).ok()?;
    let gap = tidy_expr(&d.clone().sub(f.clone()));
    if gap.is_zero() {
        return Some(false);
    }
    let params: Vec<Sym> = f.vars().into_iter().filter(|v| &**v != x).collect();
    let mut good = 0;
    let mut partial = false;
    for round in 0..4u32 {
        let value = |name: &str| {
            params.iter().position(|p| &**p == name).map(|i| {
                let base = 0.83 + 0.47 * i as f64 + 0.29 * f64::from(round);
                if round >> (i % 2) & 1 == 1 {
                    -base
                } else {
                    base
                }
            })
        };
        let mut here = 0;
        for k in 0..48 {
            let at = ((f64::from(k) * 0.618_033_988_75).fract() - 0.5)
                * if k % 3 == 0 { 24.0 } else { 5.0 };
            let v = |n: &str| if n == x { Some(at) } else { value(n) };
            let (a, b) = (eval_const(&d, &v).ok()?, eval_const(f, &v).ok()?);
            if !b.is_finite() {
                continue;
            }
            if !a.is_finite() || !eval_const(big, &v).ok()?.is_finite() {
                partial = true;
                continue;
            }
            let size = 1.0 + a.abs().max(b.abs());
            if (a - b).abs() > 1e-7 * size {
                return None;
            }
            here += 1;
        }
        good += here;
        if params.is_empty() {
            break;
        }
    }
    (good >= 8).then_some(partial && !params.is_empty())
}

/// Primitiva de `f` respecto a `x`, sin la constante; `None` si no se encuentra.
pub fn antiderivative(f: &Expr, x: &str) -> Option<Primitive> {
    let f = canonical(f);
    let plain = !f.any(&|e| {
        matches!(
            e,
            Expr::Piecewise(..) | Expr::Tuple(_) | Expr::Matrix(_) | Expr::Op(..) | Expr::Call(..)
        )
    });
    if !plain || f.size() > 400 {
        return None;
    }
    let mut s = Search {
        x: sym(x),
        budget: 60_000,
        depth: 0,
        steps: Vec::new(),
        open: Vec::new(),
    };
    let raw = s.go(&f)?;
    // Lo que no depende de `x` va a la constante de integración.
    let tidy = tidy_expr(&polish(&canonical(&raw), x));
    let tidy = match canonical(&tidy) {
        Expr::Add(v) => add(v.into_iter().filter(|t| t.has_var(x)).collect()),
        e => e,
    };
    let expr = factor_out(&canonical(&expand(&tidy)));
    let expr = if expr.size() <= tidy.size() + 2 {
        expr
    } else {
        factor_out(&tidy)
    };
    let expr = match expr {
        Expr::Mul(v) => Expr::Mul(v),
        e => display_order(&e),
    };
    let partial = verify(&expr, &f, x)?;
    Some(Primitive {
        expr,
        steps: s.steps,
        partial,
    })
}

type Known = (Expr, Sym, Option<Primitive>);

/// Como [`antiderivative`], recordando las últimas: el documento se vuelve a
/// leer con cada cambio y la búsqueda no siempre es inmediata.
pub fn cached(f: &Expr, x: &Sym) -> Option<Primitive> {
    static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());
    let f = canonical(f);
    let lock = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = lock().iter().find(|k| k.1 == *x && k.0 == f) {
        return k.2.clone();
    }
    let r = antiderivative(&f, x);
    let mut k = lock();
    if k.len() >= 128 {
        k.remove(0);
    }
    k.push((f, x.clone(), r.clone()));
    r
}

/// Quita los valores absolutos cuyo argumento no cambia de signo en la región,
/// según una muestra: quien usa la integral la contrasta después.
fn steady(e: &Expr, over: &[Range]) -> Expr {
    let ends: Option<Vec<(f64, f64)>> = over
        .iter()
        .map(|r| {
            let v = |e: &Expr| eval_const(e, &|_| None).ok().filter(|x| x.is_finite());
            Some((v(&r.lo)?, v(&r.hi)?))
        })
        .collect();
    let Some(ends) = ends else { return e.clone() };
    fn walk(e: &Expr, over: &[Range], ends: &[(f64, f64)]) -> Expr {
        if let Expr::Fn(f @ (Func::Abs | Func::Sign), a) = e {
            let (n, m) = (over.len() as u32, 9usize);
            let mut signs = [false; 2];
            for k in 0..m.pow(n) {
                let at = |v: &str| {
                    let i = over.iter().position(|r| *r.var == *v)?;
                    let t = (k / m.pow(i as u32) % m) as f64;
                    let (a, b) = ends[i];
                    Some(a + (b - a) * (t + 0.5) / m as f64)
                };
                match eval_const(&a[0], &at) {
                    Ok(y) if y != 0.0 && y.is_finite() => signs[usize::from(y > 0.0)] = true,
                    _ => signs = [true; 2],
                }
            }
            let k = match signs {
                [false, true] => 1,
                [true, false] => -1,
                _ => return e.clone(),
            };
            return if *f == Func::Sign {
                Expr::int(k)
            } else {
                mul(vec![Expr::int(k), a[0].clone()])
            };
        }
        e.map(&mut |c| walk(c, over, ends))
    }
    walk(e, over, &ends)
}

/// Puntos interiores donde cambian de signo los valores absolutos, los signos
/// y las condiciones.
fn corners(e: &Expr, r: &Range) -> Vec<(f64, Expr)> {
    fn walk(e: &Expr, x: &str, region: [f64; 2], out: &mut Vec<Expr>) {
        let mut edge = |u: Expr| {
            out.extend(crate::solve::zeros(&u, x, region).roots);
        };
        match e {
            Expr::Fn(Func::Abs | Func::Sign, a) if a.len() == 1 => edge(a[0].clone()),
            Expr::Piecewise(b, _) => {
                for c in b.iter().flat_map(|b| &b.conds) {
                    edge(c.lhs.clone().sub(c.rhs.clone()));
                }
            }
            _ => {}
        }
        e.for_children(&mut |c| walk(c, x, region, out));
    }
    let number = |e: &Expr| eval_const(e, &|_| None).ok();
    let (Some(lo), Some(hi)) = (number(&r.lo), number(&r.hi)) else {
        return Vec::new();
    };
    let mut v = Vec::new();
    walk(e, &r.var, [lo.min(hi), lo.max(hi)], &mut v);
    let mut v: Vec<(f64, Expr)> = v
        .into_iter()
        .filter_map(|e| Some((number(&e)?, e)))
        .filter(|c| c.0 > lo.min(hi) && c.0 < lo.max(hi))
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-12 * (1.0 + b.0.abs()));
    v
}

/// Integral como suma de los trozos entre esos puntos.
fn by_pieces(e: &Expr, r: &Range, cuts: Vec<(f64, Expr)>) -> Option<Expr> {
    fn settle(e: &Expr, x: &str, at: f64) -> Expr {
        let sign = |u: &Expr| eval_const(u, &|n| (n == x).then_some(at)).ok();
        match e {
            Expr::Fn(f @ (Func::Abs | Func::Sign), a) if a.len() == 1 => match sign(&a[0]) {
                Some(s) if s != 0.0 => {
                    let k = Expr::int(if s > 0.0 { 1 } else { -1 });
                    if *f == Func::Sign {
                        k
                    } else {
                        mul(vec![k, settle(&a[0], x, at)])
                    }
                }
                _ => e.clone(),
            },
            Expr::Piecewise(b, other) => {
                for b in b {
                    let mut all = Some(true);
                    for c in &b.conds {
                        let d = sign(&c.lhs.clone().sub(c.rhs.clone()));
                        all = match (all, d) {
                            (Some(a), Some(d)) => Some(a && c.op.test(d, 0.0)),
                            _ => None,
                        };
                    }
                    match all {
                        Some(true) => return settle(&b.value, x, at),
                        Some(false) => {}
                        None => return e.clone(),
                    }
                }
                match other {
                    Some(o) => settle(o, x, at),
                    None => e.clone(),
                }
            }
            e => e.map(&mut |c| settle(c, x, at)),
        }
    }
    let ends = [
        (eval_const(&r.lo, &|_| None).ok()?, r.lo.clone()),
        (eval_const(&r.hi, &|_| None).ok()?, r.hi.clone()),
    ];
    let mut at: Vec<(f64, Expr)> = Vec::new();
    let back = ends[0].0 > ends[1].0;
    let [a, b] = ends;
    at.push(a);
    let mut cuts = cuts;
    if back {
        cuts.reverse();
    }
    at.extend(cuts);
    at.push(b);
    let mut sum = Vec::new();
    for w in at.windows(2) {
        let (a, b) = (w[0].0, w[1].0);
        let mid = match (a.is_finite(), b.is_finite()) {
            (true, true) => 0.5 * (a + b),
            (true, false) => a + b.signum(),
            (false, true) => b + a.signum(),
            _ => 0.0,
        };
        let f = canonical(&settle(e, &r.var, mid));
        if !corners(&f, r).is_empty() {
            return None;
        }
        let part = Range {
            var: r.var.clone(),
            lo: w[0].1.clone(),
            hi: w[1].1.clone(),
        };
        sum.push(definite(&f, &[part])?);
    }
    Some(tidy_expr(&add(sum)))
}

/// Integral definida exacta, de la variable interior a la exterior. Quien la
/// llama debe contrastarla con el valor numérico: una primitiva puede tener un
/// salto dentro del intervalo.
pub fn definite(f: &Expr, over: &[Range]) -> Option<Expr> {
    let mut e = canonical(&steady(&canonical(f), over));
    for r in over.iter().rev() {
        let cuts = corners(&e, r);
        if !cuts.is_empty() {
            e = by_pieces(&e, r, cuts)?;
            continue;
        }
        let big = cached(&e, &r.var)?;
        let at = |a: &Expr| -> Option<Expr> {
            let direct = || canonical(&big.expr.subst1(&r.var, a));
            if !is_inf(a) {
                let v = direct();
                let finite = v.vars().is_empty()
                    && eval_const(&v, &|_| None).is_ok_and(f64::is_finite)
                    || !v.vars().is_empty();
                if finite {
                    return Some(v);
                }
            }
            match limit(&big.expr, &r.var, a, Side::Both) {
                Limit::Value(v) => Some(v),
                Limit::Unknown if !is_inf(a) => {
                    [Side::Right, Side::Left].into_iter().find_map(|s| {
                        match limit(&big.expr, &r.var, a, s) {
                            Limit::Value(v) => Some(v),
                            _ => None,
                        }
                    })
                }
                _ => None,
            }
        };
        e = tidy_expr(&at(&r.hi)?.sub(at(&r.lo)?));
        if e.size() > 400 {
            return None;
        }
    }
    (!e.has_real()).then_some(e)
}
