//! Superficies compiladas: posición y derivadas parciales en un solo programa.

use mathaxis_core::{
    calculus,
    document::Bounds,
    expr::Expr,
    model::{Dom, Surface},
    program::{eval_const, Program},
    strings::Msg,
};

/// Programa de una superficie con coordenadas `u, v`.
///
/// Salidas: `x y z` y, si se puede derivar, `∂u` y `∂v` de las tres.
#[derive(Clone, Debug)]
pub struct SurfaceProgram {
    pub prog: Program,
    pub derivatives: bool,
    dom: [Dom; 2],
}

impl SurfaceProgram {
    pub fn new(s: &Surface) -> Result<SurfaceProgram, Msg> {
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
            let e: Vec<&Expr> = all[..n].iter().collect();
            Program::new(&e, &names)
        };
        // Si las derivadas son demasiado grandes basta con la posición.
        let (prog, derivatives) = match full.then(|| make(9)) {
            Some(Ok(p)) => (p, true),
            _ => (make(3)?, false),
        };
        Ok(SurfaceProgram {
            prog,
            derivatives,
            dom: s.dom.clone(),
        })
    }

    /// Límites de las dos variables para una caja y unos parámetros.
    pub fn domain(
        &self,
        b: &Bounds,
        value: &dyn Fn(&str) -> Option<f64>,
    ) -> Result<[[f64; 2]; 2], Msg> {
        let one = |d: &Dom| -> Result<[f64; 2], Msg> {
            Ok(match d {
                Dom::Axis(k) => b.axes()[*k],
                // Cubre también las esquinas de la caja.
                Dom::Radius => {
                    let m = |r: [f64; 2]| r[0].abs().max(r[1].abs());
                    [0.0, m(b.x).hypot(m(b.y))]
                }
                Dom::Fixed(lo, hi) => [eval_const(lo, value)?, eval_const(hi, value)?],
            })
        };
        Ok([one(&self.dom[0])?, one(&self.dom[1])?])
    }
}
