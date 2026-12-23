//! Curvas de un parámetro como polilíneas adaptadas a la pantalla.

use mathaxis_core::{
    expr::{Expr, Func},
    interval::Interval,
    model::Curve,
    program::{Bound, Program},
    strings::Msg,
};

pub type P3 = [f64; 3];

/// Curva compilada: la única coordenada es el parámetro y las salidas son
/// sus dos o tres componentes.
#[derive(Clone, Debug)]
pub struct CurveProgram {
    pub prog: Program,
    pub dim: usize,
}

/// Componentes cartesianas de una curva y nombre de su parámetro.
pub fn components(c: &Curve) -> (Vec<Expr>, String) {
    let v = Expr::var;
    let polar = |r: Expr, a: Expr| {
        vec![
            Expr::Mul(vec![r.clone(), Expr::func(Func::Cos, a.clone())]),
            Expr::Mul(vec![r, Expr::func(Func::Sin, a)]),
        ]
    };
    match c {
        Curve::Y(e) => (vec![v("x"), e.clone()], "x".into()),
        Curve::X(e) => (vec![e.clone(), v("y")], "y".into()),
        Curve::R(e) => (polar(e.clone(), v("θ")), "θ".into()),
        Curve::Theta(e) => (polar(v("r"), e.clone()), "r".into()),
        Curve::Param { var, pos, .. } => (pos.clone(), var.to_string()),
    }
}

impl CurveProgram {
    pub fn new(c: &Curve) -> Result<CurveProgram, Msg> {
        let (pos, var) = components(c);
        let e: Vec<&Expr> = pos.iter().collect();
        Ok(CurveProgram {
            prog: Program::new(&e, &[&var])?,
            dim: pos.len(),
        })
    }
}

/// Cómo medir la curva: unidades por píxel en cada eje y ventana visible.
#[derive(Clone, Copy, Debug)]
pub struct Metric {
    pub scale: P3,
    pub window: [[f64; 2]; 3],
}

impl Metric {
    fn distance(&self, a: &P3, b: &P3) -> f64 {
        (0..3)
            .map(|k| ((a[k] - b[k]) / self.scale[k]).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    /// Los dos extremos quedan fuera por el mismo lado.
    fn hidden(&self, a: &P3, b: &P3) -> bool {
        (0..3).any(|k| {
            let [lo, hi] = self.window[k];
            (a[k] < lo && b[k] < lo) || (a[k] > hi && b[k] > hi)
        })
    }

    /// Distancia en píxeles de `m` a la recta `ab`.
    fn deviation(&self, a: &P3, b: &P3, m: &P3) -> f64 {
        let d = |p: &P3, q: &P3| -> P3 { std::array::from_fn(|k| (q[k] - p[k]) / self.scale[k]) };
        let (u, v) = (d(a, b), d(a, m));
        let uu: f64 = u.iter().map(|x| x * x).sum();
        if uu == 0.0 {
            return self.distance(a, m);
        }
        let t = (u.iter().zip(&v).map(|(x, y)| x * y).sum::<f64>() / uu).clamp(0.0, 1.0);
        (0..3)
            .map(|k| (v[k] - t * u[k]).powi(2))
            .sum::<f64>()
            .sqrt()
    }
}

fn valid(p: &P3) -> bool {
    p.iter().all(|x| x.is_finite())
}

const DEPTH: usize = 15;
const MAX_POINTS: usize = 120_000;

/// Polilíneas de la curva en `[lo, hi]`. No une los lados de un salto o de
/// una asíntota: lo decide la aritmética de intervalos.
pub fn sample(b: &Bound, dim: usize, lo: f64, hi: f64, n: usize, m: &Metric) -> Vec<Vec<P3>> {
    if !(lo.is_finite() && hi.is_finite()) || lo == hi {
        return Vec::new();
    }
    let mut ev = b.evaluator();
    let mut eval = |t: &[f64]| -> Vec<P3> {
        let mut out = vec![Vec::new(); dim];
        ev.batch(&[t], &mut out);
        (0..t.len())
            .map(|i| std::array::from_fn(|k| if k < dim { out[k][i] } else { 0.0 }))
            .collect()
    };
    let n = n.max(8);
    let mut ts: Vec<f64> = (0..=n)
        .map(|i| lo + (hi - lo) * i as f64 / n as f64)
        .collect();
    let mut ps = eval(&ts);
    // Tramo i: de i a i+1. Activo si aún no se ha comprobado que es recto.
    let mut active: Vec<bool> = vec![true; n];
    for _ in 0..DEPTH {
        let mids: Vec<usize> = (0..active.len())
            .filter(|&i| {
                let (a, b) = (&ps[i], &ps[i + 1]);
                active[i] && (valid(a) || valid(b)) && !(valid(a) && valid(b) && m.hidden(a, b))
            })
            .collect();
        if mids.is_empty() || ts.len() + mids.len() > MAX_POINTS {
            break;
        }
        let t: Vec<f64> = mids.iter().map(|&i| 0.5 * (ts[i] + ts[i + 1])).collect();
        let p = eval(&t);
        let len = ts.len() + mids.len();
        let (mut nt, mut np, mut na) = (
            Vec::with_capacity(len),
            Vec::with_capacity(len),
            Vec::with_capacity(len),
        );
        let mut j = 0;
        for i in 0..ts.len() {
            nt.push(ts[i]);
            np.push(ps[i]);
            if i == active.len() {
                break;
            }
            if j < mids.len() && mids[j] == i {
                let (a, b) = (&ps[i], &ps[i + 1]);
                let whole = valid(a) && valid(b) && valid(&p[j]);
                // Recto, y sin tramos tan largos que escondan una oscilación.
                let flat = whole && m.deviation(a, b, &p[j]) < 0.12 && m.distance(a, b) < 60.0;
                na.push(!flat);
                nt.push(t[j]);
                np.push(p[j]);
                na.push(!flat);
                j += 1;
            } else {
                na.push(active[i] && false);
            }
        }
        ts = nt;
        ps = np;
        active = na;
    }
    let mut out: Vec<Vec<P3>> = Vec::new();
    let mut line: Vec<P3> = Vec::new();
    let flush = |line: &mut Vec<P3>, out: &mut Vec<Vec<P3>>| {
        if line.len() > 1 {
            out.push(std::mem::take(line));
        } else {
            line.clear();
        }
    };
    for i in 0..ps.len() {
        if !valid(&ps[i]) {
            flush(&mut line, &mut out);
            continue;
        }
        if i > 0 && !line.is_empty() {
            let d = m.distance(&ps[i - 1], &ps[i]);
            // Un tramo que sigue sin ser recto tras todas las divisiones es un
            // salto, salvo que la función sea continua en él con seguridad.
            if active[i - 1] && d > 0.5 {
                let iv = b.interval(&[Interval::new(ts[i - 1], ts[i])]);
                if !iv.iter().all(|v| v.cont) {
                    flush(&mut line, &mut out);
                }
            }
        }
        line.push(ps[i]);
    }
    flush(&mut line, &mut out);
    out
}

/// Tramos de unas líneas que quedan dentro de la caja `b`.
pub fn clip_box(lines: Vec<Vec<[f64; 3]>>, b: &[[f64; 2]; 3]) -> Vec<Vec<[f64; 3]>> {
    let mut out = Vec::new();
    for l in lines {
        let mut run: Vec<[f64; 3]> = Vec::new();
        for w in l.windows(2) {
            let (mut lo, mut hi) = (0.0f64, 1.0f64);
            for k in 0..3 {
                let (p, d) = (w[0][k], w[1][k] - w[0][k]);
                if d == 0.0 {
                    if p < b[k][0] || p > b[k][1] {
                        lo = 2.0;
                    }
                    continue;
                }
                let (s, t) = ((b[k][0] - p) / d, (b[k][1] - p) / d);
                (lo, hi) = (lo.max(s.min(t)), hi.min(s.max(t)));
            }
            if lo > hi {
                if run.len() > 1 {
                    out.push(std::mem::take(&mut run));
                }
                run.clear();
                continue;
            }
            let at = |t: f64| std::array::from_fn(|k| w[0][k] + (w[1][k] - w[0][k]) * t);
            if lo > 0.0 {
                if run.len() > 1 {
                    out.push(std::mem::take(&mut run));
                }
                run.clear();
            }
            if run.is_empty() {
                run.push(at(lo));
            }
            run.push(at(hi));
            if hi < 1.0 {
                out.push(std::mem::take(&mut run));
            }
        }
        if run.len() > 1 {
            out.push(run);
        }
    }
    out
}
