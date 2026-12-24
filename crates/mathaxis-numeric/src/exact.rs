//! Álgebra lineal exacta con coeficientes racionales.

use mathaxis_core::{
    expr::{Expr, Func},
    gauss,
    matrix::{dims, Mat},
    num::Num,
    simplify::{canonical, simplify},
};

type Rows = Vec<Vec<Num>>;

/// Entradas racionales de una matriz; `None` si alguna no lo es.
pub fn rationals(a: &Mat) -> Option<Rows> {
    a.iter()
        .map(|r| {
            r.iter()
                .map(|e| canonical(e).as_num().filter(|n| n.is_exact()))
                .collect()
        })
        .collect()
}

pub fn rank(a: &Mat) -> Option<usize> {
    let (_, c) = dims(a);
    gauss::reduce(a, c).map(|r| r.pivots.len())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Solution {
    Unique(Mat),
    /// Solución particular y una dirección por cada incógnita libre.
    Infinite {
        x: Mat,
        kernel: Vec<Vec<Expr>>,
    },
    None,
}

pub fn solve(a: &Mat, b: &Mat) -> Option<Solution> {
    let (_, n) = dims(a);
    let (_, k) = dims(b);
    let joined: Mat = a
        .iter()
        .zip(b)
        .map(|(p, q)| p.iter().chain(q).cloned().collect())
        .collect();
    let full = gauss::reduce(&joined, n)?;
    let (m, pivots) = (&full.rows, &full.pivots);
    let r = pivots.len();
    if m[r..]
        .iter()
        .any(|row| row[n..].iter().any(|x| !x.is_zero()))
    {
        return Some(Solution::None);
    }
    let mut x = vec![vec![Expr::int(0); k]; n];
    for (i, c) in pivots.iter().enumerate() {
        for j in 0..k {
            x[*c][j] = m[i][n + j].clone();
        }
    }
    if r == n {
        return Some(Solution::Unique(x));
    }
    let kernel = gauss::kernel(&full, n);
    Some(Solution::Infinite { x, kernel })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Eigen2 {
    pub values: [Expr; 2],
    /// Un autovector por cada dirección propia.
    pub vectors: Vec<Vec<Expr>>,
    pub diagonalizable: bool,
}

/// Autovalores y autovectores exactos de una matriz 2×2 racional.
pub fn eigen2(a: &Mat) -> Option<Eigen2> {
    if dims(a) != (2, 2) {
        return None;
    }
    let m = rationals(a)?;
    let (p, q, r, s) = (m[0][0], m[0][1], m[1][0], m[1][1]);
    let tr = p.add(s);
    let det = p.mul(s).add(q.mul(r).neg());
    let disc = tr.mul(tr).add(det.mul(Num::int(-4)));
    if !disc.is_exact() {
        return None;
    }
    let half = Num::ratio(1, 2);
    let size = if disc.is_neg() { disc.neg() } else { disc };
    let mut root = vec![Expr::func(Func::Sqrt, Expr::Num(size)), Expr::Num(half)];
    if disc.is_neg() {
        root.push(Expr::var("i"));
    }
    let root = Expr::Mul(root);
    let mid = Expr::Num(tr.mul(half));
    let tidy = |e: Expr| simplify(&e).expr;
    // Con autovalores reales, primero el menor; con complejos, primero +i.
    let low = tidy(mid.clone().sub(root.clone()));
    let high = tidy(Expr::Add(vec![mid, root]));
    let values = if disc.is_neg() {
        [high, low]
    } else {
        [low, high]
    };
    let vector = |l: &Expr| -> Vec<Expr> {
        let v = if !q.is_zero() {
            [Expr::Num(q), l.clone().sub(Expr::Num(p))]
        } else {
            [l.clone().sub(Expr::Num(s)), Expr::Num(r)]
        };
        v.into_iter().map(tidy).collect()
    };
    let (vectors, diagonalizable) = if q.is_zero() && r.is_zero() {
        let e = |x, y| vec![Expr::int(x), Expr::int(y)];
        // Los vectores siguen el orden de los autovalores.
        let first = p.cmp_value(s).is_le();
        (
            if first {
                vec![e(1, 0), e(0, 1)]
            } else {
                vec![e(0, 1), e(1, 0)]
            },
            true,
        )
    } else if disc.is_zero() {
        (vec![vector(&values[0])], false)
    } else {
        (vec![vector(&values[0]), vector(&values[1])], true)
    };
    Some(Eigen2 {
        values,
        vectors,
        diagonalizable,
    })
}

/// Autovalor con su multiplicidad y una base de su espacio propio.
pub type Eigenspace = (Expr, usize, Vec<Vec<Expr>>);

/// Autovalores y espacios propios de una matriz racional si todos los
/// autovalores son racionales.
pub fn eigen(a: &Mat) -> Option<Vec<Eigenspace>> {
    let m = rationals(a)?;
    let n = m.len();
    if dims(a) != (n, n) || n > 8 {
        return None;
    }
    // Polinomio característico por Faddeev-LeVerrier.
    let mut c = vec![Num::ONE];
    let mut b: Rows = vec![vec![Num::ZERO; n]; n];
    for k in 1..=n {
        // B ← A B + c I
        let top = *c.last()?;
        let mut next: Rows = (0..n)
            .map(|i| {
                (0..n)
                    .map(|j| (0..n).fold(Num::ZERO, |s, l| s.add(m[i][l].mul(b[l][j]))))
                    .collect()
            })
            .collect();
        for (i, r) in next.iter_mut().enumerate() {
            r[i] = r[i].add(top);
        }
        b = next;
        let trace = (0..n).fold(Num::ZERO, |s, i| {
            (0..n).fold(s, |s, l| s.add(m[i][l].mul(b[l][i])))
        });
        c.push(trace.mul(Num::ratio(-1, k as i128)));
    }
    if c.iter().any(|x| !x.is_exact()) {
        return None;
    }
    c.reverse();
    let r = mathaxis_core::rational::exact_roots(&c)?;
    if !r.complete || r.roots.iter().any(|(e, _)| e.as_num().is_none()) {
        return None;
    }
    let mut roots = r.roots;
    roots.sort_by(|p, q| match (p.0.as_num(), q.0.as_num()) {
        (Some(p), Some(q)) => p.cmp_value(q),
        _ => std::cmp::Ordering::Equal,
    });
    roots
        .into_iter()
        .map(|(l, k)| {
            let shifted: Mat = a
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    r.iter()
                        .enumerate()
                        .map(|(j, e)| {
                            canonical(&if i == j {
                                e.clone().sub(l.clone())
                            } else {
                                e.clone()
                            })
                        })
                        .collect()
                })
                .collect();
            let basis = gauss::kernel(&gauss::reduce(&shifted, n)?, n);
            Some((l, k as usize, basis))
        })
        .collect()
}
