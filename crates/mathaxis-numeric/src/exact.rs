//! Álgebra lineal exacta con coeficientes racionales.

use mathaxis_core::{
    expr::{Expr, Func},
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

/// Forma escalonada reducida y columnas con pivote; `None` si desborda.
fn reduce(mut m: Rows, cols: usize) -> Option<(Rows, Vec<usize>)> {
    let mut pivots = Vec::new();
    let mut r = 0;
    for c in 0..cols {
        let Some(p) = (r..m.len()).find(|i| !m[*i][c].is_zero()) else {
            continue;
        };
        m.swap(r, p);
        let k = m[r][c].recip();
        for x in &mut m[r] {
            *x = x.mul(k);
        }
        for i in 0..m.len() {
            if i == r || m[i][c].is_zero() {
                continue;
            }
            let k = m[i][c].neg();
            for j in 0..m[i].len() {
                m[i][j] = m[i][j].add(k.mul(m[r][j]));
            }
        }
        if m.iter().flatten().any(|x| !x.is_exact()) {
            return None;
        }
        pivots.push(c);
        r += 1;
        if r == m.len() {
            break;
        }
    }
    Some((m, pivots))
}

pub fn rank(a: &Mat) -> Option<usize> {
    let (_, c) = dims(a);
    reduce(rationals(a)?, c).map(|r| r.1.len())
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
    let (ra, rb) = (rationals(a)?, rationals(b)?);
    let joined: Rows = ra
        .into_iter()
        .zip(rb)
        .map(|(mut p, q)| {
            p.extend(q);
            p
        })
        .collect();
    let (m, pivots) = reduce(joined, n)?;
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
            x[*c][j] = Expr::Num(m[i][n + j]);
        }
    }
    if r == n {
        return Some(Solution::Unique(x));
    }
    let kernel = (0..n)
        .filter(|c| !pivots.contains(c))
        .map(|free| {
            let mut v = vec![Expr::int(0); n];
            v[free] = Expr::int(1);
            for (i, c) in pivots.iter().enumerate() {
                v[*c] = Expr::Num(m[i][free].neg());
            }
            v
        })
        .collect();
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
