//! Desarrollo paso a paso. Los pasos los escriben las propias reglas que
//! obtienen el resultado.

use crate::{
    calculus::derive,
    expr::{Const, Expr},
    simplify::{canonical, display_order, tidy_expr},
    strings::{Msg, S},
};

/// Un paso de la resolución. `depth` indica de qué paso depende.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub depth: usize,
    pub rule: Msg,
    pub from: Option<Expr>,
    pub to: Expr,
    /// Lo que se ha sustituido, si la regla cambia de variable: `u = g(x)`.
    pub with: Option<(Expr, Expr)>,
}

/// Derivada de `f` respecto a `x`, regla a regla.
pub fn derivative(f: &Expr, x: &str) -> Result<Vec<Step>, Msg> {
    let mut out = Vec::new();
    walk(&canonical(f), x, 0, &mut out)?;
    Ok(out)
}

fn walk(f: &Expr, x: &str, depth: usize, out: &mut Vec<Step>) -> Result<(), Msg> {
    if out.len() > 120 {
        return Ok(());
    }
    // Una constante o la propia variable no necesitan un paso, salvo solas.
    if depth > 0 && (!f.has_var(x) || matches!(f, Expr::Var(_))) {
        return Ok(());
    }
    let inner = |e: &Expr| matches!(e, Expr::Var(_));
    let (rule, parts): (S, Vec<Expr>) = match f {
        f if !f.has_var(x) => (S::RuleConstant, vec![]),
        Expr::Var(_) => (S::RuleIdentity, vec![]),
        Expr::Add(v) => (S::RuleSum, v.clone()),
        Expr::Mul(v) => {
            let own: Vec<Expr> = v.iter().filter(|e| e.has_var(x)).cloned().collect();
            let below =
                |e: &Expr| matches!(e, Expr::Pow(_, n) if n.as_num().is_some_and(|n| n.is_neg()));
            if own.len() == 1 {
                (S::RuleFactor, own)
            } else if own.iter().any(below) && !own.iter().all(below) {
                let part = |want: bool| {
                    canonical(&Expr::Mul(
                        own.iter()
                            .filter(|e| below(e) == want)
                            .map(|e| if want { e.clone().recip() } else { e.clone() })
                            .collect(),
                    ))
                };
                (S::RuleQuotient, vec![part(false), part(true)])
            } else {
                (S::RuleProduct, own)
            }
        }
        Expr::Pow(b, n) if !n.has_var(x) => {
            if inner(b) {
                (S::RulePower, vec![])
            } else {
                (S::RulePowerChain, vec![(**b).clone()])
            }
        }
        Expr::Pow(b, n) if !b.has_var(x) => {
            if inner(n) {
                (S::RuleExp, vec![])
            } else {
                (S::RuleExpChain, vec![(**n).clone()])
            }
        }
        Expr::Pow(b, n) => {
            // b^n = e^(n ln b)
            let l = Expr::Mul(vec![
                (**n).clone(),
                Expr::func(crate::expr::Func::Ln, (**b).clone()),
            ]);
            (S::RuleLogarithmic, vec![canonical(&l)])
        }
        Expr::Fn(_, a) if a.iter().all(inner) => (S::RuleTable, vec![]),
        Expr::Fn(_, a) => (S::RuleChain, a.clone()),
        Expr::Piecewise(br, o) => {
            let mut v: Vec<Expr> = br.iter().map(|b| b.value.clone()).collect();
            v.extend(o.iter().map(|o| (**o).clone()));
            (S::RulePieces, v)
        }
        _ => (S::RuleTable, vec![]),
    };
    let d = display_order(&tidy_expr(&derive(f, x)?));
    let with = (rule == S::RuleLogarithmic)
        .then(|| (f.clone(), Expr::Const(Const::E).pow(parts[0].clone())));
    out.push(Step {
        depth,
        rule: rule.into(),
        from: Some(f.clone()),
        to: d,
        with,
    });
    for p in parts {
        walk(&p, x, depth + 1, out)?;
    }
    Ok(())
}
