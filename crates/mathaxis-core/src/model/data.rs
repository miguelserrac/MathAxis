//! Listas de números: columnas de las tablas, sus estadísticos, ajustes de
//! modelos, interpolación, histogramas y distribuciones.

use super::*;
use crate::{
    data::{segments, sorted},
    num::parse_decimal,
    program::Program,
};
use std::{
    collections::hash_map::DefaultHasher,
    fmt,
    hash::{Hash, Hasher},
    sync::Arc,
};

/// Nombre de una lista escrita en una fórmula.
pub(super) fn is_list(name: &str) -> bool {
    name.starts_with('[')
}

/// Columna de datos a la que se refiere una fórmula.
#[derive(Clone)]
pub struct Series {
    pub name: Sym,
    pub values: Arc<[f64]>,
    /// Identifica el contenido.
    pub stamp: u64,
}

impl PartialEq for Series {
    fn eq(&self, o: &Series) -> bool {
        self.name == o.name && self.stamp == o.stamp
    }
}

impl fmt::Debug for Series {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.name, self.stamp)
    }
}

/// Columnas de una tabla, ya resueltas.
#[derive(Clone, Debug, PartialEq)]
pub struct TableModel {
    pub names: Vec<Sym>,
    pub cols: Vec<Expr>,
    pub data: Vec<Series>,
    pub rows: usize,
    pub dim: usize,
}

fn in_order(e: &Expr, out: &mut Vec<Sym>) {
    if let Expr::Var(v) = e {
        if !out.contains(v) {
            out.push(v.clone());
        }
    }
    e.for_children(&mut |e| in_order(e, out));
}

/// Filas con dato en todas las series.
pub fn length(data: &[Series]) -> usize {
    data.iter().map(|s| s.values.len()).min().unwrap_or(0)
}

/// Valores de varias expresiones para cada fila de los datos.
pub fn columnar(
    e: &[&Expr],
    data: &[Series],
    rows: usize,
    value: &dyn Fn(&str) -> Option<f64>,
) -> Res<Vec<Vec<f64>>> {
    let names: Vec<&str> = data.iter().map(|s| &*s.name).collect();
    let mut out = vec![Vec::with_capacity(rows); e.len()];
    for (e, out) in e.iter().zip(&mut out) {
        // Lo más habitual: la columna tal cual.
        if let Expr::Var(v) = e {
            if let Some(s) = data.iter().find(|s| s.name == *v) {
                out.extend(s.values.iter().take(rows));
                out.resize(rows, f64::NAN);
                continue;
            }
        }
        let p = Program::one(e, &names)?;
        let b = p.bind(value);
        let mut ev = b.evaluator();
        let mut at = vec![0.0; data.len()];
        for r in 0..rows {
            for (a, s) in at.iter_mut().zip(data) {
                *a = s.values.get(r).copied().unwrap_or(f64::NAN);
            }
            out.push(ev.at(&at));
        }
    }
    Ok(out)
}

/// Elementos de una lista que se suman símbolo a símbolo.
const MAX_SYMBOLIC: usize = 60;
/// Elementos que se suman como fracciones exactas.
const MAX_EXACT: usize = 1000;
/// Tramos de una interpolación dentro de otra fórmula.
const MAX_PIECES: usize = 200;

fn exact(x: f64) -> Option<Expr> {
    let t = format!("{}", x.abs());
    if t.len() > 12 {
        return None;
    }
    let n = parse_decimal(&t).filter(|n| n.is_exact())?;
    Some(Expr::Num(if x < 0.0 { n.neg() } else { n }))
}

impl Resolver<'_> {
    /// Columnas de datos que aparecen en unas expresiones.
    pub(super) fn columns_in<'a>(&self, e: impl IntoIterator<Item = &'a Expr>) -> Vec<Series> {
        let mut v = BTreeSet::new();
        e.into_iter().for_each(|e| e.collect_vars(&mut v));
        let mut out: Vec<Series> = v
            .iter()
            .filter_map(|v| self.env.data.get(v).or(self.lists.get(v)).cloned())
            .collect();
        out.sort_by_key(|s| self.env.columns.iter().position(|c| *c == s.name));
        out
    }

    /// Lista con estos elementos. Los números son datos, como una columna; lo que
    /// depende de parámetros se elige según el lugar que ocupa.
    pub(super) fn listed(&mut self, v: &[Expr]) -> Res<Expr> {
        let v: Vec<Expr> = v.iter().map(canonical).collect();
        v.iter().try_for_each(scalar)?;
        let floats: Option<Vec<f64>> = v.iter().map(|e| e.as_num().map(|n| n.to_f64())).collect();
        if let Some(x) = floats {
            return Ok(self.numbers(&x));
        }
        if v.len() > MAX_PIECES {
            return Err(Msg::with(S::ListTooLong, [MAX_PIECES.to_string()]));
        }
        let place: Vec<f64> = (1..=v.len()).map(|k| k as f64).collect();
        let place = self.numbers(&place);
        let branches = v.into_iter().enumerate().map(|(k, value)| Branch {
            conds: vec![Cond {
                lhs: place.clone(),
                op: CmpOp::Eq,
                rhs: Expr::int(k as i64 + 1),
            }],
            value,
        });
        Ok(Expr::Piecewise(branches.collect(), None))
    }

    /// Lista de números, con su contenido por nombre.
    pub(super) fn numbers(&mut self, x: &[f64]) -> Expr {
        let mut h = DefaultHasher::new();
        x.iter().for_each(|x| x.to_bits().hash(&mut h));
        let stamp = h.finish();
        let short: Vec<String> = x.iter().take(9).map(|x| x.to_string()).collect();
        let short = short.join(", ");
        let name = sym(&if x.len() <= 8 && short.len() < 60 {
            format!("[{short}]")
        } else {
            let first = x.first().copied().unwrap_or(f64::NAN);
            format!("[{first}, …, #{stamp:x}]")
        });
        self.lists.entry(name.clone()).or_insert_with(|| Series {
            name: name.clone(),
            values: x.into(),
            stamp,
        });
        Expr::Var(name)
    }

    /// Argumento que debe ser una lista: `[1, 2, 3]` lo es aquí, aunque suelto sea
    /// un vector columna.
    fn as_list(&mut self, e: Expr) -> Res<Expr> {
        match e {
            Expr::Matrix(m) if m.iter().all(|r| r.len() == 1) => {
                let v: Vec<Expr> = m.into_iter().flatten().collect();
                self.listed(&v)
            }
            e => Ok(e),
        }
    }

    /// Elementos de una lista como expresiones.
    fn elements(&mut self, e: &Expr) -> Res<Vec<Expr>> {
        let data = self.columns_in([e]);
        if data.is_empty() {
            return Ok(match e {
                Expr::Tuple(v) => v.clone(),
                Expr::Matrix(m) if m.iter().all(|r| r.len() == 1) => {
                    m.iter().flatten().cloned().collect()
                }
                e => {
                    scalar(e)?;
                    vec![e.clone()]
                }
            });
        }
        scalar(e)?;
        let n = length(&data);
        let fixed = e.vars().iter().all(|v| data.iter().any(|s| s.name == *v));
        if fixed {
            let v = columnar(&[e], &data, n, &|_| None)?.remove(0);
            let whole = matches!(e, Expr::Var(_)) && n <= MAX_EXACT;
            return Ok(v
                .into_iter()
                .filter(|x| x.is_finite())
                .map(|x| exact(x).filter(|_| whole).unwrap_or(Expr::real(x)))
                .collect());
        }
        if n > MAX_SYMBOLIC {
            return Err(Msg::with(S::ListTooLong, [MAX_SYMBOLIC.to_string()]));
        }
        Ok((0..n)
            .filter(|r| data.iter().all(|s| s.values[*r].is_finite()))
            .map(|r| {
                canonical(&e.subst(&|v| {
                    let s = data.iter().find(|s| *s.name == *v)?;
                    Some(exact(s.values[r]).unwrap_or(Expr::real(s.values[r])))
                }))
            })
            .collect())
    }

    /// `min` o `max` de una lista; `None` si no lo es.
    pub(super) fn extreme(&mut self, f: Func, e: &Expr) -> Res<Option<Expr>> {
        if self.columns_in([e]).is_empty() {
            return Ok(None);
        }
        let v = self.elements(e)?;
        if let Some(x) = v
            .iter()
            .map(|e| e.as_num().map(|n| n.to_f64()))
            .collect::<Option<Vec<f64>>>()
        {
            let best = x.iter().copied().enumerate().reduce(|a, b| {
                if (b.1 > a.1) == (f == Func::Max) {
                    b
                } else {
                    a
                }
            });
            return Ok(Some(best.map_or(Expr::real(f64::NAN), |b| v[b.0].clone())));
        }
        Ok(v.into_iter().reduce(|a, b| Expr::Fn(f, vec![a, b])))
    }

    /// Media, mediana, desviación típica, suma o número de elementos.
    pub(super) fn statistic(&mut self, o: OpKind, a: &[Expr], bound: &[Sym]) -> Res<Expr> {
        let e = self.resolve(&a[0], bound)?;
        let mut v = self.elements(&e)?;
        let n = v.len();
        if o == OpKind::Count {
            return Ok(Expr::int(n as i64));
        }
        let need = if o == OpKind::Stdev { 2 } else { 1 };
        if n < need {
            return Err(Msg::with(
                S::ListTooShort,
                [o.name().to_owned(), need.to_string()],
            ));
        }
        let floats: Option<Vec<f64>> = v.iter().map(|e| e.as_num().map(|n| n.to_f64())).collect();
        // Con números reales se opera en coma flotante, sin acumular símbolos.
        if let Some(x) = floats.filter(|_| v.iter().any(Expr::has_real)) {
            let mean = x.iter().sum::<f64>() / n as f64;
            return Ok(Expr::real(match o {
                OpKind::Total => x.iter().sum(),
                OpKind::Mean => mean,
                OpKind::Median => {
                    let mut x = x;
                    x.sort_by(f64::total_cmp);
                    (x[(n - 1) / 2] + x[n / 2]) / 2.0
                }
                _ => {
                    let s: f64 = x.iter().map(|x| (x - mean).powi(2)).sum();
                    (s / (n - 1) as f64).sqrt()
                }
            }));
        }
        let over = |e: Expr, k: i64| Expr::Mul(vec![e, Expr::int(k).recip()]);
        Ok(canonical(&match o {
            OpKind::Total => Expr::Add(v),
            OpKind::Mean => over(Expr::Add(v), n as i64),
            OpKind::Median => {
                let key = |e: &Expr| e.as_num().map(|n| n.to_f64());
                if v.iter().any(|e| key(e).is_none()) {
                    return Err(S::MedianParams.into());
                }
                v.sort_by(|a, b| {
                    key(a)
                        .partial_cmp(&key(b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                over(Expr::Add(vec![v[(n - 1) / 2].clone(), v[n / 2].clone()]), 2)
            }
            _ => {
                let mean = canonical(&over(Expr::Add(v.clone()), n as i64));
                let s = v
                    .into_iter()
                    .map(|e| e.sub(mean.clone()).pow(Expr::int(2)))
                    .collect();
                Expr::func(Func::Sqrt, over(Expr::Add(s), n as i64 - 1))
            }
        }))
    }

    /// `spline(x_1, y_1, x)` como función a trozos.
    pub(super) fn interpolation(&mut self, o: OpKind, a: &[Expr], bound: &[Sym]) -> Res<Expr> {
        let Some(at) = a.get(2) else {
            return Err(Msg::with(S::OpAlone, [o.name().to_owned()]));
        };
        let (x, y) = (self.resolve(&a[0], bound)?, self.resolve(&a[1], bound)?);
        let at = self.resolve(at, bound)?;
        scalar(&at)?;
        let (x, y) = (self.elements(&x)?, self.elements(&y)?);
        let floats = |v: &[Expr]| -> Res<Vec<f64>> {
            v.iter()
                .map(|e| crate::program::eval_const(e, &|_| None))
                .collect()
        };
        let p = sorted(&floats(&x)?, &floats(&y)?);
        if p.len() < 2 {
            return Err(Msg::with(
                S::ListTooShort,
                [o.name().to_owned(), "2".into()],
            ));
        }
        if p.len() > MAX_PIECES {
            return Err(Msg::with(S::ListTooLong, [MAX_PIECES.to_string()]));
        }
        let num = |x: f64| exact(x).unwrap_or(Expr::real(x));
        let s = segments(&p, o == OpKind::Spline);
        let branches = s.iter().enumerate().map(|(i, c)| {
            let t = canonical(&at.clone().sub(num(p[i][0])));
            let terms = c
                .iter()
                .enumerate()
                .filter(|(_, c)| **c != 0.0)
                .map(|(k, c)| Expr::Mul(vec![num(*c), t.clone().pow(Expr::int(k as i64))]));
            let cond = |lhs: Expr, rhs: Expr| Cond {
                lhs,
                op: CmpOp::Le,
                rhs,
            };
            let mut conds = vec![cond(at.clone(), num(p[i + 1][0]))];
            if i == 0 {
                conds.insert(0, cond(num(p[0][0]), at.clone()));
            }
            Branch {
                conds,
                value: canonical(&Expr::Add(terms.collect())),
            }
        });
        // Antes del primer dato no hay valor: cada tramo empieza donde acaba el anterior.
        let mut branches: Vec<Branch> = branches.collect();
        let first = Cond {
            lhs: num(p[0][0]),
            op: CmpOp::Le,
            rhs: at.clone(),
        };
        for b in branches.iter_mut().skip(1) {
            b.conds.insert(0, first.clone());
        }
        Ok(Expr::Piecewise(branches, None))
    }

    /// Órdenes que dibujan datos o distribuciones.
    pub(super) fn chart(&mut self, o: OpKind, a: &[Expr]) -> Res<Study> {
        let mut s = Study::new(o);
        s.dim = Some(2);
        match o {
            OpKind::Histogram => {
                let n = a.len();
                let named = matches!(a.last(), Some(Expr::Var(v)) if **v == *"density");
                if named {
                    s.mode = Mode::Density;
                }
                if n - usize::from(named) > 2 {
                    return Err(self.bad_mode(&a[2], &[Mode::Density]));
                }
                s.f = vec![self.resolve(&a[0], &[])?];
                if n - usize::from(named) == 2 {
                    s.at = vec![self.scalar_at(&a[1])?];
                }
            }
            OpKind::Spline | OpKind::Interpolate => {
                s.f = vec![self.resolve(&a[0], &[])?, self.resolve(&a[1], &[])?];
                if let Some(x) = a.get(2) {
                    s.at = vec![self.scalar_at(x)?];
                }
            }
            _ => {
                for e in a {
                    s.at.push(self.scalar_at(e)?);
                }
                let n = if matches!(o, OpKind::Normal | OpKind::Binomial) {
                    2
                } else {
                    1
                };
                if a.len() == n + 1 {
                    return Err(Msg::with(S::DistributionEnds, [o.name().to_owned()]));
                }
                return Ok(s);
            }
        }
        let f = std::mem::take(&mut s.f).into_iter();
        s.f = f.map(|e| self.as_list(e)).collect::<Res<_>>()?;
        s.f.iter().try_for_each(scalar)?;
        s.data = self.columns_in(&s.f);
        if s.data.is_empty() {
            return Err(Msg::with(S::NeedsList, [o.name().to_owned()]));
        }
        Ok(s)
    }

    /// Miembro de un ajuste, donde los vectores columna son listas.
    fn fitted_side(&mut self, e: &Expr) -> Res<Expr> {
        let e = self.lists_inside(e)?;
        self.member(&e)
    }

    fn lists_inside(&mut self, e: &Expr) -> Res<Expr> {
        if matches!(e, Expr::Matrix(_)) {
            let m = self.resolve(e, &[])?;
            return self.as_list(m);
        }
        e.try_map(&mut |c| self.lists_inside(c))
    }

    /// `y_1 ~ m x_1 + b`: lo que no está definido se ajusta.
    pub(super) fn regression(&mut self, l: &Expr, r: &Expr) -> Res<Study> {
        let mut s = Study::new(OpKind::Regression);
        let mut only = Vec::new();
        let (y, f) = (self.fitted_side(l)?, self.fitted_side(r)?);
        let y = split_restriction(y, &mut only);
        let f = split_restriction(f, &mut only);
        scalar(&y)?;
        scalar(&f)?;
        let given = self.columns_in([&y]);
        if given.is_empty() {
            return Err(S::FitNeedsColumn.into());
        }
        let by = self.columns_in([&f]);
        let known =
            |v: &Sym| self.env.data.contains_key(v) || is_list(v) || self.env.params.contains(v);
        // En el orden en que se escriben; al final, los de funciones propias.
        let all = f.vars();
        in_order(r, &mut s.vars);
        s.vars.retain(|v| all.contains(v));
        let rest = all.iter().filter(|v| !s.vars.contains(v)).cloned();
        let rest: Vec<Sym> = rest.collect();
        s.vars.extend(rest);
        s.vars.retain(|v| !known(v));
        if let Some(v) = s
            .vars
            .iter()
            .find(|v| matches!(&***v, "x" | "y" | "z" | "θ" | "φ" | "ρ"))
        {
            return Err(Msg::with(S::FitCoordinate, [v.to_string()]));
        }
        if s.vars.is_empty() {
            return Err(S::FitNothing.into());
        }
        if s.vars.len() > MAX_UNKNOWNS {
            return Err(Msg::with(S::FitTooMany, [MAX_UNKNOWNS.to_string()]));
        }
        // La curva solo tiene sentido si se ajusta una columna, no una función de ella.
        let plain = matches!(l, Expr::Var(v) if self.env.columns.contains(v));
        let to = |e: &Expr| {
            e.subst(&|v| {
                by.iter()
                    .position(|s| *s.name == *v)
                    .map(|i| Expr::var(["x", "y"][i]))
            })
        };
        if plain && by.len() == 1 {
            s.show.push(Kind::Curve(Curve::Y(to(&f))));
            s.dim = Some(2);
        } else if plain && by.len() == 2 {
            s.show
                .push(Kind::Surface(Box::new(surface(SurfaceForm::Z, to(&f)))));
            s.dim = Some(3);
        }
        let filter = restrict(Expr::int(1), only);
        s.data = self.columns_in([&y, &f, &filter]);
        s.f = vec![y, f, filter];
        Ok(s)
    }

    pub(super) fn table(&mut self, cols: &[Sym], rows: usize) -> Result<TableModel, (usize, Msg)> {
        let cols_e: Vec<Expr> = cols
            .iter()
            .enumerate()
            .map(|(k, c)| {
                let e = self.resolve(&Expr::Var(c.clone()), &[]);
                e.and_then(|e| scalar(&e).map(|()| e)).map_err(|m| (k, m))
            })
            .collect::<Result<_, _>>()?;
        let solid = matches!(cols, [_, _, z] if z.starts_with('z'));
        Ok(TableModel {
            names: cols.to_vec(),
            data: self.columns_in(&cols_e),
            cols: cols_e,
            rows,
            dim: if solid { 3 } else { 2 },
        })
    }
}

/// Parámetros que se ajustan a la vez.
const MAX_UNKNOWNS: usize = 12;

/// Un objeto con listas es un objeto por elemento.
pub(super) fn lift(r: &Resolver<'_>, k: Kind) -> Res<Kind> {
    let mut all = Vec::new();
    match &k {
        Kind::Table(_) | Kind::Each(..) => return Ok(k),
        Kind::Calc(c) if matches!(&**c, Calc::Study(s) if !s.data.is_empty()) => return Ok(k),
        k => k.exprs(&mut |e| all.push(e)),
    }
    let data = r.columns_in(all);
    if data.is_empty() {
        return Ok(k);
    }
    match k {
        Kind::Value(_)
        | Kind::Point(_)
        | Kind::Vector { .. }
        | Kind::Curve(_)
        | Kind::Implicit { dim: 2, .. }
        | Kind::Region(_) => Ok(Kind::Each(Box::new(k), data)),
        _ => Err(S::ListNotHere.into()),
    }
}
