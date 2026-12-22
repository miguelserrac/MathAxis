//! Álgebra de matrices con entradas simbólicas.

use crate::{
    expr::Expr,
    simplify::{add, mul, tidy_expr},
    strings::{Msg, S},
};

pub type Mat = Vec<Vec<Expr>>;

pub fn dims(m: &Mat) -> (usize, usize) {
    (m.len(), m.first().map_or(0, Vec::len))
}

pub fn size_text(m: &Mat) -> String {
    let (r, c) = dims(m);
    format!("{r}×{c}")
}

pub fn identity(n: usize) -> Mat {
    (0..n)
        .map(|i| (0..n).map(|j| Expr::int((i == j) as i64)).collect())
        .collect()
}

pub fn sum(a: &Mat, b: &Mat) -> Result<Mat, Msg> {
    if dims(a) != dims(b) {
        return Err(Msg::with(S::SizeMismatch, [size_text(a), size_text(b)]));
    }
    Ok(a.iter()
        .zip(b)
        .map(|(x, y)| {
            x.iter()
                .zip(y)
                .map(|(p, q)| add(vec![p.clone(), q.clone()]))
                .collect()
        })
        .collect())
}

pub fn scale(a: &Mat, k: &Expr) -> Mat {
    a.iter()
        .map(|r| r.iter().map(|e| mul(vec![k.clone(), e.clone()])).collect())
        .collect()
}

pub fn product(a: &Mat, b: &Mat) -> Result<Mat, Msg> {
    let ((n, k), (l, m)) = (dims(a), dims(b));
    if k != l {
        return Err(Msg::with(S::SizeMismatch, [size_text(a), size_text(b)]));
    }
    Ok((0..n)
        .map(|i| {
            (0..m)
                .map(|j| {
                    add((0..k)
                        .map(|t| mul(vec![a[i][t].clone(), b[t][j].clone()]))
                        .collect())
                })
                .collect()
        })
        .collect())
}

pub fn transpose(a: &Mat) -> Mat {
    let (n, m) = dims(a);
    (0..m)
        .map(|j| (0..n).map(|i| a[i][j].clone()).collect())
        .collect()
}

pub fn trace(a: &Mat) -> Result<Expr, Msg> {
    let (n, m) = dims(a);
    if n != m {
        return Err(Msg::with(S::NeedsSquare, [size_text(a)]));
    }
    Ok(tidy_expr(&add((0..n).map(|i| a[i][i].clone()).collect())))
}

/// Todas las entradas son racionales exactos.
pub fn is_exact(a: &Mat) -> bool {
    a.iter()
        .flatten()
        .all(|e| e.as_num().is_some_and(|n| n.is_exact()))
}

/// Tamaño máximo de un determinante simbólico con parámetros.
const MAX_SYMBOLIC: usize = 4;

/// Determinante exacto. `None` si es demasiado grande para hacerlo simbólico.
pub fn det(a: &Mat) -> Result<Option<Expr>, Msg> {
    let (n, m) = dims(a);
    if n != m {
        return Err(Msg::with(S::NeedsSquare, [size_text(a)]));
    }
    if is_exact(a) {
        // Eliminación con racionales exactos.
        let mut w = a.clone();
        let mut d = Expr::int(1);
        for k in 0..n {
            let Some(p) = (k..n).find(|i| !w[*i][k].is_zero()) else {
                return Ok(Some(Expr::int(0)));
            };
            if p != k {
                w.swap(p, k);
                d = mul(vec![Expr::int(-1), d]);
            }
            let pivot = w[k].clone();
            d = mul(vec![d, pivot[k].clone()]);
            for row in w.iter_mut().skip(k + 1) {
                let f = mul(vec![
                    Expr::int(-1),
                    row[k].clone(),
                    crate::simplify::pow(pivot[k].clone(), Expr::int(-1)),
                ]);
                for j in k..n {
                    row[j] = add(vec![row[j].clone(), mul(vec![f.clone(), pivot[j].clone()])]);
                }
            }
            if !is_exact(&w) {
                return Ok(None);
            }
        }
        return Ok(Some(d));
    }
    if n > MAX_SYMBOLIC {
        return Ok(None);
    }
    Ok(Some(tidy_expr(&cofactor(a))))
}

fn minor(a: &Mat, i: usize, j: usize) -> Mat {
    a.iter()
        .enumerate()
        .filter(|(r, _)| *r != i)
        .map(|(_, r)| {
            r.iter()
                .enumerate()
                .filter(|(c, _)| *c != j)
                .map(|(_, e)| e.clone())
                .collect()
        })
        .collect()
}

fn cofactor(a: &Mat) -> Expr {
    match a.len() {
        0 => Expr::int(1),
        1 => a[0][0].clone(),
        n => add((0..n)
            .filter(|j| !a[0][*j].is_zero())
            .map(|j| {
                let s = if j % 2 == 0 { 1 } else { -1 };
                mul(vec![
                    Expr::int(s),
                    a[0][j].clone(),
                    cofactor(&minor(a, 0, j)),
                ])
            })
            .collect()),
    }
}

/// Inversa exacta. `None` si es demasiado grande; error si es singular.
pub fn inverse(a: &Mat) -> Result<Option<Mat>, Msg> {
    let Some(d) = det(a)? else { return Ok(None) };
    if d.is_zero() {
        return Err(S::SingularMatrix.into());
    }
    let n = a.len();
    if n > MAX_SYMBOLIC && !is_exact(a) || n > 8 {
        return Ok(None);
    }
    if is_exact(a) {
        // Gauss-Jordan con racionales.
        let mut w: Mat = a
            .iter()
            .zip(identity(n))
            .map(|(r, i)| r.iter().cloned().chain(i).collect())
            .collect();
        for k in 0..n {
            let Some(p) = (k..n).find(|i| !w[*i][k].is_zero()) else {
                return Err(S::SingularMatrix.into());
            };
            w.swap(p, k);
            let inv = crate::simplify::pow(w[k][k].clone(), Expr::int(-1));
            for e in w[k].iter_mut() {
                *e = mul(vec![inv.clone(), e.clone()]);
            }
            let pivot = w[k].clone();
            for (i, row) in w.iter_mut().enumerate() {
                if i == k || row[k].is_zero() {
                    continue;
                }
                let f = mul(vec![Expr::int(-1), row[k].clone()]);
                for j in 0..2 * n {
                    row[j] = add(vec![row[j].clone(), mul(vec![f.clone(), pivot[j].clone()])]);
                }
            }
        }
        let out: Mat = w.into_iter().map(|r| r[n..].to_vec()).collect();
        return Ok(is_exact(&out).then_some(out));
    }
    let inv = crate::simplify::pow(d, Expr::int(-1));
    let out = (0..n)
        .map(|i| {
            (0..n)
                .map(|j| {
                    let s = if (i + j) % 2 == 0 { 1 } else { -1 };
                    tidy_expr(&mul(vec![
                        Expr::int(s),
                        inv.clone(),
                        cofactor(&minor(a, j, i)),
                    ]))
                })
                .collect()
        })
        .collect();
    Ok(Some(out))
}

pub fn power(a: &Mat, n: i64) -> Result<Mat, Msg> {
    let (r, c) = dims(a);
    if r != c {
        return Err(Msg::with(S::NeedsSquare, [size_text(a)]));
    }
    if n.abs() > 64 {
        return Err(S::PowerTooBig.into());
    }
    let base = if n < 0 {
        inverse(a)?.ok_or_else(|| Msg::from(S::UseInv))?
    } else {
        a.clone()
    };
    let mut acc = identity(r);
    for _ in 0..n.abs() {
        acc = product(&acc, &base)?;
        if acc.iter().flatten().map(Expr::size).sum::<usize>() > 20_000 {
            return Err(S::TooComplex.into());
        }
    }
    Ok(acc)
}
