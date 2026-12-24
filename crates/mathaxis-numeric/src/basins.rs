//! Cuencas de atracción: a dónde llega la solución que parte de cada punto.
//!
//! Primero se buscan los atractores siguiendo unas cuantas soluciones; después
//! cada punto se integra con el mismo Runge-Kutta que usa la GPU y se asigna al
//! atractor que alcanza.

use crate::{
    control::Control,
    ode::{initial, System},
    phase::{self, Stability},
};
use mathaxis_core::{
    document::Simulation,
    expr::Expr,
    model::OdeSystem,
    program::{Bound, Evaluator, Program},
    strings::{Msg, S},
};
use rayon::prelude::*;

type State = [f64; 4];

/// Soluciones de prueba por lado.
const SEEDS: usize = 22;
/// Pasos como mucho por solución.
const MAX_STEPS: usize = 12_000;
/// Los que se dan cuando hay una fuerza: no se puede parar antes.
const FORCED_STEPS: usize = 3000;
/// Pasos con los que se reconoce un ciclo.
const PATH: usize = 9000;
/// Atractores que se distinguen.
const MAX_FOUND: usize = 24;
/// Puntos que describen los atractores, en total.
pub const MAX_POINTS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Point,
    Cycle,
    /// Ni punto ni curva cerrada en el tiempo observado.
    Strange,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attractor {
    pub shape: Shape,
    pub points: Vec<State>,
    /// Color, estable aunque cambie la vista.
    pub tag: usize,
    /// Parte de la zona que va a parar a él.
    pub share: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fate {
    /// Atractor al que llega, por su posición, y cuándo.
    Reaches(usize, f64),
    Escapes,
    /// No se acerca a ningún atractor hasta el instante dado.
    Unsettled(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Basins {
    /// Campo completado hasta cuatro coordenadas; el tiempo avanza a ritmo 1.
    pub prog: Program,
    /// Parámetros con los que se calculó.
    pub values: Vec<f64>,
    /// Estados y ejes de la zona.
    pub n: usize,
    pub axes: [usize; 2],
    pub base: State,
    pub region: [[f64; 2]; 2],
    pub step: f64,
    pub steps: usize,
    /// Distancia a un punto fijo de la que ya no se sale.
    pub near: f64,
    /// Distancia máxima a un atractor al acabar.
    pub reach: f64,
    pub escape: f64,
    /// Tiempo típico de llegada.
    pub scale: f64,
    pub attractors: Vec<Attractor>,
    pub escaping: f64,
    pub unsettled: f64,
}

fn gap(a: &State, b: &State, n: usize) -> f64 {
    let d: f64 = a[..n]
        .iter()
        .zip(&b[..n])
        .map(|(x, y)| (x - y).powi(2))
        .sum();
    d.sqrt()
}

fn rk4(ev: &mut Evaluator, y: &mut State, h: f64) -> bool {
    let mut f = |y: &State| {
        let mut o = [0.0; 4];
        ev.eval(y, &mut o);
        o
    };
    let on = |y: &State, k: &State, s: f64| -> State { std::array::from_fn(|i| y[i] + s * k[i]) };
    let a = f(y);
    let b = f(&on(y, &a, h / 2.0));
    let c = f(&on(y, &b, h / 2.0));
    let d = f(&on(y, &c, h));
    for i in 0..4 {
        y[i] += h / 6.0 * (a[i] + 2.0 * b[i] + 2.0 * c[i] + d[i]);
    }
    y.iter().all(|x| x.is_finite())
}

/// Las cuencas de este sistema caben en cuatro coordenadas.
pub fn suits(s: &OdeSystem) -> bool {
    let forced = s.rhs.iter().any(|e| e.has_var("t"));
    s.states.len() >= 2 && s.states.len() + usize::from(forced) <= 4
}

impl Basins {
    /// Busca los atractores que se alcanzan desde `region`.
    pub fn find(
        s: &OdeSystem,
        value: &dyn Fn(&str) -> Option<f64>,
        sim: &Simulation,
        axes: [usize; 2],
        region: [[f64; 2]; 2],
        ctl: &Control,
    ) -> Result<Basins, Msg> {
        let n = s.states.len();
        let forced = s.rhs.iter().any(|e| e.has_var("t"));
        if !suits(s) {
            return Err(S::BasinStates.into());
        }
        let (t0, y0) = initial(s, value)?;
        let mut base = [0.0; 4];
        base[..n].copy_from_slice(&y0);
        let mut coords: Vec<&str> = s.states.iter().map(|v| &**v).collect();
        let mut rhs = s.rhs.clone();
        if forced {
            base[n] = t0;
            coords.push("t");
            rhs.push(Expr::int(1));
        }
        let spare = ["𝑝", "𝑞"];
        while rhs.len() < 4 {
            coords.push(spare[rhs.len() - 2]);
            rhs.push(Expr::int(0));
        }
        let all: Vec<&Expr> = rhs.iter().collect();
        let prog = Program::new(&all, &coords)?;
        let size = region
            .iter()
            .map(|r| r[1] - r[0])
            .fold(0.0, f64::max)
            .max(f64::MIN_POSITIVE);
        let mut out = Basins {
            prog,
            values: Vec::new(),
            n,
            axes,
            base,
            region,
            step: 0.01,
            steps: if forced { FORCED_STEPS } else { MAX_STEPS },
            near: 0.004 * size,
            reach: 0.06 * size,
            escape: 1e3 * (size + region.iter().flatten().fold(0.0, |a, x| x.abs().max(a))),
            scale: 1.0,
            attractors: Vec::new(),
            escaping: 0.0,
            unsettled: 0.0,
        };
        out.values = out
            .prog
            .params
            .iter()
            .map(|p| value(p).unwrap_or(f64::NAN))
            .collect();
        let seeds = out.seeds(SEEDS);
        out.step = pace(s, value, &out, &seeds)?;
        if sim.method == mathaxis_core::document::Method::Rk4 {
            out.step = out.step.min(sim.step);
        }

        // Con mucho zoom, la escala la pone el recorrido y no la vista.
        let size = size.max(out.travel(value, &seeds));
        (out.near, out.reach) = (0.004 * size, 0.06 * size);

        // Los equilibrios estables se conocen por la linealización.
        let mut found: Vec<Attractor> = Vec::new();
        if !forced {
            let wide: Vec<[f64; 2]> = (0..n)
                .map(|k| {
                    let r = axes
                        .iter()
                        .position(|a| *a == k)
                        .map_or([base[k] - size, base[k] + size], |i| region[i]);
                    let m = 0.6 * (r[1] - r[0]);
                    [r[0] - m, r[1] + m]
                })
                .collect();
            let eq = phase::equilibria(s, &wide, value, ctl)?;
            for p in eq.points {
                if matches!(p.stability, Stability::StableNode | Stability::StableFocus) {
                    let mut at = base;
                    at[..n].copy_from_slice(&p.at);
                    found.push(Attractor::new(Shape::Point, vec![at]));
                }
            }
        }
        out.separate(&found);

        let b = out.prog.bind(value);
        let (mut times, mut slow) = (Vec::<f64>::new(), false);
        // La segunda vuelta mide cuánto se tarda en llegar a los puntos fijos que
        // solo se han descubierto en la primera.
        for turn in 0..2 {
            let known = found.len();
            let ends: Vec<Option<Trace>> = seeds
                .par_iter()
                .enumerate()
                .map_init(
                    || b.evaluator(),
                    |ev, (i, p)| {
                        if i % 16 == 0 {
                            ctl.set_progress(i as f64 / seeds.len() as f64);
                        }
                        if ctl.is_cancelled() {
                            return None;
                        }
                        out.trace(ev, *p, &found)
                    },
                )
                .collect();
            times.clear();
            let mut rest: Vec<State> = Vec::new();
            for e in ends.into_iter().flatten() {
                match e {
                    Trace::Caught(k) => times.push(k as f64),
                    Trace::Moving(y) => rest.push(y),
                }
            }
            slow = !rest.is_empty();
            if turn == 0 {
                out.gather(&mut b.evaluator(), rest, &mut found, forced, ctl);
            }
            if ctl.is_cancelled() {
                return Err(S::Cancelled.into());
            }
            let new = found[known.min(found.len())..].iter();
            if !new.clone().any(|a| a.shape == Shape::Point) {
                break;
            }
        }
        drop(b);
        let caught = times.len();
        out.separate(&found);
        found.sort_by(|a, b| {
            let r = |x: f64| (x / size * 1e3).round();
            r(a.points[0][axes[0]])
                .total_cmp(&r(b.points[0][axes[0]]))
                .then(r(a.points[0][axes[1]]).total_cmp(&r(b.points[0][axes[1]])))
        });
        found.iter_mut().enumerate().for_each(|(i, a)| a.tag = i);
        // Los puntos de los ciclos se reparten el sitio que queda.
        let curves = found.iter().filter(|a| a.points.len() > 1).count();
        let room = (MAX_POINTS - (found.len() - curves)) / curves.max(1);
        for a in &mut found {
            let len = a.points.len();
            if len > room {
                a.points = (0..room).map(|k| a.points[k * len / room]).collect();
            }
        }
        times.sort_by(f64::total_cmp);
        let typical = times.get(caught / 2).copied().unwrap_or(1000.0);
        out.scale = (typical * out.step).max(out.step);
        // Sin ciclos y con todo resuelto, basta con el tiempo que han necesitado.
        if !forced && curves == 0 && !slow {
            let late = times.last().copied().unwrap_or(0.0) * 1.25;
            out.steps = (late as usize).clamp(200, MAX_STEPS);
        }
        out.attractors = found;
        out.measure(value, ctl);
        Ok(out)
    }

    fn seeds(&self, per: usize) -> Vec<State> {
        (0..per * per)
            .map(|i| {
                let u = [i % per, i / per].map(|k| (k as f64 + 0.5) / per as f64);
                self.start([
                    self.region[0][0] + u[0] * (self.region[0][1] - self.region[0][0]),
                    self.region[1][0] + u[1] * (self.region[1][1] - self.region[1][0]),
                ])
            })
            .collect()
    }

    /// Lo que suelen alejarse las soluciones de su punto de partida.
    fn travel(&self, value: &dyn Fn(&str) -> Option<f64>, seeds: &[State]) -> f64 {
        let b = self.prog.bind(value);
        let mut ev = b.evaluator();
        let mut all: Vec<f64> = Vec::new();
        for p in seeds.iter().step_by(23) {
            let (mut y, mut far) = (*p, 0.0f64);
            for _ in 0..1500 {
                if !rk4(&mut ev, &mut y, self.step) || self.lost(&y) {
                    far = f64::NAN;
                    break;
                }
                far = far.max(gap(p, &y, self.n));
            }
            all.push(far);
        }
        all.retain(|x| x.is_finite());
        all.sort_by(f64::total_cmp);
        // Unas cuantas pueden irse muy lejos: mandan las que se quedan cerca.
        all.get(all.len() / 4).copied().unwrap_or(0.0)
    }

    /// Estado del que parte la solución de un punto de la zona.
    pub fn start(&self, p: [f64; 2]) -> State {
        let mut y = self.base;
        y[self.axes[0]] = p[0];
        y[self.axes[1]] = p[1];
        y
    }

    fn lost(&self, y: &State) -> bool {
        y[..self.n].iter().map(|x| x * x).sum::<f64>() >= self.escape * self.escape
    }

    /// Dos puntos fijos cercanos no comparten zona de captura.
    fn separate(&mut self, found: &[Attractor]) {
        let fixed: Vec<&State> = found
            .iter()
            .filter(|a| a.shape == Shape::Point)
            .map(|a| &a.points[0])
            .collect();
        for (i, a) in fixed.iter().enumerate() {
            for b in &fixed[..i] {
                let d = gap(a, b, self.n);
                if d > 0.0 {
                    self.near = self.near.min(0.1 * d);
                }
            }
        }
    }

    fn trace(&self, ev: &mut Evaluator, mut y: State, found: &[Attractor]) -> Option<Trace> {
        for k in 0..self.steps {
            if !rk4(ev, &mut y, self.step) || self.lost(&y) {
                return None;
            }
            let near = |a: &Attractor| {
                a.shape == Shape::Point && gap(&a.points[0], &y, self.n) < self.near
            };
            if k % 4 == 3 && found.iter().any(near) {
                return Some(Trace::Caught(k));
            }
        }
        Some(Trace::Moving(y))
    }

    /// Camino que sigue desde `y`; `None` si se escapa.
    fn path(&self, ev: &mut Evaluator, mut y: State) -> Option<Vec<State>> {
        let mut out = Vec::with_capacity(PATH);
        for _ in 0..PATH {
            if !rk4(ev, &mut y, self.step) || self.lost(&y) {
                return None;
            }
            out.push(y);
        }
        Some(out)
    }

    /// Un ciclo solo es un atractor si lo que está al lado se acerca a él: las
    /// órbitas de un sistema conservativo no lo son.
    fn attracts(&self, ev: &mut Evaluator, path: &[State]) -> bool {
        let off = |y: &State| {
            let near = |p: &State| gap(p, y, self.n);
            path.iter().map(near).fold(f64::MAX, f64::min)
        };
        let axes = (0..self.n).flat_map(|k| [(k, 1.0), (k, -1.0)]);
        axes.into_iter().all(|(k, s)| {
            let mut y = path[0];
            y[k] += s * 0.3 * self.reach;
            let first = off(&y);
            let end = self.path(ev, y);
            let last = end.and_then(|p| p.last().map(&off));
            last.is_some_and(|d| d < 0.5 * first.max(0.05 * self.reach))
        })
    }

    /// Agrupa las soluciones que acaban recorriendo lo mismo.
    fn gather(
        &self,
        ev: &mut Evaluator,
        rest: Vec<State>,
        found: &mut Vec<Attractor>,
        forced: bool,
        ctl: &Control,
    ) {
        let near_any =
            |list: &[State], p: &State, d: f64| list.iter().any(|q| gap(p, q, self.n) < d);
        let tol = 0.25 * self.reach;
        // Recorrido y estado de cada solución en el instante en que se detiene.
        let mut sets: Vec<(Vec<State>, Vec<State>)> = Vec::new();
        for (tried, end) in rest.into_iter().enumerate() {
            if ctl.is_cancelled() || sets.len() >= MAX_FOUND || tried >= 4 * MAX_POINTS {
                break;
            }
            // Con una fuerza, el mismo sitio puede ser de dos órbitas distintas:
            // cuenta también la fase.
            let known = sets
                .iter_mut()
                .find(|(path, ends)| near_any(if forced { ends } else { path }, &end, 0.3 * tol));
            if let Some(s) = known {
                s.1.push(end);
                continue;
            }
            let old = |a: &Attractor, p: &State| {
                a.shape == Shape::Point && gap(&a.points[0], p, self.n) < 4.0 * self.near
            };
            if found.iter().any(|a| old(a, &end)) {
                continue;
            }
            let Some(path) = self.path(ev, end) else {
                continue;
            };
            let last = &path[path.len() / 2..];
            let spread = last
                .iter()
                .map(|p| gap(p, &last[0], self.n))
                .fold(0.0, f64::max);
            if spread < self.near {
                let at = last[last.len() - 1];
                if !found.iter().any(|a| old(a, &at)) {
                    found.push(Attractor::new(Shape::Point, vec![at]));
                }
                continue;
            }
            // Una solución lenta que aún va hacia un punto fijo no es un ciclo.
            let closer = |a: &Attractor| {
                let d = |p: &State| gap(p, &a.points[0], self.n);
                let far = |v: &[State]| v.iter().map(d).fold(0.0, f64::max);
                a.shape == Shape::Point && far(last) < 0.7 * far(&path[..path.len() / 2])
            };
            if found.iter().any(closer) {
                continue;
            }
            let step = (last.len() / 24).max(1);
            let same = |dense: &[State]| {
                last.iter()
                    .step_by(step)
                    .all(|p| near_any(dense, p, tol.max(0.0125 * spread)))
            };
            match sets.iter_mut().find(|s| same(&s.0)) {
                Some(s) => s.1.push(end),
                None if self.attracts(ev, last) => sets.push((last.to_vec(), vec![end])),
                None => {}
            }
        }
        for (path, mut ends) in sets {
            let shape = if closes(&path, self.n) {
                Shape::Cycle
            } else {
                Shape::Strange
            };
            let points = if forced {
                // Basta con el estado en el instante en que se detiene cada una.
                ends.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
                ends.dedup_by(|a, b| gap(a, b, self.n) < 0.2 * self.near);
                ends
            } else {
                spaced(&path, self.n, 48)
            };
            found.push(Attractor::new(shape, points));
        }
        found.truncate(MAX_FOUND);
    }

    /// Reparto de la zona entre los atractores.
    fn measure(&mut self, value: &dyn Fn(&str) -> Option<f64>, ctl: &Control) {
        const PER: usize = 48;
        let b = self.prog.bind(value);
        let fates: Vec<Fate> = self
            .seeds(PER)
            .par_iter()
            .map_init(
                || b.evaluator(),
                |ev, y| {
                    if ctl.is_cancelled() {
                        Fate::Unsettled(0.0)
                    } else {
                        self.fate(ev, *y)
                    }
                },
            )
            .collect();
        drop(b);
        let share = |f: &dyn Fn(&Fate) -> bool| {
            fates.iter().filter(|x| f(x)).count() as f64 / fates.len() as f64
        };
        let each: Vec<f64> = (0..self.attractors.len())
            .map(|i| share(&|f| matches!(f, Fate::Reaches(k, _) if *k == i)))
            .collect();
        self.escaping = share(&|f| *f == Fate::Escapes);
        self.unsettled = share(&|f| matches!(f, Fate::Unsettled(_)));
        self.attractors
            .iter_mut()
            .zip(each)
            .for_each(|(a, s)| a.share = s);
    }

    /// Destino de la solución que parte de `y`, con los mismos pasos que la GPU.
    pub fn fate(&self, ev: &mut Evaluator, mut y: State) -> Fate {
        for k in 0..self.steps {
            if !rk4(ev, &mut y, self.step) || self.lost(&y) {
                return Fate::Escapes;
            }
            if k % 4 == 3 {
                let near = |a: &Attractor| {
                    a.shape == Shape::Point && gap(&a.points[0], &y, self.n) < self.near
                };
                if let Some(i) = self.attractors.iter().position(near) {
                    return Fate::Reaches(i, (k + 1) as f64 * self.step);
                }
            }
        }
        let mut best = (self.reach, None);
        for (i, a) in self.attractors.iter().enumerate() {
            for p in &a.points {
                let d = gap(p, &y, self.n);
                if d < best.0 {
                    best = (d, Some(i));
                }
            }
        }
        let t = self.steps as f64 * self.step;
        best.1.map_or(Fate::Unsettled(t), |i| Fate::Reaches(i, t))
    }

    pub fn bind(&self, value: &dyn Fn(&str) -> Option<f64>) -> Bound<'_> {
        self.prog.bind(value)
    }

    /// Conserva los colores de los atractores que ya estaban.
    pub fn adopt(&mut self, old: &Basins) {
        let mut used: Vec<usize> = Vec::new();
        let mut fresh = Vec::new();
        for (i, a) in self.attractors.iter_mut().enumerate() {
            let same = |b: &&Attractor| {
                b.points
                    .iter()
                    .any(|p| gap(p, &a.points[0], self.n) < 0.5 * self.reach)
            };
            match old.attractors.iter().find(same) {
                Some(b) if !used.contains(&b.tag) => {
                    a.tag = b.tag;
                    used.push(b.tag);
                }
                _ => fresh.push(i),
            }
        }
        for i in fresh {
            let free = (0..).find(|k| !used.contains(k)).unwrap_or(0);
            self.attractors[i].tag = free;
            used.push(free);
        }
    }
}

impl Attractor {
    fn new(shape: Shape, points: Vec<State>) -> Attractor {
        Attractor {
            shape,
            points,
            tag: 0,
            share: 0.0,
        }
    }
}

enum Trace {
    /// Pasos hasta un punto fijo conocido.
    Caught(usize),
    /// Estado en el que está al acabar el tiempo.
    Moving(State),
}

/// Paso con el que Runge-Kutta es estable y preciso en toda la zona.
fn pace(
    s: &OdeSystem,
    value: &dyn Fn(&str) -> Option<f64>,
    b: &Basins,
    seeds: &[State],
) -> Result<f64, Msg> {
    let sys = System::new(s)?;
    let jac = sys.jacobian().ok_or(S::NoJacobian)?;
    let jb = jac.bind(value);
    let mut je = jb.evaluator();
    let fb = b.prog.bind(value);
    let mut fe = fb.evaluator();
    let n = b.n;
    let mut flat = vec![0.0; n * n];
    let mut size = |y: &State| {
        let mut at = vec![0.0; n + 1];
        at.copy_from_slice(&[&y[..n], &[y.get(n).copied().unwrap_or(0.0)]].concat());
        je.eval(&at, &mut flat);
        flat.iter().map(|x| x * x).sum::<f64>().sqrt()
    };
    // Tamaño de la jacobiana y tiempo que se pasa en él: lo que ya se escapa dura
    // un instante y no debe frenar a los demás.
    let mut all: Vec<(f64, f64)> = Vec::new();
    for y in seeds.iter().step_by(3) {
        let r = size(y);
        all.push((r, 0.2 / r.max(1e-3)));
        // Y a lo largo de la solución, que puede salirse de la zona.
        let (mut z, mut h) = (*y, 0.2 / r.max(1e-3));
        for _ in 0..60 {
            let away = z[..n].iter().any(|x| x.abs() > 0.004 * b.escape);
            if !rk4(&mut fe, &mut z, h.min(1.0)) || away {
                break;
            }
            let r = size(&z);
            h = 0.2 / r.max(1e-3);
            all.push((r, h));
        }
    }
    all.retain(|x| x.0.is_finite());
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = all.iter().map(|x| x.1).sum();
    let mut spent = 0.0;
    let last = all.iter().find(|x| {
        spent += x.1;
        spent >= 0.97 * total
    });
    let r = last.map_or(1.0, |x| x.0);
    Ok((0.5 / r.max(1e-9)).min(0.25))
}

/// La curva vuelve a pasar por donde empezó y repite el camino.
fn closes(path: &[State], n: usize) -> bool {
    let size = path.iter().map(|p| gap(p, &path[0], n)).fold(0.0, f64::max);
    let pace = path
        .windows(2)
        .map(|w| gap(&w[0], &w[1], n))
        .fold(0.0, f64::max);
    let tol = pace.max(1e-3 * size);
    let mut away = false;
    for (k, p) in path.iter().enumerate() {
        let d = gap(p, &path[0], n);
        away |= d > 0.2 * size;
        if away && d < tol {
            // La segunda vuelta debe coincidir con la primera.
            return path[k..]
                .iter()
                .take(k)
                .step_by((k / 40).max(1))
                .all(|q| path[..=k].iter().any(|p| gap(p, q, n) < 2.0 * tol));
        }
    }
    false
}

/// `count` puntos repartidos por igual a lo largo del camino.
fn spaced(path: &[State], n: usize, count: usize) -> Vec<State> {
    let mut at = 0.0;
    let along: Vec<f64> = std::iter::once(0.0)
        .chain(path.windows(2).map(|w| {
            at += gap(&w[0], &w[1], n);
            at
        }))
        .collect();
    // Basta con una vuelta; si no se cierra, con todo.
    let size = path.iter().map(|p| gap(p, &path[0], n)).fold(0.0, f64::max);
    let mut away = false;
    let turn = path.iter().position(|p| {
        let d = gap(p, &path[0], n);
        away |= d > 0.2 * size;
        away && d < 0.02 * size
    });
    let end = turn.map_or(at, |k| along[k]);
    (0..count)
        .map(|k| {
            let s = end * k as f64 / count as f64;
            path[along.partition_point(|x| *x < s).min(path.len() - 1)]
        })
        .collect()
}
