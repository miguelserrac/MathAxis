//! Ecuaciones en derivadas parciales: `pde: u_t = 0.1 u_xx, x = 0..1, t = 0..2`,
//! con las condiciones iniciales y de contorno en filas aparte.

use super::*;
use crate::{
    lexer::{derivative, split_derivative},
    parser::{PdeCond, Range},
};

/// Condición en un extremo del dominio.
#[derive(Clone, Debug, PartialEq)]
pub enum Edge {
    /// `u(0, t) = …`
    Value(Expr),
    /// `u_x(0, t) = …`, la derivada respecto al eje.
    Slope(Expr),
    /// `u(0, t) = u(1, t)`.
    Wrap,
}

/// Sistema de EDP con cada ecuación despejada.
#[derive(Clone, Debug, PartialEq)]
pub struct PdeSystem {
    pub vars: Vec<Sym>,
    /// Dimensiones del espacio: `x`, o `x` e `y`.
    pub dims: usize,
    /// Orden de la derivada en el tiempo de cada incógnita; 0 si no depende de él.
    pub order: Vec<usize>,
    /// Derivada temporal de mayor orden o, sin tiempo, lo que debe anularse.
    pub rhs: Vec<Expr>,
    /// Intervalos de `x`, de `y` si aparece y de `t`.
    pub space: Vec<[Expr; 2]>,
    pub time: [Expr; 2],
    /// Valor inicial y velocidad inicial de cada incógnita.
    pub init: Vec<[Option<Expr>; 2]>,
    /// Extremos de `x` y de `y` de cada incógnita.
    pub edges: Vec<[Option<Edge>; 4]>,
    pub rows: Vec<usize>,
    /// Intervalos que el usuario no ha escrito.
    pub assumed: Vec<Sym>,
}

/// Comienzo del nombre de los sistemas de EDP.
pub const PDE: &str = "pde ";
/// Incógnitas como mucho.
const MAX_VARS: usize = 6;
/// Derivadas que puede llevar una ecuación.
pub const DERIVATIVES: [&str; 9] = ["x", "y", "xx", "yy", "xy", "xxx", "xxxx", "t", "tt"];

impl PdeSystem {
    pub fn key(&self) -> String {
        let v: Vec<&str> = self.vars.iter().map(|v| &**v).collect();
        format!("{PDE}{}", v.join(","))
    }

    /// Sin derivadas en el tiempo: se busca el equilibrio.
    pub fn is_steady(&self) -> bool {
        self.order.iter().all(|o| *o == 0)
    }

    /// Símbolos propios: coordenadas, incógnitas y sus derivadas.
    pub fn own(&self) -> Vec<Sym> {
        let mut out: Vec<Sym> = ["x", "y", "t"].map(sym).to_vec();
        for v in &self.vars {
            out.push(v.clone());
            out.extend(DERIVATIVES.iter().map(|d| sym(&derivative(v, d))));
        }
        out
    }
}

/// `laplacian(u)` como suma de derivadas, y las cruzadas siempre en `xy`.
fn expand(e: &Expr, vars: &BTreeSet<Sym>, flat: bool) -> Res<Expr> {
    match e {
        Expr::Op(op, v) if vars.iter().any(|u| e.has_var(u)) => match &v[..] {
            [Expr::Var(u)] if *op == OpKind::Laplacian => {
                let d = |s: &str| Expr::var(&derivative(u, s));
                Ok(if flat {
                    d("xx")
                } else {
                    Expr::Add(vec![d("xx"), d("yy")])
                })
            }
            _ => Err(S::PdeOperator.into()),
        },
        Expr::Var(v) if v.ends_with("_{yx}") => Ok(Expr::var(&v.replace("_{yx}", "_{xy}"))),
        e => e.try_map(&mut |e| expand(e, vars, flat)),
    }
}

struct Equation {
    row: usize,
    lhs: Expr,
    rhs: Expr,
    vars: BTreeSet<Sym>,
    ranges: Vec<Range>,
}

/// Sistemas, sistema y símbolos de cada fila de condiciones, y errores.
type Built = (
    Vec<PdeSystem>,
    HashMap<usize, (usize, BTreeSet<Sym>)>,
    Vec<(usize, Msg)>,
);

/// Reúne las ecuaciones que comparten incógnitas y les asigna sus condiciones.
pub(super) fn build(
    r: &mut Resolver<'_>,
    unknowns: &BTreeSet<Sym>,
    parsed: &[Result<RowAst, SynError>],
) -> Built {
    let mut errors = Vec::new();
    let mut eqs: Vec<Equation> = Vec::new();
    for (row, p) in parsed.iter().enumerate() {
        let Ok(RowAst::Pde(lhs, rhs, ranges)) = p else {
            continue;
        };
        let vars: BTreeSet<Sym> = [lhs, rhs]
            .iter()
            .flat_map(|e| e.vars())
            .filter_map(|v| {
                let base = split_derivative(&v).map_or(&*v, |x| x.0);
                unknowns.get(base).cloned()
            })
            .collect();
        eqs.push(Equation {
            row,
            lhs: lhs.clone(),
            rhs: rhs.clone(),
            vars,
            ranges: ranges.clone(),
        });
    }
    // Cuántas variables llevan las incógnitas en sus condiciones.
    let conds: Vec<(&Sym, usize)> = parsed
        .iter()
        .filter_map(|p| match p {
            Ok(RowAst::PdeCond(c)) => Some((&c.var, c.args.len())),
            _ => None,
        })
        .collect();
    let mut systems = Vec::new();
    while !eqs.is_empty() {
        // Componente de la primera ecuación que queda.
        let mut group = vec![eqs.remove(0)];
        while let Some(k) = eqs
            .iter()
            .position(|e| group.iter().any(|g| !g.vars.is_disjoint(&e.vars)))
        {
            group.push(eqs.remove(k));
        }
        group.sort_by_key(|e| e.row);
        r.spent = 0;
        r.stack.clear();
        match system(r, &group, &conds) {
            Ok(s) => systems.push(s),
            Err(e) => errors.extend(group.iter().map(|g| (g.row, e.clone()))),
        }
    }
    let mut conds = HashMap::new();
    for (row, p) in parsed.iter().enumerate() {
        let Ok(RowAst::PdeCond(c)) = p else { continue };
        let Some(k) = systems.iter().position(|s| s.vars.contains(&c.var)) else {
            errors.push((row, Msg::with(S::NoEquationFor, [c.var.to_string()])));
            continue;
        };
        r.spent = 0;
        r.stack.clear();
        match condition(r, &mut systems[k], c) {
            Ok(free) => {
                conds.insert(row, (k, free));
            }
            Err(e) => errors.push((row, e)),
        }
    }
    for s in &mut systems {
        if let Some(e) = unmatched(s) {
            errors.push((s.rows[0], e));
        }
    }
    (systems, conds, errors)
}

/// Un eje periódico lo es para todas las incógnitas.
fn unmatched(s: &mut PdeSystem) -> Option<Msg> {
    for axis in 0..s.dims {
        let pair = [2 * axis, 2 * axis + 1];
        let wraps = s
            .edges
            .iter()
            .any(|e| pair.iter().any(|k| e[*k] == Some(Edge::Wrap)));
        if !wraps {
            continue;
        }
        for e in &mut s.edges {
            for k in pair {
                match e[k] {
                    None | Some(Edge::Wrap) => e[k] = Some(Edge::Wrap),
                    _ => return Some(S::PdeWrapAll.into()),
                }
            }
        }
    }
    None
}

fn system(r: &mut Resolver<'_>, group: &[Equation], conds: &[(&Sym, usize)]) -> Res<PdeSystem> {
    let vars: BTreeSet<Sym> = group.iter().flat_map(|g| g.vars.iter().cloned()).collect();
    if vars.is_empty() {
        return Err(S::PdeNoUnknown.into());
    }
    if vars.len() > MAX_VARS {
        return Err(Msg::with(S::PdeTooMany, [MAX_VARS.to_string()]));
    }
    if vars.len() != group.len() {
        let n = [vars.len().to_string(), group.len().to_string()];
        return Err(Msg::with(S::PdeCount, n));
    }
    let mut ranges: HashMap<Sym, [Expr; 2]> = HashMap::new();
    for q in group.iter().flat_map(|g| &g.ranges) {
        if !matches!(&*q.var, "x" | "y" | "t") {
            return Err(Msg::with(S::PdeRange, [q.var.to_string()]));
        }
        let ends = [r.resolve(&q.lo, &[])?, r.resolve(&q.hi, &[])?].map(|e| canonical(&e));
        match ranges.get(&q.var) {
            Some(old) if *old != ends => {
                return Err(Msg::with(S::RepeatedRange, [q.var.to_string()]))
            }
            _ => ranges.insert(q.var.clone(), ends),
        };
    }
    let mut used: BTreeSet<Sym> = BTreeSet::new();
    for g in group {
        g.lhs.collect_vars(&mut used);
        g.rhs.collect_vars(&mut used);
    }
    let uses = |c: char| {
        used.iter().any(|v| {
            &**v == c.encode_utf8(&mut [0; 4])
                || split_derivative(v).is_some_and(|(b, d)| vars.contains(b) && d.contains(c))
        })
    };
    // El plano se reconoce por `y`, por las condiciones o por un laplaciano del
    // que no se sabe nada más.
    let moving = ranges.contains_key("t") || uses('t');
    let args: Vec<usize> = conds
        .iter()
        .filter(|c| vars.contains(c.0))
        .map(|c| c.1)
        .collect();
    let bare = args.is_empty() && !ranges.contains_key("x");
    let lap = |e: &Expr| e.any(&|e| matches!(e, Expr::Op(OpKind::Laplacian, _)));
    let flat = ranges.contains_key("y")
        || uses('y')
        || args.contains(&(2 + usize::from(moving)))
        || bare && group.iter().any(|g| lap(&g.lhs) || lap(&g.rhs));
    let dims = if flat { 2 } else { 1 };
    let mut bound: Vec<Sym> = ["x", "y", "t"].map(sym).to_vec();
    for v in &vars {
        bound.push(v.clone());
        bound.extend(DERIVATIVES.iter().map(|d| sym(&derivative(v, d))));
    }
    // `F = 0` de cada ecuación y la incógnita que despeja.
    let mut list: Vec<(usize, Sym, usize, Expr)> = Vec::new();
    let strange = used.iter().find(|v| {
        split_derivative(v).is_some_and(|(b, d)| {
            vars.contains(b) && d != "yx" && !DERIVATIVES.contains(&d)
                || dims == 2 && vars.contains(b) && matches!(d, "xxx" | "xxxx")
        })
    });
    if let Some(v) = strange {
        return Err(Msg::with(S::PdeDerivative, [v.to_string()]));
    }
    for g in group {
        let side = |r: &mut Resolver<'_>, e: &Expr| {
            let e = r.resolve(&expand(e, &vars, dims == 1)?, &bound)?;
            scalar(&e).map(|()| e)
        };
        let f = side(r, &g.lhs)?.sub(side(r, &g.rhs)?);
        let tops: Vec<(Sym, usize)> = vars
            .iter()
            .filter_map(|v| {
                let has = |d: &str| f.has_var(&derivative(v, d));
                let k = if has("tt") { 2 } else { usize::from(has("t")) };
                (k > 0).then(|| (v.clone(), k))
            })
            .collect();
        let (v, k, rhs) = match &tops[..] {
            [] => {
                // Sin tiempo, la incógnita es la que el usuario escribe primero.
                let free = |v: &&Sym| !list.iter().any(|l| l.1 == **v) && g.vars.contains(*v);
                let v = vars.iter().find(free).ok_or(S::PdeSolve)?;
                (v.clone(), 0, f)
            }
            [(v, k)] => {
                let top = derivative(v, if *k == 2 { "tt" } else { "t" });
                let a = simplify(&calculus::diff(&f, &top, 1)?).into_expr();
                if a.has_var(&top) || a.is_zero() {
                    return Err(Msg::with(S::PdeLinearTime, [top]));
                }
                let b = f.subst1(&top, &Expr::int(0));
                let rhs = simplify(&Expr::Mul(vec![b.neg(), a.recip()])).into_expr();
                (v.clone(), *k, rhs)
            }
            _ => return Err(S::PdeSolve.into()),
        };
        if list.iter().any(|l| l.1 == v) {
            return Err(Msg::with(S::Repeated, [v.to_string()]));
        }
        list.push((g.row, v, k, rhs));
    }
    let steady = list[0].2 == 0;
    if list.iter().any(|l| (l.2 == 0) != steady) {
        return Err(S::PdeMixed.into());
    }
    if steady && list.iter().any(|l| l.3.has_var("t")) {
        return Err(S::PdeSteadyTime.into());
    }
    if steady
        && !list.iter().all(|l| {
            ["xx", "yy", "x", "y", "xxxx"]
                .iter()
                .any(|d| l.3.has_var(&derivative(&l.1, d)))
        })
    {
        return Err(S::PdeSolve.into());
    }
    let mut assumed = Vec::new();
    let mut range = |v: &str| {
        ranges.get(v).cloned().unwrap_or_else(|| {
            assumed.push(sym(v));
            [Expr::int(0), Expr::int(1)]
        })
    };
    let space = ["x", "y"][..dims].iter().map(|v| range(v)).collect();
    let time = if steady {
        [Expr::int(0), Expr::int(1)]
    } else {
        range("t")
    };
    let n = list.len();
    Ok(PdeSystem {
        dims,
        space,
        time,
        rows: list.iter().map(|l| l.0).collect(),
        order: list.iter().map(|l| l.2).collect(),
        vars: list.iter().map(|l| l.1.clone()).collect(),
        rhs: list.into_iter().map(|l| l.3).collect(),
        init: vec![[None, None]; n],
        edges: vec![[None, None, None, None]; n],
        assumed,
    })
}

fn condition(r: &mut Resolver<'_>, s: &mut PdeSystem, c: &PdeCond) -> Res<BTreeSet<Sym>> {
    let names: Vec<&str> = match (s.dims, s.is_steady()) {
        (1, true) => vec!["x"],
        (1, false) => vec!["x", "t"],
        (_, true) => vec!["x", "y"],
        (_, false) => vec!["x", "y", "t"],
    };
    let example = format!("{}({})", c.var, names.join(", "));
    if c.args.len() != names.len() {
        return Err(Msg::with(S::PdeCondArgs, [example]));
    }
    // El argumento que no es una variable dice dónde se impone.
    let mut at = None;
    for (k, (a, n)) in c.args.iter().zip(&names).enumerate() {
        if matches!(a, Expr::Var(v) if **v == **n) {
            continue;
        }
        if at.is_some() {
            return Err(Msg::with(S::PdeCondArgs, [example]));
        }
        at = Some((k, canonical(&r.resolve(a, &[])?)));
    }
    let Some((k, at)) = at else {
        return Err(Msg::with(S::PdeCondArgs, [example]));
    };
    let i = s.vars.iter().position(|v| *v == c.var).unwrap_or(0);
    let axis = names[k];
    let der = c.der.as_ref().map(|d| d.to_string());
    let written = match &der {
        Some(d) => derivative(&c.var, d),
        None => c.var.to_string(),
    };
    let twice = |old: bool| {
        if old {
            Err(Msg::with(S::Repeated, [written.clone()]))
        } else {
            Ok(())
        }
    };
    let mut bound: Vec<Sym> = names.iter().map(|n| sym(n)).collect();
    bound.remove(k);
    let mut free = BTreeSet::new();
    at.collect_vars(&mut free);
    // Solo una pendiente puede depender de la propia incógnita: `u_x(1, t) = -u`.
    if axis != "t" && der.is_some() {
        bound.push(c.var.clone());
    } else if s.vars.iter().any(|v| c.value.has_var(v)) {
        return Err(S::PdeCondUnknown.into());
    }
    let mut value = |r: &mut Resolver<'_>| -> Res<Expr> {
        let e = r.resolve(&c.value, &bound)?;
        scalar(&e)?;
        e.collect_vars(&mut free);
        for b in &bound {
            free.remove(b);
        }
        Ok(e)
    };
    if axis == "t" {
        if at != s.time[0] {
            let t0 = exact_text(&s.time[0], false);
            return Err(Msg::with(S::PdeCondStart, [t0]));
        }
        let order = match der.as_deref() {
            None => 0,
            Some("t") if s.order[i] == 2 => 1,
            _ => return Err(Msg::with(S::InitOrder, [written])),
        };
        if c.wrap.is_some() {
            return Err(Msg::with(S::PdeCondArgs, [example]));
        }
        twice(s.init[i][order].is_some())?;
        s.init[i][order] = Some(value(r)?);
        return Ok(free);
    }
    let ends = &s.space[k];
    let Some(side) = ends.iter().position(|e| *e == at) else {
        let [a, b] = [0, 1].map(|j| exact_text(&ends[j], false));
        return Err(Msg::with(S::PdeCondEdge, [axis.to_owned(), a, b]));
    };
    let slot = 2 * k + side;
    if let Some(w) = &c.wrap {
        // `u(0, t) = u(1, t)`: los dos extremos del mismo eje.
        let other = w.get(k).map(|e| r.resolve(e, &[])).transpose()?;
        let fits = other.is_some_and(|e| canonical(&e) == ends[1 - side]) && der.is_none();
        if !fits {
            return Err(S::PdeWrapForm.into());
        }
        twice(s.edges[i][2 * k].is_some() || s.edges[i][2 * k + 1].is_some())?;
        s.edges[i][2 * k] = Some(Edge::Wrap);
        s.edges[i][2 * k + 1] = Some(Edge::Wrap);
        return Ok(free);
    }
    twice(s.edges[i][slot].is_some())?;
    let e = value(r)?;
    s.edges[i][slot] = Some(match der.as_deref() {
        None => Edge::Value(e),
        Some(d) if d == axis => Edge::Slope(e),
        _ => return Err(Msg::with(S::PdeCondSlope, [axis.to_owned()])),
    });
    Ok(free)
}
