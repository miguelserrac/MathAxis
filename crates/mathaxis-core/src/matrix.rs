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
        return Ok(crate::gauss::det(a));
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
    if n > MAX_SYMBOLIC && !is_exact(a) {
        return Ok(None);
    }
    if is_exact(a) {
        let r = crate::gauss::reduce(&crate::gauss::with_identity(a), n);
        return Ok(r.map(|r| r.rows.into_iter().map(|r| r[n..].to_vec()).collect()));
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
