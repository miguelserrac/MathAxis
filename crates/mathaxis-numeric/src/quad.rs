//! Integración numérica: Gauss-Kronrod adaptativa y doble exponencial.
//!
//! Antes de integrar se buscan con intervalos los puntos donde la función no
//! está acotada o salta. Ahí se parte el intervalo y se comprueba si la
//! integral diverge, en lugar de confiar en que los nodos lo detecten.

use crate::control::Control;
use mathaxis_core::{
    expr::Expr,
    interval::Interval,
    parser::Range,
    program::{eval_const, Bound, Evaluator, Program},
    scalar::Sum,
    simplify::canonical,
    strings::Msg,
};
use rayon::prelude::*;
use std::f64::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Converged,
    /// No alcanza la tolerancia pedida: el error indicado es el real estimado.
    Loose,
    /// La función no está definida en parte del intervalo.
    Undefined,
    Divergent,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub value: f64,
    pub error: f64,
    pub status: Status,
}

impl Quad {
    fn new(value: f64, error: f64, status: Status) -> Quad {
        Quad {
            value,
            error,
            status,
        }
    }
    fn fail(status: Status) -> Quad {
        Quad::new(f64::NAN, f64::INFINITY, status)
    }
}

/// Evalúa un lote de abscisas; devuelve también el error de cada valor.
type Batch<'a> = dyn FnMut(&[f64], &mut Vec<f64>, &mut Vec<f64>) -> Status + 'a;

/// Nodos y pesos de Kronrod de 21 puntos y de Gauss de 10.
const XGK: [f64; 11] = [
    0.995_657_163_025_808_1,
    0.973_906_528_517_171_7,
    0.930_157_491_355_708_2,
    0.865_063_366_688_984_5,
    0.780_817_726_586_416_9,
    0.679_409_568_299_024_4,
    0.562_757_134_668_604_7,
    0.433_395_394_129_247_2,
    0.294_392_862_701_460_2,
    0.148_874_338_981_631_22,
    0.0,
];
const WGK: [f64; 11] = [
    0.011_694_638_867_371_874,
    0.032_558_162_307_964_725,
    0.054_755_896_574_351_995,
    0.075_039_674_810_919_96,
    0.093_125_454_583_697_6,
    0.109_387_158_802_297_64,
    0.123_491_976_262_065_84,
    0.134_709_217_311_473_34,
    0.142_775_938_577_060_09,
    0.147_739_104_901_338_49,
    0.149_445_554_002_916_9,
];
const WG: [f64; 5] = [
    0.066_671_344_308_688_14,
    0.149_451_349_150_580_6,
    0.219_086_362_515_982_04,
    0.269_266_719_309_996_35,
    0.295_524_224_714_752_87,
];

struct Buf {
    x: Vec<f64>,
    y: Vec<f64>,
    e: Vec<f64>,
}

impl Buf {
    fn new() -> Buf {
        Buf {
            x: Vec::new(),
            y: Vec::new(),
            e: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: f64,
    b: f64,
    value: f64,
    error: f64,
    /// Error de redondeo inevitable, incluido el de las integrales interiores.
    floor: f64,
    bad: bool,
}

fn gk21(f: &mut Batch, a: f64, b: f64, buf: &mut Buf) -> Result<Seg, Status> {
    let (c, h) = (0.5 * (a + b), 0.5 * (b - a));
    buf.x.clear();
    for x in XGK {
        buf.x.push(c - h * x);
        buf.x.push(c + h * x);
    }
    buf.x.pop();
    let s = f(&buf.x, &mut buf.y, &mut buf.e);
    if s >= Status::Undefined {
        return Err(s);
    }
    let (mut k, mut g, mut abs, mut inner) = (Sum::default(), 0.0, 0.0, 0.0);
    let bad = buf.y.iter().any(|y| !y.is_finite());
    for i in 0..11 {
        let pair = if i == 10 {
            buf.y[20]
        } else {
            buf.y[2 * i] + buf.y[2 * i + 1]
        };
        k.add(WGK[i] * pair);
        if i % 2 == 1 {
            g += WG[i / 2] * pair;
        }
        let (u, v) = if i == 10 {
            (buf.y[20].abs(), buf.e[20])
        } else {
            (
                buf.y[2 * i].abs() + buf.y[2 * i + 1].abs(),
                buf.e[2 * i] + buf.e[2 * i + 1],
            )
        };
        abs += WGK[i] * u;
        inner += WGK[i] * v;
    }
    let k = k.value();
    let mean = 0.5 * k;
    let mut asc = 0.0;
    for i in 0..11 {
        asc += WGK[i]
            * if i == 10 {
                (buf.y[20] - mean).abs()
            } else {
                (buf.y[2 * i] - mean).abs() + (buf.y[2 * i + 1] - mean).abs()
            };
    }
    let mut err = ((k - g) * h).abs();
    let asc = asc * h.abs();
    if asc != 0.0 && err != 0.0 {
        err = asc * (200.0 * err / asc).powf(1.5).min(1.0);
    }
    let floor = 5e-16 * abs * h.abs() + inner * h.abs();
    Ok(Seg {
        a,
        b,
        value: k * h,
        error: if bad { f64::INFINITY } else { err.max(floor) },
        floor,
        bad,
    })
}

struct Goal {
    rel: f64,
    abs: f64,
    segments: usize,
}

/// Cota de la función en un tramo, para no pasar por alto picos estrechos.
type Bounder<'a> = dyn Fn(f64, f64) -> Interval + 'a;

fn adaptive(
    f: &mut Batch,
    pieces: &[(f64, f64)],
    goal: &Goal,
    bound: Option<&Bounder>,
    ctl: &Control,
) -> Result<Quad, Status> {
    let mut buf = Buf::new();
    let mut segs: Vec<Seg> = Vec::new();
    for &(a, b) in pieces {
        segs.push(gk21(f, a, b, &mut buf)?);
    }
    let width: f64 = pieces.iter().map(|p| p.1 - p.0).sum();
    // Tramos donde todos los nodos valen casi cero pero la cota dice otra cosa.
    if let Some(bound) = bound {
        let top = segs.iter().map(|s| s.value.abs()).fold(0.0, f64::max);
        let mut i = 0;
        let mut budget = 600;
        while i < segs.len() && budget > 0 {
            let s = segs[i];
            if s.bad || s.b - s.a < 1e-13 * width {
                i += 1;
                continue;
            }
            let iv = bound(s.a, s.b);
            let reach = iv.lo.abs().max(iv.hi.abs()) * (s.b - s.a);
            let tiny = reach <= 1e-13 * top || reach <= 1e-300;
            let seen = s.value.abs() > 1e-9 * top && s.value.abs() > 1e-9 * reach;
            if seen || tiny || iv.is_empty() || reach.is_nan() {
                i += 1;
                continue;
            }
            budget -= 1;
            let m = 0.5 * (s.a + s.b);
            segs[i] = gk21(f, s.a, m, &mut buf)?;
            segs.push(gk21(f, m, s.b, &mut buf)?);
        }
    }
    loop {
        if ctl.is_cancelled() {
            return Err(Status::Cancelled);
        }
        let mut value = Sum::default();
        let (mut error, mut floor) = (0.0, 0.0);
        for s in &segs {
            value.add(s.value);
            error += s.error;
            floor += s.floor;
        }
        let v = value.value();
        let tol = goal.abs.max(goal.rel * v.abs()).max(floor * 1.01);
        if error <= tol {
            return Ok(Quad::new(v, error, Status::Converged));
        }
        let (i, worst) = segs
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.error.total_cmp(&b.1.error))
            .map(|(i, s)| (i, *s))
            .ok_or(Status::Undefined)?;
        let m = 0.5 * (worst.a + worst.b);
        if segs.len() >= goal.segments || m <= worst.a || m >= worst.b {
            return Ok(Quad::new(v, error, Status::Loose));
        }
        segs[i] = gk21(f, worst.a, m, &mut buf)?;
        segs.push(gk21(f, m, worst.b, &mut buf)?);
    }
}

/// Función en un tramo con las distancias a cada extremo exactas.
struct Piece<'p> {
    a: f64,
    b: f64,
    /// Valores en `a + d`.
    left: Box<Batch<'p>>,
    /// Valores en `b − d`.
    right: Box<Batch<'p>>,
}

/// Trapecios tras un cambio de variable doble exponencial. Vale para
/// singularidades integrables en los extremos y para intervalos infinitos.
fn double_exponential(p: &mut Piece, goal: &Goal, ctl: &Control) -> Result<Quad, Status> {
    let (a, b) = (p.a, p.b);
    let finite = a.is_finite() && b.is_finite();
    let whole = !a.is_finite() && !b.is_finite();
    let top = if finite { 6.1 } else { 6.6 };
    // Nodo: distancia al extremo de su lado y peso.
    let node = |t: f64| -> (f64, f64) {
        let s = FRAC_PI_2 * t.abs().sinh();
        let c = FRAC_PI_2 * t.cosh();
        if finite {
            let d = (b - a) / (1.0 + (2.0 * s).exp());
            (
                d,
                (b - a) * c * 2.0 / ((2.0 * s).exp() + 2.0 + (-2.0 * s).exp()),
            )
        } else if whole {
            (s.sinh(), c * s.cosh())
        } else {
            let u = if t < 0.0 { -s } else { s };
            (u.exp(), c * u.exp())
        }
    };
    let mut total = Sum::default();
    let (mut prev, mut before) = (f64::NAN, f64::NAN);
    let mut inner = 0.0;
    let mut buf = Buf::new();
    let mut h = 1.0;
    for level in 0..9 {
        // Mayor aportación en los nodos más extremos: lo que queda fuera.
        let mut tail = 0.0f64;
        if ctl.is_cancelled() {
            return Err(Status::Cancelled);
        }
        let step = if level == 0 { 1.0 } else { 2.0 * h };
        let from = if level == 0 { 0.0 } else { h };
        for side in [-1.0, 1.0] {
            let mut t: Vec<f64> = Vec::new();
            let mut x = from;
            while x <= top {
                if !(x == 0.0 && side > 0.0) {
                    t.push(side * x);
                }
                x += step;
            }
            let nodes: Vec<(f64, f64)> = t.iter().map(|t| node(*t)).collect();
            buf.x.clear();
            buf.x.extend(nodes.iter().map(|n| n.0));
            // En una semirrecta la distancia se mide siempre desde el extremo finito.
            let from_left = if finite || whole {
                side < 0.0
            } else {
                a.is_finite()
            };
            let g = if from_left { &mut p.left } else { &mut p.right };
            let s = g(&buf.x, &mut buf.y, &mut buf.e);
            if s > Status::Undefined {
                return Err(s);
            }
            // Más allá del último valor útil la contribución es nula.
            let mut last = 0.0;
            for (i, (y, n)) in buf.y.iter().zip(&nodes).enumerate() {
                let v = y * n.1;
                if v.is_finite() {
                    total.add(v);
                    inner += buf.e[i].abs() * n.1;
                    last = v.abs();
                } else if n.0 > 0.0 && n.1 > 1e-290 && y.is_nan() && i > 0 && i + 1 < nodes.len() {
                    // Un hueco en el interior no es un extremo.
                    let deep = t[i].abs() > 2.8;
                    if !deep {
                        return Err(Status::Undefined);
                    }
                }
            }
            tail = tail.max(last);
        }
        let v = total.value() * h;
        if level >= 3 {
            let d1 = (v - prev).abs();
            let d2 = (prev - before).abs();
            // La convergencia es cuadrática: el último salto ya es muy conservador.
            let est = if d2 > 0.0 && d1 < d2 {
                (d1 * (d1 / d2).min(1.0)).max(d1 * 1e-3)
            } else {
                d1
            };
            let err = est + 4e-16 * v.abs() + inner * h + tail * h * 4.0;
            let tol = goal
                .abs
                .max(goal.rel * v.abs())
                .max(inner * h * 1.5 + 6e-16 * v.abs());
            if err <= tol {
                return Ok(Quad::new(v, err, Status::Converged));
            }
            if level == 8 {
                return Ok(Quad::new(v, d1.max(err), Status::Loose));
            }
        }
        before = prev;
        prev = v;
        h *= 0.5;
    }
    Ok(Quad::new(prev, f64::INFINITY, Status::Loose))
}

/// Comportamiento cerca de un extremo: `true` si la integral diverge ahí.
/// `scale` es la longitud del tramo; con `infinite` se mira hacia el infinito.
fn diverges(f: &mut Batch, scale: f64, infinite: bool, deepest: f64) -> bool {
    let k: Vec<f64> = if infinite {
        (2..40).map(|k| scale.max(1.0) * 10f64.powi(k)).collect()
    } else {
        (3..60)
            .map(|k| scale * 10f64.powi(-k))
            .filter(|d| *d > deepest)
            .collect()
    };
    if k.len() < 6 {
        return false;
    }
    let (mut y, mut e) = (Vec::new(), Vec::new());
    f(&k, &mut y, &mut e);
    // d·|f(d)| debe tender a cero si la integral existe.
    let m: Vec<f64> = k.iter().zip(&y).map(|(d, y)| (d * y).abs()).collect();
    let n = m.iter().take_while(|v| v.is_finite()).count();
    if n < 6 {
        // Se hace infinita de verdad antes de llegar al extremo.
        return n < m.len() && !y[n].is_nan() && (n == 0 || m[n - 1] > 1e-6);
    }
    let (y, m, k) = (&y[..n], &m[..n], &k[..n]);
    let same = y.iter().all(|v| *v > 0.0) || y.iter().all(|v| *v < 0.0);
    if !same {
        return false;
    }
    let decades = (k[n - 1] / k[0]).log10().abs();
    let slope = (m[0] / m[n - 1]).log10() / decades;
    let half = n / 2;
    let late = (m[half] / m[n - 1]).log10() / (k[n - 1] / k[half]).log10().abs();
    slope < 1e-4 && late < 1e-4 && m[n - 1] > 0.0
}

/// Puntos de `[a, b]` donde la función salta, no está acotada o deja de existir.
struct Breaks {
    /// Tramos donde se puede integrar.
    pieces: Vec<(f64, f64)>,
    /// Hay una parte del intervalo sin valores.
    gap: bool,
}

fn find_breaks(bound: &Bounder, a: f64, b: f64) -> Breaks {
    let mut gap = false;
    let mut marks: Vec<(f64, f64)> = Vec::new();
    let mut stack = vec![(a, b)];
    let mut budget = 3000;
    let limit = (b - a) * 1e-15;
    while let Some((l, r)) = stack.pop() {
        let iv = bound(l, r);
        if iv.is_empty() {
            gap |= r - l > (b - a) * 1e-9;
            continue;
        }
        if iv.cont && iv.lo.is_finite() && iv.hi.is_finite() {
            continue;
        }
        let m = 0.5 * (l + r);
        budget -= 1;
        if r - l <= limit.max(4e-16 * l.abs().max(r.abs())) || m <= l || m >= r || budget <= 0 {
            marks.push((l, r));
            continue;
        }
        stack.push((m, r));
        stack.push((l, m));
    }
    marks.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut points: Vec<(f64, f64)> = Vec::new();
    for (l, r) in marks {
        match points.last_mut() {
            Some(p) if l - p.1 <= (b - a) * 1e-12 => p.1 = r,
            _ => points.push((l, r)),
        }
    }
    let mut cuts = vec![a];
    for (l, r) in points {
        // Una zona ancha sin resolver no indica ningún punto concreto.
        if r - l > (b - a) * 1e-6 {
            continue;
        }
        let m = round_nice(l, r);
        if m > a && m < b && cuts.len() < 200 {
            cuts.push(m);
        }
    }
    cuts.push(b);
    Breaks {
        pieces: cuts.windows(2).map(|w| (w[0], w[1])).collect(),
        gap,
    }
}

/// El número más sencillo de un tramo diminuto: 0.3 en vez de 0.30000000000000004.
fn round_nice(l: f64, r: f64) -> f64 {
    for digits in 0..15 {
        let k = 10f64.powi(digits);
        let m = (0.5 * (l + r) * k).round() / k;
        if l <= m && m <= r {
            return m;
        }
    }
    0.5 * (l + r)
}

/// Integral iterada; `over` va de la variable exterior a la interior.
struct Nest<'a> {
    f: Bound<'a>,
    lo: Vec<Bound<'a>>,
    hi: Vec<Bound<'a>>,
    dims: usize,
    ctl: &'a Control,
}

struct Workspace<'a> {
    f: Evaluator<'a>,
    limits: Vec<(Evaluator<'a>, Evaluator<'a>)>,
}

impl<'a> Nest<'a> {
    fn workspace(&self) -> Workspace<'a> {
        Workspace {
            f: self.f.evaluator(),
            limits: self
                .lo
                .iter()
                .zip(&self.hi)
                .map(|(l, h)| (l.evaluator(), h.evaluator()))
                .collect(),
        }
    }

    fn goal(&self, k: usize) -> Goal {
        // Cada nivel interior es más preciso que el que lo usa.
        let rel = [1e-9, 1e-11, 1e-12][(k + 3 - self.dims).min(2)];
        Goal {
            rel,
            abs: 1e-14,
            segments: if k == 0 { 60 } else { 24 },
        }
    }

    /// Integra respecto de la variable `k` con las anteriores fijas en `at`.
    fn level(&self, k: usize, at: &[f64], ws: &mut Workspace<'a>) -> Quad {
        if self.ctl.is_cancelled() {
            return Quad::fail(Status::Cancelled);
        }
        let mut point = at.to_vec();
        point.resize(self.dims, 0.0);
        let a = ws.limits[k].0.at(&point);
        let b = ws.limits[k].1.at(&point);
        if a.is_nan() || b.is_nan() {
            return Quad::fail(Status::Undefined);
        }
        if a == b {
            return Quad::new(0.0, 0.0, Status::Converged);
        }
        if a > b {
            let q = self.range(k, at, b, a, ws);
            return Quad {
                value: -q.value,
                ..q
            };
        }
        self.range(k, at, a, b, ws)
    }

    fn sample(
        &self,
        k: usize,
        at: &[f64],
        x: &[f64],
        out: &mut Vec<f64>,
        err: &mut Vec<f64>,
        ws: &mut Workspace<'a>,
    ) -> Status {
        err.clear();
        if k + 1 == self.dims {
            let fixed: Vec<Vec<f64>> = at.iter().map(|v| vec![*v; x.len()]).collect();
            let mut coords: Vec<&[f64]> = fixed.iter().map(|v| &v[..]).collect();
            coords.push(x);
            let mut o = [std::mem::take(out)];
            ws.f.batch(&coords, &mut o);
            *out = std::mem::take(&mut o[0]);
            err.resize(x.len(), 0.0);
            return Status::Converged;
        }
        let one = |x: &f64, ws: &mut Workspace<'a>| {
            let mut p = at.to_vec();
            p.push(*x);
            self.level(k + 1, &p, ws)
        };
        let q: Vec<Quad> = if k == 0 {
            x.par_iter()
                .map_init(|| self.workspace(), |ws, x| one(x, ws))
                .collect()
        } else {
            x.iter().map(|x| one(x, ws)).collect()
        };
        out.clear();
        let mut worst = Status::Converged;
        for q in q {
            worst = worst.max(q.status);
            out.push(q.value);
            err.push(q.error);
        }
        // Un nodo suelto divergente (medida nula) no arruina la integral.
        match worst {
            Status::Cancelled => worst,
            _ if out.iter().all(|v| !v.is_finite()) => worst,
            _ => Status::Converged,
        }
    }

    fn range(&self, k: usize, at: &[f64], a: f64, b: f64, ws: &mut Workspace<'a>) -> Quad {
        let inner = k + 1 == self.dims;
        // Cota de la función en un tramo de la variable interior.
        let bound = |l: f64, r: f64| -> Interval {
            let mut region: Vec<Interval> = at.iter().map(|v| Interval::point(*v)).collect();
            region.push(Interval::new(l, r));
            self.f.interval(&region)[0]
        };
        let goal = self.goal(k);
        let finite = a.is_finite() && b.is_finite();
        // Las semirrectas se llevan a [0, 1): x = a + s/(1 − s).
        let map = |s: f64| s / (1.0 - s);
        let (lo, hi) = match (a.is_finite(), b.is_finite()) {
            (true, true) => (a, b),
            (true, false) | (false, true) => (0.0, 1.0),
            (false, false) => (-1.0, 1.0),
        };
        let to_x = |s: f64| -> f64 {
            match (a.is_finite(), b.is_finite()) {
                (true, true) => s,
                (true, false) => a + map(s),
                (false, true) => b - map(s),
                (false, false) => s / (1.0 - s.abs()),
            }
        };
        let jac = |s: f64| {
            if finite {
                1.0
            } else {
                (1.0 - s.abs()).powi(-2)
            }
        };
        let bound_s = |l: f64, r: f64| {
            let (u, v) = (to_x(l), to_x(r));
            if u.is_nan() || v.is_nan() {
                return bound(l, r);
            }
            bound(u, v)
        };
        let mut pieces = vec![(lo, hi)];
        if inner {
            // La cola infinita no se puede acotar por tramos: se deja fuera.
            let (sl, sh) = match (a.is_finite(), b.is_finite()) {
                (true, true) => (lo, hi),
                (true, false) | (false, true) => (0.0, 1.0 - 1e-6),
                _ => (-1.0 + 1e-6, 1.0 - 1e-6),
            };
            let whole = bound_s(sl, sh);
            if whole.is_empty() {
                return Quad::fail(Status::Undefined);
            }
            if !(whole.cont && whole.lo.is_finite() && whole.hi.is_finite()) {
                let br = find_breaks(&bound_s, sl, sh);
                if br.gap {
                    return Quad::fail(Status::Undefined);
                }
                pieces = br.pieces;
                if let Some(p) = pieces.first_mut() {
                    p.0 = lo;
                }
                if let Some(p) = pieces.last_mut() {
                    p.1 = hi;
                }
            }
        }
        // Densidad en la variable transformada, para las cotas de picos.
        let peak = |l: f64, r: f64| {
            let iv = bound_s(l, r);
            let j = jac(l).max(jac(r));
            let by = |v: f64| if v == 0.0 { 0.0 } else { v * j };
            Interval {
                lo: by(iv.lo),
                hi: by(iv.hi),
                cont: iv.cont,
            }
        };
        let result = {
            let mut xs = Vec::new();
            let mut g = |s: &[f64], y: &mut Vec<f64>, e: &mut Vec<f64>| {
                xs.clear();
                xs.extend(s.iter().map(|s| to_x(*s)));
                let st = self.sample(k, at, &xs, y, e, ws);
                if !finite {
                    for (i, s) in s.iter().enumerate() {
                        let j = jac(*s);
                        y[i] = if y[i] == 0.0 { 0.0 } else { y[i] * j };
                        e[i] *= j;
                    }
                }
                st
            };
            adaptive(
                &mut g,
                &pieces,
                &goal,
                if inner { Some(&peak) } else { None },
                self.ctl,
            )
        };
        let first = match result {
            Ok(q) if q.status == Status::Converged => return q,
            Ok(q) => q,
            Err(Status::Undefined) if !inner => Quad::fail(Status::Loose),
            Err(s) => return Quad::fail(s),
        };
        // Segundo intento, tramo a tramo y con los extremos tratados aparte.
        let mut value = Sum::default();
        let mut error = 0.0;
        let mut status = Status::Converged;
        let n = pieces.len();
        let cell = std::cell::RefCell::new(ws);
        for (i, (l, r)) in pieces.iter().enumerate() {
            let l = if i == 0 { a } else { to_x(*l) };
            let r = if i + 1 == n { b } else { to_x(*r) };
            let shifted = |end: f64, sign: f64| {
                let cell = &cell;
                move |d: &[f64], y: &mut Vec<f64>, e: &mut Vec<f64>| {
                    let xs: Vec<f64> = d.iter().map(|d| end + sign * d).collect();
                    let s = self.sample(k, at, &xs, y, e, &mut cell.borrow_mut());
                    // La distancia al extremo se perdió por redondeo: aportación nula.
                    if end != 0.0 {
                        for (x, y) in xs.iter().zip(y.iter_mut()) {
                            if *x == end {
                                *y = f64::NAN;
                            }
                        }
                    }
                    s
                }
            };
            let infinite = |x: f64| !x.is_finite();
            let len = if infinite(l) || infinite(r) {
                1.0
            } else {
                r - l
            };
            let deepest = |e: f64| (e.abs() * 1e-15).max(1e-290);
            if inner {
                let mut bad = false;
                if infinite(l) {
                    let o = if infinite(r) { 0.0 } else { r };
                    bad |= diverges(&mut shifted(o, -1.0), len, true, 0.0);
                } else {
                    bad |= diverges(&mut shifted(l, 1.0), len, false, deepest(l));
                }
                if infinite(r) {
                    let o = if infinite(l) { 0.0 } else { l };
                    bad |= diverges(&mut shifted(o, 1.0), len, true, 0.0);
                } else {
                    bad |= diverges(&mut shifted(r, -1.0), len, false, deepest(r));
                }
                if bad {
                    return Quad::fail(Status::Divergent);
                }
            }
            let (from_l, from_r) = match (infinite(l), infinite(r)) {
                (true, true) => (0.0, 0.0),
                _ => (l, r),
            };
            let mut p = Piece {
                a: l,
                b: r,
                left: Box::new(shifted(from_l, if infinite(l) { -1.0 } else { 1.0 })),
                right: Box::new(shifted(from_r, if infinite(r) { 1.0 } else { -1.0 })),
            };
            match double_exponential(&mut p, &goal, self.ctl) {
                Ok(q) => {
                    value.add(q.value);
                    error += q.error;
                    status = status.max(q.status);
                }
                Err(s) => return Quad::fail(s),
            }
        }
        let second = Quad::new(value.value(), error, status);
        if second.status == Status::Converged || second.error < first.error {
            second
        } else if first.value.is_finite() {
            first
        } else {
            Quad::fail(Status::Undefined)
        }
    }
}

/// Integra `f` sobre `over`, de la variable exterior a la interior.
pub fn integrate(
    f: &Expr,
    over: &[Range],
    value: &dyn Fn(&str) -> Option<f64>,
    ctl: &Control,
) -> Result<Quad, Msg> {
    let vars: Vec<&str> = over.iter().map(|r| &*r.var).collect();
    let n = vars.len();
    // Con una sola variable y extremos singulares, desplazar el origen al
    // extremo conserva las distancias diminutas: (1−x)^(-1/2) pasa a h^(-1/2).
    if n == 1 {
        let lo = eval_const(&over[0].lo, value)?;
        let hi = eval_const(&over[0].hi, value)?;
        if let Some(q) = shifted_ends(f, &over[0], lo, hi, value, ctl)? {
            return Ok(q);
        }
    }
    direct(f, over, value, ctl, &vars)
}

fn direct(
    f: &Expr,
    over: &[Range],
    value: &dyn Fn(&str) -> Option<f64>,
    ctl: &Control,
    vars: &[&str],
) -> Result<Quad, Msg> {
    let fp = Program::one(f, vars)?;
    let lo: Vec<Program> = over
        .iter()
        .map(|r| Program::one(&r.lo, vars))
        .collect::<Result<_, _>>()?;
    let hi: Vec<Program> = over
        .iter()
        .map(|r| Program::one(&r.hi, vars))
        .collect::<Result<_, _>>()?;
    let nest = Nest {
        f: fp.bind(value),
        lo: lo.iter().map(|p| p.bind(value)).collect(),
        hi: hi.iter().map(|p| p.bind(value)).collect(),
        dims: vars.len(),
        ctl,
    };
    let mut ws = nest.workspace();
    Ok(nest.level(0, &[], &mut ws))
}

/// Parte el intervalo por la mitad y mide cada mitad desde su extremo.
fn shifted_ends(
    f: &Expr,
    r: &Range,
    lo: f64,
    hi: f64,
    value: &dyn Fn(&str) -> Option<f64>,
    ctl: &Control,
) -> Result<Option<Quad>, Msg> {
    if !(lo.is_finite() && hi.is_finite()) || lo == hi || (lo == 0.0 && hi == 0.0) {
        return Ok(None);
    }
    let p = Program::one(f, &[&r.var])?;
    let b = p.bind(value);
    let singular = |x: f64| {
        let w = (hi - lo).abs() * 1e-12;
        let iv = b.interval(&[Interval::new(x - w, x + w)])[0];
        !(iv.cont && iv.lo.is_finite() && iv.hi.is_finite())
    };
    let needs = |x: f64| x != 0.0 && singular(x);
    if !needs(lo) && !needs(hi) {
        return Ok(None);
    }
    let half = Expr::real(0.5 * (hi - lo));
    let zero = Expr::int(0);
    let v = || Expr::Var(r.var.clone());
    let left = canonical(&f.subst1(&r.var, &Expr::Add(vec![r.lo.clone(), v()])));
    let right = canonical(&f.subst1(&r.var, &Expr::Add(vec![r.hi.clone(), v().neg()])));
    let mut total = Quad::new(0.0, 0.0, Status::Converged);
    for g in [left, right] {
        let over = [Range {
            var: r.var.clone(),
            lo: zero.clone(),
            hi: half.clone(),
        }];
        let q = direct(&g, &over, value, ctl, &[&r.var])?;
        total.value += q.value;
        total.error += q.error;
        total.status = total.status.max(q.status);
    }
    if total.status >= Status::Undefined {
        total = Quad::fail(total.status);
    }
    Ok(Some(total))
}
