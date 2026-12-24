//! Equilibrios: método de Newton con matrices dispersas.

use super::space::Mesh;
use crate::Control;
use faer::{
    prelude::Solve,
    sparse::{SparseColMat, Triplet},
    Mat,
};
use mathaxis_core::strings::{Msg, S};

const MAX_ITERATIONS: usize = 60;

fn size(r: &[f64]) -> f64 {
    r.iter().fold(0.0f64, |m, x| {
        if x.is_finite() {
            m.max(x.abs())
        } else {
            f64::INFINITY
        }
    })
}

/// Anula el residuo partiendo de `y`; devuelve las iteraciones.
pub fn settle(m: &mut Mesh<'_>, y: &mut Vec<f64>, ctl: &Control) -> Result<usize, Msg> {
    let n = y.len();
    m.impose(0.0, y);
    let mut r = vec![0.0; n];
    m.rate(0.0, y, &mut r);
    let mut now = size(&r);
    let first = now.max(1e-300);
    let mut trial = vec![0.0; n];
    for k in 0..MAX_ITERATIONS {
        if ctl.is_cancelled() {
            return Ok(k);
        }
        let rows: Vec<Triplet<usize, usize, f64>> = m
            .linearize(y)
            .into_iter()
            .map(|(i, j, x)| Triplet::new(i, j, x))
            .collect();
        let a = SparseColMat::<usize, f64>::try_new_from_triplets(n, n, &rows)
            .map_err(|_| Msg::from(S::PdeNoEquilibrium))?;
        let lu = a.sp_lu().map_err(|_| Msg::from(S::PdeNeedsValue))?;
        let d = lu.solve(Mat::from_fn(n, 1, |i, _| -r[i]));
        let step = (0..n).fold(0.0f64, |m, i| m.max(d[(i, 0)].abs()));
        let big = size(y).max(1e-12);
        if !step.is_finite() || step > 1e12 * big.max(first) {
            return Err(S::PdeNeedsValue.into());
        }
        // Paso amortiguado: solo se acepta si el residuo baja.
        let mut q = 1.0;
        loop {
            for i in 0..n {
                trial[i] = y[i] + q * d[(i, 0)];
            }
            m.rate(0.0, &trial, &mut r);
            let new = size(&r);
            if new < now || step * q <= 1e-11 * size(&trial) || new <= 1e-13 * first {
                now = new;
                break;
            }
            q /= 2.0;
            if q < 1e-6 {
                return Err(S::PdeNoEquilibrium.into());
            }
        }
        std::mem::swap(y, &mut trial);
        ctl.set_progress(0.8 * (k + 1) as f64 / 8.0);
        if q == 1.0 && step <= 1e-9 * size(y).max(1e-300) || now == 0.0 {
            return Ok(k + 1);
        }
    }
    Err(S::PdeNoEquilibrium.into())
}
