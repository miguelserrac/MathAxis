//! Discretización en el espacio: diferencias centradas de cuarto orden sobre
//! una malla uniforme, con nodos fantasma que imponen las condiciones.

use mathaxis_core::{
    calculus,
    document::EdgeRule,
    expr::{sym, Expr},
    lexer::derivative,
    model::{Edge, PdeSystem, DERIVATIVES},
    program::{eval_const, Bound, Evaluator, Program},
    strings::{Msg, S},
};
use rayon::prelude::*;
use std::ops::Range;

/// Valor de los parámetros por su nombre.
pub type Value<'a> = &'a (dyn Fn(&str) -> Option<f64> + Sync);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Der {
    V,
    X,
    Y,
    Xx,
    Yy,
    Xy,
    Xxx,
    X4,
    T,
}

impl Der {
    fn read(s: &str) -> Option<Der> {
        Some(match s {
            "x" => Der::X,
            "y" => Der::Y,
            "xx" => Der::Xx,
            "yy" => Der::Yy,
            "xy" => Der::Xy,
            "xxx" => Der::Xxx,
            "xxxx" => Der::X4,
            "t" => Der::T,
            _ => return None,
        })
    }
}

/// Nodos que ocupa un nodo fantasma a cada lado.
const PAD: usize = 2;
const D1: [f64; 5] = [1.0 / 12.0, -8.0 / 12.0, 0.0, 8.0 / 12.0, -1.0 / 12.0];
const D2: [f64; 5] = [
    -1.0 / 12.0,
    16.0 / 12.0,
    -30.0 / 12.0,
    16.0 / 12.0,
    -1.0 / 12.0,
];
const D3: [f64; 5] = [-0.5, 1.0, 0.0, -1.0, 0.5];
const D4: [f64; 5] = [1.0, -4.0, 6.0, -4.0, 1.0];

/// Nodos fantasma como combinación de los cinco primeros nodos y de la
/// pendiente en el borde, en unidades del paso.
#[derive(Clone, Copy, Debug)]
struct Closure {
    near: [f64; 5],
    far: [f64; 5],
    slope: [f64; 2],
}

/// Polinomio de grado 4 por el valor del borde y los cuatro nodos siguientes.
const FIXED: Closure = Closure {
    near: [5.0, -10.0, 10.0, -5.0, 1.0],
    far: [15.0, -40.0, 45.0, -24.0, 5.0],
    slope: [0.0; 2],
};
/// Polinomio de grado 4 por la pendiente y los cuatro primeros nodos.
const SLOPED: Closure = Closure {
    near: [-10.0 / 3.0, 6.0, -2.0, 1.0 / 3.0, 0.0],
    far: [-80.0 / 3.0, 40.0, -15.0, 8.0 / 3.0, 0.0],
    slope: [-4.0, -20.0],
};
/// Reflexiones, para las derivadas de tercer y cuarto orden.
const ODD: Closure = Closure {
    near: [2.0, -1.0, 0.0, 0.0, 0.0],
    far: [2.0, 0.0, -1.0, 0.0, 0.0],
    slope: [0.0; 2],
};
const EVEN: Closure = Closure {
    near: [0.0, 1.0, 0.0, 0.0, 0.0],
    far: [0.0, 0.0, 1.0, 0.0, 0.0],
    slope: [-2.0, -4.0],
};
/// Salida libre: prolonga la solución con una parábola.
const LEAVE: Closure = Closure {
    near: [3.0, -3.0, 1.0, 0.0, 0.0],
    far: [6.0, -8.0, 3.0, 0.0, 0.0],
    slope: [0.0; 2],
};

enum Rule {
    Value(Program),
    Slope(Program),
    Wrap,
    /// Borde sin condición de una ecuación de advección.
    Open,
}

/// Ecuaciones compiladas, sin valores todavía.
pub struct Compiled {
    pub vars: usize,
    pub order: Vec<usize>,
    /// Derivadas que usan las ecuaciones.
    inputs: Vec<(usize, Der)>,
    rate: Program,
    /// Advección de cada incógnita: ecuación y eje de cada salida extra.
    flow: Vec<(usize, usize)>,
    /// Derivada de la ecuación `i` respecto a cada entrada.
    coefs: Vec<(usize, usize)>,
    jacobian: Program,
    /// Alguna derivada no se ha podido calcular.
    pub rough: bool,
    rules: Vec<[Rule; 4]>,
    init: Vec<[Option<Program>; 2]>,
    /// Hay derivadas de tercer o cuarto orden.
    high: bool,
    /// Bordes en los que se ha supuesto la condición.
    pub assumed: usize,
}

impl Compiled {
    pub fn new(s: &PdeSystem, edges: EdgeRule) -> Result<Compiled, Msg> {
        let n = s.vars.len();
        let mut names = vec![sym("x"), sym("y"), sym("t")];
        let mut inputs = Vec::new();
        for (v, name) in s.vars.iter().enumerate() {
            let mut add = |key: String, d: Der| {
                if s.rhs.iter().any(|e| e.has_var(&key)) {
                    names.push(sym(&key));
                    inputs.push((v, d));
                }
            };
            add(name.to_string(), Der::V);
            for d in DERIVATIVES {
                if let Some(k) = Der::read(d) {
                    add(derivative(name, d), k);
                }
            }
        }
        let coords: Vec<&str> = names.iter().map(|c| &**c).collect();
        let (mut flow, mut coefs, mut rough) = (Vec::new(), Vec::new(), false);
        let (mut outs, mut slopes): (Vec<Expr>, Vec<Expr>) = (s.rhs.clone(), Vec::new());
        for (i, f) in s.rhs.iter().enumerate() {
            for (k, (v, d)) in inputs.iter().enumerate() {
                let name = coords[3 + k];
                if !f.has_var(name) {
                    continue;
                }
                let Ok(e) = calculus::diff(f, name, 1) else {
                    rough = true;
                    continue;
                };
                if e.is_zero() {
                    continue;
                }
                if *v == i && s.order[i] == 1 && matches!(d, Der::X | Der::Y) {
                    flow.push((i, usize::from(*d == Der::Y)));
                    outs.push(e.clone());
                }
                coefs.push((i, k));
                slopes.push(e);
            }
        }
        let refs = |v: &[Expr]| -> Result<Program, Msg> {
            Program::new(&v.iter().collect::<Vec<_>>(), &coords)
        };
        let rate = refs(&outs)?;
        let jacobian = refs(&slopes)?;
        let high = inputs.iter().any(|(_, d)| matches!(d, Der::Xxx | Der::X4));
        let mut on_edge = vec!["x", "y", "t"];
        on_edge.extend(s.vars.iter().map(|v| &**v));
        let mut rules = Vec::with_capacity(n);
        let mut assumed = 0;
        for (v, list) in s.edges.iter().enumerate() {
            let rule = |k: usize| -> Result<(Rule, bool), Msg> {
                let axis = k / 2;
                Ok(match &list[k] {
                    Some(Edge::Value(e)) => (Rule::Value(Program::one(e, &on_edge)?), false),
                    Some(Edge::Slope(e)) => (Rule::Slope(Program::one(e, &on_edge)?), false),
                    Some(Edge::Wrap) => (Rule::Wrap, false),
                    None => {
                        let zero = Program::one(&Expr::int(0), &on_edge)?;
                        let bare = s
                            .edges
                            .iter()
                            .all(|e| e[2 * axis].is_none() && e[2 * axis + 1].is_none());
                        let own = |d: &[Der]| inputs.iter().any(|(w, e)| *w == v && d.contains(e));
                        let bends = if axis == 0 {
                            own(&[Der::Xx, Der::Xxx, Der::X4])
                        } else {
                            own(&[Der::Yy])
                        };
                        let moves = flow.contains(&(v, axis));
                        let r = match edges {
                            EdgeRule::Periodic if bare => Rule::Wrap,
                            EdgeRule::Zero => Rule::Value(zero),
                            _ if moves && !bends => Rule::Open,
                            _ => Rule::Slope(zero),
                        };
                        (r, true)
                    }
                })
            };
            let mut four = Vec::with_capacity(4);
            for k in 0..4 {
                let (r, guess) = rule(k)?;
                assumed += usize::from(guess && k < 2 * s.dims);
                four.push(r);
            }
            let four: [Rule; 4] = four.try_into().map_err(|_| S::PdeSolve)?;
            rules.push(four);
        }
        let mut init = Vec::with_capacity(n);
        for (v, two) in s.init.iter().enumerate() {
            let one =
                |e: &Option<Expr>| e.as_ref().map(|e| Program::one(e, &["x", "y"])).transpose();
            let pair = [one(&two[0])?, one(&two[1])?];
            if s.order[v] > 0 && pair[0].is_none() {
                let at = if s.dims == 2 { "x, y" } else { "x" };
                let t0 = mathaxis_core::model::exact_text(&s.time[0], false);
                return Err(Msg::with(
                    S::PdeNeedsInit,
                    [format!("{}({at}, {t0})", s.vars[v])],
                ));
            }
            init.push(pair);
        }
        Ok(Compiled {
            vars: n,
            order: s.order.clone(),
            inputs,
            rate,
            flow,
            coefs,
            jacobian,
            rough,
            rules,
            init,
            high,
            assumed,
        })
    }

    /// El eje se cierra sobre sí mismo.
    pub fn wraps(&self, axis: usize) -> bool {
        matches!(self.rules[0][2 * axis], Rule::Wrap)
    }

    /// Algún borde fija el valor de una incógnita.
    pub fn is_anchored(&self, dims: usize) -> bool {
        let fixes = |r: &Rule| match r {
            Rule::Value(_) => true,
            // Una pendiente que depende de la incógnita también la fija.
            Rule::Slope(p) => p.reads_beyond(3),
            _ => false,
        };
        let edges = self.rules.iter().all(|r| r[..2 * dims].iter().any(fixes));
        let inner = (0..self.vars).all(|v| {
            self.coefs
                .iter()
                .any(|(i, k)| *i == v && self.inputs[*k].1 == Der::V)
        });
        edges || inner
    }
}

/// Evaluador de una parte de las filas, con su memoria.
struct Worker<'a> {
    rows: Range<usize>,
    rate: Evaluator<'a>,
    jacobian: Evaluator<'a>,
    fields: Vec<Vec<f64>>,
    outs: Vec<Vec<f64>>,
    coefs: Vec<Vec<f64>>,
}

/// Condición de un borde con sus valores en cada nodo.
struct Side<'a> {
    prog: Option<Bound<'a>>,
    values: Vec<f64>,
    /// Cambia con el tiempo o con la solución.
    live: bool,
    fresh: bool,
}

/// Malla con las ecuaciones listas para evaluarse.
pub struct Mesh<'a> {
    c: &'a Compiled,
    /// Nodos con incógnita en cada eje; uno solo si no hay segundo eje.
    pub n: [usize; 2],
    pub lo: [f64; 2],
    pub hi: [f64; 2],
    pub h: [f64; 2],
    dims: usize,
    xs: Vec<f64>,
    ys: Vec<f64>,
    /// Lugar de la velocidad de cada incógnita de segundo orden.
    speed: Vec<Option<usize>>,
    pub len: usize,
    pads: Vec<Vec<f64>>,
    sides: Vec<[Side<'a>; 4]>,
    workers: Vec<Worker<'a>>,
    /// Última advección en los bordes abiertos.
    flows: Vec<Vec<f64>>,
}

/// Tamaño del operador y su reparto, para elegir el método de avance.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spectrum {
    pub radius: f64,
    /// Parte que amortigua y parte que transporta u oscila.
    pub smooth: f64,
    pub moving: f64,
    /// La solución no dependería de forma continua de los datos.
    pub ill_posed: bool,
}

impl<'a> Mesh<'a> {
    pub fn new(
        c: &'a Compiled,
        s: &PdeSystem,
        intervals: [usize; 2],
        val: Value,
    ) -> Result<Mesh<'a>, Msg> {
        let (mut lo, mut hi, mut h, mut n) = ([0.0; 2], [1.0; 2], [1.0; 2], [1; 2]);
        for (k, ends) in s.space.iter().enumerate() {
            lo[k] = eval_const(&ends[0], val)?;
            hi[k] = eval_const(&ends[1], val)?;
            let w = hi[k] - lo[k];
            if !w.is_finite() || w <= 0.0 {
                return Err(Msg::with(S::PdeBadRange, [["x", "y"][k].to_owned()]));
            }
            h[k] = w / intervals[k] as f64;
            n[k] = intervals[k] + usize::from(!c.wraps(k));
        }
        let nodes = n[0] * n[1];
        let mut speed = Vec::new();
        let mut len = c.vars * nodes;
        for o in &c.order {
            speed.push((*o == 2).then_some(len));
            len += if *o == 2 { nodes } else { 0 };
        }
        let line = |k: usize| -> Vec<f64> {
            (0..n[k])
                .map(|i| {
                    if i == intervals[k] {
                        hi[k]
                    } else {
                        lo[k] + h[k] * i as f64
                    }
                })
                .collect()
        };
        let pads = vec![vec![0.0; (n[0] + 2 * PAD) * (n[1] + 2 * PAD)]; c.vars];
        let sides = c
            .rules
            .iter()
            .map(|r| {
                [0, 1, 2, 3].map(|k| {
                    let prog = match &r[k] {
                        Rule::Value(p) | Rule::Slope(p) => Some(p.bind(val)),
                        _ => None,
                    };
                    Side {
                        live: prog.as_ref().is_some_and(|p| p.prog.reads_beyond(2)),
                        prog,
                        values: vec![0.0; n[1 - k / 2]],
                        fresh: false,
                    }
                })
            })
            .collect();
        let parts = if nodes < 4000 {
            1
        } else {
            (rayon::current_num_threads() * 2).clamp(1, n[1])
        };
        let (rate, jacobian) = (c.rate.bind(val), c.jacobian.bind(val));
        let workers = (0..parts)
            .map(|k| {
                let rows = k * n[1] / parts..(k + 1) * n[1] / parts;
                let m = rows.len() * n[0];
                Worker {
                    rows,
                    rate: rate.evaluator(),
                    jacobian: jacobian.evaluator(),
                    fields: vec![vec![0.0; m]; 3 + c.inputs.len()],
                    outs: vec![Vec::new(); c.vars + c.flow.len()],
                    coefs: vec![Vec::new(); c.coefs.len()],
                }
            })
            .collect();
        Ok(Mesh {
            c,
            n,
            lo,
            hi,
            h,
            dims: s.dims,
            xs: line(0),
            ys: if s.dims == 2 { line(1) } else { vec![0.0] },
            speed,
            len,
            pads,
            sides,
            workers,
            flows: vec![vec![0.0; nodes]; c.flow.len()],
        })
    }

    pub fn nodes(&self) -> usize {
        self.n[0] * self.n[1]
    }

    /// Estado inicial. Las velocidades que faltan son nulas.
    pub fn start(&mut self, val: Value) -> Result<Vec<f64>, Msg> {
        let mut y = vec![0.0; self.len];
        let m = self.nodes();
        for v in 0..self.c.vars {
            for (k, p) in self.c.init[v].iter().enumerate() {
                let at = if k == 0 { Some(v * m) } else { self.speed[v] };
                let (Some(p), Some(at)) = (p, at) else {
                    continue;
                };
                let b = p.bind(val);
                let mut ev = b.evaluator();
                for (j, q) in self.ys.iter().enumerate() {
                    for (i, p) in self.xs.iter().enumerate() {
                        let x = ev.at(&[*p, *q]);
                        if !x.is_finite() {
                            return Err(S::PdeBadInit.into());
                        }
                        y[at + j * self.n[0] + i] = x;
                    }
                }
            }
        }
        Ok(y)
    }

    fn value_edge(&self, v: usize, k: usize) -> bool {
        k < 2 * self.dims && matches!(self.c.rules[v][k], Rule::Value(_))
    }

    /// Recalcula los valores de los bordes que cambian.
    fn refresh(&mut self, t: f64, y: &[f64]) {
        let (m, n, vars) = (self.nodes(), self.n, self.c.vars);
        let mut at = vec![0.0; 3 + vars];
        for v in 0..vars {
            for k in 0..2 * self.dims {
                let (xs, ys) = (&self.xs, &self.ys);
                let side = &mut self.sides[v][k];
                let Some(p) = side.prog.as_ref().filter(|_| side.live || !side.fresh) else {
                    continue;
                };
                side.fresh = true;
                let mut ev = p.evaluator();
                for (q, out) in side.values.iter_mut().enumerate() {
                    let (i, j) = match k {
                        0 => (0, q),
                        1 => (n[0] - 1, q),
                        2 => (q, 0),
                        _ => (q, n[1] - 1),
                    };
                    at[..3].copy_from_slice(&[xs[i], ys[j], t]);
                    for w in 0..vars {
                        at[3 + w] = y[w * m + j * n[0] + i];
                    }
                    *out = ev.at(&at);
                }
            }
        }
    }

    /// Escribe en el estado los valores que imponen los bordes.
    pub fn impose(&mut self, t: f64, y: &mut [f64]) {
        self.refresh(t, y);
        let m = self.nodes();
        for v in 0..self.c.vars {
            self.stamp(v, &mut y[v * m..(v + 1) * m], 0, self.n[0]);
        }
    }

    /// Pone los valores de los bordes en una malla que empieza en `first` y
    /// cuyas filas distan `width`.
    fn stamp(&self, v: usize, u: &mut [f64], first: usize, width: usize) {
        let n = self.n;
        for k in 0..2 * self.dims {
            if !self.value_edge(v, k) {
                continue;
            }
            for (q, g) in self.sides[v][k].values.iter().enumerate() {
                let at = first
                    + match k {
                        0 => q * width,
                        1 => q * width + n[0] - 1,
                        2 => q,
                        _ => (n[1] - 1) * width + q,
                    };
                // En una esquina con dos valores, la media.
                let corner = k >= 2
                    && (q == 0 && self.value_edge(v, 0) || q + 1 == n[0] && self.value_edge(v, 1));
                u[at] = if corner { (u[at] + g) / 2.0 } else { *g };
            }
        }
    }

    fn closure(&self, v: usize, k: usize, at: usize) -> Option<Closure> {
        Some(match &self.c.rules[v][k] {
            Rule::Wrap => return None,
            Rule::Value(_) if self.c.high => ODD,
            Rule::Value(_) => FIXED,
            Rule::Slope(_) if self.c.high => EVEN,
            Rule::Slope(_) => SLOPED,
            Rule::Open => {
                let i = self.c.flow.iter().position(|f| *f == (v, k / 2));
                let a = i.map_or(0.0, |i| self.flows[i][at]);
                // `u_t = a u_x`: con `a` positiva la solución va a la izquierda.
                let leaves = if k.is_multiple_of(2) {
                    a > 0.0
                } else {
                    a < 0.0
                };
                if leaves {
                    LEAVE
                } else {
                    EVEN
                }
            }
        })
    }

    /// Copia el estado con los valores de los bordes y sus nodos fantasma.
    fn fill(&mut self, t: f64, y: &[f64]) {
        self.refresh(t, y);
        let (m, n) = (self.nodes(), self.n);
        let w = n[0] + 2 * PAD;
        for v in 0..self.c.vars {
            let mut pad = std::mem::take(&mut self.pads[v]);
            let u = &y[v * m..(v + 1) * m];
            for j in 0..n[1] {
                let at = (j + PAD) * w + PAD;
                pad[at..at + n[0]].copy_from_slice(&u[j * n[0]..(j + 1) * n[0]]);
            }
            self.stamp(v, &mut pad, PAD * w + PAD, w);
            for axis in 0..self.dims {
                let (count, stride) = if axis == 0 { (n[0], 1) } else { (n[1], w) };
                let lines = if axis == 0 { n[1] } else { w };
                for q in 0..lines {
                    let (first, node) = if axis == 0 {
                        ((q + PAD) * w + PAD, q)
                    } else {
                        (PAD * w + q, q.saturating_sub(PAD).min(n[0] - 1))
                    };
                    let last = first + (count - 1) * stride;
                    let at = |k: usize| match k {
                        0 => node * n[0],
                        1 => node * n[0] + n[0] - 1,
                        2 => node,
                        _ => (n[1] - 1) * n[0] + node,
                    };
                    for k in [2 * axis, 2 * axis + 1] {
                        let right = k % 2 == 1;
                        let place = |i: usize| {
                            if right {
                                last - i * stride
                            } else {
                                first + i * stride
                            }
                        };
                        let ghost = |i: usize| {
                            if right {
                                last + i * stride
                            } else {
                                first - i * stride
                            }
                        };
                        let Some(c) = self.closure(v, k, at(k)) else {
                            for i in 1..=PAD {
                                let from = if right {
                                    first + (i - 1) * stride
                                } else {
                                    last + stride - i * stride
                                };
                                pad[ghost(i)] = pad[from];
                            }
                            continue;
                        };
                        // Hacia dentro, la pendiente del lado derecho cambia de signo.
                        let s = self.sides[v][k].values[node.min(n[1 - axis] - 1)]
                            * self.h[axis]
                            * if right { -1.0 } else { 1.0 };
                        for (i, (weights, b)) in [(&c.near, c.slope[0]), (&c.far, c.slope[1])]
                            .iter()
                            .enumerate()
                        {
                            let slope = if *b == 0.0 { 0.0 } else { b * s };
                            let sum: f64 = weights
                                .iter()
                                .enumerate()
                                .filter(|(_, w)| **w != 0.0)
                                .map(|(q, w)| w * pad[place(q)])
                                .sum();
                            pad[ghost(i + 1)] = sum + slope;
                        }
                    }
                }
            }
            self.pads[v] = pad;
        }
    }

    /// Derivadas que piden las ecuaciones en las filas de cada parte.
    fn gather(&mut self, t: f64, y: &[f64], then: impl Fn(&mut Worker<'_>, &Grid<'_>) + Sync) {
        self.fill(t, y);
        let grid = Grid {
            n: self.n,
            h: self.h,
            pads: &self.pads,
            c: self.c,
        };
        let (xs, ys, speed) = (&self.xs, &self.ys, &self.speed);
        let nx = self.n[0];
        let work = |w: &mut Worker<'_>| {
            for (r, j) in w.rows.clone().enumerate() {
                let own = r * nx..(r + 1) * nx;
                w.fields[0][own.clone()].copy_from_slice(xs);
                w.fields[1][own.clone()].fill(ys[j]);
                w.fields[2][own.clone()].fill(t);
                for (k, (v, d)) in grid.c.inputs.iter().enumerate() {
                    let out = &mut w.fields[3 + k][own.clone()];
                    match (*d, speed[*v]) {
                        (Der::T, Some(s)) => out.copy_from_slice(&y[s + j * nx..s + (j + 1) * nx]),
                        (Der::T, None) => out.fill(f64::NAN),
                        _ => grid.derive(*v, *d, j, out),
                    }
                }
            }
            then(w, &grid);
        };
        if self.workers.len() == 1 {
            work(&mut self.workers[0]);
        } else {
            self.workers.par_iter_mut().for_each(work);
        }
    }

    /// Derivada en el tiempo de todo el estado o, sin tiempo, el residuo.
    pub fn rate(&mut self, t: f64, y: &[f64], out: &mut [f64]) {
        self.gather(t, y, |w, grid| {
            let coords: Vec<&[f64]> = w.fields.iter().map(Vec::as_slice).collect();
            w.rate.batch(&coords, &mut w.outs);
            let nx = grid.n[0];
            let (outs, flows) = w.outs.split_at_mut(grid.c.vars);
            for ((v, axis), a) in grid.c.flow.iter().zip(flows) {
                for (r, j) in w.rows.clone().enumerate() {
                    let own = r * nx..(r + 1) * nx;
                    grid.damp(*v, *axis, j, &a[own.clone()], &mut outs[*v][own]);
                }
            }
        });
        let (m, nx) = (self.nodes(), self.n[0]);
        for w in &self.workers {
            let at = w.rows.start * nx..w.rows.end * nx;
            for v in 0..self.c.vars {
                let base = self.speed[v].unwrap_or(v * m);
                out[base + at.start..base + at.end].copy_from_slice(&w.outs[v]);
            }
            for (f, own) in self.flows.iter_mut().zip(&w.outs[self.c.vars..]) {
                f[at.clone()].copy_from_slice(own);
            }
        }
        for v in 0..self.c.vars {
            if let Some(s) = self.speed[v] {
                out[v * m..(v + 1) * m].copy_from_slice(&y[s..s + m]);
            }
        }
        self.clear_fixed(out);
    }

    /// Los nodos con el valor impuesto no evolucionan.
    pub fn clear_fixed(&self, out: &mut [f64]) {
        let m = self.nodes();
        for v in 0..self.c.vars {
            for base in [Some(v * m), self.speed[v]].into_iter().flatten() {
                self.fixed(v, |i| out[base + i] = 0.0);
            }
        }
    }

    fn fixed(&self, v: usize, mut f: impl FnMut(usize)) {
        let n = self.n;
        for k in 0..2 * self.dims {
            if !self.value_edge(v, k) {
                continue;
            }
            match k {
                0 => (0..n[1]).for_each(|j| f(j * n[0])),
                1 => (0..n[1]).for_each(|j| f(j * n[0] + n[0] - 1)),
                2 => (0..n[0]).for_each(&mut f),
                _ => (0..n[0]).for_each(|i| f((n[1] - 1) * n[0] + i)),
            }
        }
    }

    /// Cota del radio espectral y carácter de las ecuaciones.
    pub fn spectrum(&mut self, t: f64, y: &[f64]) -> Spectrum {
        let c = self.c;
        let h = self.h;
        let sloped = c
            .rules
            .iter()
            .flat_map(|r| &r[..2 * self.dims])
            .any(|r| matches!(r, Rule::Slope(_)));
        let second = if sloped && !c.high { 7.5 } else { 16.0 / 3.0 };
        let size = |d: Der, upwind: bool| match d {
            Der::V | Der::T => 1.0,
            Der::X => (1.5 + 0.5 * f64::from(u8::from(upwind))) / h[0],
            Der::Y => (1.5 + 0.5 * f64::from(u8::from(upwind))) / h[1],
            Der::Xx => second / (h[0] * h[0]),
            Der::Yy => second / (h[1] * h[1]),
            Der::Xy => 2.25 / (h[0] * h[1]),
            Der::Xxx => 3.0 / h[0].powi(3),
            Der::X4 => 16.0 / h[0].powi(4),
        };
        self.gather(t, y, |w, _| {
            let coords: Vec<&[f64]> = w.fields.iter().map(Vec::as_slice).collect();
            w.jacobian.batch(&coords, &mut w.coefs);
        });
        let has4 = c.inputs.iter().any(|(_, d)| *d == Der::X4);
        let mut s = Spectrum::default();
        for w in &self.workers {
            for q in 0..w.rows.len() * self.n[0] {
                // Suma de cada ecuación: primer orden, muelle y rozamiento.
                let (mut spring, mut drag, mut plain) = (0.0f64, 0.0f64, 0.0f64);
                let (mut smooth, mut moving) = (0.0f64, 0.0f64);
                let mut cross = [0.0f64; 2];
                for i in 0..c.vars {
                    let (mut sum, mut own) = (0.0, 0.0);
                    // Coeficientes de `u_xx`, `u_yy` y `u_xy`.
                    let mut form = [0.0f64; 3];
                    for ((e, k), col) in c.coefs.iter().zip(&w.coefs) {
                        if *e != i {
                            continue;
                        }
                        let a = col[q];
                        if !a.is_finite() {
                            continue;
                        }
                        let (v, d) = c.inputs[*k];
                        let z = a.abs() * size(d, v == i && c.order[i] == 1);
                        if d == Der::T {
                            own += z;
                            continue;
                        }
                        sum += z;
                        if v == i {
                            match d {
                                Der::Xx => form[0] = a,
                                Der::Yy => form[1] = a,
                                Der::Xy => form[2] = a,
                                _ => {}
                            }
                        }
                        let even = matches!(d, Der::Xx | Der::Yy | Der::X4);
                        if v == i && even {
                            smooth += z;
                            let down = if d == Der::X4 { a > 0.0 } else { a < 0.0 };
                            if down && z > 1e-9 && (d == Der::X4 || !has4) {
                                s.ill_posed = true;
                            }
                        } else if v != i && even {
                            // Difusión cruzada de signos opuestos: oscila.
                            let slot = usize::from(a < 0.0);
                            cross[slot] = cross[slot].max(z);
                        } else if d != Der::V && d != Der::Xy {
                            moving += z;
                        }
                    }
                    let [a, b, d] = form;
                    if d * d > 4.0 * a * b * (1.0 + 1e-9) {
                        s.ill_posed = true;
                    }
                    if c.order[i] == 2 {
                        spring = spring.max(sum);
                        drag = drag.max(own);
                    } else {
                        plain = plain.max(sum);
                    }
                }
                if cross[0] > 0.0 && cross[1] > 0.0 {
                    moving += cross[0].min(cross[1]);
                }
                let wave = (drag + (drag * drag + 4.0 * spring).sqrt()) / 2.0;
                s.radius = s.radius.max(wave).max(plain);
                s.smooth = s.smooth.max(smooth);
                s.moving = s.moving.max(moving);
            }
        }
        if c.order.contains(&2) || c.rough {
            s.moving = s.moving.max(s.smooth).max(1.0);
            s.smooth = 0.0;
        }
        s
    }

    /// Combinación de nodos que da una derivada a lo largo de un eje.
    fn row(
        &self,
        v: usize,
        axis: usize,
        stencil: &[f64; 5],
        scale: f64,
        i: usize,
    ) -> Vec<(usize, f64)> {
        let n = self.n[axis] as isize;
        let mut out: Vec<(usize, f64)> = Vec::with_capacity(10);
        let mut add = |j: usize, w: f64| match out.iter_mut().find(|x| x.0 == j) {
            Some(x) => x.1 += w,
            None => out.push((j, w)),
        };
        for (k, w) in stencil.iter().enumerate() {
            let w = w * scale;
            if w == 0.0 {
                continue;
            }
            let j = i as isize + k as isize - PAD as isize;
            if (0..n).contains(&j) {
                add(j as usize, w);
                continue;
            }
            let right = j >= n;
            let Some(c) = self.closure(v, 2 * axis + usize::from(right), 0) else {
                add(j.rem_euclid(n) as usize, w);
                continue;
            };
            let far = if right { j - n + 1 } else { -j };
            let weights = if far == 1 { &c.near } else { &c.far };
            for (q, x) in weights.iter().enumerate() {
                if *x != 0.0 {
                    add(if right { n as usize - 1 - q } else { q }, w * x);
                }
            }
        }
        out
    }

    /// Elementos no nulos de la matriz del residuo linealizado: fila, columna
    /// y valor.
    pub fn linearize(&mut self, y: &[f64]) -> Vec<(usize, usize, f64)> {
        self.gather(0.0, y, |w, _| {
            let coords: Vec<&[f64]> = w.fields.iter().map(Vec::as_slice).collect();
            w.jacobian.batch(&coords, &mut w.coefs);
        });
        let c = self.c;
        let (m, n, h) = (self.nodes(), self.n, self.h);
        let mut fixed = vec![false; c.vars * m];
        for v in 0..c.vars {
            self.fixed(v, |i| fixed[v * m + i] = true);
        }
        type Row = Vec<(usize, f64)>;
        let table = |v: usize, axis: usize, st: &[f64; 5], scale: f64| -> Vec<Row> {
            (0..n[axis])
                .map(|i| self.row(v, axis, st, scale, i))
                .collect()
        };
        let one = [0.0, 0.0, 1.0, 0.0, 0.0];
        let mut out = Vec::new();
        for (slot, (e, k)) in c.coefs.iter().enumerate() {
            let (v, d) = c.inputs[*k];
            let (sx, sy) = match d {
                Der::V | Der::T => ((one, 1.0), (one, 1.0)),
                Der::X => ((D1, 1.0 / h[0]), (one, 1.0)),
                Der::Y => ((one, 1.0), (D1, 1.0 / h[1])),
                Der::Xx => ((D2, h[0].powi(-2)), (one, 1.0)),
                Der::Yy => ((one, 1.0), (D2, h[1].powi(-2))),
                Der::Xy => ((D1, 1.0 / h[0]), (D1, 1.0 / h[1])),
                Der::Xxx => ((D3, h[0].powi(-3)), (one, 1.0)),
                Der::X4 => ((D4, h[0].powi(-4)), (one, 1.0)),
            };
            let (rx, ry) = (table(v, 0, &sx.0, sx.1), table(v, 1, &sy.0, sy.1));
            for w in &self.workers {
                for (r, j) in w.rows.clone().enumerate() {
                    for i in 0..n[0] {
                        let node = j * n[0] + i;
                        let a = w.coefs[slot][r * n[0] + i];
                        if fixed[e * m + node] || a == 0.0 || !a.is_finite() {
                            continue;
                        }
                        for (q, b) in &ry[j] {
                            for (p, z) in &rx[i] {
                                out.push((e * m + node, v * m + q * n[0] + p, a * b * z));
                            }
                        }
                    }
                }
            }
        }
        for (i, f) in fixed.iter().enumerate() {
            if *f {
                out.push((i, i, 1.0));
            }
        }
        out
    }

    /// Nodos de cada eje tal como se muestran.
    pub fn shown(&self) -> [usize; 2] {
        [0, 1].map(|k| self.n[k] + usize::from(k < self.dims && self.c.wraps(k)))
    }
}

/// Lo que comparten todas las partes durante una evaluación.
struct Grid<'a> {
    n: [usize; 2],
    h: [f64; 2],
    pads: &'a [Vec<f64>],
    c: &'a Compiled,
}

impl Grid<'_> {
    fn width(&self) -> usize {
        self.n[0] + 2 * PAD
    }

    fn sweep(&self, v: usize, j: usize, st: &[f64; 5], stride: usize, scale: f64, out: &mut [f64]) {
        let pad = &self.pads[v];
        let first = (j + PAD) * self.width() + PAD;
        let w = st.map(|x| x * scale);
        let line = |k: usize| &pad[first + k * stride - PAD * stride..][..out.len()];
        let (a, b, c, d, e) = (line(0), line(1), line(2), line(3), line(4));
        for i in 0..out.len() {
            out[i] = w[0] * a[i] + w[1] * b[i] + w[2] * c[i] + w[3] * d[i] + w[4] * e[i];
        }
    }

    fn derive(&self, v: usize, d: Der, j: usize, out: &mut [f64]) {
        let (w, h) = (self.width(), self.h);
        match d {
            Der::V => {
                let at = (j + PAD) * w + PAD;
                out.copy_from_slice(&self.pads[v][at..at + out.len()]);
            }
            Der::X => self.sweep(v, j, &D1, 1, 1.0 / h[0], out),
            Der::Y => self.sweep(v, j, &D1, w, 1.0 / h[1], out),
            Der::Xx => self.sweep(v, j, &D2, 1, h[0].powi(-2), out),
            Der::Yy => self.sweep(v, j, &D2, w, h[1].powi(-2), out),
            Der::Xxx => self.sweep(v, j, &D3, 1, h[0].powi(-3), out),
            Der::X4 => self.sweep(v, j, &D4, 1, h[0].powi(-4), out),
            Der::Xy => {
                let pad = &self.pads[v];
                let scale = 1.0 / (h[0] * h[1]);
                for (i, o) in out.iter_mut().enumerate() {
                    let mut sum = 0.0;
                    for (q, b) in D1.iter().enumerate() {
                        let at = (j + q) * w + i;
                        let line = &pad[at..at + 5];
                        sum += b * line.iter().zip(&D1).map(|(x, y)| x * y).sum::<f64>();
                    }
                    *o = sum * scale;
                }
            }
            Der::T => out.fill(f64::NAN),
        }
    }

    /// Descentra la derivada de la advección hacia donde viene la solución.
    fn damp(&self, v: usize, axis: usize, j: usize, a: &[f64], out: &mut [f64]) {
        let mut bend = vec![0.0; out.len()];
        let stride = if axis == 0 { 1 } else { self.width() };
        self.sweep(v, j, &D4, stride, 1.0 / (12.0 * self.h[axis]), &mut bend);
        for ((o, a), b) in out.iter_mut().zip(a).zip(bend) {
            *o -= a.abs() * b;
        }
    }
}
