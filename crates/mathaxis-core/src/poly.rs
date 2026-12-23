//! Polinomios en varias variables con coeficientes racionales exactos.

use crate::{
    expr::{Expr, Sym},
    num::Num,
    simplify::{add, mul, pow},
};
use std::collections::BTreeMap;

/// Términos que admite un polinomio: más allá, los cálculos exactos no compensan.
const MAX_TERMS: usize = 400;

/// `terms[exponentes] = coeficiente`, sin ceros. El orden es lexicográfico.
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    pub vars: Vec<Sym>,
    pub terms: BTreeMap<Vec<u32>, Num>,
}

impl Poly {
    pub fn constant(vars: &[Sym], c: Num) -> Poly {
        let mut terms = BTreeMap::new();
        if !c.is_zero() {
            terms.insert(vec![0; vars.len()], c);
        }
        Poly {
            vars: vars.to_vec(),
            terms,
        }
    }

    /// Polinomio de `e` en todas sus variables; `None` si no lo es o si hay
    /// coeficientes decimales.
    pub fn from_expr(e: &Expr) -> Option<Poly> {
        let vars: Vec<Sym> = e.vars().into_iter().collect();
        Poly::build(e, &vars)
    }

    fn build(e: &Expr, vars: &[Sym]) -> Option<Poly> {
        match e {
            Expr::Num(n) if n.is_exact() => Some(Poly::constant(vars, *n)),
            Expr::Var(v) => {
                let mut x = vec![0; vars.len()];
                x[vars.iter().position(|w| w == v)?] = 1;
                Some(Poly {
                    vars: vars.to_vec(),
                    terms: BTreeMap::from([(x, Num::ONE)]),
                })
            }
            Expr::Add(v) => {
                let mut acc = Poly::constant(vars, Num::ZERO);
                for t in v {
                    acc = acc.plus(&Poly::build(t, vars)?, Num::ONE)?;
                }
                Some(acc)
            }
            Expr::Mul(v) => {
                let mut acc = Poly::constant(vars, Num::ONE);
                for t in v {
                    acc = acc.times(&Poly::build(t, vars)?)?;
                }
                Some(acc)
            }
            Expr::Pow(b, x) => {
                let n = x.as_int().filter(|n| (0..=24).contains(n))?;
                let b = Poly::build(b, vars)?;
                let mut acc = Poly::constant(vars, Num::ONE);
                for _ in 0..n {
                    acc = acc.times(&b)?;
                }
                Some(acc)
            }
            _ => None,
        }
    }

    pub fn is_zero(&self) -> bool {
        self.terms.is_empty()
    }

    fn checked(self) -> Option<Poly> {
        let ok = self.terms.len() <= MAX_TERMS && self.terms.values().all(|c| c.is_exact());
        ok.then_some(self)
    }

    /// `self + k·o`.
    pub fn plus(&self, o: &Poly, k: Num) -> Option<Poly> {
        let mut out = self.clone();
        for (x, c) in &o.terms {
            let e = out.terms.entry(x.clone()).or_insert(Num::ZERO);
            *e = e.add(c.mul(k));
            if e.is_zero() {
                out.terms.remove(x);
            }
        }
        out.checked()
    }

    pub fn times(&self, o: &Poly) -> Option<Poly> {
        let mut out = Poly::constant(&self.vars, Num::ZERO);
        for (x, a) in &self.terms {
            for (y, b) in &o.terms {
                let z: Vec<u32> = x.iter().zip(y).map(|(p, q)| p + q).collect();
                let e = out.terms.entry(z).or_insert(Num::ZERO);
                *e = e.add(a.mul(*b));
            }
            if out.terms.len() > 4 * MAX_TERMS {
                return None;
            }
        }
        out.terms.retain(|_, c| !c.is_zero());
        out.checked()
    }

    fn lead(&self) -> Option<(&Vec<u32>, Num)> {
        self.terms.last_key_value().map(|(x, c)| (x, *c))
    }

    /// Raíz cuadrada exacta, salvo un factor constante: `q` con `self = k·q²`.
    pub fn square_root(&self) -> Option<Poly> {
        let (x, c) = self.lead()?;
        if x.iter().any(|e| e % 2 == 1) {
            return None;
        }
        // Mónico: así no hacen falta raíces de coeficientes.
        let me = Poly::constant(&self.vars, Num::ZERO).plus(self, c.recip())?;
        let top: Vec<u32> = x.iter().map(|e| e / 2).collect();
        let mut q = Poly {
            vars: self.vars.clone(),
            terms: BTreeMap::from([(top.clone(), Num::ONE)]),
        };
        for _ in 0..MAX_TERMS {
            let rest = me.plus(&q.times(&q)?, Num::int(-1))?;
            let Some((y, k)) = rest.lead() else {
                return Some(q);
            };
            // Término siguiente: LT(resto) / (2·LT(q)).
            let e: Option<Vec<u32>> = y.iter().zip(&top).map(|(a, b)| a.checked_sub(*b)).collect();
            let e = e?;
            if q.terms.contains_key(&e) || q.lead().is_some_and(|l| *l.0 <= e) {
                return None;
            }
            q.terms.insert(e, k.mul(Num::ratio(1, 2)));
        }
        None
    }

    pub fn to_expr(&self) -> Expr {
        add(self
            .terms
            .iter()
            .rev()
            .map(|(x, c)| {
                let mut f = vec![Expr::Num(*c)];
                for (v, n) in self.vars.iter().zip(x) {
                    f.push(pow(Expr::Var(v.clone()), Expr::int(i64::from(*n))));
                }
                mul(f)
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::print::to_text;

    #[test]
    fn exact_square_roots() {
        let v = |s: &str| Expr::var(s);
        // (x − y + 2)², desarrollado.
        let g = v("x").sub(v("y")).sub(Expr::int(-2));
        let p = Poly::from_expr(&g).unwrap();
        let mut sq = p.times(&p).unwrap();
        assert_eq!(sq.terms.len(), 6);
        let r = sq.square_root().unwrap();
        assert_eq!(r, p, "{}", to_text(&r.to_expr(), false));
        // Sumarle uno deja de ser un cuadrado.
        sq = sq
            .plus(&Poly::constant(&sq.vars, Num::ONE), Num::ONE)
            .unwrap();
        assert!(sq.square_root().is_none());
    }
}
