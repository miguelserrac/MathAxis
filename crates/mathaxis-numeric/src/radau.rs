//! Radau IIA de orden 5 (tres etapas), implícito y adaptativo, para sistemas
//! rígidos. Sigue el algoritmo RADAU5 de Hairer y Wanner.

/// Problema `y' = f(t, y)` con el álgebra lineal que necesita Newton.
pub trait Implicit {
    fn rhs(&mut self, t: f64, y: &[f64], out: &mut [f64]);
    /// Calcula y guarda `∂f/∂y`; `f` es el segundo miembro en ese punto.
    fn jacobian(&mut self, t: f64, y: &[f64], f: &[f64]);
    /// Factoriza `a I - J` y `(b + c i) I - J`; `false` si son singulares.
    fn factor(&mut self, a: f64, b: f64, c: f64) -> bool;
    fn solve_real(&mut self, x: &mut [f64]);
    /// Resuelve el sistema complejo con partes real e imaginaria separadas.
    fn solve_complex(&mut self, re: &mut [f64], im: &mut [f64]);
}

/// Paso aceptado con el polinomio de colocación.
pub struct Accepted<'s> {
    pub t0: f64,
    pub t1: f64,
    pub y0: &'s [f64],
    pub y1: &'s [f64],
    c: &'s [Vec<f64>; 3],
}

impl Accepted<'_> {
    /// Coeficientes del polinomio cúbico en la base de la salida densa.
    pub fn dense(&self, r: &mut [Vec<f64>; 5]) {
        let (a, b) = (C2 - 1.0, C1 - 1.0);
        for i in 0..self.y0.len() {
            let [c2, c3, c4] = [self.c[0][i], self.c[1][i], self.c[2][i]];
            let d = self.y1[i] - self.y0[i];
            // Derivadas respecto a la fracción de paso en los dos extremos.
            let start = c2 - (2.0 + a) * c3 + (3.0 + 2.0 * (a + b) + a * b) * c4;
            let end = c2 - a * c3 + a * b * c4;
            r[0][i] = self.y0[i];
            r[1][i] = d;
            r[2][i] = start - d;
            r[3][i] = d - end - r[2][i];
            r[4][i] = 0.0;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    /// Quien llama ha pedido parar.
    Asked,
    MinStep,
    /// La función no está definida cerca del último estado.
    Undefined,
    TooManySteps,
    Cancelled,
}

pub struct Setup {
    pub rtol: f64,
    pub atol: f64,
    pub max_steps: usize,
    /// Paso inicial; se estima si no se indica.
    pub first: Option<f64>,
}

pub struct Outcome {
    pub end: End,
    pub t: f64,
    pub y: Vec<f64>,
    pub steps: usize,
    pub rejected: usize,
}

const SQ6: f64 = 2.449_489_742_783_178;
const C1: f64 = (4.0 - SQ6) / 10.0;
const C2: f64 = (4.0 + SQ6) / 10.0;
/// Coeficientes del estimador del error.
const DD: [f64; 3] = [
    -(13.0 + 7.0 * SQ6) / 3.0,
    (-13.0 + 7.0 * SQ6) / 3.0,
    -1.0 / 3.0,
];
/// Cambio de base que separa las etapas en un sistema real y otro complejo.
const T: [[f64; 3]; 3] = [
    [
        9.123_239_487_089_295e-2,
        -0.141_255_295_020_954_2,
        -3.002_919_410_514_742_4e-2,
    ],
    [
        0.241_717_932_707_107,
        0.204_129_352_293_799_93,
        0.382_942_112_757_261_9,
    ],
    [0.966_048_182_615_093, 1.0, 0.0],
];
const TI: [[f64; 3]; 3] = [
    [
        4.325_579_890_063_155,
        0.339_199_251_815_809_86,
        0.541_770_539_935_874_9,
    ],
    [
        -4.178_718_591_551_905,
        -0.327_682_820_761_062_4,
        0.476_623_554_500_550_44,
    ],
    [
        -0.502_872_634_945_786_9,
        2.571_926_949_855_605,
        -0.596_039_204_828_224_9,
    ],
];

const NEWTON: usize = 7;
const SAFE: f64 = 0.9;

/// Avanza de `t0` a `t1` llamando a `each` tras cada paso aceptado.
pub fn integrate<P: Implicit>(
    p: &mut P,
    t0: f64,
    y0: &[f64],
    t1: f64,
    set: &Setup,
    cancelled: &dyn Fn() -> bool,
    each: &mut dyn FnMut(&Accepted) -> bool,
) -> Outcome {
    let n = y0.len();
    let zeros = || vec![0.0; n];
    let dir = if t1 >= t0 { 1.0 } else { -1.0 };
    let span = (t1 - t0).abs();
    // Autovalores de la inversa de la matriz de Runge-Kutta.
    let (g, al, be) = {
        let (p3, p9) = (81f64.cbrt(), 9f64.cbrt());
        let u = (6.0 + p3 - p9) / 30.0;
        let a = (12.0 - p3 + p9) / 60.0;
        let b = (p3 + p9) * 3f64.sqrt() / 60.0;
        let m = a * a + b * b;
        (1.0 / u, a / m, b / m)
    };
    // El estimador es de orden menor: la tolerancia se ajusta como en RADAU5.
    let rtol = 0.1 * set.rtol.powf(2.0 / 3.0);
    let atol = rtol * set.atol / set.rtol;
    let fnewt = (10.0 * f64::EPSILON / rtol).max(rtol.sqrt().min(0.03));

    let mut out = Outcome {
        end: End::Done,
        t: t0,
        y: y0.to_vec(),
        steps: 0,
        rejected: 0,
    };
    let mut y = y0.to_vec();
    let mut f0 = zeros();
    p.rhs(t0, &y, &mut f0);
    if f0.iter().any(|v| !v.is_finite()) {
        out.end = End::Undefined;
        return out;
    }
    let mut scal: Vec<f64> = y.iter().map(|v| atol + rtol * v.abs()).collect();
    let rms = |v: &[f64], s: &[f64]| {
        (v.iter().zip(s).map(|(a, b)| (a / b).powi(2)).sum::<f64>() / n.max(1) as f64).sqrt()
    };
    let mut h = set.first.unwrap_or_else(|| {
        let (d0, d1) = (rms(&y, &scal), rms(&f0, &scal));
        if d0 < 1e-5 || d1 < 1e-5 {
            1e-6 * span.max(1.0)
        } else {
            0.01 * d0 / d1
        }
    });
    h = h.min(span);
    let mut t = t0;
    let mut z: [Vec<f64>; 3] = std::array::from_fn(|_| zeros());
    let mut w: [Vec<f64>; 3] = std::array::from_fn(|_| zeros());
    let mut k: [Vec<f64>; 3] = std::array::from_fn(|_| zeros());
    let mut c: [Vec<f64>; 3] = std::array::from_fn(|_| zeros());
    let mut at = zeros();
    let mut e = zeros();
    let (mut first, mut reject) = (true, false);
    let (mut fresh, mut factored) = (false, false);
    let mut need_jac = true;
    let mut faccon = 1.0f64;
    let (mut h_old, mut h_acc, mut err_acc) = (h, h, 1e-2f64);
    let mut tries = 0usize;
    while (t1 - t) * dir > 0.0 {
        tries += 1;
        if tries.is_multiple_of(16) && cancelled() {
            out.end = End::Cancelled;
            break;
        }
        if tries > set.max_steps {
            out.end = End::TooManySteps;
            break;
        }
        if 0.1 * h <= t.abs() * f64::EPSILON || h < 1e-290 {
            out.end = End::MinStep;
            break;
        }
        let last = (t + dir * h * 1.0001 - t1) * dir >= 0.0;
        if last && h != (t1 - t).abs() {
            h = (t1 - t).abs();
            factored = false;
        }
        let hs = h * dir;
        if need_jac {
            p.jacobian(t, &y, &f0);
            need_jac = false;
            fresh = true;
            factored = false;
        }
        if !factored {
            if !p.factor(g / hs, al / hs, be / hs) {
                out.rejected += 1;
                h *= 0.5;
                reject = true;
                continue;
            }
            factored = true;
        }
        // Valores iniciales de las etapas: se prolonga el polinomio anterior.
        if first {
            z.iter_mut().chain(&mut w).for_each(|v| v.fill(0.0));
        } else {
            let q = h / h_old;
            for (s, x) in [C1 * q, C2 * q, q].into_iter().enumerate() {
                for i in 0..n {
                    z[s][i] =
                        x * (c[0][i] + (x - (C2 - 1.0)) * (c[1][i] + (x - (C1 - 1.0)) * c[2][i]));
                }
            }
            for (s, row) in TI.iter().enumerate() {
                for i in 0..n {
                    w[s][i] = row[0] * z[0][i] + row[1] * z[1][i] + row[2] * z[2][i];
                }
            }
        }
        // Newton simplificado.
        faccon = faccon.max(f64::EPSILON).powf(0.8);
        let mut theta = 0.001f64;
        let (mut old, mut thq_old) = (0.0f64, 0.0f64);
        let mut fail = None;
        let mut newt = 0;
        loop {
            if newt >= NEWTON {
                fail = Some(0.5);
                break;
            }
            for (s, x) in [C1, C2, 1.0].into_iter().enumerate() {
                for i in 0..n {
                    at[i] = y[i] + z[s][i];
                }
                p.rhs(t + x * hs, &at, &mut k[s]);
            }
            for i in 0..n {
                let a = [k[0][i], k[1][i], k[2][i]];
                let m = |r: &[f64; 3]| r[0] * a[0] + r[1] * a[1] + r[2] * a[2];
                let (w1, w2, w3) = (w[0][i], w[1][i], w[2][i]);
                z[0][i] = m(&TI[0]) - w1 * g / hs;
                z[1][i] = m(&TI[1]) - (w2 * al - w3 * be) / hs;
                z[2][i] = m(&TI[2]) - (w3 * al + w2 * be) / hs;
            }
            let [z0, z1, z2] = &mut z;
            p.solve_real(z0);
            p.solve_complex(z1, z2);
            newt += 1;
            let size = ((rms(z0, &scal).powi(2) + rms(z1, &scal).powi(2) + rms(z2, &scal).powi(2))
                / 3.0)
                .sqrt();
            if !size.is_finite() {
                fail = Some(0.25);
                break;
            }
            if newt > 1 && newt < NEWTON {
                let thq = size / old;
                theta = if newt == 2 {
                    thq
                } else {
                    (thq * thq_old).sqrt()
                };
                thq_old = thq;
                if theta >= 0.99 {
                    fail = Some(0.5);
                    break;
                }
                faccon = theta / (1.0 - theta);
                let left = (NEWTON - 1 - newt) as f64;
                let dyth = faccon * size * theta.powf(left) / fnewt;
                if dyth >= 1.0 {
                    let q = dyth.clamp(1e-4, 20.0);
                    fail = Some(0.8 * q.powf(-1.0 / (4.0 + left)));
                    break;
                }
            }
            old = size.max(f64::EPSILON);
            for i in 0..n {
                for s in 0..3 {
                    w[s][i] += z[s][i];
                }
                let a = [w[0][i], w[1][i], w[2][i]];
                for s in 0..3 {
                    z[s][i] = T[s][0] * a[0] + T[s][1] * a[1] + T[s][2] * a[2];
                }
            }
            if faccon * size <= fnewt {
                break;
            }
        }
        if let Some(q) = fail {
            out.rejected += 1;
            h *= q;
            reject = true;
            factored = false;
            // Con una jacobiana antigua, primero se prueba con una nueva.
            need_jac = !fresh;
            if h < 1e-14 * span && k.iter().flatten().any(|v| !v.is_finite()) {
                out.end = End::Undefined;
                break;
            }
            continue;
        }
        // Estimación del error.
        for i in 0..n {
            w_error(&mut at, &z, i, hs);
            e[i] = at[i] + f0[i];
        }
        p.solve_real(&mut e);
        let mut err = rms(&e, &scal).max(1e-10);
        if !(err < 1.0) && (first || reject) {
            for i in 0..n {
                e[i] += y[i];
            }
            p.rhs(t, &e, &mut k[0]);
            for i in 0..n {
                e[i] = k[0][i] + at[i];
            }
            p.solve_real(&mut e);
            err = rms(&e, &scal).max(1e-10);
        }
        if !err.is_finite() {
            out.rejected += 1;
            h *= 0.25;
            (reject, factored, need_jac) = (true, false, !fresh);
            continue;
        }
        let limit = (NEWTON * 2) as f64;
        let fac = SAFE.min(SAFE * (1.0 + limit) / (newt as f64 + limit));
        let mut quot = (err.powf(0.25) / fac).clamp(0.125, 5.0);
        let mut next = h / quot;
        if err >= 1.0 {
            out.rejected += 1;
            h = if first { 0.1 * h } else { next };
            (reject, factored, need_jac) = (true, false, !fresh);
            continue;
        }
        // Control predictivo de Gustafsson.
        if out.steps > 0 {
            let q = (h_acc / h * (err * err / err_acc).powf(0.25) / SAFE).clamp(0.125, 5.0);
            quot = quot.max(q);
            next = h / quot;
        }
        (h_acc, err_acc) = (h, err.max(1e-2));
        first = false;
        let from = t;
        t = if last { t1 } else { t + hs };
        at.copy_from_slice(&y);
        for i in 0..n {
            let [z1, z2, z3] = [z[0][i], z[1][i], z[2][i]];
            y[i] += z3;
            let ak = (z1 - z2) / (C1 - C2);
            c[0][i] = (z2 - z3) / (C2 - 1.0);
            c[1][i] = (ak - c[0][i]) / (C1 - 1.0);
            c[2][i] = c[1][i] - (ak - z1 / C1) / C2;
            scal[i] = atol + rtol * y[i].abs();
        }
        h_old = h;
        out.steps += 1;
        out.t = t;
        out.y.copy_from_slice(&y);
        let go = each(&Accepted {
            t0: from,
            t1: t,
            y0: &at,
            y1: &y,
            c: &c,
        });
        if !go {
            out.end = End::Asked;
            return out;
        }
        p.rhs(t, &y, &mut f0);
        if f0.iter().any(|v| !v.is_finite()) && !last {
            out.end = End::Undefined;
            break;
        }
        if reject {
            next = next.min(h);
        }
        reject = false;
        fresh = false;
        need_jac = theta > 0.001;
        // Un paso parecido aprovecha la factorización.
        let q = next / h;
        if need_jac || !(1.0..=1.2).contains(&q) {
            h = next;
            factored = false;
        }
    }
    out
}

fn w_error(at: &mut [f64], z: &[Vec<f64>; 3], i: usize, h: f64) {
    at[i] = (DD[0] * z[0][i] + DD[1] * z[1][i] + DD[2] * z[2][i]) / h;
}
