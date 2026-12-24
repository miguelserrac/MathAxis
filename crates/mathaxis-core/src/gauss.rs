//! Eliminación de Gauss-Jordan exacta. Los cálculos intermedios usan fracciones
//! de 128 bits para que una matriz mediana no pierda la exactitud.

use crate::{
    expr::Expr,
    matrix::{dims, Mat},
    num::Num,
    simplify::canonical,
    steps::Step,
    strings::{Msg, S},
};

/// Fracción irreducible con denominador positivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frac(i128, i128);

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Frac {
    pub const ZERO: Frac = Frac(0, 1);
    pub const ONE: Frac = Frac(1, 1);

    fn new(n: i128, d: i128) -> Option<Frac> {
        if d == 0 {
            return None;
        }
        let g = i128::try_from(gcd(n.unsigned_abs(), d.unsigned_abs())).ok()?;
        let (n, d) = (n / g, d / g);
        if d < 0 {
            Some(Frac(n.checked_neg()?, d.checked_neg()?))
        } else {
            Some(Frac(n, d))
        }
    }
    pub fn from_num(n: Num) -> Option<Frac> {
        match n {
            Num::Rat(p, q) => Some(Frac(p.into(), q.into())),
            Num::Real(_) => None,
        }
    }
    pub fn to_num(self) -> Option<Num> {
        let r = |x: i128| i64::try_from(x).ok();
        Some(Num::Rat(r(self.0)?, r(self.1)?))
    }
    pub fn is_zero(self) -> bool {
        self.0 == 0
    }
    fn mul(self, o: Frac) -> Option<Frac> {
        // Simplificar antes evita desbordamientos innecesarios.
        let a = Frac::new(self.0, o.1)?;
        let b = Frac::new(o.0, self.1)?;
        Some(Frac(a.0.checked_mul(b.0)?, a.1.checked_mul(b.1)?))
    }
    fn add(self, o: Frac) -> Option<Frac> {
        let g = i128::try_from(gcd(self.1.unsigned_abs(), o.1.unsigned_abs())).ok()?;
        let n = self
            .0
            .checked_mul(o.1 / g)?
            .checked_add(o.0.checked_mul(self.1 / g)?)?;
        Frac::new(n, (self.1 / g).checked_mul(o.1)?)
    }
    fn neg(self) -> Frac {
        Frac(-self.0, self.1)
    }
    fn recip(self) -> Option<Frac> {
        Frac::new(self.1, self.0)
    }
}

type Rows = Vec<Vec<Frac>>;

fn rows(a: &Mat) -> Option<Rows> {
    a.iter()
        .map(|r| {
            r.iter()
                .map(|e| Frac::from_num(canonical(e).as_num()?))
                .collect()
        })
        .collect()
}

fn mat(m: &Rows) -> Option<Mat> {
    m.iter()
        .map(|r| r.iter().map(|x| Some(Expr::Num(x.to_num()?))).collect())
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reduced {
    /// Forma escalonada reducida.
    pub rows: Mat,
    /// Columna del pivote de cada fila no nula.
    pub pivots: Vec<usize>,
    /// Producto de los pivotes con el signo de los intercambios: el
    /// determinante si la matriz es cuadrada y hay un pivote por fila.
    pub scale: Expr,
    pub steps: Vec<Step>,
}

/// Forma escalonada reducida de una matriz racional usando pivotes de las
/// primeras `cols` columnas; `None` si no es racional o desborda.
pub fn reduce(a: &Mat, cols: usize) -> Option<Reduced> {
    let mut m = rows(a)?;
    let (n, width) = dims(a);
    let mut steps = Vec::new();
    let mut pivots = Vec::new();
    let mut scale = Frac::ONE;
    let record = |m: &Rows, rule: Msg, steps: &mut Vec<Step>| -> Option<()> {
        if n * width <= 64 && steps.len() < 200 {
            steps.push(Step {
                depth: 0,
                rule,
                from: None,
                to: Expr::Matrix(mat(m)?),
                with: None,
            });
        }
        Some(())
    };
    let row = |i: usize| (i + 1).to_string();
    // Factor que precede a una fila, con el signo menos tipográfico.
    let text = |f: Frac| {
        let one = f.0.abs() == 1 && f.1 == 1;
        let size = Expr::Num(Frac(f.0.abs(), f.1).to_num()?).to_string();
        Some(match (f.0 < 0, one) {
            (true, true) => "−".to_owned(),
            (true, false) => format!("−{size} "),
            (false, true) => String::new(),
            (false, false) => format!("{size} "),
        })
    };
    let mut r = 0;
    for c in 0..cols.min(width) {
        if r == n {
            break;
        }
        // Un pivote ±1 da cuentas más cortas.
        let find = |f: &dyn Fn(Frac) -> bool| (r..n).find(|i| f(m[*i][c]));
        let Some(p) =
            find(&|x| x.0.abs() == 1 && x.1 == 1).or_else(|| find(&|x: Frac| !x.is_zero()))
        else {
            continue;
        };
        if p != r {
            m.swap(r, p);
            scale = scale.neg();
            record(&m, Msg::with(S::RowSwap, [row(r), row(p)]), &mut steps)?;
        }
        let k = m[r][c];
        scale = scale.mul(k)?;
        if k != Frac::ONE {
            let i = k.recip()?;
            for x in &mut m[r] {
                *x = x.mul(i)?;
            }
            record(&m, Msg::with(S::RowScale, [row(r), text(i)?]), &mut steps)?;
        }
        for i in 0..n {
            let k = m[i][c].neg();
            if i == r || k.is_zero() {
                continue;
            }
            for j in 0..width {
                m[i][j] = m[i][j].add(k.mul(m[r][j])?)?;
            }
            let (sign, size) = if k.0 < 0 { ("−", k.neg()) } else { ("+", k) };
            record(
                &m,
                Msg::with(S::RowAdd, [row(i), sign.to_owned(), text(size)?, row(r)]),
                &mut steps,
            )?;
        }
        pivots.push(c);
        r += 1;
    }
    if pivots.len() < n {
        scale = Frac::ZERO;
    }
    Some(Reduced {
        rows: mat(&m)?,
        pivots,
        scale: Expr::Num(scale.to_num()?),
        steps,
    })
}

/// Determinante de una matriz racional; `None` si desborda.
pub fn det(a: &Mat) -> Option<Expr> {
    let mut m = rows(a)?;
    let n = m.len();
    let mut d = Frac::ONE;
    for k in 0..n {
        let Some(p) = (k..n).find(|i| !m[*i][k].is_zero()) else {
            return Some(Expr::int(0));
        };
        if p != k {
            m.swap(p, k);
            d = d.neg();
        }
        d = d.mul(m[k][k])?;
        let inv = m[k][k].recip()?;
        for i in k + 1..n {
            let f = m[i][k].mul(inv)?.neg();
            if f.is_zero() {
                continue;
            }
            for j in k..n {
                m[i][j] = m[i][j].add(f.mul(m[k][j])?)?;
            }
        }
    }
    Some(Expr::Num(d.to_num()?))
}

/// La matriz ampliada con la identidad, para invertir.
pub fn with_identity(a: &Mat) -> Mat {
    a.iter()
        .zip(crate::matrix::identity(a.len()))
        .map(|(r, i)| r.iter().cloned().chain(i).collect())
        .collect()
}

/// Base del núcleo a partir de la forma reducida de las `n` primeras columnas.
pub fn kernel(r: &Reduced, n: usize) -> Vec<Vec<Expr>> {
    (0..n)
        .filter(|c| !r.pivots.contains(c))
        .map(|free| {
            let mut v = vec![Expr::int(0); n];
            v[free] = Expr::int(1);
            for (i, c) in r.pivots.iter().enumerate() {
                v[*c] = canonical(&r.rows[i][free].clone().neg());
            }
            v
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(rows: &[&[i64]]) -> Mat {
        rows.iter()
            .map(|r| r.iter().map(|x| Expr::int(*x)).collect())
            .collect()
    }

    #[test]
    fn reduces_with_exact_fractions() {
        let a = m(&[&[1, 2, 3], &[4, 5, 6], &[7, 8, 9]]);
        let r = reduce(&a, 3).unwrap();
        assert_eq!(r.rows, m(&[&[1, 0, -1], &[0, 1, 2], &[0, 0, 0]]));
        assert_eq!(r.pivots, [0, 1]);
        assert_eq!(kernel(&r, 3), m(&[&[1, -2, 1]]));
        assert!(r.steps.len() >= 4);
        // Hilbert 6×6: el determinante exacto es 1/186313420339200000.
        let h: Mat = (0..6)
            .map(|i| (0..6).map(|j| Expr::rat(1, i + j + 1)).collect())
            .collect();
        assert_eq!(det(&h), Some(Expr::rat(1, 186_313_420_339_200_000)));
        let i = reduce(&with_identity(&h), 6).unwrap();
        assert_eq!(i.rows[5][11], Expr::int(698_544));
    }
}
