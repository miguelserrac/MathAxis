//! Álgebra lineal densa sobre `faer`.

use faer::{Mat, Side};

/// Matriz por filas.
pub type Dense = Vec<Vec<f64>>;
/// Número complejo como (real, imaginaria).
pub type C64 = (f64, f64);

fn to_faer(a: &Dense) -> Mat<f64> {
    let (m, n) = (a.len(), a.first().map_or(0, Vec::len));
    Mat::from_fn(m, n, |i, j| a[i][j])
}

fn from_faer(a: faer::MatRef<'_, f64>) -> Dense {
    (0..a.nrows())
        .map(|i| (0..a.ncols()).map(|j| clean(a[(i, j)])).collect())
        .collect()
}

/// Quita el signo del cero.
fn clean(x: f64) -> f64 {
    if x == 0.0 {
        0.0
    } else {
        x
    }
}

pub fn finite(a: &Dense) -> bool {
    a.iter().flatten().all(|x| x.is_finite())
}

pub fn norm(a: &Dense) -> f64 {
    a.iter().flatten().map(|x| x * x).sum::<f64>().sqrt()
}

pub fn mul(a: &Dense, b: &Dense) -> Dense {
    let n = b.first().map_or(0, Vec::len);
    a.iter()
        .map(|r| {
            (0..n)
                .map(|j| r.iter().zip(b).map(|(x, y)| x * y[j]).sum())
                .collect()
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Svd {
    pub u: Dense,
    pub s: Vec<f64>,
    pub v: Dense,
}

/// Descomposición `A = U Σ Vᵀ`; `None` si el algoritmo no converge.
pub fn svd(a: &Dense) -> Option<Svd> {
    if !finite(a) || a.is_empty() {
        return None;
    }
    let d = to_faer(a).thin_svd().ok()?;
    let s = d.S().column_vector();
    let mut r = Svd {
        u: from_faer(d.U()),
        s: (0..s.nrows()).map(|i| s[i].abs()).collect(),
        v: from_faer(d.V()),
    };
    // Signos estables: la mayor componente de cada columna de V es positiva.
    for k in 0..r.s.len() {
        let top = (0..r.v.len()).max_by(|i, j| {
            let (x, y) = (r.v[*i][k].abs(), r.v[*j][k].abs());
            // Con empate manda la primera componente.
            if (x - y).abs() < 1e-12 {
                j.cmp(i)
            } else {
                x.total_cmp(&y)
            }
        });
        if top.is_some_and(|i| r.v[i][k] < 0.0) {
            r.v.iter_mut().for_each(|row| row[k] = clean(-row[k]));
            r.u.iter_mut().for_each(|row| row[k] = clean(-row[k]));
        }
    }
    Some(r)
}

/// Tolerancia de rango habitual: `max(m, n) · ε · σ₁`.
fn rank_tol(a: &Dense, s: &[f64]) -> f64 {
    let n = a.len().max(a[0].len()) as f64;
    n * f64::EPSILON * s.first().copied().unwrap_or(0.0) * 4.0
}

pub fn rank(a: &Dense) -> Option<usize> {
    let d = svd(a)?;
    let t = rank_tol(a, &d.s);
    Some(d.s.iter().filter(|s| **s > t).count())
}

/// Número de condición en norma 2; infinito si es singular.
pub fn condition(a: &Dense) -> Option<f64> {
    let d = svd(a)?;
    let (hi, lo) = (d.s.first()?, d.s.last()?);
    Some(if *lo <= rank_tol(a, &d.s) {
        f64::INFINITY
    } else {
        hi / lo
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lu {
    /// Fila original de cada fila permutada: `P A = L U`.
    pub perm: Vec<usize>,
    pub l: Dense,
    pub u: Dense,
    pub sign: f64,
}

pub fn lu(a: &Dense) -> Option<Lu> {
    if !finite(a) || a.is_empty() {
        return None;
    }
    let d = to_faer(a).partial_piv_lu();
    let perm: Vec<usize> = d.P().arrays().0.to_vec();
    // Paridad de la permutación por ciclos.
    let mut seen = vec![false; perm.len()];
    let mut sign = 1.0;
    for i in 0..perm.len() {
        let mut j = i;
        let mut len = 0;
        while !seen[j] {
            seen[j] = true;
            j = perm[j];
            len += 1;
        }
        if len > 0 && len % 2 == 0 {
            sign = -sign;
        }
    }
    Some(Lu {
        perm,
        l: from_faer(d.L()),
        u: from_faer(d.U()),
        sign,
    })
}

pub fn det(a: &Dense) -> Option<f64> {
    let d = lu(a)?;
    Some(clean((0..a.len()).fold(d.sign, |acc, i| acc * d.u[i][i])))
}

/// Descomposición `A = Q R` reducida, con diagonal de `R` no negativa.
pub fn qr(a: &Dense) -> Option<(Dense, Dense)> {
    if !finite(a) || a.is_empty() {
        return None;
    }
    let d = to_faer(a).qr();
    let mut q = from_faer(d.compute_thin_Q().as_ref());
    let mut r = from_faer(d.thin_R());
    for k in 0..r.len() {
        if r[k][k] < 0.0 {
            r[k].iter_mut().for_each(|x| *x = clean(-*x));
            q.iter_mut().for_each(|row| row[k] = clean(-row[k]));
        }
        for x in r[k].iter_mut().take(k) {
            *x = 0.0;
        }
    }
    Some((q, r))
}

pub fn inverse(a: &Dense) -> Option<Dense> {
    use faer::linalg::solvers::DenseSolveCore;
    if !finite(a) || rank(a)? < a.len() {
        return None;
    }
    Some(from_faer(to_faer(a).partial_piv_lu().inverse().as_ref()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Solution {
    Unique(Dense),
    /// Solución de norma mínima y base de las direcciones libres (columnas).
    Infinite {
        x: Dense,
        kernel: Vec<Vec<f64>>,
    },
    /// Sin solución: la de mínimos cuadrados y la norma del residuo.
    None {
        x: Dense,
        residual: f64,
    },
}

/// Resuelve `A X = B` distinguiendo el número de soluciones.
pub fn solve(a: &Dense, b: &Dense) -> Option<Solution> {
    use faer::linalg::solvers::Solve;
    if !finite(b) {
        return None;
    }
    let d = svd(a)?;
    let t = rank_tol(a, &d.s);
    let r = d.s.iter().filter(|s| **s > t).count();
    let n = a[0].len();
    let k = b[0].len();
    // x = V Σ⁺ Uᵀ b
    let mut x: Dense = vec![vec![0.0; k]; n];
    for j in 0..k {
        for i in 0..r {
            let c: f64 = d.u.iter().zip(b).map(|(u, b)| u[i] * b[j]).sum::<f64>() / d.s[i];
            for (x, v) in x.iter_mut().zip(&d.v) {
                x[j] += c * v[i];
            }
        }
    }
    let res = |x: &Dense| {
        let ax = mul(a, x);
        ax.iter()
            .zip(b)
            .flat_map(|(p, q)| p.iter().zip(q).map(|(p, q)| (p - q).powi(2)))
            .sum::<f64>()
            .sqrt()
    };
    let residual = res(&x);
    let scale = d.s[0] * norm(&x) + norm(b);
    if residual > 1e-11 * scale.max(1e-300) && r < a.len() {
        return Some(Solution::None { x, residual });
    }
    if r == n {
        if a.len() == n {
            // La eliminación con pivote da más cifras que la SVD.
            let y = from_faer(to_faer(a).partial_piv_lu().solve(to_faer(b)).as_ref());
            if finite(&y) && res(&y) <= residual.max(1e-15 * scale) {
                x = y;
            }
        }
        return Some(Solution::Unique(x));
    }
    Some(Solution::Infinite {
        x,
        kernel: kernel(a, t),
    })
}

/// Base ortonormal del núcleo con la tolerancia habitual.
pub fn null_space(a: &Dense) -> Vec<Vec<f64>> {
    match svd(a) {
        Some(d) => kernel(a, rank_tol(a, &d.s)),
        None => Vec::new(),
    }
}

/// Base ortonormal del núcleo de `A`.
fn kernel(a: &Dense, tol: f64) -> Vec<Vec<f64>> {
    let n = a[0].len();
    // Se completa con filas nulas para tener todas las columnas de V.
    let mut full = a.clone();
    while full.len() < n {
        full.push(vec![0.0; n]);
    }
    let Some(d) = svd(&full) else {
        return Vec::new();
    };
    (0..n)
        .filter(|k| d.s[*k] <= tol)
        .map(|k| d.v.iter().map(|r| r[k]).collect())
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Eigen {
    pub values: Vec<C64>,
    /// `vectors[k]` es el autovector unitario de `values[k]`.
    pub vectors: Vec<Vec<C64>>,
    /// Hay una base de autovectores.
    pub diagonalizable: bool,
    pub symmetric: bool,
}

pub fn eigen(a: &Dense) -> Option<Eigen> {
    let n = a.len();
    if n == 0 || !finite(a) {
        return None;
    }
    let scale = norm(a);
    let symmetric = (0..n).all(|i| (0..i).all(|j| a[i][j] == a[j][i]));
    if symmetric {
        let d = to_faer(a).self_adjoint_eigen(Side::Lower).ok()?;
        let s = d.S().column_vector();
        let u = from_faer(d.U());
        return Some(Eigen {
            values: (0..n).map(|k| (clean(s[k]), 0.0)).collect(),
            vectors: (0..n)
                .map(|k| normalize(u.iter().map(|r| (r[k], 0.0)).collect()))
                .collect(),
            diagonalizable: true,
            symmetric,
        });
    }
    let d = to_faer(a).eigen().ok()?;
    let s = d.S().column_vector();
    let u = d.U();
    let mut pairs: Vec<(C64, Vec<C64>)> = (0..n)
        .map(|k| {
            let v = (0..n).map(|i| (u[(i, k)].re, u[(i, k)].im)).collect();
            let mut l = (clean(s[k].re), clean(s[k].im));
            if l.1.abs() <= 1e-14 * scale {
                l.1 = 0.0;
            }
            (l, normalize(v))
        })
        .collect();
    // Una matriz defectuosa separa sus autovalores en torno a √ε: se agrupan
    // y se mide la dimensión de cada espacio propio.
    let close = |p: C64, q: C64, t: f64| (p.0 - q.0).hypot(p.1 - q.1) <= t * scale;
    let mut diagonalizable = true;
    let mut used = vec![false; n];
    for i in 0..n {
        if used[i] {
            continue;
        }
        let group: Vec<usize> = (0..n)
            .filter(|j| !used[*j] && close(pairs[i].0, pairs[*j].0, 1e-5))
            .collect();
        if group.len() < 2 {
            continue;
        }
        let m = group.len() as f64;
        let mean = (
            group.iter().map(|j| pairs[*j].0 .0).sum::<f64>() / m,
            group.iter().map(|j| pairs[*j].0 .1).sum::<f64>() / m,
        );
        let tight = group.iter().all(|j| close(mean, pairs[*j].0, 1e-12));
        let geometric = eigenspace(a, mean, if tight { 1e-10 } else { 1e-7 } * scale);
        if geometric < group.len() && geometric > 0 {
            diagonalizable = false;
            for &j in &group {
                pairs[j].0 = (clean(mean.0), clean(mean.1));
            }
        }
        group.iter().for_each(|j| used[*j] = true);
    }
    pairs.sort_by(|p, q| p.0 .0.total_cmp(&q.0 .0).then(q.0 .1.total_cmp(&p.0 .1)));
    let (values, vectors) = pairs.into_iter().unzip();
    Some(Eigen {
        values,
        vectors,
        diagonalizable,
        symmetric,
    })
}

/// Dimensión del espacio propio de `λ`.
fn eigenspace(a: &Dense, l: C64, tol: f64) -> usize {
    let n = a.len();
    // (A − λI) compleja escrita como matriz real por bloques.
    let size = if l.1 == 0.0 { n } else { 2 * n };
    let m: Dense = (0..size)
        .map(|i| {
            (0..size)
                .map(|j| {
                    let (p, q) = (i % n, j % n);
                    let same = p == q;
                    if (i < n) == (j < n) {
                        a[p][q] - if same { l.0 } else { 0.0 }
                    } else if same {
                        if i < n {
                            l.1
                        } else {
                            -l.1
                        }
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect();
    let Some(d) = svd(&m) else { return 0 };
    let k = d.s.iter().filter(|s| **s <= tol).count();
    if l.1 == 0.0 {
        k
    } else {
        k / 2
    }
}

/// Vector unitario con la mayor componente real y positiva.
fn normalize(mut v: Vec<C64>) -> Vec<C64> {
    let n = v.iter().map(|c| c.0 * c.0 + c.1 * c.1).sum::<f64>().sqrt();
    let mut top = (0.0, (1.0, 0.0));
    for c in &v {
        let m = c.0.hypot(c.1);
        if m > top.0 + 1e-12 * n {
            top = (m, *c);
        }
    }
    let (m, (re, im)) = top;
    if n == 0.0 || m == 0.0 {
        return v;
    }
    let (cr, ci) = (re / m / n, -im / m / n);
    for c in &mut v {
        let mut z = (c.0 * cr - c.1 * ci, c.0 * ci + c.1 * cr);
        if z.0.abs() < 1e-16 {
            z.0 = 0.0;
        }
        if z.1.abs() < 1e-16 {
            z.1 = 0.0;
        }
        *c = z;
    }
    v
}
