//! Conjunto de ceros: la misma figura escrita con una función que cambia de signo.

use crate::{
    expr::{Const, Expr, Func},
    num::Num,
    poly::Poly,
    simplify::{add, canonical, func, mul},
};

/// Función con los mismos ceros que `f` y que sí cambia de signo en ellos: sin
/// potencias pares, valores absolutos, cuadrados desarrollados ni `sin u = ±1`.
/// `(x²+y²−1)² = 0` se dibuja como `x²+y²−1 = 0`.
pub fn zero_form(f: &Expr) -> Expr {
    let e = canonical(f);
    let r = radical(&e);
    if r != e {
        return r;
    }
    // Lo que no necesita cambios conserva la escritura original.
    match square(&e).or_else(|| crest(&e)) {
        Some(q) => zero_form(&q),
        None => f.clone(),
    }
}

fn radical(e: &Expr) -> Expr {
    match e {
        // Los exponentes negativos no aportan ceros, pero sí huecos en el dominio.
        Expr::Pow(b, x) if x.as_num().is_some_and(|n| !n.is_neg() && !n.is_zero()) => radical(b),
        Expr::Fn(Func::Abs | Func::Sqrt | Func::Cbrt, a) => radical(&a[0]),
        Expr::Mul(v) => {
            let f: Vec<Expr> = v
                .iter()
                .filter(|t| t.as_num().is_none_or(Num::is_zero))
                // Una raíz par limita dónde existe el producto entero.
                .map(|t| {
                    if half_domain(t) {
                        t.clone()
                    } else {
                        radical(t)
                    }
                })
                .collect();
            match f.len() {
                0 => e.clone(),
                _ => mul(f),
            }
        }
        // −a² es una suma con un solo término tras simplificar; lo demás, tal cual.
        _ => e.clone(),
    }
}

/// Solo existe donde su argumento no es negativo.
fn half_domain(e: &Expr) -> bool {
    match e {
        Expr::Fn(Func::Sqrt, _) => true,
        Expr::Pow(_, x) => matches!(x.as_num(), Some(Num::Rat(_, q)) if q % 2 == 0),
        _ => false,
    }
}

/// Cuadrado perfecto ya desarrollado. Lo que no es polinómico, como `sin(x)`,
/// cuenta como una variable más.
fn square(e: &Expr) -> Option<Expr> {
    if e.size() > 400 || !matches!(e, Expr::Add(_)) {
        return None;
    }
    let mut atoms = Vec::new();
    let q = Poly::from_expr(&hide(e, &mut atoms))?.square_root()?;
    Some(q.to_expr().subst(&|v| {
        let i: usize = v.strip_prefix('#')?.parse().ok()?;
        atoms.get(i).cloned()
    }))
}

fn hide(e: &Expr, atoms: &mut Vec<Expr>) -> Expr {
    let whole = |x: &Expr| x.as_int().is_some_and(|n| n >= 0);
    match e {
        Expr::Num(_) | Expr::Var(_) => e.clone(),
        Expr::Add(_) | Expr::Mul(_) => e.map(&mut |t| hide(t, atoms)),
        Expr::Pow(b, x) if whole(x) => hide(b, atoms).pow((**x).clone()),
        _ => {
            let i = atoms.iter().position(|a| a == e).unwrap_or_else(|| {
                atoms.push(e.clone());
                atoms.len() - 1
            });
            Expr::var(&format!("#{i}"))
        }
    }
}

/// `sin u ± 1` y `cos u ± 1` rozan el cero: `1 − cos u = 2 sin²(u/2)`.
fn crest(e: &Expr) -> Option<Expr> {
    let Expr::Add(v) = e else { return None };
    let [a, b] = &v[..] else { return None };
    let (wave, c) = match (a.as_num(), b.as_num()) {
        (None, Some(c)) => (a, c),
        (Some(c), None) => (b, c),
        _ => return None,
    };
    let (k, wave) = match wave {
        Expr::Mul(f) => match &f[..] {
            [Expr::Num(k), w] => (*k, w),
            _ => return None,
        },
        w => (Num::ONE, w),
    };
    let Expr::Fn(f, u) = wave else { return None };
    let sign = c.mul(k.recip());
    let up = if sign == Num::int(-1) {
        true
    } else if sign.is_one() {
        false
    } else {
        return None;
    };
    let half = mul(vec![Expr::rat(1, 2), u[0].clone()]);
    let quarter = |s| mul(vec![Expr::rat(s, 4), Expr::Const(Const::Pi)]);
    Some(match (f, up) {
        (Func::Cos, true) => func(Func::Sin, half),
        (Func::Cos, false) => func(Func::Cos, half),
        (Func::Sin, up) => func(Func::Sin, add(vec![half, quarter(if up { -1 } else { 1 })])),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::print::to_text;

    fn form(s: &str) -> String {
        let m = crate::Model::build(&crate::Document::default());
        to_text(&zero_form(&m.resolve_text(s).unwrap()), false).replace(' ', "")
    }

    #[test]
    fn even_powers_lose_their_exponent() {
        for (a, b) in [
            ("(x^2+y^2+z^2-1)^2", "x^2+y^2+z^2-1"),
            ("abs(x-y)", "x-y"),
            ("3(x-1)^4", "x-1"),
            ("sqrt(x^2+y^2-1)", "x^2+y^2-1"),
            // Desarrollado: x² − 2xy + y².
            ("x^2-2x y+y^2", "x-y"),
            ("z^2-2z sin(x)+sin(x)^2", "sin(x)-z"),
            ("cos(x)-1", "sin(x/2)"),
            ("3-3sin(y)", "sin(-π/4+y/2)"),
            ("x sqrt(y)", "xsqrt(y)"),
        ] {
            assert_eq!(form(a), b, "{a}");
        }
        // Lo que ya cambia de signo no se toca.
        assert_eq!(form("x^2+y^2-1"), "x^2+y^2-1");
        assert_eq!(form("(x-1)^2+y^2"), "(x-1)^2+y^2");
    }
}
