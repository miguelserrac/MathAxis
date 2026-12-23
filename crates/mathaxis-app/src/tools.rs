//! Herramientas de la cinta que escriben filas nuevas a partir de la selección.

use mathaxis_core::{
    document::Document,
    expr::{Expr, OpKind},
    matrix::dims,
    model::{Curve, Dom, Kind, Model, SurfaceForm},
    num::fmt_sig,
    parser::{parse_row, RowAst},
    print::to_text,
    strings::S,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Partials,
    Gradient,
    Jacobian,
    Tangent,
    TangentPlane,
    Taylor,
    Integral,
    Double,
    Triple,
    Roots,
    Extrema,
    Intersect,
    Revolve,
    Contour,
    Det,
    Inv,
    Transpose,
    Rank,
    Trace,
    Solve,
    Eig,
    Lu,
    Qr,
    Svd,
    Transform,
}

/// Lo que se puede calcular con una fila.
#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    /// Función escalar de estas variables.
    Scalar(Vec<String>),
    /// Función con valores vectoriales.
    Field(Vec<String>),
    Matrix(usize, usize),
}

/// Fila que sirve de operando: su texto y lo que es.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub text: String,
    pub subject: Subject,
}

/// Interpreta la fila `i` como operando.
pub fn target(m: &Model, doc: &Document, i: usize) -> Option<Target> {
    let (r, row) = (m.rows.get(i)?, doc.expressions.get(i)?);
    if r.error.is_some() {
        return None;
    }
    let names = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    // Una función con nombre se usa por su nombre y sus argumentos.
    if let Ok(RowAst::FuncDef(name, args, body, _)) = parse_row(&row.input, &m.ctx) {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let subject = match (&r.kind, &body) {
            (Kind::Field(_), _) | (_, Expr::Tuple(_)) => Subject::Field(args),
            (_, Expr::Matrix(_)) => return None,
            _ => Subject::Scalar(args),
        };
        return Some(Target {
            text: name.to_string(),
            subject,
        });
    }
    let own = r.name.as_ref().map(|n| n.to_string());
    let scalar = |e: &Expr, v: &[&str]| {
        Some(Target {
            text: own.clone().unwrap_or_else(|| to_text(e, r.decimals)),
            subject: Subject::Scalar(names(v)),
        })
    };
    match &r.kind {
        Kind::Curve(Curve::Y(e)) => scalar(e, &["x"]),
        Kind::Curve(Curve::X(e)) => scalar(e, &["y"]),
        Kind::Curve(Curve::R(e)) => scalar(e, &["θ"]),
        Kind::Surface(s) if s.form == SurfaceForm::Z => scalar(&s.value, &["x", "y"]),
        Kind::Surface(s) if s.form == SurfaceForm::CylZ => scalar(&s.value, &["r", "θ"]),
        Kind::Surface(s) if s.form == SurfaceForm::SphRho => scalar(&s.value, &["θ", "φ"]),
        Kind::Implicit { dim, f, only } if only.is_empty() => scalar(
            f,
            if *dim == 2 {
                &["x", "y"]
            } else {
                &["x", "y", "z"]
            },
        ),
        Kind::Matrix(a) => {
            let (n, k) = dims(a);
            Some(Target {
                text: own.unwrap_or_else(|| to_text(&Expr::Matrix(a.clone()), r.decimals)),
                subject: Subject::Matrix(n, k),
            })
        }
        _ => None,
    }
}

/// Longitud de una curva o área de una superficie paramétrica, como orden.
pub fn measure(k: &Kind, decimals: bool) -> Option<(S, String)> {
    let t = |e: &Expr| to_text(e, decimals);
    // Suma de los productos de las derivadas respecto a dos variables.
    let dot = |pos: &[Expr], a: &str, b: &str| {
        pos.iter()
            .map(|e| match a == b {
                true => format!("diff({}, {a})^2", t(e)),
                false => format!("diff({0}, {a}) * diff({0}, {b})", t(e)),
            })
            .collect::<Vec<_>>()
            .join(" + ")
    };
    match k {
        Kind::Curve(Curve::Param { var, pos, lo, hi }) => Some((
            S::ArcLength,
            format!(
                "integral(sqrt({}), {var}, {}, {})",
                dot(pos, var, var),
                t(lo),
                t(hi)
            ),
        )),
        Kind::Surface(s) if s.form == SurfaceForm::Param => {
            let [Dom::Fixed(a, b), Dom::Fixed(c, d)] = &s.dom else {
                return None;
            };
            let [u, v] = &s.vars;
            Some((
                S::SurfaceArea,
                format!(
                    "integral2(sqrt(({}) * ({}) - ({})^2), {u}, {}, {}, {v}, {}, {})",
                    dot(&s.pos, u, u),
                    dot(&s.pos, v, v),
                    dot(&s.pos, u, v),
                    t(a),
                    t(b),
                    t(c),
                    t(d)
                ),
            ))
        }
        _ => None,
    }
}

/// Primer nombre libre para un parámetro nuevo.
fn fresh(m: &Model, used: &mut Vec<String>) -> String {
    let letters = "abcpqsmnkhw";
    let name = letters
        .chars()
        .map(String::from)
        .find(|n| !m.is_defined(n) && !m.missing().iter().any(|s| **s == **n) && !used.contains(n))
        .unwrap_or_else(|| "a_{0}".into());
    used.push(name.clone());
    name
}

/// Extremos redondeados de un intervalo visible.
fn nice(r: [f64; 2]) -> (String, String) {
    (fmt_sig(r[0], 2), fmt_sig(r[1], 2))
}

/// Filas que añade la herramienta, o el motivo por el que no se puede usar.
pub fn rows(t: Tool, m: &Model, doc: &Document, selected: Option<usize>) -> Result<Vec<String>, S> {
    use Tool::*;
    let need = match t {
        Partials | Gradient | Double | Extrema | Roots | Contour | Taylor | Integral => {
            S::WhyFunction
        }
        Jacobian => S::WhyField,
        Tangent | Intersect | Revolve => S::WhyOneVar,
        TangentPlane => S::WhyTwoVars,
        Triple => S::WhyFunction,
        _ => S::WhyMatrix,
    };
    let i = selected.ok_or(S::WhySelect)?;
    let g = target(m, doc, i).ok_or(need)?;
    let f = &g.text;
    let vars = |n: usize| match &g.subject {
        Subject::Scalar(v) if v.len() == n => Ok(v.clone()),
        _ => Err(need),
    };
    let b = crate::engine::around(&doc.view, 1.0);
    let half = 0.5 * doc.view.plane.width;
    let c = doc.view.plane.center[0];
    let seen = match doc.view.mode {
        mathaxis_core::document::ViewMode::D3 => b[0],
        _ => [c - half, c + half],
    };
    let (lo, hi) = nice(seen);
    let one = |s: String| Ok(vec![s]);
    let mut used = Vec::new();
    match t {
        Partials => match &g.subject {
            Subject::Scalar(v) => Ok(v.iter().map(|v| format!("diff({f}, {v})")).collect()),
            Subject::Field(v) if v.len() == 1 => one(format!("diff({f}, {})", v[0])),
            _ => Err(need),
        },
        Gradient => match &g.subject {
            Subject::Scalar(_) => one(format!("grad({f})")),
            _ => Err(need),
        },
        Jacobian => match &g.subject {
            Subject::Field(_) => one(format!("jacobian({f})")),
            _ => Err(need),
        },
        Tangent => {
            vars(1)?;
            one(format!("tangent({f}, {})", fresh(m, &mut used)))
        }
        TangentPlane => {
            vars(2)?;
            let (a, b) = (fresh(m, &mut used), fresh(m, &mut used));
            one(format!("tangentplane({f}, {a}, {b})"))
        }
        Taylor => {
            let v = vars(1)?;
            one(format!("taylor({f}, {}, 0, 4)", v[0]))
        }
        Integral => {
            let v = vars(1)?;
            one(format!("integral({f}, {}, 0, 1)", v[0]))
        }
        Double => {
            let v = vars(2)?;
            one(format!("integral2({f}, {}, 0, 1, {}, 0, 1)", v[0], v[1]))
        }
        Triple => {
            let v = vars(3).map_err(|_| S::WhyThreeVars)?;
            one(format!(
                "integral3({f}, {}, 0, 1, {}, 0, 1, {}, 0, 1)",
                v[0], v[1], v[2]
            ))
        }
        Roots | Extrema => {
            vars(1).map_err(|_| S::WhyOneVar)?;
            let o = if t == Roots { "roots" } else { "extrema" };
            one(format!("{o}({f}, {lo}, {hi})"))
        }
        Intersect => {
            vars(1)?;
            let other = (0..doc.expressions.len())
                .filter(|j| *j != i)
                .filter_map(|j| target(m, doc, j))
                .find(|t| matches!(&t.subject, Subject::Scalar(v) if v.len() == 1));
            let o = other.ok_or(S::WhySecond)?;
            one(format!("intersect({f}, {}, {lo}, {hi})", o.text))
        }
        Revolve => {
            vars(1)?;
            one(format!("revolve({f}, 0, 2, x)"))
        }
        Contour => {
            vars(2).map_err(|_| S::WhyTwoVars)?;
            one(format!("contour({f}, 10)"))
        }
        _ => {
            let Subject::Matrix(n, k) = g.subject else {
                return Err(need);
            };
            let op = match t {
                Det => OpKind::Det,
                Inv => OpKind::Inv,
                Transpose => OpKind::Transpose,
                Rank => OpKind::Rank,
                Trace => OpKind::Trace,
                Eig => OpKind::Eig,
                Lu => OpKind::Lu,
                Qr => OpKind::Qr,
                Svd => OpKind::Svd,
                Transform => OpKind::Transform,
                _ => {
                    // Un vector de la misma altura, o uno nuevo de unos.
                    let known = (0..doc.expressions.len())
                        .filter(|j| *j != i)
                        .filter_map(|j| target(m, doc, j))
                        .find(|t| t.subject == Subject::Matrix(n, 1));
                    if let Some(b) = known {
                        return one(format!("solve({f}, {})", b.text));
                    }
                    let b = if m.is_defined("b") {
                        fresh(m, &mut used)
                    } else {
                        "b".into()
                    };
                    let ones = vec!["1"; n].join(", ");
                    let v = if n == 1 {
                        "[[1]]".to_owned()
                    } else {
                        format!("[{ones}]")
                    };
                    return Ok(vec![format!("{b} = {v}"), format!("solve({f}, {b})")]);
                }
            };
            if matches!(t, Det | Inv | Trace | Eig) && n != k {
                return Err(S::WhySquare);
            }
            if t == Transform && !(n == k && (n == 2 || n == 3)) {
                return Err(S::WhyTransform);
            }
            one(format!("{}({f})", op.name()))
        }
    }
}
