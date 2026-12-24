//! Órbitas de los fractales del plano complejo, con doble precisión.

use mathaxis_core::{
    model::{Fractal, FractalSet},
    program::{Bound, Evaluator, Program},
    strings::Msg,
};

/// Módulo al cuadrado a partir del cual una órbita ya no vuelve.
const ESCAPE: f64 = 1e6;
/// Paso relativo al cuadrado con el que Newton ha llegado.
const NEAR: f64 = 1e-10;
/// Raíces que se distinguen con un color propio.
pub const MAX_ROOTS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// No se escapa en las iteraciones dadas.
    Inside,
    /// Iteraciones hasta escaparse, con decimales si se conoce el grado.
    Escaped(f64),
    /// Llega a una raíz, por su posición en la lista si es conocida.
    Root(Option<usize>, f64),
    /// Newton encuentra una derivada nula o un valor sin definir.
    Undefined,
}

/// Datos de un fractal que no dependen de la vista.
#[derive(Clone, Debug, PartialEq)]
pub struct Orbits {
    pub prog: Program,
    pub set: FractalSet,
    pub count: u32,
    /// Grado con el que crece la función; 0 si no crece como una potencia.
    pub degree: f64,
    pub roots: Vec<[f64; 2]>,
}

fn norm2(z: [f64; 2]) -> f64 {
    z[0] * z[0] + z[1] * z[1]
}

impl Orbits {
    pub fn new(f: &Fractal, value: &dyn Fn(&str) -> Option<f64>) -> Result<Orbits, Msg> {
        let mut out = Orbits {
            prog: Program::iteration(&f.step)?,
            set: f.set,
            count: f.count,
            degree: 0.0,
            roots: Vec::new(),
        };
        let b = out.prog.bind(value);
        let mut ev = b.evaluator();
        let (mut degree, mut roots) = (0.0, Vec::new());
        if f.set == FractalSet::Newton {
            let probe = Orbits {
                count: 200,
                ..out.clone()
            };
            // Desde lejos y desde cerca: todas las raíces atraen alguna semilla.
            for r in [0.1, 0.5, 1.0, 2.0, 5.0, 20.0, 100.0] {
                for k in 0..36 {
                    let a = (f64::from(k) + 0.37) * std::f64::consts::TAU / 36.0;
                    let z = probe.settle(&mut ev, [r * a.cos(), r * a.sin()]);
                    let Some(z) = z else { continue };
                    // Una parte nula queda con el error de redondeo.
                    let tiny = 1e-13 * norm2(z).sqrt();
                    let z = z.map(|x| if x.abs() < tiny { 0.0 } else { x });
                    let new = |q: &[f64; 2]| norm2([q[0] - z[0], q[1] - z[1]]) > 1e-8;
                    if roots.iter().all(new) {
                        roots.push(z);
                    }
                }
            }
            roots.sort_by(|a, b| {
                let key = |z: &[f64; 2]| (norm2(*z) * 1e4).round();
                let turn = |z: &[f64; 2]| z[1].atan2(z[0]).rem_euclid(std::f64::consts::TAU - 1e-6);
                key(a).total_cmp(&key(b)).then(turn(a).total_cmp(&turn(b)))
            });
            roots.truncate(MAX_ROOTS);
        } else {
            let mut size = |r: f64| {
                let mut o = [0.0; 2];
                ev.eval(&[r * 0.8, r * 0.6, 0.0, 0.0], &mut o);
                norm2(o).ln() / 2.0
            };
            let d = (size(1e8) - size(1e6)) / 100f64.ln();
            if d.is_finite() && d > 1.05 && (d - d.round()).abs() < 1e-3 {
                degree = d.round();
            }
        }
        drop(ev);
        (out.degree, out.roots) = (degree, roots);
        Ok(out)
    }

    pub fn bind(&self, value: &dyn Fn(&str) -> Option<f64>) -> Bound<'_> {
        self.prog.bind(value)
    }

    fn settle(&self, ev: &mut Evaluator, mut z: [f64; 2]) -> Option<[f64; 2]> {
        let mut o = [0.0; 2];
        for _ in 0..self.count {
            ev.eval(&[z[0], z[1], 0.0, 0.0], &mut o);
            let e = norm2([o[0] - z[0], o[1] - z[1]]) / (1.0 + norm2(o));
            z = o;
            if !e.is_finite() {
                return None;
            }
            if e < 1e-26 {
                return Some(z);
            }
        }
        None
    }

    /// Sigue la órbita que corresponde a un punto del plano.
    pub fn follow(&self, ev: &mut Evaluator, p: [f64; 2]) -> End {
        let mut z = match self.set {
            FractalSet::Mandelbrot => [0.0; 2],
            _ => p,
        };
        let mut o = [0.0; 2];
        for i in 0..self.count {
            ev.eval(&[z[0], z[1], p[0], p[1]], &mut o);
            let m = norm2(o);
            let k = f64::from(i) + 1.0;
            if self.set == FractalSet::Newton {
                if !m.is_finite() {
                    return End::Undefined;
                }
                let e = norm2([o[0] - z[0], o[1] - z[1]]) / (1.0 + m);
                z = o;
                if e < NEAR {
                    let near = |r: &[f64; 2]| norm2([r[0] - z[0], r[1] - z[1]]);
                    let best = (0..self.roots.len())
                        .min_by(|a, b| near(&self.roots[*a]).total_cmp(&near(&self.roots[*b])))
                        .filter(|i| near(&self.roots[*i]) < 1e-4);
                    let turn = (e.max(1e-20).ln() / NEAR.ln()).max(1.0).log2();
                    return End::Root(best, k - turn);
                }
                continue;
            }
            if m.is_nan() || m >= ESCAPE {
                let smooth = if self.degree > 1.0 && m < 1e36 {
                    (m.ln() / ESCAPE.ln()).ln() / self.degree.ln()
                } else {
                    0.0
                };
                return End::Escaped(k - smooth);
            }
            z = o;
        }
        End::Inside
    }

    /// Zona del plano en la que está lo interesante, como intervalos.
    pub fn extent(&self, value: &dyn Fn(&str) -> Option<f64>) -> [[f64; 2]; 2] {
        let mut out = [[f64::MAX, f64::MIN]; 2];
        let mut add = |p: [f64; 2]| {
            for (r, x) in out.iter_mut().zip(p) {
                *r = [r[0].min(x), r[1].max(x)];
            }
        };
        if self.set == FractalSet::Newton {
            self.roots.iter().for_each(|r| add(*r));
            let grow = |r: [f64; 2]| {
                let m = (0.7 * (r[1] - r[0])).max(1.0);
                [r[0] - m, r[1] + m]
            };
            return if self.roots.is_empty() {
                [[-2.0, 2.0]; 2]
            } else {
                out.map(grow)
            };
        }
        const N: i32 = 90;
        let b = self.bind(value);
        let mut ev = b.evaluator();
        let few = Orbits {
            count: 40,
            ..self.clone()
        };
        let mut any = false;
        for i in 0..N * N {
            let p = [i % N, i / N].map(|k| 8.0 * (f64::from(k) + 0.5) / f64::from(N) - 4.0);
            if matches!(few.follow(&mut ev, p), End::Inside | End::Escaped(7.0..)) {
                add(p);
                any = true;
            }
        }
        if any {
            out
        } else {
            [[-2.0, 2.0]; 2]
        }
    }
}
