//! Ecuaciones en derivadas parciales por el método de líneas.

mod march;
mod space;
mod steady;

pub use march::{End, Scheme};
pub use space::Value;

use crate::Control;
use march::{march, March, Plan};
use mathaxis_core::{
    document::{Simulation, PDE_NODES},
    model::PdeSystem,
    program::eval_const,
    strings::{Msg, S},
    table::Table,
};
use space::{Compiled, Mesh};

/// Intervalos por eje si el usuario no los elige.
const USUAL: [usize; 2] = [200, 128];
/// Error relativo permitido al avanzar en el tiempo.
const TOLERANCE: [f64; 2] = [1e-10, 1e-7];
/// Cuánto se relaja en la solución de contraste, para que la diferencia note
/// también el error del avance en el tiempo.
const SLACK: f64 = 30.0;
/// Instantes que se guardan y memoria que ocupan como mucho.
const FRAMES: [usize; 2] = [401, 241];
const MAX_VALUES: usize = 12_000_000;

/// Cómo se ha calculado la solución y cuánto se puede confiar en ella.
#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub scheme: Scheme,
    pub end: End,
    pub steps: usize,
    pub rejected: usize,
    /// Mayor paso estable del Runge–Kutta clásico con esta malla.
    pub stable_step: f64,
    pub unstable: bool,
    /// Diferencia con la mitad de nodos, que acota el error.
    pub error: Option<f64>,
    /// Bordes en los que se ha supuesto la condición.
    pub assumed: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solution {
    pub vars: Vec<String>,
    pub dims: usize,
    /// Nodos de cada eje, extremos incluidos.
    pub nodes: [usize; 2],
    pub lo: [f64; 2],
    pub hi: [f64; 2],
    /// Un único instante si es un equilibrio.
    pub times: Vec<f64>,
    /// Por instante, incógnita, fila y columna.
    values: Vec<f32>,
    /// Extremos de cada incógnita en todo el tiempo.
    pub range: Vec<[f64; 2]>,
    /// Estado en los instantes pedidos, con toda su precisión.
    pub stops: Vec<(f64, Vec<f64>)>,
    pub health: Health,
}

/// Resuelve el sistema; `stops` son instantes que se quieren con precisión.
pub fn solve(
    s: &PdeSystem,
    sim: &Simulation,
    stops: &[f64],
    val: Value,
    ctl: &Control,
) -> Result<Solution, Msg> {
    let c = Compiled::new(s, sim.pde.edges)?;
    let k = s.dims - 1;
    let most = *PDE_NODES[k].end() as usize;
    let mut n = match sim.pde.nodes {
        0 => USUAL[k],
        n => (n as usize).min(most),
    };
    n += n % 2;
    // En dos dimensiones, el mismo paso en los dos ejes si el dominio lo permite.
    let mut mesh = [n, 1];
    if s.dims == 2 {
        let mut w = [1.0; 2];
        for (w, r) in w.iter_mut().zip(&s.space) {
            *w = eval_const(&r[1], val)? - eval_const(&r[0], val)?;
        }
        let long = w[0].max(w[1]);
        mesh = w.map(|x| {
            let m = (n as f64 * x / long).round().max(16.0) as usize;
            m + m % 2
        });
    }
    let mut out = attempt(s, &c, mesh, sim, stops, val, ctl, 1.0)?;
    let whole = matches!(out.health.end, End::Done | End::BlewUp(_));
    if whole && !out.health.unstable && !ctl.is_cancelled() {
        // La misma solución con la mitad de nodos da una cota del error.
        let half = mesh.map(|m| if m == 1 { 1 } else { m / 2 });
        if let Ok(b) = attempt(s, &c, half, sim, &[], val, ctl, SLACK) {
            if b.health.end == End::Done {
                out.health.error = out.distance(&b).map(|d| d / 3.0);
            }
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn attempt(
    s: &PdeSystem,
    c: &Compiled,
    intervals: [usize; 2],
    sim: &Simulation,
    stops: &[f64],
    val: Value,
    ctl: &Control,
    slack: f64,
) -> Result<Solution, Msg> {
    let mut m = Mesh::new(c, s, intervals, val)?;
    let nodes = m.shown();
    let size = nodes[0] * nodes[1] * c.vars;
    let mut out = Solution {
        vars: s.vars.iter().map(|v| v.to_string()).collect(),
        dims: s.dims,
        nodes,
        lo: m.lo,
        hi: m.hi,
        times: vec![0.0],
        values: Vec::new(),
        range: Vec::new(),
        stops: Vec::new(),
        health: Health {
            scheme: Scheme::Newton,
            end: End::Done,
            steps: 0,
            rejected: 0,
            stable_step: 0.0,
            unstable: false,
            error: None,
            assumed: c.assumed,
        },
    };
    let frame = Shape {
        n: m.n,
        shown: nodes,
        vars: c.vars,
    };
    if s.is_steady() {
        if !c.is_anchored(s.dims) {
            return Err(S::PdeNeedsValue.into());
        }
        let mut y = vec![0.0; m.len];
        out.health.steps = steady::settle(&mut m, &mut y, ctl)?;
        if ctl.is_cancelled() {
            out.health.end = End::Cancelled(0.0);
        }
        frame.push(&y, |x| out.values.push(x as f32));
        out.measure();
        return Ok(out);
    }
    let t0 = eval_const(&s.time[0], val)?;
    let t1 = eval_const(&s.time[1], val)?;
    if !(t1 - t0).is_finite() || t1 <= t0 {
        return Err(Msg::with(S::PdeBadRange, ["t".to_owned()]));
    }
    let count = FRAMES[s.dims - 1].min(MAX_VALUES / size.max(1)).max(2);
    out.times = (0..count)
        .map(|i| t0 + (t1 - t0) * i as f64 / (count - 1) as f64)
        .collect();
    let mut y = m.start(val)?;
    m.impose(t0, &mut y);
    let spectrum = m.spectrum(t0, &y);
    if spectrum.ill_posed {
        return Err(S::PdeIllPosed.into());
    }
    let grid = m.nodes();
    let parts: Vec<(usize, usize)> = (0..m.len / grid)
        .map(|i| (i * grid, (i + 1) * grid))
        .collect();
    let mut wanted: Vec<f64> = stops
        .iter()
        .copied()
        .filter(|t| (t0..=t1).contains(t))
        .collect();
    wanted.sort_by(f64::total_cmp);
    wanted.dedup();
    let plan = Plan {
        from: t0,
        to: t1,
        tol: TOLERANCE[s.dims - 1] * slack,
        step: sim.pde.step,
        times: &out.times.clone(),
        stops: &wanted,
        parts: &parts,
        share: if slack > 1.0 {
            [0.85, 1.0]
        } else {
            [0.0, 0.85]
        },
    };
    let (mut values, mut exact) = (Vec::with_capacity(size * count), Vec::new());
    let r: March = march(
        &mut m,
        &mut y,
        &spectrum,
        &plan,
        &mut |_, y| frame.push(y, |x| values.push(x as f32)),
        &mut |k, y| {
            let mut all = Vec::with_capacity(size);
            frame.push(y, |x| all.push(x));
            exact.push((wanted[k], all));
        },
        ctl,
    );
    out.times.truncate(values.len() / size);
    out.values = values;
    out.stops = exact;
    out.health = Health {
        scheme: r.scheme,
        end: r.end,
        steps: r.steps,
        rejected: r.rejected,
        stable_step: r.stable_step,
        unstable: r.unstable,
        ..out.health
    };
    out.measure();
    Ok(out)
}

/// Disposición del estado en la malla que se muestra.
struct Shape {
    n: [usize; 2],
    shown: [usize; 2],
    vars: usize,
}

impl Shape {
    fn push(&self, y: &[f64], mut f: impl FnMut(f64)) {
        let m = self.n[0] * self.n[1];
        for v in 0..self.vars {
            for j in 0..self.shown[1] {
                for i in 0..self.shown[0] {
                    f(y[v * m + (j % self.n[1]) * self.n[0] + i % self.n[0]]);
                }
            }
        }
    }
}

/// Pesos del polinomio cúbico por cuatro nodos seguidos alrededor de `x`,
/// medido en nodos, y el primero de ellos.
fn cubic(x: f64, n: usize) -> (usize, usize, [f64; 4]) {
    if n < 4 {
        let i = (x.floor().max(0.0) as usize).min(n.saturating_sub(2));
        let q = if n == 1 { 0.0 } else { x - i as f64 };
        return (i, n.min(2), [1.0 - q, q, 0.0, 0.0]);
    }
    let i = (x.floor() - 1.0).clamp(0.0, (n - 4) as f64) as usize;
    let q = x - i as f64;
    let w = [
        -(q - 1.0) * (q - 2.0) * (q - 3.0) / 6.0,
        q * (q - 2.0) * (q - 3.0) / 2.0,
        -q * (q - 1.0) * (q - 3.0) / 2.0,
        q * (q - 1.0) * (q - 2.0) / 6.0,
    ];
    (i, 4, w)
}

impl Solution {
    fn plane(&self) -> usize {
        self.nodes[0] * self.nodes[1]
    }

    /// Valores guardados en un instante, por filas.
    pub fn frame(&self, k: usize, v: usize) -> &[f32] {
        let m = self.plane();
        let at = (k * self.vars.len() + v) * m;
        self.values.get(at..at + m).unwrap_or(&[])
    }

    fn measure(&mut self) {
        let n = self.vars.len();
        self.range = vec![[f64::MAX, f64::MIN]; n];
        for (k, part) in self
            .values
            .chunks_exact(self.nodes[0] * self.nodes[1])
            .enumerate()
        {
            let r = &mut self.range[k % n];
            for x in part.iter().filter(|x| x.is_finite()) {
                r[0] = r[0].min(f64::from(*x));
                r[1] = r[1].max(f64::from(*x));
            }
        }
        for r in &mut self.range {
            if r[0] > r[1] {
                *r = [0.0, 0.0];
            }
        }
    }

    pub fn steady(&self) -> bool {
        self.health.scheme == Scheme::Newton
    }

    /// Lugar de un instante entre los guardados.
    pub fn place(&self, t: f64) -> f64 {
        let (Some(a), Some(b)) = (self.times.first(), self.times.last()) else {
            return 0.0;
        };
        if b <= a {
            return 0.0;
        }
        ((t - a) / (b - a)).clamp(0.0, 1.0) * (self.times.len() - 1) as f64
    }

    /// Solución de toda la malla en un instante cualquiera.
    pub fn at_time(&self, v: usize, t: f64) -> Vec<f32> {
        let (i, n, w) = cubic(self.place(t), self.times.len());
        let mut out = vec![0.0f32; self.plane()];
        for (k, w) in w[..n].iter().enumerate() {
            if *w != 0.0 {
                for (o, x) in out.iter_mut().zip(self.frame(i + k, v)) {
                    *o += *w as f32 * x;
                }
            }
        }
        out
    }

    /// Lugar de un punto en la malla; `None` fuera del dominio.
    fn spot(&self, at: [f64; 2]) -> Option<[(usize, usize, [f64; 4]); 2]> {
        let mut out = [(0, 1, [1.0, 0.0, 0.0, 0.0]); 2];
        for k in 0..self.dims {
            let w = self.hi[k] - self.lo[k];
            let q = (at[k] - self.lo[k]) / w;
            if !(-1e-9..=1.0 + 1e-9).contains(&q) {
                return None;
            }
            out[k] = cubic(
                q.clamp(0.0, 1.0) * (self.nodes[k] - 1) as f64,
                self.nodes[k],
            );
        }
        Some(out)
    }

    fn mix(&self, spot: &[(usize, usize, [f64; 4]); 2], f: impl Fn(usize) -> f64) -> f64 {
        let [(i, m, a), (j, n, b)] = spot;
        let mut sum = 0.0;
        for q in 0..*n {
            for p in 0..*m {
                sum += a[p] * b[q] * f((j + q) * self.nodes[0] + i + p);
            }
        }
        sum
    }

    /// Valor en un punto y un instante del dominio.
    pub fn value(&self, v: usize, at: [f64; 2], t: f64) -> Option<f64> {
        let spot = self.spot(at)?;
        let m = self.plane();
        if let Some((_, y)) = self.stops.iter().find(|s| s.0 == t) {
            return Some(self.mix(&spot, |i| y[v * m + i]));
        }
        let (i, n, w) = cubic(self.place(t), self.times.len());
        Some(
            (0..n)
                .map(|k| {
                    let frame = self.frame(i + k, v);
                    w[k] * self.mix(&spot, |q| f64::from(frame[q]))
                })
                .sum(),
        )
    }

    /// Mayor diferencia en los nodos comunes con una malla de la mitad.
    fn distance(&self, b: &Solution) -> Option<f64> {
        let step = |k: usize| {
            let (n, m) = (self.nodes[k] - 1, b.nodes[k].max(2) - 1);
            if n == 0 {
                Some(1)
            } else {
                n.is_multiple_of(m).then(|| n / m)
            }
        };
        let (sx, sy) = (step(0)?, step(1)?);
        let mut worst = 0.0f64;
        // Las mallas gruesas pueden guardar más instantes que las finas.
        for (k, t) in self.times.iter().enumerate() {
            if *t > *b.times.last()? * (1.0 + 1e-12) {
                break;
            }
            for v in 0..self.vars.len() {
                let fine = self.frame(k, v);
                let coarse = if b.times.len() == self.times.len() {
                    b.frame(k, v).to_vec()
                } else {
                    b.at_time(v, *t)
                };
                for j in 0..b.nodes[1] {
                    for i in 0..b.nodes[0] {
                        let x = fine[j * sy * self.nodes[0] + i * sx];
                        worst = worst.max(f64::from((x - coarse[j * b.nodes[0] + i]).abs()));
                    }
                }
            }
        }
        // Los valores guardados tienen siete cifras.
        let big = self
            .range
            .iter()
            .flatten()
            .fold(0.0f64, |m, x| m.max(x.abs()));
        worst.is_finite().then(|| worst.max(2e-7 * big))
    }

    /// Mayor valor absoluto de una incógnita en todo el tiempo.
    pub fn scale(&self, v: usize) -> f64 {
        self.range
            .get(v)
            .map_or(0.0, |r| r[1].max(-r[0]))
            .max(1e-300)
    }

    /// Datos en columnas: toda la evolución en una dimensión, o el instante
    /// más cercano a `t` en dos.
    pub fn table(&self, key: &str, t: f64) -> Table {
        let mut head = vec!["x"];
        if self.dims == 2 {
            head.push("y");
        }
        if !self.steady() {
            head.insert(0, "t");
        }
        let mut out = Table::new(key, &head);
        out.columns.extend(self.vars.iter().cloned());
        let frames = if self.dims == 2 {
            let k = self.place(t).round() as usize;
            k..k + 1
        } else {
            0..self.times.len()
        };
        let at = |k: usize, i: usize| {
            let n = (self.nodes[k].max(2) - 1) as f64;
            self.lo[k] + (self.hi[k] - self.lo[k]) * i as f64 / n
        };
        for k in frames {
            for q in 0..self.plane() {
                let mut row = Vec::with_capacity(head.len() + self.vars.len());
                if !self.steady() {
                    row.push(self.times[k]);
                }
                row.push(at(0, q % self.nodes[0]));
                if self.dims == 2 {
                    row.push(at(1, q / self.nodes[0]));
                }
                row.extend((0..self.vars.len()).map(|v| f64::from(self.frame(k, v)[q])));
                out.rows.push(row);
            }
        }
        out
    }
}
