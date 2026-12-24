//! Avance en el tiempo de las ecuaciones ya discretizadas.

use super::space::{Mesh, Spectrum};
use crate::Control;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    /// Runge–Kutta–Chebyshev: explícito, estable con difusión.
    Chebyshev,
    /// Runge–Kutta explícito de orden 5 con paso adaptado.
    Explicit,
    /// Runge–Kutta clásico con el paso que elige el usuario.
    Fixed,
    /// Newton sobre el equilibrio.
    Newton,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Done,
    /// La solución crece sin límite en ese instante.
    BlewUp(f64),
    Cancelled(f64),
    /// Demasiados pasos.
    Exhausted(f64),
}

#[derive(Clone, Debug)]
pub struct March {
    pub scheme: Scheme,
    pub end: End,
    pub steps: usize,
    pub rejected: usize,
    pub radius: f64,
    /// Mayor paso estable del método clásico.
    pub stable_step: f64,
    /// El paso elegido supera ese límite.
    pub unstable: bool,
}

/// Pasos como mucho.
const MAX_STEPS: usize = 4_000_000;
/// Etapas de un paso de Chebyshev.
const MAX_STAGES: usize = 250;
/// Límite de estabilidad del Runge–Kutta clásico en el eje real y, con un
/// margen, en el imaginario.
const CLASSIC: f64 = 2.78;

struct Error<'a> {
    tol: f64,
    /// Principio y final de cada componente.
    parts: &'a [(usize, usize)],
}

impl Error<'_> {
    /// Error cuadrático medio de cada componente respecto a su tamaño.
    fn norm(&self, e: &[f64], y: &[f64], z: &[f64]) -> f64 {
        let mut worst = 0.0f64;
        for (a, b) in self.parts {
            let big = y[*a..*b]
                .iter()
                .chain(&z[*a..*b])
                .fold(1e-12f64, |m, x| m.max(x.abs()));
            let sum: f64 = e[*a..*b].iter().map(|x| x * x).sum();
            let r = (sum / (b - a) as f64).sqrt() / (self.tol * big);
            worst = if r.is_finite() {
                worst.max(r)
            } else {
                f64::INFINITY
            };
        }
        worst
    }
}

/// Un paso de Runge–Kutta–Chebyshev de segundo orden con `s` etapas.
fn chebyshev(
    m: &mut Mesh<'_>,
    t: f64,
    h: f64,
    s: usize,
    y: &[f64],
    f0: &[f64],
    w: &mut [Vec<f64>],
) {
    let sf = s as f64;
    let w0 = 1.0 + 2.0 / 13.0 / (sf * sf);
    // T, T' y T'' en w0 por recurrencia.
    let (mut t0, mut t1) = ([1.0, 0.0, 0.0], [w0, 1.0, 0.0]);
    let mut cheb = vec![t0, t1];
    for _ in 2..=s {
        let n = [
            2.0 * w0 * t1[0] - t0[0],
            2.0 * t1[0] + 2.0 * w0 * t1[1] - t0[1],
            4.0 * t1[1] + 2.0 * w0 * t1[2] - t0[2],
        ];
        cheb.push(n);
        (t0, t1) = (t1, n);
    }
    let w1 = cheb[s][1] / cheb[s][2];
    let b = |j: usize| {
        let j = j.max(2);
        cheb[j][2] / (cheb[j][1] * cheb[j][1])
    };
    let place = |j: usize| match j {
        0 => 0.0,
        1 => w1 * cheb[2][2] / cheb[2][1] / (4.0 * w0),
        _ => w1 * cheb[j][2] / cheb[j][1],
    };
    let [prev, cur, f, next] = w else { return };
    prev.copy_from_slice(y);
    let mu1 = b(1) * w1;
    for i in 0..y.len() {
        cur[i] = y[i] + mu1 * h * f0[i];
    }
    for j in 2..=s {
        let (bj, b1, b2) = (b(j), b(j - 1), b(j - 2));
        let mu = 2.0 * bj * w0 / b1;
        let nu = -bj / b2;
        let mt = 2.0 * bj * w1 / b1;
        let gt = -(1.0 - b1 * cheb[j - 1][0]) * mt;
        m.rate(t + place(j - 1) * h, cur, f);
        for i in 0..y.len() {
            next[i] =
                (1.0 - mu - nu) * y[i] + mu * cur[i] + nu * prev[i] + h * (mt * f[i] + gt * f0[i]);
        }
        std::mem::swap(prev, cur);
        std::mem::swap(cur, next);
    }
}

const A: [&[f64]; 6] = [
    &[1.0 / 5.0],
    &[3.0 / 40.0, 9.0 / 40.0],
    &[44.0 / 45.0, -56.0 / 15.0, 32.0 / 9.0],
    &[
        19372.0 / 6561.0,
        -25360.0 / 2187.0,
        64448.0 / 6561.0,
        -212.0 / 729.0,
    ],
    &[
        9017.0 / 3168.0,
        -355.0 / 33.0,
        46732.0 / 5247.0,
        49.0 / 176.0,
        -5103.0 / 18656.0,
    ],
    &[
        35.0 / 384.0,
        0.0,
        500.0 / 1113.0,
        125.0 / 192.0,
        -2187.0 / 6784.0,
        11.0 / 84.0,
    ],
];
const C: [f64; 6] = [0.2, 0.3, 0.8, 8.0 / 9.0, 1.0, 1.0];
const E: [f64; 7] = [
    71.0 / 57600.0,
    0.0,
    -71.0 / 16695.0,
    71.0 / 1920.0,
    -17253.0 / 339200.0,
    22.0 / 525.0,
    -1.0 / 40.0,
];

/// Suma `y + h Σ aᵢ kᵢ`.
fn blend(y: &[f64], h: f64, a: &[f64], k: &[Vec<f64>], out: &mut [f64]) {
    out.copy_from_slice(y);
    for (a, k) in a.iter().zip(k) {
        if *a != 0.0 {
            for (o, x) in out.iter_mut().zip(k) {
                *o += h * a * x;
            }
        }
    }
}

/// Lo que se quiere conocer mientras se avanza.
pub struct Plan<'p> {
    pub from: f64,
    pub to: f64,
    pub tol: f64,
    /// Paso fijo; 0 lo adapta.
    pub step: f64,
    /// Instantes ordenados en los que se guarda la solución.
    pub times: &'p [f64],
    /// Instantes ordenados que se alcanzan exactamente.
    pub stops: &'p [f64],
    /// Principio y final de cada componente del estado.
    pub parts: &'p [(usize, usize)],
    /// Parte de la barra de progreso.
    pub share: [f64; 2],
}

/// Integra y entrega cada instante pedido con `keep(lugar, estado)`.
pub fn march(
    m: &mut Mesh<'_>,
    y: &mut Vec<f64>,
    s: &Spectrum,
    p: &Plan<'_>,
    keep: &mut dyn FnMut(usize, &[f64]),
    stop: &mut dyn FnMut(usize, &[f64]),
    ctl: &Control,
) -> March {
    let n = y.len();
    let span = p.to - p.from;
    // La difusión domina: el transporte cabe en su región de estabilidad.
    let scheme = if p.step > 0.0 {
        Scheme::Fixed
    } else if s.smooth > 0.0 && s.moving <= 0.25 * s.smooth {
        Scheme::Chebyshev
    } else {
        Scheme::Explicit
    };
    let reach = if s.smooth > s.moving { 2.5 } else { 1.0 };
    let norm = Error {
        tol: p.tol,
        parts: p.parts,
    };
    let mut out = March {
        scheme,
        end: End::Done,
        steps: 0,
        rejected: 0,
        radius: s.radius,
        stable_step: CLASSIC / s.radius.max(1e-300),
        unstable: false,
    };
    let mut t = p.from;
    m.impose(t, y);
    let mut f = vec![0.0; n];
    m.rate(t, y, &mut f);
    // La primera evaluación conoce ya el sentido de la advección.
    m.rate(t, y, &mut f);
    let mut z = vec![0.0; n];
    let mut fz = vec![0.0; n];
    let mut shot = vec![0.0; n];
    let mut k = vec![vec![0.0; n]; if scheme == Scheme::Chebyshev { 4 } else { 7 }];
    let mut next = 0;
    while next < p.times.len() && p.times[next] <= t {
        keep(next, y);
        next += 1;
    }
    let mut pending = 0;
    while pending < p.stops.len() && p.stops[pending] <= t {
        stop(pending, y);
        pending += 1;
    }
    let mut h = if p.step > 0.0 {
        p.step
    } else {
        // Un paso pequeño respecto a lo que cambia la solución.
        let rate = p.parts.iter().fold(0.0f64, |m, (a, b)| {
            let top = |v: &[f64]| v[*a..*b].iter().fold(0.0f64, |m, x| m.max(x.abs()));
            let big = top(y);
            if big > 0.0 {
                m.max(top(&f) / big)
            } else {
                m
            }
        });
        (p.tol.powf(1.0 / 3.0) / rate.max(1e-300)).min(span * 1e-3)
    };
    let mut before = 1.0f64;
    let mut again = false;
    while t < p.to {
        if ctl.is_cancelled() {
            out.end = End::Cancelled(t);
            break;
        }
        if out.steps + out.rejected > MAX_STEPS {
            out.end = End::Exhausted(t);
            break;
        }
        if out.steps > 0 && out.steps.is_multiple_of(8) && !again {
            let now = m.spectrum(t, y);
            out.radius = out.radius.max(now.radius);
            out.stable_step = CLASSIC / out.radius.max(1e-300);
        }
        let radius = out.radius;
        let mut order = 3.0;
        match scheme {
            Scheme::Chebyshev => {
                let most = (MAX_STAGES * MAX_STAGES - 1) as f64 / (1.54 * radius.max(1e-300));
                h = h.min(most);
            }
            Scheme::Explicit => {
                h = h.min(reach / radius.max(1e-300));
                order = 5.0;
            }
            _ => out.unstable |= p.step * radius > CLASSIC,
        }
        // El último paso y los instantes pedidos se alcanzan sin restos.
        let goal = p.stops.get(pending).copied().unwrap_or(p.to).min(p.to);
        let left = goal - t;
        let own = h;
        let mut step = h;
        let lands = step >= left * (1.0 - 1e-9);
        if lands {
            step = left;
        } else if scheme != Scheme::Fixed && step > left / 2.0 {
            step = left / 2.0;
        }
        if !lands && step < 1e-13 * span {
            out.end = End::BlewUp(t);
            break;
        }
        let end = if lands { goal } else { t + step };
        let err = match scheme {
            Scheme::Chebyshev => {
                let stages = 1 + (1.0 + 1.54 * step * radius).sqrt() as usize;
                chebyshev(m, t, step, stages.clamp(2, MAX_STAGES + 1), y, &f, &mut k);
                z.copy_from_slice(&k[1]);
                m.impose(end, &mut z);
                m.rate(end, &z, &mut fz);
                for i in 0..n {
                    shot[i] = 0.8 * (y[i] - z[i]) + 0.4 * step * (f[i] + fz[i]);
                }
                m.clear_fixed(&mut shot);
                norm.norm(&shot, y, &z)
            }
            Scheme::Explicit => {
                k[0].copy_from_slice(&f);
                for (i, a) in A.iter().enumerate() {
                    blend(y, step, a, &k, &mut z);
                    if i + 1 == A.len() {
                        m.impose(end, &mut z);
                    }
                    let (_, rest) = k.split_at_mut(i + 1);
                    m.rate(t + C[i] * step, &z, &mut rest[0]);
                }
                fz.copy_from_slice(&k[6]);
                shot.fill(0.0);
                for (e, k) in E.iter().zip(&k) {
                    for (o, x) in shot.iter_mut().zip(k) {
                        *o += step * e * x;
                    }
                }
                norm.norm(&shot, y, &z)
            }
            _ => {
                k[0].copy_from_slice(&f);
                for i in 1..4 {
                    let c = if i == 3 { 1.0 } else { 0.5 };
                    let mut a = [0.0; 3];
                    a[i - 1] = c;
                    blend(y, step, &a, &k, &mut z);
                    let (_, rest) = k.split_at_mut(i);
                    m.rate(t + c * step, &z, &mut rest[0]);
                }
                let a = [1.0 / 6.0, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 6.0];
                blend(y, step, &a, &k, &mut z);
                m.impose(end, &mut z);
                m.rate(end, &z, &mut fz);
                if z.iter().all(|x| x.is_finite()) {
                    0.0
                } else {
                    f64::INFINITY
                }
            }
        };
        if err > 1.0 {
            if scheme == Scheme::Fixed {
                out.end = End::BlewUp(t);
                break;
            }
            out.rejected += 1;
            again = true;
            let r = if err.is_finite() {
                0.8 * err.powf(-1.0 / order)
            } else {
                0.1
            };
            h = step * r.clamp(0.1, 0.5);
            continue;
        }
        // Los instantes intermedios salen del polinomio de Hermite del paso.
        while next < p.times.len() && p.times[next] <= end {
            let at = p.times[next];
            if at >= end {
                keep(next, &z);
            } else {
                let q = (at - t) / step;
                let (a, b) = (q * q * (3.0 - 2.0 * q), q * (1.0 - q));
                for i in 0..n {
                    shot[i] = y[i] + a * (z[i] - y[i]) + step * b * ((1.0 - q) * f[i] - q * fz[i]);
                }
                m.impose(at, &mut shot);
                keep(next, &shot);
            }
            next += 1;
        }
        std::mem::swap(y, &mut z);
        std::mem::swap(&mut f, &mut fz);
        t = end;
        out.steps += 1;
        if lands && goal < p.to || p.stops.get(pending).is_some_and(|x| *x <= t) {
            while p.stops.get(pending).is_some_and(|x| *x <= t) {
                stop(pending, y);
                pending += 1;
            }
        }
        if y.iter().any(|x| x.abs() > 1e15) {
            out.end = End::BlewUp(t);
            break;
        }
        if scheme != Scheme::Fixed {
            let e = err.max(1e-10);
            let r = 0.8 * e.powf(-0.8 / order) * before.powf(0.3 / order);
            let r = r.clamp(0.2, if again { 1.0 } else { 5.0 });
            // Un paso recortado para llegar a un instante no dice nada del siguiente.
            h = if step < own {
                own.max(step * r)
            } else {
                step * r
            };
            before = e;
        }
        again = false;
        let done = (t - p.from) / span;
        ctl.set_progress(p.share[0] + (p.share[1] - p.share[0]) * done);
    }
    out
}
