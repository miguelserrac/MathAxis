//! Expresión que da el color de cada punto de una superficie.

use super::{sym, Kind, Model, Surface};
use crate::{
    calculus::diff,
    expr::{Expr, Func, Sym},
    strings::{Msg, S},
};

pub const HEIGHT: &str = "height";
/// Curvatura de Gauss.
pub const CURVATURE: &str = "curvature";
pub const MEAN_CURVATURE: &str = "mean_curvature";

const XYZ: [&str; 3] = ["x", "y", "z"];

fn sqrt(e: Expr) -> Expr {
    Expr::func(Func::Sqrt, e)
}
fn mul(a: &Expr, b: &Expr) -> Expr {
    Expr::Mul(vec![a.clone(), b.clone()])
}
fn dot(a: &[Expr], b: &[Expr]) -> Expr {
    Expr::Add(a.iter().zip(b).map(|(a, b)| mul(a, b)).collect())
}
fn det(a: &[Expr], b: &[Expr], c: &[Expr]) -> Expr {
    let term = |i: usize| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        mul(&a[i], &mul(&b[j], &c[k]).sub(mul(&b[k], &c[j])))
    };
    Expr::Add((0..3).map(term).collect())
}

fn on_surface(s: &Surface, mean: bool) -> Result<Expr, Msg> {
    let d = |f: &[Expr], v: &str| {
        f.iter()
            .map(|e| diff(e, v, 1))
            .collect::<Result<Vec<_>, _>>()
    };
    let (u, v) = (&*s.vars[0], &*s.vars[1]);
    let (du, dv) = (d(&s.pos, u)?, d(&s.pos, v)?);
    let (duu, duv, dvv) = (d(&du, u)?, d(&du, v)?, d(&dv, v)?);
    let (e, f, g) = (dot(&du, &du), dot(&du, &dv), dot(&dv, &dv));
    // Segunda forma fundamental, sin dividir aún por el módulo de la normal.
    let [l, m, n] = [&duu, &duv, &dvv].map(|w| det(w, &du, &dv));
    let area = mul(&e, &g).sub(mul(&f, &f));
    Ok(if mean {
        let top = Expr::Add(vec![
            mul(&e, &n),
            Expr::Mul(vec![Expr::int(-2), f, m]),
            mul(&g, &l),
        ]);
        let w = Expr::Mul(vec![Expr::int(2), area.clone(), sqrt(area)]);
        mul(&top, &w.recip())
    } else {
        let top = mul(&l, &n).sub(mul(&m, &m));
        mul(&top, &area.pow(Expr::int(2)).recip())
    })
}

fn on_level(f: &Expr, mean: bool) -> Result<Expr, Msg> {
    let g: Vec<Expr> = XYZ
        .iter()
        .map(|v| diff(f, v, 1))
        .collect::<Result<_, _>>()?;
    let mut h = Vec::new();
    for a in &g {
        for v in XYZ {
            h.push(diff(a, v, 1)?);
        }
    }
    let at = |i: usize, j: usize| &h[3 * i + j];
    let square = dot(&g, &g);
    Ok(if mean {
        // Mitad de la divergencia de la normal unitaria.
        let trace = Expr::Add((0..3).map(|i| at(i, i).clone()).collect());
        let mut bent = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                bent.push(Expr::Mul(vec![
                    g[i].clone(),
                    at(i, j).clone(),
                    g[j].clone(),
                ]));
            }
        }
        let top = mul(&square, &trace).sub(Expr::Add(bent));
        let w = Expr::Mul(vec![Expr::int(2), square.clone(), sqrt(square)]);
        mul(&top, &w.recip())
    } else {
        // Gradiente por la matriz adjunta de la hessiana.
        let mut sum = Vec::new();
        for i in 0..3 {
            for j in 0..3 {
                let (a, b) = ((i + 1) % 3, (i + 2) % 3);
                let (c, d) = ((j + 1) % 3, (j + 2) % 3);
                let minor = mul(at(a, c), at(b, d)).sub(mul(at(a, d), at(b, c)));
                sum.push(Expr::Mul(vec![g[i].clone(), minor, g[j].clone()]));
            }
        }
        let w = square.pow(Expr::int(2));
        mul(&Expr::Add(sum), &w.recip())
    })
}

impl Model {
    /// Color de una superficie escrito por el usuario, en las variables con las
    /// que se dibuja: las suyas si es paramétrica o `x`, `y`, `z`.
    pub fn tint(&self, kind: &Kind, text: &str) -> Result<Expr, Msg> {
        let mean = text.trim() == MEAN_CURVATURE;
        if mean || text.trim() == CURVATURE {
            return match kind {
                Kind::Surface(s) => on_surface(s, mean),
                Kind::Implicit { dim: 3, f, .. } => on_level(f, mean),
                _ => Err(S::TintMesh.into()),
            };
        }
        let text = if text.trim() == HEIGHT { "z" } else { text };
        let mut names: Vec<Sym> = XYZ.iter().map(|v| sym(v)).collect();
        if let Kind::Surface(s) = kind {
            names.extend(s.vars.iter().filter(|v| !XYZ.contains(&&***v)).cloned());
        }
        if text.contains('=') {
            return Err(S::TintScalar.into());
        }
        let e = self.resolve_with(text, &names).map_err(|e| e.msg)?;
        let stray = e
            .vars()
            .into_iter()
            .find(|v| !names.contains(v) && !self.env.params.contains(&**v) && &**v != "t");
        if let Some(v) = stray {
            return Err(Msg::with(S::TintUnknown, [v.to_string()]));
        }
        Ok(match kind {
            Kind::Surface(s) => e.subst(&|n| {
                let k = XYZ.iter().position(|v| *v == n)?;
                Some(s.pos[k].clone())
            }),
            _ => e,
        })
    }
}
