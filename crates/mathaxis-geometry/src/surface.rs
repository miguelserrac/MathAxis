//! Superficies compiladas: posición y derivadas parciales en un solo programa.

use mathaxis_core::{
    calculus,
    expr::Expr,
    model::{Dom, Surface},
    program::{eval_const, Bound, Program},
    strings::Msg,
};
use std::collections::BTreeMap;

/// Parte del dominio cuya imagen toca la zona `b`: al ampliar un trozo de una
/// superficie, toda la malla se gasta en lo que se ve.
pub fn focus(p: &Bound, dom: [[f64; 2]; 2], b: &[[f64; 2]; 3]) -> [[f64; 2]; 2] {
    const N: usize = 48;
    let mut dom = dom;
    let mut out = vec![0.0; p.prog.outs.len()];
    let mut ev = p.evaluator();
    for _ in 0..12 {
        let at = |k: usize, i: usize| dom[k][0] + (dom[k][1] - dom[k][0]) * i as f64 / N as f64;
        let mut pts = Vec::with_capacity((N + 1) * (N + 1));
        for j in 0..=N {
            for i in 0..=N {
                ev.eval(&[at(0, i), at(1, j)], &mut out);
                pts.push([out[0], out[1], out[2]]);
            }
        }
        // Celdas cuya caja, con holgura por la curvatura, toca la zona.
        let mut hit = [[N, 0], [N, 0]];
        for j in 0..N {
            for i in 0..N {
                let c = [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)];
                let touches = (0..3).all(|k| {
                    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                    for (a, b) in c {
                        let x = pts[b * (N + 1) + a][k];
                        (lo, hi) = (lo.min(x), hi.max(x));
                    }
                    let w = hi - lo;
                    // Con algún valor indefinido no se puede descartar.
                    !w.is_finite() || (lo - w <= b[k][1] && hi + w >= b[k][0])
                });
                if touches {
                    hit[0] = [hit[0][0].min(i), hit[0][1].max(i + 1)];
                    hit[1] = [hit[1][0].min(j), hit[1][1].max(j + 1)];
                }
            }
        }
        if hit[0][0] >= hit[0][1] {
            return dom;
        }
        let next: [[f64; 2]; 2] = std::array::from_fn(|k| {
            [
                at(k, hit[k][0].saturating_sub(1)),
                at(k, (hit[k][1] + 1).min(N)),
            ]
        });
        let size = |d: &[[f64; 2]; 2]| (d[0][1] - d[0][0]).abs() * (d[1][1] - d[1][0]).abs();
        let done = size(&next) > 0.6 * size(&dom);
        dom = next;
        if done {
            break;
        }
    }
    dom
}

/// Programa de una superficie con coordenadas `u, v`.
///
/// Salidas: `x y z` y, si se puede derivar, `∂u` y `∂v` de las tres.
#[derive(Clone, Debug)]
pub struct SurfaceProgram {
    pub prog: Program,
    pub derivatives: bool,
    /// Salida que da el color, si depende del punto.
    pub tint: Option<usize>,
    pub dom: [Dom; 2],
    vars: [String; 2],
}

impl SurfaceProgram {
    pub fn new(s: &Surface) -> Result<SurfaceProgram, Msg> {
        SurfaceProgram::painted(s, None)
    }

    /// Con una expresión de `u, v` que da el color de cada punto.
    pub fn painted(s: &Surface, tint: Option<&Expr>) -> Result<SurfaceProgram, Msg> {
        let names = [&*s.vars[0], &*s.vars[1]];
        let mut all: Vec<Expr> = s.pos.to_vec();
        for v in names {
            for p in &s.pos {
                match calculus::diff(p, v, 1) {
                    Ok(d) => all.push(d),
                    Err(_) => break,
                }
            }
        }
        let full = all.len() == 9;
        let make = |n: usize| {
            let e: Vec<&Expr> = all[..n].iter().chain(tint).collect();
            Program::new(&e, &names)
        };
        // Si las derivadas son demasiado grandes basta con la posición.
        let (prog, derivatives) = match full.then(|| make(9)) {
            Some(Ok(p)) => (p, true),
            _ => (make(3)?, false),
        };
        Ok(SurfaceProgram {
            tint: tint.map(|_| prog.outs.len() - 1),
            prog,
            derivatives,
            dom: s.dom.clone(),
            vars: names.map(str::to_owned),
        })
    }

    /// Límites de las dos variables en una zona del espacio. `own` son los
    /// intervalos que ha elegido el usuario.
    pub fn domain(
        &self,
        b: &[[f64; 2]; 3],
        own: &BTreeMap<String, [f64; 2]>,
        value: &dyn Fn(&str) -> Option<f64>,
    ) -> Result<[[f64; 2]; 2], Msg> {
        let one = |i: usize| -> Result<[f64; 2], Msg> {
            if let Some(r) = own.get(&self.vars[i]) {
                return Ok(*r);
            }
            Ok(match &self.dom[i] {
                Dom::Axis(k) => b[*k],
                // Cubre también las esquinas de la caja.
                Dom::Radius => {
                    let m = |r: [f64; 2]| r[0].abs().max(r[1].abs());
                    [0.0, m(b[0]).hypot(m(b[1]))]
                }
                Dom::Fixed(lo, hi) => [eval_const(lo, value)?, eval_const(hi, value)?],
            })
        };
        Ok([one(0)?, one(1)?])
    }
}
