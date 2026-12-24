//! Órdenes de cálculo que combinan una respuesta y un dibujo: límites, series,
//! ecuaciones, puntos críticos, integrales sobre curvas y superficies…

use super::*;
use crate::{
    geo::{self, Geo},
    integrate,
    limit::{limit, Limit, Side},
    num::Num,
    parser::is_inf,
    rational, series,
    simplify::{expand, split_coef, together},
    trig::pythagoras,
};

/// Variante de la orden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Plain,
    Left,
    Right,
    Mid,
    Trapezoid,
    /// Histograma de área 1.
    Density,
}

/// Curva o superficie sobre la que se integra.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub pos: Vec<Expr>,
    pub over: Vec<Range>,
}

/// Orden con todos sus datos resueltos.
#[derive(Clone, Debug, PartialEq)]
pub struct Study {
    pub op: OpKind,
    /// Funciones, componentes o lados de las ecuaciones, por parejas.
    pub f: Vec<Expr>,
    /// Variables de `f`.
    pub vars: Vec<Sym>,
    /// Puntos, extremos y números.
    pub at: Vec<Expr>,
    /// Región de cada variable, si se da.
    pub over: Vec<Range>,
    pub patches: Vec<Patch>,
    pub mats: Vec<Mat>,
    /// Columnas de datos que usa.
    pub data: Vec<Series>,
    pub mode: Mode,
    /// Objetos que se dibujan tal cual, el principal primero.
    pub show: Vec<Kind>,
    pub dim: Option<usize>,
}

impl Study {
    pub(super) fn new(op: OpKind) -> Study {
        Study {
            op,
            f: Vec::new(),
            vars: Vec::new(),
            at: Vec::new(),
            over: Vec::new(),
            patches: Vec::new(),
            mats: Vec::new(),
            data: Vec::new(),
            mode: Mode::Plain,
            show: Vec::new(),
            dim: None,
        }
    }

    pub fn exprs<'a>(&'a self, f: &mut dyn FnMut(&'a Expr)) {
        self.f.iter().chain(&self.at).for_each(&mut *f);
        let ranges = self.patches.iter().flat_map(|p| &p.over);
        for r in self.over.iter().chain(ranges) {
            f(&r.lo);
            f(&r.hi);
        }
        for p in &self.patches {
            p.pos.iter().for_each(&mut *f);
        }
        self.mats.iter().flatten().flatten().for_each(&mut *f);
    }

    /// Variables propias, que no son parámetros.
    pub fn bound(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.vars.iter().map(|v| &**v).collect();
        for p in &self.patches {
            v.extend(p.over.iter().map(|r| &*r.var));
        }
        for k in &self.show {
            v.extend(k.coords());
        }
        v
    }
}

/// Términos de una suma cuyo final es un parámetro.
const MAX_LIVE: i64 = 60;

fn curve_y(f: &Expr, v: &str) -> Kind {
    Kind::Curve(Curve::Y(f.subst1(v, &Expr::var("x"))))
}

fn implicit(dim: usize, l: &Expr, r: &Expr) -> Kind {
    Kind::Implicit {
        dim,
        f: zero_form(&l.clone().sub(r.clone())),
        only: Vec::new(),
    }
}

fn dim_of(m: usize) -> Option<usize> {
    (2..=3).contains(&m).then_some(m)
}

/// Orden que se trata aquí con esos argumentos.
pub(super) fn is_study(o: OpKind, a: &[Expr]) -> bool {
    use OpKind::*;
    match o {
        Mean | Median | Stdev | Total | Count => false,
        Length | Area => a.len() > 1,
        Integral => a.len() == 2,
        o => o >= Limit,
    }
}

impl Resolver<'_> {
    /// Los argumentos `t = a..b` del final, aparte.
    fn split_ranges<'a>(&mut self, a: &'a [Expr]) -> Res<(&'a [Expr], Vec<Range>)> {
        let n = a
            .iter()
            .position(|e| matches!(e, Expr::Op(OpKind::Interval, _)))
            .unwrap_or(a.len());
        let mut out: Vec<Range> = Vec::new();
        for e in &a[n..] {
            let Expr::Op(OpKind::Interval, v) = e else {
                return Err(S::RangeMisplaced.into());
            };
            let var = self.variable(&v[0])?;
            if out.iter().any(|r| r.var == var) {
                return Err(Msg::with(S::RepeatedRange, [var.to_string()]));
            }
            let (lo, hi) = (self.resolve(&v[1], &[])?, self.resolve(&v[2], &[])?);
            scalar(&lo)?;
            scalar(&hi)?;
            out.push(Range { var, lo, hi });
        }
        Ok((&a[..n], out))
    }

    pub(super) fn scalar_at(&mut self, e: &Expr) -> Res<Expr> {
        let e = self.resolve(e, &[])?;
        scalar(&e)?;
        Ok(canonical(&e))
    }

    /// Lado de una ecuación, que puede ser el nombre de una función.
    pub(super) fn member(&mut self, e: &Expr) -> Res<Expr> {
        match e {
            Expr::Var(v) if self.env.funcs.contains_key(v) => Ok(self.function(e, &[])?.0),
            e => self.resolve(e, &[]),
        }
    }

    /// Los dos lados de `a = b`; una expresión suelta se iguala a cero.
    fn sides(&mut self, e: &Expr) -> Res<[Expr; 2]> {
        let (l, r) = match e {
            Expr::Op(OpKind::Equation, v) => (self.member(&v[0])?, self.member(&v[1])?),
            e => (self.function(e, &[])?.0, Expr::int(0)),
        };
        scalar(&l)?;
        scalar(&r)?;
        Ok([l, r])
    }

    /// Cuerpo de una función y su variable, que toma el nombre `var` si se da.
    fn body_in(&mut self, e: &Expr, var: &Expr, bound: &[Sym]) -> Res<(Expr, Sym)> {
        let v = self.variable(var)?;
        let mut b = bound.to_vec();
        b.push(v.clone());
        let (mut f, args) = self.function(e, &b)?;
        if let Some(args) = args {
            if let [a] = &args[..] {
                f = f.subst1(a, var);
            }
        }
        scalar(&f)?;
        Ok((f, v))
    }

    fn mode(&mut self, e: Option<&Expr>, all: &[Mode]) -> Res<Mode> {
        let Some(e) = e else { return Ok(Mode::Plain) };
        let m = match e {
            Expr::Var(v) => match &**v {
                "left" => Mode::Left,
                "right" => Mode::Right,
                "mid" => Mode::Mid,
                "trapezoid" => Mode::Trapezoid,
                _ => return Err(self.bad_mode(e, all)),
            },
            e => match canonical(e).as_int() {
                Some(1) => Mode::Right,
                Some(-1) => Mode::Left,
                Some(0) => Mode::Plain,
                _ => return Err(self.bad_mode(e, all)),
            },
        };
        if all.contains(&m) {
            Ok(m)
        } else {
            Err(self.bad_mode(e, all))
        }
    }

    pub(super) fn bad_mode(&self, e: &Expr, all: &[Mode]) -> Msg {
        let names = all
            .iter()
            .filter(|m| **m != Mode::Plain)
            .map(|m| format!("{m:?}").to_lowercase());
        Msg::with(
            S::BadMode,
            [
                e.to_string().replace(' ', ""),
                names.collect::<Vec<_>>().join(", "),
            ],
        )
    }

    /// Suma cuyo final depende de un parámetro: cada término aparece cuando el
    /// parámetro lo alcanza, y mover el control no obliga a rehacer nada.
    fn live_sum(
        &self,
        term: &mut dyn FnMut(i64) -> Res<Expr>,
        lo: i64,
        hi: &Expr,
        product: bool,
    ) -> Res<Expr> {
        let mut top = f64::NEG_INFINITY;
        if let [v] = &hi.vars().into_iter().collect::<Vec<_>>()[..] {
            if let Some([a, b]) = self.travel(v) {
                for x in [a, b] {
                    let y = crate::program::eval_const(hi, &|_| Some(x))?;
                    top = top.max(y);
                }
            }
        }
        if !top.is_finite() {
            return Err(Msg::with(S::SumBound, [hi.to_string()]));
        }
        let top = top.floor() as i64;
        if top - lo >= MAX_LIVE {
            return Err(Msg::with(S::TooManyTerms, [MAX_LIVE.to_string()]));
        }
        let mut out = Vec::new();
        for k in lo..=top {
            out.push(Expr::Piecewise(
                vec![Branch {
                    conds: vec![Cond {
                        lhs: Expr::int(k),
                        op: CmpOp::Le,
                        rhs: hi.clone(),
                    }],
                    value: term(k)?,
                }],
                Some(Box::new(Expr::int(product as i64))),
            ));
        }
        Ok(match out.len() {
            0 => Expr::int(product as i64),
            1 => out.remove(0),
            _ if product => Expr::Mul(out),
            _ => Expr::Add(out),
        })
    }

    /// Recorrido del control de un parámetro. Uno que aún no existe se creará con
    /// el recorrido de fábrica.
    pub(super) fn travel(&self, v: &Sym) -> Option<[f64; 2]> {
        let env = &self.env;
        let known = env.params.contains(v)
            || env.fitted.contains_key(v)
            || env.data.contains_key(v)
            || matches!(&**v, "x" | "y" | "z");
        let fresh = || (!known).then_some([-10.0, 10.0]);
        env.sliders.get(v).copied().or_else(fresh)
    }

    /// Grado de un desarrollo: un entero o un parámetro.
    pub(super) fn taylor(&mut self, f: &Expr, var: &Sym, at: &Expr, n: &Expr) -> Res<Expr> {
        let bad = || Msg::with(S::BadTaylorOrder, [calculus::MAX_TAYLOR.to_string()]);
        if let Some(n) = n.as_num() {
            let n = n
                .as_int()
                .filter(|n| (0..=calculus::MAX_TAYLOR).contains(n))
                .ok_or_else(bad)?;
            return calculus::taylor(f, var, at, n as usize);
        }
        let v = n.vars();
        let top = v
            .iter()
            .filter_map(|v| self.travel(v))
            .map(|r| r[1])
            .fold(f64::NAN, f64::max);
        if v.len() != 1 || !matches!(n, Expr::Var(_)) || top.is_nan() {
            return Err(bad());
        }
        let top = (top.floor() as i64).clamp(0, 20);
        let c = calculus::taylor_coefs(f, var, at, top as usize)?;
        let x = canonical(&Expr::Var(var.clone()).sub(at.clone()));
        self.live_sum(
            &mut |k| {
                Ok(canonical(&Expr::Mul(vec![
                    c[k as usize].clone(),
                    x.clone().pow(Expr::int(k)),
                ])))
            },
            0,
            n,
            false,
        )
        .map_err(|e| match e.id {
            // El control pasa de 20: se dibuja hasta ahí.
            S::TooManyTerms => bad(),
            _ => e,
        })
    }

    /// Suma o producto como expresión, si se puede escribir.
    fn series(&mut self, o: OpKind, a: &[Expr], bound: &[Sym]) -> Res<Expr> {
        let product = o == OpKind::Product;
        let (f, n) = self.body_in(&a[0], &a[1], bound)?;
        let lo = canonical(&self.resolve(&a[2], bound)?);
        let hi = canonical(&self.resolve(&a[3], bound)?);
        let from = lo.as_int().ok_or_else(|| Msg::from(S::SumStart))?;
        if is_inf(&hi) {
            let e = if product {
                series::product_limit(&f, &n, from)
            } else {
                series::infinite(&f, &n, from)
            };
            return e.ok_or_else(|| Msg::with(S::OpAlone, [o.name().to_owned()]));
        }
        if let Some(to) = hi.as_num() {
            let to = to.as_int().ok_or_else(|| Msg::from(S::SumStart))?;
            if to - from >= series::MAX_TERMS {
                return Err(Msg::with(S::TooManyTerms, [series::MAX_TERMS.to_string()]));
            }
            return Ok(series::finite(&f, &n, from, to, product));
        }
        self.live_sum(
            &mut |k| Ok(canonical(&f.subst1(&n, &Expr::int(k)))),
            from,
            &hi,
            product,
        )
    }

    /// Componentes de un campo y las coordenadas que usa.
    fn field(&mut self, e: &Expr, bound: &[Sym]) -> Res<(Vec<Expr>, Vec<Sym>)> {
        let (f, args) = self.function(e, bound)?;
        let f = match f {
            Expr::Tuple(v) => v,
            Expr::Matrix(m) if m.iter().all(|r| r.len() == 1) => m.into_iter().flatten().collect(),
            _ => return Err(S::NeedsField.into()),
        };
        let vars = args.unwrap_or_else(|| {
            let all = ["x", "y", "z"];
            all[..f.len().min(3)].iter().map(|v| sym(v)).collect()
        });
        if vars.len() != f.len() || !(2..=3).contains(&f.len()) {
            return Err(S::FieldSize.into());
        }
        Ok((f, vars))
    }

    /// Resultado simbólico de una orden, para usarlo dentro de otra expresión.
    pub(super) fn embed(&mut self, o: OpKind, a: &[Expr], bound: &[Sym]) -> Res<Expr> {
        let alone = || Msg::with(S::OpAlone, [o.name().to_owned()]);
        let one = |v: &[Sym]| {
            if v.len() == 1 {
                Ok(v[0].clone())
            } else {
                Err(Msg::with(
                    S::NameVariable,
                    [o.name().to_owned(), a[0].to_string()],
                ))
            }
        };
        Ok(match o {
            OpKind::Integral => {
                let (f, v) = self.body_in(&a[0], &a[1], bound)?;
                integrate::cached(&f, &v)
                    .ok_or_else(|| Msg::with(S::NoPrimitive, [tidy_expr(&f).to_string()]))?
                    .expr
            }
            OpKind::Limit => {
                let (f, v) = self.body_in(&a[0], &a[1], bound)?;
                let at = canonical(&self.resolve(&a[2], bound)?);
                let m = self.mode(a.get(3), &[Mode::Left, Mode::Right, Mode::Plain])?;
                match limit(&f, &v, &at, side(m)) {
                    Limit::Value(e) => e,
                    _ => return Err(alone()),
                }
            }
            OpKind::Sum | OpKind::Product => self.series(o, a, bound)?,
            OpKind::Expand => {
                let (f, _) = self.function(&a[0], bound)?;
                scalar(&f)?;
                expand(&f)
            }
            OpKind::Factor | OpKind::Apart => {
                let (f, args) = self.function(&a[0], bound)?;
                scalar(&f)?;
                let v = match a.get(1) {
                    Some(v) => self.variable(v)?,
                    None => one(&Self::natural_vars(&f, args))?,
                };
                let r = if o == OpKind::Factor {
                    factorize(&f, &v)
                } else {
                    rational::apart(&f, &v)
                };
                r.ok_or_else(|| Msg::with(S::NotRational, [f.to_string(), v.to_string()]))?
            }
            OpKind::ImplicitDiff => {
                let (y, x) = (self.variable(&a[1])?, self.variable(&a[2])?);
                let [l, r] = self.sides(&a[0])?;
                let f = canonical(&l.sub(r));
                let (fx, fy) = (calculus::diff(&f, &x, 1)?, calculus::diff(&f, &y, 1)?);
                if fy.is_zero() {
                    return Err(Msg::with(S::LocusFixed, [f.to_string(), y.to_string()]));
                }
                // El factor numérico común sobra.
                let k = content(&fx, content(&fy, Num::ZERO));
                let k = Expr::Num(if k.is_zero() { Num::ONE } else { k.recip() });
                let [fx, fy] = [fx.neg(), fy].map(|e| expand(&prod(vec![k.clone(), e])));
                tidy_expr(&prod(vec![fx, fy.recip()]))
            }
            OpKind::Hessian => {
                let (f, args) = self.function(&a[0], bound)?;
                scalar(&f)?;
                Expr::Matrix(hessian(&f, &Self::natural_vars(&f, args))?)
            }
            OpKind::Laplacian => {
                let (f, args) = self.function(&a[0], bound)?;
                scalar(&f)?;
                let v = Self::natural_vars(&f, args);
                let t: Res<Vec<Expr>> = v.iter().map(|v| calculus::diff(&f, v, 2)).collect();
                tidy_expr(&Expr::Add(t?))
            }
            OpKind::Div => {
                let (f, v) = self.field(&a[0], bound)?;
                let t: Res<Vec<Expr>> = f
                    .iter()
                    .zip(&v)
                    .map(|(f, v)| calculus::diff(f, v, 1))
                    .collect();
                tidy_expr(&Expr::Add(t?))
            }
            OpKind::Curl => {
                let (f, v) = self.field(&a[0], bound)?;
                let c = |i: usize, j: usize| -> Res<Expr> {
                    let d = calculus::diff(&f[j], &v[i], 1)?.sub(calculus::diff(&f[i], &v[j], 1)?);
                    Ok(tidy_expr(&d))
                };
                if f.len() == 2 {
                    c(0, 1)?
                } else {
                    Expr::Tuple(vec![c(1, 2)?, c(2, 0)?, c(0, 1)?])
                }
            }
            OpKind::Curvature | OpKind::Torsion => {
                let (pos, v) = self.path(&a[0], bound)?;
                let e = bend(o, &pos, &v)?;
                match a.get(1) {
                    Some(t) => {
                        let t = canonical(&self.resolve(t, bound)?);
                        canonical(&e.subst1(&v, &t))
                    }
                    None => e,
                }
            }
            OpKind::Rref => {
                let m = self.matrix_arg(&a[0], bound)?;
                let (_, n) = matrix::dims(&m);
                Expr::Matrix(crate::gauss::reduce(&m, n).ok_or_else(alone)?.rows)
            }
            _ => return Err(alone()),
        })
    }

    /// Curva escrita como `(x(t), y(t))`, como `f(x)` o por su nombre.
    fn path(&mut self, e: &Expr, bound: &[Sym]) -> Res<(Vec<Expr>, Sym)> {
        let (f, args) = self.function(e, bound)?;
        match f {
            Expr::Tuple(v) if (2..=3).contains(&v.len()) => {
                let own = Self::natural_vars(&Expr::Tuple(v.clone()), args);
                let var = if own.iter().any(|v| &**v == "t") {
                    sym("t")
                } else {
                    own[0].clone()
                };
                Ok((v, var))
            }
            f => {
                scalar(&f)?;
                let var = Self::natural_vars(&f, args)[0].clone();
                Ok((vec![Expr::Var(var.clone()), f], var))
            }
        }
    }

    /// Trozos de curva o de superficie que recorre una integral.
    fn patches(&mut self, o: OpKind, e: &Expr, over: Vec<Range>, sheet: bool) -> Res<Vec<Patch>> {
        if !over.is_empty() {
            if over.len() != 1 + sheet as usize {
                return Err(Msg::with(
                    S::NeedsRanges,
                    [o.name().to_owned(), (1 + sheet as usize).to_string()],
                ));
            }
            let vars: Vec<Sym> = over.iter().map(|r| r.var.clone()).collect();
            let (f, args) = self.function(e, &vars)?;
            let f = match args {
                Some(a) if a.len() == vars.len() => {
                    let to: Vec<Expr> = vars.iter().cloned().map(Expr::Var).collect();
                    substitute(&f, &a, &to)
                }
                _ => f,
            };
            let pos = match f {
                Expr::Tuple(v) if v.len() == 3 || v.len() == 2 && !sheet => v,
                Expr::Tuple(_) | Expr::Matrix(_) => return Err(S::SurfaceNeeds3.into()),
                f => {
                    // Una gráfica: `y = f(x)` o `z = f(x, y)`.
                    let mut v: Vec<Expr> = vars.iter().cloned().map(Expr::Var).collect();
                    v.push(f);
                    v
                }
            };
            return Ok(vec![Patch { pos, over }]);
        }
        if !self.is_figure(e) {
            return Err(Msg::with(
                S::NeedsRanges,
                [o.name().to_owned(), (1 + sheet as usize).to_string()],
            ));
        }
        let wrong = || Msg::with(S::WrongObject, [o.name().to_owned(), e.to_string()]);
        let range = |v: &str, lo: Expr, hi: Expr| Range {
            var: sym(v),
            lo,
            hi,
        };
        let one = |v: &str| range(v, Expr::int(0), Expr::int(1));
        let g = self.figure(e)?;
        let along = |p: &[Expr], d: &[Expr], v: &str| -> Vec<Expr> {
            p.iter()
                .zip(d)
                .map(|(p, d)| {
                    canonical(&Expr::Add(vec![
                        p.clone(),
                        prod(vec![Expr::var(v), d.clone()]),
                    ]))
                })
                .collect()
        };
        Ok(match (g, sheet) {
            (
                Geo::Line {
                    p,
                    d,
                    span: geo::Span::Segment,
                },
                false,
            ) => vec![Patch {
                pos: along(&p, &d, "t"),
                over: vec![one("t")],
            }],
            (Geo::Polygon(v), false) => (0..v.len())
                .map(|i| Patch {
                    pos: along(&v[i], &geo::sub(&v[(i + 1) % v.len()], &v[i]), "t"),
                    over: vec![one("t")],
                })
                .collect(),
            (Geo::Circle { c, r, n }, false) if n.is_empty() => vec![Patch {
                pos: [Func::Cos, Func::Sin]
                    .iter()
                    .zip(&c)
                    .map(|(f, c)| {
                        canonical(&Expr::Add(vec![
                            c.clone(),
                            prod(vec![r.clone(), f1(*f, "t")]),
                        ]))
                    })
                    .collect(),
                over: vec![range("t", Expr::int(0), tau())],
            }],
            (Geo::Sphere { c, r }, true) => {
                let (s, k) = (f1(Func::Sin, "u"), f1(Func::Cos, "u"));
                let dir = [
                    prod(vec![s.clone(), f1(Func::Cos, "v")]),
                    prod(vec![s, f1(Func::Sin, "v")]),
                    k,
                ];
                vec![Patch {
                    pos: dir
                        .iter()
                        .zip(&c)
                        .map(|(d, c)| {
                            canonical(&Expr::Add(vec![
                                c.clone(),
                                prod(vec![r.clone(), d.clone()]),
                            ]))
                        })
                        .collect(),
                    over: vec![
                        range("u", Expr::int(0), Expr::Const(Const::Pi)),
                        range("v", Expr::int(0), tau()),
                    ],
                }]
            }
            _ => return Err(wrong()),
        })
    }

    pub(super) fn study(&mut self, o: OpKind, a: &[Expr]) -> Res<Study> {
        use OpKind::*;
        let mut s = Study::new(o);
        match o {
            Integral => {
                let (f, v) = self.body_in(&a[0], &a[1], &[])?;
                if let Some(p) = integrate::cached(&f, &v) {
                    if !has(&p.expr, &["y", "z", "θ", "φ", "ρ"]) || *v == *"y" {
                        s.show.push(curve_y(&p.expr, &v));
                        s.dim = Some(2);
                    }
                }
                s.f = vec![canonical(&f)];
                s.vars = vec![v];
            }
            Limit => {
                let (f, v) = self.body_in(&a[0], &a[1], &[])?;
                s.at = vec![self.scalar_at(&a[2])?];
                s.mode = self.mode(a.get(3), &[Mode::Left, Mode::Right, Mode::Plain])?;
                s.show.push(curve_y(&f, &v));
                s.f = vec![canonical(&f)];
                s.vars = vec![v];
                s.dim = Some(2);
            }
            Sum | Product => {
                let (f, v) = self.body_in(&a[0], &a[1], &[])?;
                s.at = vec![self.scalar_at(&a[2])?, self.scalar_at(&a[3])?];
                if s.at[0].as_num().is_some_and(|n| n.as_int().is_none()) {
                    return Err(S::SumStart.into());
                }
                s.f = vec![canonical(&f)];
                s.vars = vec![v];
                s.dim = Some(2);
            }
            Fourier => {
                let (f, v) = self.univariate(&a[0])?;
                let n = self.scalar_at(&a[1])?;
                let l = match a.get(2) {
                    Some(l) => self.scalar_at(l)?,
                    None => Expr::Const(Const::Pi),
                };
                s.show.push(curve_y(&f, &v));
                (s.f, s.vars, s.at, s.dim) = (vec![f], vec![v], vec![n, l], Some(2));
            }
            PolyRoots => {
                let (f, args) = self.function(&a[0], &[])?;
                scalar(&f)?;
                let v = match a.get(1) {
                    Some(v) => self.variable(v)?,
                    None => Self::natural_vars(&f, args)[0].clone(),
                };
                (s.f, s.vars, s.dim) = (vec![canonical(&f)], vec![v], Some(2));
            }
            Solve => self.equations(a, &mut s)?,
            Critical => {
                let (a, over) = self.split_ranges(a)?;
                if a.len() != 1 {
                    return Err(Msg::with(
                        S::Arity,
                        [o.name().into(), "1".into(), a.len().to_string()],
                    ));
                }
                let (f, args) = self.function(&a[0], &[])?;
                scalar(&f)?;
                let mut vars = self.own_vars(&f, args);
                let mut f = f;
                match vars.len() {
                    1 => {
                        s.show.push(curve_y(&f, &vars[0]));
                        s.dim = Some(2);
                    }
                    2 => {
                        if over.is_empty() {
                            let to = [Expr::var("x"), Expr::var("y")];
                            f = substitute(&f, &vars, &to);
                            vars = vec![sym("x"), sym("y")];
                        }
                        let z = substitute(&f, &vars, &[Expr::var("x"), Expr::var("y")]);
                        s.show
                            .push(Kind::Surface(Box::new(surface(SurfaceForm::Z, z))));
                        s.dim = Some(3);
                    }
                    3 => s.dim = Some(3),
                    n => return Err(Msg::with(S::TooManyUnknowns, [n.to_string()])),
                }
                (s.f, s.vars, s.over) = (vec![canonical(&f)], vars, over);
            }
            Lagrange => {
                let (a, over) = self.split_ranges(a)?;
                let (f, args) = self.function(&a[0], &[])?;
                scalar(&f)?;
                s.f = vec![canonical(&f)];
                for e in &a[1..] {
                    let [l, r] = self.sides(e)?;
                    s.f.push(canonical(&l.sub(r)));
                }
                let whole = Expr::Tuple(s.f.clone());
                s.vars = self.own_vars(&whole, args);
                let n = s.vars.len();
                if !(2..=3).contains(&n) || s.f.len() < 2 || s.f.len() > n {
                    return Err(Msg::with(
                        S::LagrangeShape,
                        [n.to_string(), (s.f.len() - 1).to_string()],
                    ));
                }
                let names = ["x", "y", "z"].map(Expr::var);
                for g in &s.f[1..] {
                    let g = substitute(g, &s.vars, &names[..n]);
                    s.show.push(implicit(n, &g, &Expr::int(0)));
                }
                s.dim = Some(n);
                s.over = over;
            }
            Descent => {
                let (f, args) = self.function(&a[0], &[])?;
                scalar(&f)?;
                let vars = self.own_vars(&f, args);
                let start = match self.resolve(&a[1], &[])? {
                    Expr::Tuple(v) => v,
                    e => vec![e],
                };
                if start.len() != vars.len() || vars.len() > 2 {
                    return Err(Msg::with(
                        S::StartSize,
                        [vars.len().to_string(), start.len().to_string()],
                    ));
                }
                let to = [Expr::var("x"), Expr::var("y")];
                let f = substitute(&f, &vars, &to[..vars.len()]);
                s.vars = vec![sym("x"), sym("y")][..vars.len()].to_vec();
                if vars.len() == 1 {
                    s.show.push(curve_y(&f, "x"));
                } else {
                    s.show
                        .push(Kind::Surface(Box::new(surface(SurfaceForm::Z, f.clone()))));
                }
                s.dim = Some(vars.len() + 1);
                s.f = vec![canonical(&f)];
                s.at = start.iter().map(canonical).collect();
                s.at.push(self.scalar_at(&a[2])?);
                s.at.push(self.scalar_at(&a[3])?);
            }
            Length | LineIntegral | Area | SurfaceIntegral | Flux => {
                let (a, mut over) = self.split_ranges(a)?;
                let measure = matches!(o, Length | Area);
                let shape = if measure {
                    &a[0]
                } else {
                    a.get(1).unwrap_or(&a[0])
                };
                if !measure {
                    if a.len() != 2 {
                        return Err(Msg::with(
                            S::Arity,
                            [o.name().into(), "2".into(), a.len().to_string()],
                        ));
                    }
                    let (f, args) = self.function(&a[0], &[])?;
                    match f {
                        Expr::Tuple(v) if o != SurfaceIntegral => {
                            let names = args.unwrap_or_else(|| {
                                ["x", "y", "z"][..v.len().min(3)]
                                    .iter()
                                    .map(|v| sym(v))
                                    .collect()
                            });
                            if names.len() != v.len() || !(2..=3).contains(&v.len()) {
                                return Err(S::FieldSize.into());
                            }
                            (s.f, s.vars) = (v, names);
                        }
                        f if o != Flux => {
                            scalar(&f)?;
                            s.vars = args.unwrap_or_else(|| {
                                ["x", "y", "z"].iter().map(|v| sym(v)).collect()
                            });
                            s.f = vec![f];
                        }
                        _ => return Err(S::NeedsField.into()),
                    }
                } else if o == Length && a.len() == 3 {
                    // length(f, a, b)
                    let (f, args) = self.function(&a[0], &[])?;
                    let v = Self::natural_vars(&f, args)[0].clone();
                    over.push(Range {
                        var: v,
                        lo: self.resolve(&a[1], &[])?,
                        hi: self.resolve(&a[2], &[])?,
                    });
                } else if a.len() != 1 {
                    return Err(Msg::with(
                        S::Arity,
                        [o.name().into(), "1".into(), a.len().to_string()],
                    ));
                }
                let flat =
                    o == Flux && over.len() == 1 || o == Flux && over.is_empty() && s.f.len() == 2;
                let sheet = matches!(o, Area | SurfaceIntegral | Flux) && !flat;
                s.patches = self.patches(o, shape, over, sheet)?;
                let n = s.patches[0].pos.len();
                if s.f.len() > 1 && s.f.len() != n {
                    return Err(S::MixedDimensions.into());
                }
                if sheet {
                    for p in &s.patches {
                        let [u, v] = [&p.over[0], &p.over[1]];
                        if [u, v]
                            .iter()
                            .any(|r| r.lo.has_var(&u.var) || r.hi.has_var(&u.var))
                        {
                            return Err(S::FiniteInterval.into());
                        }
                        let dom = |r: &Range| Dom::Fixed(r.lo.clone(), r.hi.clone());
                        s.show.push(Kind::Surface(Box::new(Surface {
                            form: SurfaceForm::Param,
                            vars: [u.var.clone(), v.var.clone()],
                            dom: [dom(u), dom(v)],
                            pos: [p.pos[0].clone(), p.pos[1].clone(), p.pos[2].clone()],
                            value: Expr::int(0),
                        })));
                    }
                } else {
                    for p in &s.patches {
                        s.show.push(Kind::Curve(Curve::Param {
                            var: p.over[0].var.clone(),
                            pos: p.pos.clone(),
                            lo: p.over[0].lo.clone(),
                            hi: p.over[0].hi.clone(),
                        }));
                    }
                }
                s.dim = Some(n);
            }
            Curvature | Torsion | Frenet => {
                let (a, over) = self.split_ranges(a)?;
                let (pos, var) = match over.first() {
                    Some(r) => {
                        let p = self.patches(o, &a[0], over.clone(), false)?.remove(0);
                        (p.pos, r.var.clone())
                    }
                    None => self.path(&a[0], &[])?,
                };
                if o == Torsion && pos.len() != 3 {
                    return Err(Msg::with(S::Needs3D, [o.name().to_owned()]));
                }
                let Some(at) = a.get(1) else {
                    return Err(Msg::with(
                        S::Arity,
                        [o.name().into(), "2".into(), a.len().to_string()],
                    ));
                };
                s.at = vec![self.scalar_at(at)?];
                s.dim = Some(pos.len());
                let (lo, hi) = match over.first() {
                    Some(r) => (r.lo.clone(), r.hi.clone()),
                    None if pos[0] == Expr::Var(var.clone()) => (Expr::int(-10), Expr::int(10)),
                    None => (Expr::int(0), tau()),
                };
                s.show.push(Kind::Curve(Curve::Param {
                    var: var.clone(),
                    pos: pos.clone(),
                    lo: lo.clone(),
                    hi: hi.clone(),
                }));
                s.patches = vec![Patch {
                    pos,
                    over: vec![Range { var, lo, hi }],
                }];
            }
            Riemann | Newton => {
                let (f, v) = self.univariate(&a[0])?;
                for e in &a[1..if o == Riemann { 4 } else { 3 }] {
                    s.at.push(self.scalar_at(e)?);
                }
                if o == Riemann {
                    let all = [Mode::Left, Mode::Right, Mode::Mid, Mode::Trapezoid];
                    s.mode = match a.get(4) {
                        Some(m) => self.mode(Some(m), &all)?,
                        None => Mode::Mid,
                    };
                }
                s.show.push(curve_y(&f, &v));
                (s.f, s.vars, s.dim) = (vec![f], vec![v], Some(2));
            }
            Rref | Null | Col | GramSchmidt | Diagonalize | Expm | Pca => {
                let m = self.matrix_arg(&a[0], &[])?;
                let (r, c) = matrix::dims(&m);
                if matches!(o, Diagonalize | Expm) && r != c {
                    return Err(Msg::with(S::NeedsSquare, [matrix::size_text(&m)]));
                }
                if o == Pca && r < 2 {
                    return Err(S::PcaShape.into());
                }
                s.dim = match o {
                    Null | Pca => dim_of(c),
                    Col | GramSchmidt => dim_of(r),
                    _ => None,
                };
                s.mats = vec![m];
            }
            ChangeBasis => {
                let (b, v) = (self.matrix_arg(&a[0], &[])?, self.matrix_arg(&a[1], &[])?);
                let (r, c) = matrix::dims(&b);
                if r != c {
                    return Err(Msg::with(S::NeedsSquare, [matrix::size_text(&b)]));
                }
                if v.len() != r {
                    return Err(Msg::with(
                        S::SizeMismatch,
                        [matrix::size_text(&b), matrix::size_text(&v)],
                    ));
                }
                s.dim = dim_of(r);
                s.mats = vec![b, v];
            }
            _ => return Err(Msg::with(S::OpAlone, [o.name().to_owned()])),
        }
        Ok(s)
    }

    /// Coordenadas de una función, sin los parámetros del documento.
    fn own_vars(&self, f: &Expr, args: Option<Vec<Sym>>) -> Vec<Sym> {
        let given = args.is_some();
        let mut v = Self::natural_vars(f, args);
        if !given {
            v.retain(|v| !self.env.params.contains(v));
        }
        if v.is_empty() {
            v.push(sym("x"));
        }
        v
    }

    /// `solve(ec₁, ec₂, …, x, y, …, x = a..b)`
    fn equations(&mut self, a: &[Expr], s: &mut Study) -> Res<()> {
        let (a, over) = self.split_ranges(a)?;
        let plain = |e: &Expr| matches!(e, Expr::Var(v) if !self.env.funcs.contains_key(v));
        let n = a.iter().skip(1).position(plain).map_or(a.len(), |i| i + 1);
        let mut vars = Vec::new();
        for v in &a[n..] {
            vars.push(self.variable(v)?);
        }
        for e in &a[..n] {
            let [l, r] = self.sides(e)?;
            s.f.push(canonical(&l));
            s.f.push(canonical(&r));
        }
        if vars.is_empty() {
            vars = over.iter().map(|r| r.var.clone()).collect();
        }
        if vars.is_empty() {
            let mut free = Expr::Tuple(s.f.clone()).vars();
            free.retain(|v| !self.env.params.contains(v));
            vars = free.into_iter().collect();
        }
        if vars.is_empty() {
            return Err(S::NoUnknown.into());
        }
        if vars.len() != n || n > 3 {
            return Err(Msg::with(
                S::EquationCount,
                [n.to_string(), vars.len().to_string()],
            ));
        }
        let names = ["x", "y", "z"].map(Expr::var);
        if n == 1 {
            let one = |e: &Expr| curve_y(e, &vars[0]);
            s.show.push(one(&s.f[0]));
            if !s.f[1].is_zero() {
                s.show.push(one(&s.f[1]));
            }
            s.dim = Some(2);
        } else {
            s.dim = Some(n);
            if n == 2 {
                for p in s.f.chunks(2) {
                    let e = p[0].clone().sub(p[1].clone());
                    s.show.push(implicit(
                        2,
                        &substitute(&e, &vars, &names[..2]),
                        &Expr::int(0),
                    ));
                }
            }
        }
        (s.vars, s.over) = (vars, over);
        Ok(())
    }
}

/// Lado por el que se toma un límite.
pub fn side(m: Mode) -> Side {
    match m {
        Mode::Left => Side::Left,
        Mode::Right => Side::Right,
        _ => Side::Both,
    }
}

/// Máximo común divisor de los coeficientes de una suma y de `k`.
fn content(e: &Expr, k: Num) -> Num {
    let e = expand(e);
    let terms = match &e {
        Expr::Add(v) => v.clone(),
        e => vec![e.clone()],
    };
    terms.into_iter().fold(k, |k, t| {
        let (Num::Rat(a, b), Num::Rat(c, d)) = (k, split_coef(t).0) else {
            return Num::ONE;
        };
        let g = |mut a: i128, mut b: i128| {
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a.abs()
        };
        let (a, b, c, d) = (a as i128, b as i128, c as i128, d as i128);
        Num::ratio(g(a * d, c * b), b * d)
    })
}

/// Factoriza un polinomio o una fracción; el numerador y el denominador se
/// reducen antes.
fn factorize(f: &Expr, v: &str) -> Option<Expr> {
    if let Some(e) = rational::factor_expr(f, v) {
        return Some(e);
    }
    let g = canonical(&together(f));
    if let Some(e) = rational::factor_expr(&g, v) {
        return Some(e);
    }
    // Las potencias comunes de otras letras salen fuera.
    let g = canonical(&expand(f));
    let terms = match &g {
        Expr::Add(v) => v.clone(),
        g => vec![g.clone()],
    };
    let degree = |t: &Expr, w: &str| -> i64 {
        let one = |f: &Expr| match f {
            Expr::Var(u) if **u == *w => 1,
            Expr::Pow(b, k) if **b == Expr::var(w) => k.as_int().unwrap_or(0).max(0),
            _ => 0,
        };
        match t {
            Expr::Mul(v) => v.iter().map(one).sum(),
            t => one(t),
        }
    };
    let mut out: Vec<Expr> = Vec::new();
    for w in g.vars().into_iter().filter(|w| **w != *v) {
        let k = terms.iter().map(|t| degree(t, &w)).min().unwrap_or(0);
        if k > 0 {
            out.push(Expr::Var(w).pow(Expr::int(k)));
        }
    }
    if out.is_empty() {
        return None;
    }
    let rest = expand(&prod(vec![g, prod(out.clone()).recip()]));
    match rational::factor_expr(&rest, v)? {
        Expr::Mul(v) => out.extend(v),
        e => out.push(e),
    }
    Some(prod(out))
}

pub fn hessian(f: &Expr, vars: &[Sym]) -> Res<Mat> {
    let d: Vec<Expr> = vars
        .iter()
        .map(|v| calculus::diff(f, v, 1))
        .collect::<Res<_>>()?;
    d.iter()
        .map(|d| vars.iter().map(|v| calculus::diff(d, v, 1)).collect())
        .collect()
}

/// Curvatura o torsión de una curva en función de su parámetro.
pub fn bend(o: OpKind, pos: &[Expr], t: &str) -> Res<Expr> {
    let d = |n: u32| -> Res<Vec<Expr>> { pos.iter().map(|p| calculus::diff(p, t, n)).collect() };
    let (a, b) = (d(1)?, d(2)?);
    let square = |v: &[Expr]| {
        pythagoras(&Expr::Add(
            v.iter().map(|e| e.clone().pow(Expr::int(2))).collect(),
        ))
    };
    if o == OpKind::Torsion {
        if pos.len() != 3 {
            return Err(Msg::with(S::Needs3D, [o.name().to_owned()]));
        }
        let c = geo::cross(&a, &b);
        let top = pythagoras(&geo::dot(&c, &d(3)?));
        return Ok(tidy_expr(&prod(vec![top, square(&c).recip()])));
    }
    let top = if pos.len() == 3 {
        square(&geo::cross(&a, &b)).pow(Expr::rat(1, 2))
    } else {
        let c = prod(vec![a[0].clone(), b[1].clone()]).sub(prod(vec![a[1].clone(), b[0].clone()]));
        Expr::func(Func::Abs, pythagoras(&c))
    };
    Ok(tidy_expr(&prod(vec![
        top,
        square(&a).pow(Expr::rat(-3, 2)),
    ])))
}
