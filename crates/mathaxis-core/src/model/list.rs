//! Listas escritas en las propias fórmulas: rangos, comprensiones, índices y
//! muestras aleatorias.
//!
//! Una lista es una variable cuyo nombre es su contenido, de modo que las
//! fórmulas la tratan como la columna de una tabla: elemento a elemento.

use super::*;
use crate::program::eval_const;
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

/// Elementos de una lista escrita en una fórmula.
const MAX_LIST: usize = 100_000;
/// Elementos que se tratan uno a uno, cada uno con su propia expresión.
pub(super) const MAX_PIECES: usize = 200;
/// Elementos de una lista cuya longitud depende de un parámetro.
const MAX_LIVE: usize = 1000;

/// Nombre de una lista escrita en una fórmula.
pub(super) fn is_list(name: &str) -> bool {
    name.starts_with('[')
}

fn equals(e: &Expr, k: usize) -> Cond {
    Cond {
        lhs: e.clone(),
        op: CmpOp::Eq,
        rhs: Expr::int(k as i64),
    }
}

fn too_long(n: usize) -> Msg {
    Msg::with(S::ListTooLong, [n.to_string()])
}

/// Generador SplitMix64: la misma semilla da siempre la misma muestra.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, salt: u64) -> Rng {
        let mut r = Rng(seed ^ salt.rotate_left(32));
        r.next();
        r
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniforme en `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Normal de media 0 y desviación 1, por el método de Box y Muller.
    fn normal(&mut self) -> f64 {
        let r = (-2.0 * (1.0 - self.unit()).ln()).sqrt();
        r * (std::f64::consts::TAU * self.unit()).cos()
    }
}

impl Resolver<'_> {
    pub(super) fn has_list(&self, e: &Expr) -> bool {
        !self.columns_in([e]).is_empty()
    }

    /// Lista de números, con su contenido por nombre.
    pub(super) fn numbers(&mut self, x: &[Num]) -> Expr {
        let values: Vec<f64> = x.iter().map(|x| x.to_f64()).collect();
        let mut h = DefaultHasher::new();
        values.iter().for_each(|x| x.to_bits().hash(&mut h));
        let stamp = h.finish();
        let short: Vec<String> = x
            .iter()
            .take(9)
            .map(|x| Expr::Num(*x).to_string())
            .collect();
        let short = short.join(", ");
        let name = sym(&if x.len() <= 8 && short.len() < 60 {
            format!("[{short}]")
        } else {
            let first = x.first().map(|x| Expr::Num(*x).to_string());
            format!("[{}, …, #{stamp:x}]", first.unwrap_or_default())
        });
        let exact = x.iter().all(|x| x.is_exact()).then(|| x.into());
        self.lists.entry(name.clone()).or_insert_with(|| Series {
            name: name.clone(),
            values: values.into(),
            exact,
            stamp,
        });
        Expr::Var(name)
    }

    fn places(&mut self, from: usize, n: usize) -> Expr {
        let v: Vec<Num> = (from..from + n).map(|k| Num::int(k as i64)).collect();
        self.numbers(&v)
    }

    /// Lista con estos elementos. Los números son datos, como una columna; lo que
    /// depende de parámetros o coordenadas se elige según el lugar que ocupa. De
    /// puntos se hace un punto de listas.
    pub(super) fn listed(&mut self, v: &[Expr]) -> Res<Expr> {
        if v.is_empty() {
            return Err(S::EmptyList.into());
        }
        if v.iter().any(|e| matches!(e, Expr::Tuple(_))) {
            let n = match &v[0] {
                Expr::Tuple(t) => t.len(),
                _ => 0,
            };
            let mut out = vec![Vec::new(); n];
            for e in v {
                let Expr::Tuple(t) = e else {
                    return Err(S::ListMixed.into());
                };
                if t.len() != n {
                    return Err(S::ListMixed.into());
                }
                out.iter_mut().zip(t).for_each(|(o, e)| o.push(e.clone()));
            }
            let t = out.iter().map(|v| self.listed(v)).collect::<Res<_>>()?;
            return Ok(Expr::Tuple(t));
        }
        v.iter().try_for_each(scalar)?;
        let v: Vec<Expr> = v.iter().map(canonical).collect();
        if let Some(x) = v.iter().map(Expr::as_num).collect::<Option<Vec<Num>>>() {
            return Ok(self.numbers(&x));
        }
        if v.len() > MAX_PIECES {
            return Err(too_long(MAX_PIECES));
        }
        let place = self.places(1, v.len());
        let branches = v.into_iter().enumerate().map(|(k, value)| Branch {
            conds: vec![equals(&place, k + 1)],
            value,
        });
        Ok(Expr::Piecewise(branches.collect(), None))
    }

    /// Donde se espera un número, `[1, 2, 3]` es una lista aunque suelto sea un
    /// vector columna.
    pub(super) fn as_list(&mut self, e: Expr) -> Res<Expr> {
        match e {
            Expr::Matrix(m) if m.iter().all(|r| r.len() == 1) => {
                let v: Vec<Expr> = m.into_iter().flatten().collect();
                self.listed(&v)
            }
            e => Ok(e),
        }
    }

    pub(super) fn as_lists(&mut self, v: Vec<Expr>) -> Res<Vec<Expr>> {
        v.into_iter().map(|e| self.as_list(e)).collect()
    }

    /// Suma y producto con vectores columna que hacen de listas.
    pub(super) fn mixed(&mut self, v: Vec<Expr>, sum: bool) -> Res<Vec<Expr>> {
        let column = |e: &Expr| matches!(e, Expr::Matrix(m) if m.iter().all(|r| r.len() == 1));
        let any = |f: &dyn Fn(&Expr) -> bool| v.iter().any(f);
        let matrix = |e: &Expr| matches!(e, Expr::Matrix(_));
        let vector = |e: &Expr| matches!(e, Expr::Tuple(_));
        let plain = any(&column) && v.iter().all(|e| column(e) || !matrix(e)) && !any(&vector);
        let list = if sum {
            any(&|e| !matrix(e))
        } else {
            any(&|e| !matrix(e) && self.has_list(e))
        };
        if plain && list {
            self.as_lists(v)
        } else {
            Ok(v)
        }
    }

    /// Lo que da nombre a un elemento de una lista, un rango o una muestra.
    pub(super) fn list_op(&mut self, o: OpKind, a: &[Expr], bound: &[Sym]) -> Res<Expr> {
        match o {
            OpKind::List => {
                let mut out = Vec::new();
                for e in a {
                    let e = self.resolve(e, bound)?;
                    let e = self.as_list(e)?;
                    out.extend(self.items(&e)?);
                }
                self.listed(&out)
            }
            OpKind::Steps => self.span(a, bound),
            OpKind::Element => self.element(&a[0], &a[1], bound),
            OpKind::Each => self.comprehension(&a[0], &a[1..], bound),
            _ => self.sample(o, a, bound),
        }
    }

    /// Todos los elementos en su lugar, también los que no están definidos.
    fn items(&mut self, e: &Expr) -> Res<Vec<Expr>> {
        if let Expr::Tuple(t) = e {
            let v = t.iter().map(|e| self.items(e)).collect::<Res<Vec<_>>>()?;
            let n = v.iter().map(Vec::len).max().unwrap_or(0);
            if v.iter().any(|v| v.len() != n && v.len() != 1) {
                return Err(S::ListMixed.into());
            }
            return Ok((0..n)
                .map(|k| Expr::Tuple(v.iter().map(|v| v[k.min(v.len() - 1)].clone()).collect()))
                .collect());
        }
        scalar(e)?;
        let data = self.columns_in([e]);
        if data.is_empty() {
            return Ok(vec![e.clone()]);
        }
        let n = length(&data);
        self.at_places(e, &data, 0..n)
    }

    /// Valor de una expresión con listas en algunos lugares.
    pub(super) fn at_places(
        &self,
        e: &Expr,
        data: &[Series],
        at: impl Iterator<Item = usize> + Clone,
    ) -> Res<Vec<Expr>> {
        let n = at.clone().count();
        let fixed = e.vars().iter().all(|v| data.iter().any(|s| s.name == *v));
        let exact = data.iter().all(|s| s.exact.is_some()) && n * e.size() <= 20_000;
        if let (Expr::Var(_), Some(x)) = (e, &data[0].exact) {
            return Ok(at.map(|k| Expr::Num(x[k])).collect());
        }
        if fixed && !exact {
            let v = columnar(&[e], data, length(data), &|_| None)?.remove(0);
            return Ok(at.map(|k| Expr::Num(data::number(v[k]))).collect());
        }
        if n * e.size() > 40_000 {
            return Err(too_long(MAX_PIECES));
        }
        Ok(at
            .map(|k| {
                canonical(&e.subst(&|v| {
                    let s = data.iter().find(|s| *s.name == *v)?;
                    Some(Expr::Num(s.num(k)))
                }))
            })
            .collect())
    }

    /// `L[3]`, `L[k]` o `L[1...3]`. Lo que no es una lista ni un vector se
    /// multiplica por la matriz de un elemento, como siempre.
    fn element(&mut self, e: &Expr, at: &Expr, bound: &[Sym]) -> Res<Expr> {
        let e = self.resolve(e, bound)?;
        let at = self.resolve(at, bound)?;
        let at = canonical(&self.as_list(at)?);
        scalar(&at)?;
        let parts: Vec<Expr> = match &e {
            Expr::Tuple(t) if t.iter().any(|e| self.has_list(e)) => t.clone(),
            Expr::Matrix(m) if m.iter().all(|r| r.len() == 1) && m.len() > 1 => {
                let v: Vec<Expr> = m.iter().flatten().cloned().collect();
                return self.pick(&v, &at);
            }
            // La coordenada de un punto.
            Expr::Tuple(t) => return self.pick(t, &at),
            e if self.has_list(e) => vec![e.clone()],
            _ => return combine_product(vec![e, Expr::Matrix(vec![vec![at]])]),
        };
        let mut out = Vec::new();
        for p in &parts {
            // Un lugar fijo no necesita conocer los demás elementos.
            let data = self.columns_in([p]);
            out.push(match at.as_int() {
                Some(k) if !data.is_empty() => {
                    let n = length(&data);
                    if k < 1 || k as usize > n {
                        return Err(Msg::with(S::IndexRange, [k.to_string(), n.to_string()]));
                    }
                    let k = k as usize - 1;
                    self.at_places(p, &data, k..k + 1)?.remove(0)
                }
                _ => {
                    let v = self.items(p)?;
                    self.pick(&v, &at)?
                }
            });
        }
        Ok(if matches!(e, Expr::Tuple(_)) {
            Expr::Tuple(out)
        } else {
            out.remove(0)
        })
    }

    fn pick(&mut self, v: &[Expr], at: &Expr) -> Res<Expr> {
        let get = |at: &Expr| -> Res<Expr> {
            let wrong = || Msg::with(S::IndexRange, [at.to_string(), v.len().to_string()]);
            let k = at.as_int().filter(|k| *k >= 1).ok_or_else(wrong)?;
            v.get(k as usize - 1).cloned().ok_or_else(wrong)
        };
        if at.as_num().is_some() {
            return get(at);
        }
        let data = self.columns_in([at]);
        let fixed = at.vars().iter().all(|v| data.iter().any(|s| s.name == *v));
        if fixed {
            let k = self.items(at)?;
            let v = k.iter().map(get).collect::<Res<Vec<_>>>()?;
            return self.listed(&v);
        }
        if v.len() > MAX_PIECES {
            return Err(too_long(MAX_PIECES));
        }
        let branches = v.iter().enumerate().map(|(k, e)| Branch {
            conds: vec![equals(at, k + 1)],
            value: e.clone(),
        });
        Ok(Expr::Piecewise(branches.collect(), None))
    }

    /// Mayor valor que puede tomar una cantidad que depende de parámetros.
    fn reach(&self, e: &Expr) -> Res<f64> {
        let names = e.vars();
        let mut ends = Vec::new();
        for n in &names {
            match self.env.sliders.get(n) {
                Some(s) => ends.push(*s),
                None => return Err(Msg::with(S::ListEnds, [n.to_string()])),
            }
        }
        if ends.len() > 6 {
            return Err(S::TooComplex.into());
        }
        let mut best = f64::NEG_INFINITY;
        for corner in 0..1usize << ends.len() {
            let at = |v: &str| {
                let i = names.iter().position(|n| **n == *v)?;
                Some(ends[i][corner >> i & 1])
            };
            best = best.max(eval_const(e, &at)?);
        }
        Ok(best)
    }

    /// `[1...10]`, `[0, 0.1...1]`. Con parámetros, la lista crece y mengua al
    /// moverlos.
    fn span(&mut self, a: &[Expr], bound: &[Sym]) -> Res<Expr> {
        let a: Vec<Expr> = self.list(a, bound)?;
        a.iter().try_for_each(scalar)?;
        let a: Vec<Expr> = a.iter().map(canonical).collect();
        let (lo, hi) = (a[0].clone(), a[a.len() - 1].clone());
        let ends = [&lo, &hi];
        let value = |e: &Expr| e.vars().is_empty().then(|| eval_const(e, &|_| None));
        let fixed = ends.iter().all(|e| value(e).is_some());
        let step = if a.len() == 3 {
            canonical(&a[1].clone().sub(lo.clone()))
        } else if fixed && eval_const(&hi, &|_| None)? < eval_const(&lo, &|_| None)? {
            Expr::int(-1)
        } else {
            Expr::int(1)
        };
        // El margen admite que `0.1` no sea exacto en binario.
        let count = canonical(&Expr::Mul(vec![
            hi.clone().sub(lo.clone()),
            step.clone().recip(),
        ]));
        if step.is_zero() || step.has_var("x") {
            return Err(S::ListStep.into());
        }
        let live = !(fixed && step.vars().is_empty());
        let n = if live {
            self.reach(&count)?
        } else {
            eval_const(&count, &|_| None)?
        };
        if !n.is_finite() {
            return Err(S::ListStep.into());
        }
        let most = if live { MAX_LIVE } else { MAX_LIST };
        if n >= most as f64 {
            return Err(Msg::with(S::ListTooBig, [most.to_string()]));
        }
        if n < 0.0 {
            return Err(S::EmptyList.into());
        }
        let n = (n + 1e-9).floor() as usize + 1;
        if let (false, Some(a), Some(d)) = (live, lo.as_num(), step.as_num()) {
            let v: Vec<Num> = (0..n).map(|k| a.add(d.mul(Num::int(k as i64)))).collect();
            return Ok(self.numbers(&v));
        }
        let k = self.places(0, n);
        let v = canonical(&Expr::Add(vec![lo, Expr::Mul(vec![k.clone(), step])]));
        if !live {
            let v = self.items(&v)?;
            return self.listed(&v);
        }
        let inside = Cond {
            lhs: k,
            op: CmpOp::Le,
            rhs: Expr::Add(vec![count, Expr::real(1e-9)]),
        };
        Ok(restrict(v, vec![inside]))
    }

    /// `[n^2 for n = 1...10]`. Con varias variables se recorren todas las
    /// combinaciones y la última es la que más deprisa cambia.
    fn comprehension(&mut self, body: &Expr, by: &[Expr], bound: &[Sym]) -> Res<Expr> {
        let (vars, lists) = self.each_of(by, bound)?;
        // Una orden necesita el valor de cada elemento; lo demás se escribe una vez.
        let whole = !ordered(body, &vars) && vars.iter().any(|v| body.has_var(v));
        if whole {
            let e = self.resolve(&spread(body, &vars, &lists), bound)?;
            if matches!(e, Expr::Matrix(_)) {
                return Err(S::ListMixed.into());
            }
            return Ok(e);
        }
        let v = lists
            .iter()
            .map(|l| self.items(l))
            .collect::<Res<Vec<_>>>()?;
        if v[0].len() > 5 * MAX_PIECES {
            return Err(too_long(5 * MAX_PIECES));
        }
        let mut out = Vec::with_capacity(v[0].len());
        for k in 0..v[0].len() {
            let e = body.subst(&|n| vars.iter().position(|w| **w == *n).map(|i| v[i][k].clone()));
            let e = self.resolve(&e, bound)?;
            if self.has_list(&e) || matches!(e, Expr::Matrix(_)) {
                return Err(S::ListMixed.into());
            }
            out.push(e);
        }
        self.listed(&out)
    }

    /// `sphere((k, 0, 0), 1) for k = 1...3`: la misma figura con listas.
    pub(super) fn figures(&mut self, body: &Expr, by: &[Expr]) -> Res<Expr> {
        let (vars, lists) = self.each_of(by, &[])?;
        Ok(spread(body, &vars, &lists))
    }

    /// Variables que recorre una comprensión y la lista de cada una.
    fn each_of(&mut self, by: &[Expr], bound: &[Sym]) -> Res<(Vec<Sym>, Vec<Expr>)> {
        let mut vars: Vec<Sym> = Vec::new();
        let mut lists: Vec<Expr> = Vec::new();
        for c in by {
            let (v, l) = match c {
                Expr::Op(OpKind::Interval, a) => (
                    self.variable(&a[0])?,
                    self.span(&[a[1].clone(), a[2].clone()], bound)?,
                ),
                Expr::Op(_, a) => {
                    let l = self.resolve(&a[1], bound)?;
                    (self.variable(&a[0])?, self.as_list(l)?)
                }
                _ => return Err(S::ExpectedRange.into()),
            };
            if vars.contains(&v) {
                return Err(Msg::with(S::RepeatedRange, [v.to_string()]));
            }
            if !self.has_list(&l) || scalar(&l).is_err() {
                return Err(Msg::with(S::NeedsList, ["for".into()]));
            }
            vars.push(v);
            lists.push(l);
        }
        if lists.len() > 1 {
            let mut all = Vec::new();
            for l in &lists {
                let v = self.items(l)?;
                let v: Option<Vec<Num>> = v.iter().map(Expr::as_num).collect();
                all.push(v.ok_or_else(|| Msg::from(S::ListGrid))?);
            }
            let n: usize = all.iter().map(Vec::len).product();
            if n > MAX_LIST {
                return Err(Msg::with(S::ListTooBig, [MAX_LIST.to_string()]));
            }
            let mut each = n;
            for (l, v) in lists.iter_mut().zip(&all) {
                each /= v.len();
                let x: Vec<Num> = (0..n).map(|k| v[k / each % v.len()]).collect();
                *l = self.numbers(&x);
            }
        }
        Ok((vars, lists))
    }

    /// `random(n)`, `randn(n)` o `random(n, semilla)`.
    fn sample(&mut self, o: OpKind, a: &[Expr], bound: &[Sym]) -> Res<Expr> {
        let n = canonical(&self.resolve(&a[0], bound)?);
        scalar(&n)?;
        let live = !n.vars().is_empty();
        let count = if live {
            self.reach(&n)?
        } else {
            eval_const(&n, &|_| None)?
        };
        let most = if live { MAX_LIVE } else { MAX_LIST };
        if !(1.0..=most as f64).contains(&count) {
            return Err(Msg::with(S::ListTooBig, [most.to_string()]));
        }
        let (seed, salt) = match a {
            [_, seed] => {
                let s = canonical(&self.resolve(seed, bound)?);
                (s.as_int().ok_or(S::BadSeed)? as u64, 0)
            }
            // Sin semilla, la del proyecto y el lugar donde está escrita.
            _ => (
                self.env.seed,
                a.last().and_then(Expr::as_int).unwrap_or(0) as u64,
            ),
        };
        let mut r = Rng::new(seed, salt);
        let v: Vec<Num> = (0..count as usize)
            .map(|_| {
                Num::Real(if o == OpKind::Randn {
                    r.normal()
                } else {
                    r.unit()
                })
            })
            .collect();
        let place = live.then(|| self.places(1, v.len()));
        let v = self.numbers(&v);
        Ok(match place {
            None => v,
            Some(k) => restrict(
                v,
                vec![Cond {
                    lhs: k,
                    op: CmpOp::Le,
                    rhs: n,
                }],
            ),
        })
    }
}

fn spread(body: &Expr, vars: &[Sym], lists: &[Expr]) -> Expr {
    body.subst(&|v| {
        let k = vars.iter().position(|w| **w == *v)?;
        Some(lists[k].clone())
    })
}

/// Alguna orden depende de una de las variables.
fn ordered(e: &Expr, vars: &[Sym]) -> bool {
    if matches!(e, Expr::Op(o, _) if !o.is_complex()) {
        return vars.iter().any(|v| e.has_var(v));
    }
    let mut any = false;
    e.for_children(&mut |c| any |= ordered(c, vars));
    any
}
