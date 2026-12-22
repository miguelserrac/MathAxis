//! Integradores de ecuaciones diferenciales: RK4 y Dormand-Prince 5(4).

use crate::control::Control;
use mathaxis_core::{
    document::{Method, Simulation},
    model::OdeSystem,
    program::{eval_const, Bound, Evaluator, Program},
    strings::Msg,
};

/// Puntos que se conservan de cada trayectoria.
pub const MAX_POINTS: usize = 20_000;
const MAX_STEPS: usize = 5_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stop {
    /// Llegó al final del intervalo.
    #[default]
    End,
    /// La solución crece sin límite.
    Diverged,
    /// El segundo miembro no está definido.
    Undefined,
    /// El paso necesario es menor que la precisión de `f64`.
    MinStep,
    TooManySteps,
    Cancelled,
}

/// Sistema compilado: las coordenadas son los estados y, al final, `t`.
#[derive(Clone, Debug)]
pub struct System {
    pub prog: Program,
    pub n: usize,
}

impl System {
    pub fn new(s: &OdeSystem) -> Result<System, Msg> {
        let mut coords: Vec<&str> = s.states.iter().map(|v| &**v).collect();
        coords.push("t");
        let rhs: Vec<_> = s.rhs.iter().collect();
        Ok(System {
            prog: Program::new(&rhs, &coords)?,
            n: s.states.len(),
        })
    }
}

/// Instante y estado iniciales. Lo que no se indica vale 1 para las
/// variables y 0 para sus derivadas.
pub fn initial(s: &OdeSystem, value: &dyn Fn(&str) -> Option<f64>) -> Result<(f64, Vec<f64>), Msg> {
    let t0 = match &s.t0 {
        Some(t) => eval_const(t, value)?,
        None => 0.0,
    };
    let y = s
        .init
        .iter()
        .zip(&s.states)
        .map(|(e, name)| match e {
            Some(e) => eval_const(e, value),
            None => Ok(if name.contains('\'') { 0.0 } else { 1.0 }),
        })
        .collect::<Result<_, _>>()?;
    Ok((t0, y))
}

struct Rhs<'a> {
    ev: Evaluator<'a>,
    at: Vec<f64>,
}

impl<'a> Rhs<'a> {
    fn new(b: &Bound<'a>, n: usize) -> Self {
        Rhs {
            ev: b.evaluator(),
            at: vec![0.0; n + 1],
        }
    }
    fn eval(&mut self, t: f64, y: &[f64], out: &mut [f64]) {
        let n = y.len();
        self.at[..n].copy_from_slice(y);
        self.at[n] = t;
        self.ev.eval(&self.at, out);
    }
}

/// Un paso aceptado con su polinomio de interpolación.
pub struct Step<'s> {
    pub t0: f64,
    pub t1: f64,
    pub y1: &'s [f64],
    /// Coeficientes de la salida densa, cinco por estado.
    r: &'s [Vec<f64>; 5],
}

impl Step<'_> {
    pub fn at(&self, t: f64, k: usize) -> f64 {
        let h = self.t1 - self.t0;
        let s = if h == 0.0 { 1.0 } else { (t - self.t0) / h };
        let u = 1.0 - s;
        let r = self.r;
        r[0][k] + s * (r[1][k] + u * (r[2][k] + s * (r[3][k] + u * r[4][k])))
    }
}

/// Valor absoluto a partir del cual se da por divergente.
const HUGE: f64 = 1e12;

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub stop: Stop,
    pub t: f64,
    pub y: Vec<f64>,
    pub steps: usize,
    pub rejected: usize,
    /// El sistema parece rígido: el paso lo limita la estabilidad.
    pub stiff: bool,
}

/// Avanza de `t0` a `t1` llamando a `each` tras cada paso; si devuelve
/// `false`, se detiene.
pub fn drive(
    b: &Bound,
    t0: f64,
    y0: &[f64],
    t1: f64,
    cfg: &Simulation,
    ctl: &Control,
    each: &mut dyn FnMut(&Step) -> bool,
) -> Report {
    match cfg.method {
        Method::Dopri5 => dopri5(b, t0, y0, t1, cfg, ctl, each),
        Method::Rk4 => rk4(b, t0, y0, t1, cfg, ctl, each),
    }
}

fn check(y: &[f64]) -> Option<Stop> {
    if y.iter().any(|v| v.is_nan()) {
        Some(Stop::Undefined)
    } else if y.iter().any(|v| v.abs() > HUGE) {
        Some(Stop::Diverged)
    } else {
        None
    }
}

fn rk4(
    b: &Bound,
    t0: f64,
    y0: &[f64],
    t1: f64,
    cfg: &Simulation,
    ctl: &Control,
    each: &mut dyn FnMut(&Step) -> bool,
) -> Report {
    let n = y0.len();
    let mut f = Rhs::new(b, n);
    let mut y = y0.to_vec();
    let mut k: [Vec<f64>; 5] = std::array::from_fn(|_| vec![0.0; n]);
    let mut r: [Vec<f64>; 5] = std::array::from_fn(|_| vec![0.0; n]);
    let mut w = vec![0.0; n];
    let span = t1 - t0;
    let count = (span.abs() / cfg.step).ceil().max(1.0);
    let mut rep = Report {
        stop: Stop::End,
        t: t0,
        y: y.clone(),
        steps: 0,
        rejected: 0,
        stiff: false,
    };
    f.eval(t0, &y, &mut k[0]);
    let total = count.min(MAX_STEPS as f64) as usize;
    for i in 0..total {
        if i % 1024 == 0 && ctl.is_cancelled() {
            rep.stop = Stop::Cancelled;
            break;
        }
        // Los instantes se calculan sin acumular el error de redondeo.
        let t = t0 + span * (i as f64 / count);
        let next = if i + 1 == total && count <= MAX_STEPS as f64 {
            t1
        } else {
            t0 + span * ((i + 1) as f64 / count)
        };
        let h = next - t;
        for (s, c) in [(1, 0.5), (2, 0.5), (3, 1.0)] {
            for j in 0..n {
                w[j] = y[j] + h * c * k[s - 1][j];
            }
            f.eval(t + c * h, &w, &mut k[s]);
        }
        for j in 0..n {
            w[j] = y[j] + h / 6.0 * (k[0][j] + 2.0 * k[1][j] + 2.0 * k[2][j] + k[3][j]);
        }
        f.eval(next, &w, &mut k[4]);
        // Interpolación cúbica de Hermite escrita en la misma base.
        for j in 0..n {
            let d = w[j] - y[j];
            r[0][j] = y[j];
            r[1][j] = d;
            r[2][j] = h * k[0][j] - d;
            r[3][j] = d - h * k[4][j] - r[2][j];
            r[4][j] = 0.0;
        }
        if let Some(s) = check(&w) {
            rep.stop = s;
            break;
        }
        y.copy_from_slice(&w);
        k.swap(0, 4);
        rep.steps += 1;
        rep.t = next;
        rep.y.copy_from_slice(&y);
        let go = each(&Step {
            t0: t,
            t1: next,
            y1: &y,
            r: &r,
        });
        if !go {
            return rep;
        }
    }
    if rep.stop == Stop::End && count > MAX_STEPS as f64 {
        rep.stop = Stop::TooManySteps;
    }
    rep
}

const C: [f64; 7] = [0.0, 0.2, 0.3, 0.8, 8.0 / 9.0, 1.0, 1.0];
const A: [[f64; 6]; 7] = [
    [0.0; 6],
    [0.2, 0.0, 0.0, 0.0, 0.0, 0.0],
    [3.0 / 40.0, 9.0 / 40.0, 0.0, 0.0, 0.0, 0.0],
    [44.0 / 45.0, -56.0 / 15.0, 32.0 / 9.0, 0.0, 0.0, 0.0],
    [
        19372.0 / 6561.0,
        -25360.0 / 2187.0,
        64448.0 / 6561.0,
        -212.0 / 729.0,
        0.0,
        0.0,
    ],
    [
        9017.0 / 3168.0,
        -355.0 / 33.0,
        46732.0 / 5247.0,
        49.0 / 176.0,
        -5103.0 / 18656.0,
        0.0,
    ],
    [
        35.0 / 384.0,
        0.0,
        500.0 / 1113.0,
        125.0 / 192.0,
        -2187.0 / 6784.0,
        11.0 / 84.0,
    ],
];
/// Diferencia entre las soluciones de orden 5 y 4.
const E: [f64; 7] = [
    71.0 / 57600.0,
    0.0,
    -71.0 / 16695.0,
    71.0 / 1920.0,
    -17253.0 / 339200.0,
    22.0 / 525.0,
    -1.0 / 40.0,
];
/// Salida densa de Hairer.
const D: [f64; 7] = [
    -12715105075.0 / 11282082432.0,
    0.0,
    87487479700.0 / 32700410799.0,
    -10690763975.0 / 1880347072.0,
    701980252875.0 / 199316789632.0,
    -1453857185.0 / 822651844.0,
    69997945.0 / 29380423.0,
];

fn dopri5(
    b: &Bound,
    t0: f64,
    y0: &[f64],
    t1: f64,
    cfg: &Simulation,
    ctl: &Control,
    each: &mut dyn FnMut(&Step) -> bool,
) -> Report {
    let n = y0.len();
    let mut f = Rhs::new(b, n);
    let dir = if t1 >= t0 { 1.0 } else { -1.0 };
    let mut k: [Vec<f64>; 7] = std::array::from_fn(|_| vec![0.0; n]);
    let mut r: [Vec<f64>; 5] = std::array::from_fn(|_| vec![0.0; n]);
    let mut y = y0.to_vec();
    let mut w = vec![0.0; n];
    let mut w6 = vec![0.0; n];
    let mut t = t0;
    let mut rep = Report {
        stop: Stop::End,
        t,
        y: y.clone(),
        steps: 0,
        rejected: 0,
        stiff: false,
    };
    f.eval(t, &y, &mut k[0]);
    if let Some(s) = check(&k[0].iter().map(|v| v * 1e-12).collect::<Vec<_>>()).or(check(&y)) {
        rep.stop = s;
        return rep;
    }
    let scale = |a: f64, b: f64| cfg.atol + cfg.rtol * a.abs().max(b.abs());
    let rms = |v: &dyn Fn(usize) -> f64| {
        ((0..n).map(|i| v(i).powi(2)).sum::<f64>() / n.max(1) as f64).sqrt()
    };
    // Paso inicial de Hairer.
    let d0 = rms(&|i| y[i] / scale(y[i], y[i]));
    let d1 = rms(&|i| k[0][i] / scale(y[i], y[i]));
    let mut h = if d0 < 1e-5 || d1 < 1e-5 {
        1e-6
    } else {
        0.01 * d0 / d1
    };
    for i in 0..n {
        w[i] = y[i] + dir * h * k[0][i];
    }
    f.eval(t + dir * h, &w, &mut k[1]);
    let d2 = rms(&|i| (k[1][i] - k[0][i]) / scale(y[i], y[i])) / h;
    let top = d1.max(d2);
    let h1 = if !(top > 1e-15) {
        (h * 1e-3).max(1e-6)
    } else {
        (0.01 / top).powf(0.2)
    };
    let max_h = (t1 - t0).abs() / 10.0;
    h = (100.0 * h).min(h1).min(max_h);
    let mut old = 1e-4f64;
    let mut stiff_hits = 0;
    let mut calm = 0;
    let mut rejected = false;
    let mut tries = 0usize;
    while (t1 - t) * dir > 0.0 {
        tries += 1;
        if tries.is_multiple_of(256) && ctl.is_cancelled() {
            rep.stop = Stop::Cancelled;
            break;
        }
        if tries > MAX_STEPS {
            rep.stop = Stop::TooManySteps;
            break;
        }
        if h <= 16.0 * f64::EPSILON * t.abs().max(1e-300) || h < 1e-290 {
            rep.stop = Stop::MinStep;
            break;
        }
        let last = (t + dir * h * 1.01 - t1) * dir >= 0.0;
        if last {
            h = (t1 - t).abs();
        }
        let hs = h * dir;
        for s in 1..7 {
            for i in 0..n {
                let mut v = 0.0;
                for j in 0..s {
                    v += A[s][j] * k[j][i];
                }
                w[i] = y[i] + hs * v;
            }
            if s == 5 {
                w6.copy_from_slice(&w);
            }
            f.eval(t + C[s] * hs, &w, &mut k[s]);
        }
        let err = rms(&|i| {
            let e: f64 = (0..7).map(|s| E[s] * k[s][i]).sum();
            hs * e / scale(y[i], w[i])
        });
        if !err.is_finite() {
            // Fuera del dominio o desbordado: se prueba con un paso menor.
            rep.rejected += 1;
            h *= 0.1;
            rejected = true;
            if h < 1e-13 * (t1 - t0).abs() {
                rep.stop = check(&w).unwrap_or(Stop::Undefined);
                break;
            }
            continue;
        }
        let fac = (0.9 * err.max(1e-16).powf(-0.17) * old.powf(0.04)).clamp(0.2, 10.0);
        if err > 1.0 {
            rep.rejected += 1;
            rejected = true;
            h *= fac.min(1.0);
            continue;
        }
        old = err.max(1e-4);
        if rep.steps.is_multiple_of(32) || stiff_hits > 0 {
            let num: f64 = (0..n).map(|i| (k[6][i] - k[5][i]).powi(2)).sum();
            let den: f64 = (0..n).map(|i| (w[i] - w6[i]).powi(2)).sum();
            if den > 0.0 && h * (num / den).sqrt() > 3.25 {
                calm = 0;
                stiff_hits += 1;
                rep.stiff |= stiff_hits == 15;
            } else {
                calm += 1;
                if calm == 6 {
                    stiff_hits = 0;
                }
            }
        }
        for i in 0..n {
            let d = w[i] - y[i];
            let bs = hs * k[0][i] - d;
            r[0][i] = y[i];
            r[1][i] = d;
            r[2][i] = bs;
            r[3][i] = d - hs * k[6][i] - bs;
            r[4][i] = hs * (0..7).map(|s| D[s] * k[s][i]).sum::<f64>();
        }
        let from = t;
        t = if last { t1 } else { t + hs };
        y.copy_from_slice(&w);
        k.swap(0, 6);
        rep.steps += 1;
        rep.t = t;
        rep.y.copy_from_slice(&y);
        let go = each(&Step {
            t0: from,
            t1: t,
            y1: &y,
            r: &r,
        });
        if !go {
            return rep;
        }
        if let Some(s) = check(&y) {
            rep.stop = s;
            break;
        }
        h = if rejected { h * fac.min(1.0) } else { h * fac }.min(max_h);
        rejected = false;
    }
    rep
}

/// Trayectoria muestreada; `y` guarda los estados seguidos, `n` por instante.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub n: usize,
    pub t: Vec<f64>,
    pub y: Vec<f64>,
    pub stop: Stop,
    pub stiff: bool,
    pub steps: usize,
    pub rejected: usize,
}

impl Track {
    pub fn len(&self) -> usize {
        self.t.len()
    }
    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }
    pub fn state(&self, i: usize) -> &[f64] {
        &self.y[i * self.n..(i + 1) * self.n]
    }
    pub fn series(&self, k: usize) -> Vec<f64> {
        self.y
            .iter()
            .skip(k)
            .step_by(self.n.max(1))
            .copied()
            .collect()
    }

    /// Estado en el instante `t`, interpolado entre muestras.
    pub fn sample(&self, t: f64) -> Vec<f64> {
        if self.t.is_empty() {
            return Vec::new();
        }
        let up = self.t.last() >= self.t.first();
        let i = self
            .t
            .partition_point(|v| if up { *v <= t } else { *v >= t })
            .clamp(1, self.t.len().max(2) - 1);
        if self.t.len() < 2 {
            return self.state(0).to_vec();
        }
        let (a, b) = (self.t[i - 1], self.t[i]);
        let s = if a == b {
            1.0
        } else {
            ((t - a) / (b - a)).clamp(0.0, 1.0)
        };
        self.state(i - 1)
            .iter()
            .zip(self.state(i))
            .map(|(u, v)| u + (v - u) * s)
            .collect()
    }

    fn push(&mut self, t: f64, y: impl Iterator<Item = f64>) {
        self.t.push(t);
        self.y.extend(y);
    }

    /// Quita uno de cada dos puntos, menos el último.
    fn halve(&mut self) {
        let last = self.t.len() - 1;
        let keep: Vec<usize> = (0..=last).filter(|i| i % 2 == 0 || *i == last).collect();
        self.t = keep.iter().map(|i| self.t[*i]).collect();
        self.y = keep.iter().flat_map(|i| self.state(*i).to_vec()).collect();
    }
}

/// Integra `duration` unidades de tiempo guardando como mucho [`MAX_POINTS`].
pub fn track(b: &Bound, t0: f64, y0: &[f64], cfg: &Simulation, ctl: &Control) -> Track {
    let n = y0.len();
    let mut out = Track {
        n,
        ..Default::default()
    };
    out.push(t0, y0.iter().copied());
    // Además de los pasos, instantes repartidos para que la curva salga suave.
    let dt = cfg.duration / 4000.0;
    let mut stride = dt;
    let mut next = t0 + dt;
    let mut skip = 1usize;
    let mut count = 0usize;
    let rep = drive(b, t0, y0, t0 + cfg.duration, cfg, ctl, &mut |s| {
        let mut wrote = false;
        while next < s.t1 {
            out.push(next, (0..n).map(|k| s.at(next, k)));
            next += stride;
            wrote = true;
        }
        count += 1;
        if count.is_multiple_of(skip) || wrote {
            out.push(s.t1, s.y1.iter().copied());
        }
        if out.t.len() > MAX_POINTS {
            out.halve();
            skip *= 2;
            stride *= 2.0;
        }
        ctl.set_progress((s.t1 - t0) / cfg.duration);
        true
    });
    if out.t.last() != Some(&rep.t) {
        out.push(rep.t, rep.y.iter().copied());
    }
    out.stop = rep.stop;
    out.stiff = rep.stiff;
    out.steps = rep.steps;
    out.rejected = rep.rejected;
    out
}
