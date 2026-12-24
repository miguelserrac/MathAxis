//! Herramientas de la cinta que escriben filas nuevas a partir de la selección.

use mathaxis_core::{
    data::FitShape,
    document::Document,
    expr::{Expr, OpKind},
    matrix::dims,
    model::{Curve, Dom, Kind, Model, SurfaceForm},
    num::fmt_sig,
    parser::{parse_row, RowAst},
    print::to_text,
    strings::S,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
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
    // Cálculo.
    Hessian,
    Divergence,
    Curl,
    Laplacian,
    ImplicitDiff,
    Limit,
    Sum,
    Product,
    Fourier,
    Primitive,
    Riemann,
    Length,
    SurfaceArea,
    LineIntegral,
    SurfaceIntegral,
    Flux,
    Curvature,
    Torsion,
    Frenet,
    Equations,
    PolyRoots,
    Newton,
    Critical,
    Lagrange,
    Descent,
    Expand,
    Factor,
    Apart,
    // Álgebra.
    Rref,
    Null,
    Col,
    GramSchmidt,
    ChangeBasis,
    Diagonalize,
    Expm,
    Pca,
    // Datos.
    Fit(FitShape),
    Histogram,
    Spline,
    Interpolate,
    Mean,
    Median,
    Stdev,
    Normal,
    Binomial,
    Poisson,
    Student,
    ChiSquare,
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

/// Nombre libre para un número de términos.
fn count(m: &Model, used: &mut Vec<String>) -> String {
    match ["n", "m", "k"].into_iter().find(|n| !m.is_defined(n)) {
        Some(n) => n.to_owned(),
        None => fresh(m, used),
    }
}

/// Extremos redondeados de un intervalo visible.
fn nice(r: [f64; 2]) -> (String, String) {
    (fmt_sig(r[0], 2), fmt_sig(r[1], 2))
}

/// Ejemplo de las herramientas que no parten necesariamente de una fila.
fn starter(t: Tool) -> Option<&'static str> {
    Some(match t {
        Tool::Sum => "sum(1/n^2, n, 1, inf)",
        Tool::Product => "product(1 + 1/n^2, n, 1, inf)",
        Tool::Equations => "solve(cos(x) = x/3, x)",
        Tool::LineIntegral => "lineintegral((-y, x), (2cos(t), sin(t)), t = 0..2pi)",
        Tool::SurfaceIntegral => "surfaceintegral(x^2 + y^2, sphere((0, 0, 0), 1))",
        Tool::Flux => "flux((x, y, z), sphere((0, 0, 0), 1))",
        Tool::Normal => "normal(0, 1, -1, 1)",
        Tool::Binomial => "binomial(10, 1/2, 4, 6)",
        Tool::Poisson => "poisson(3, 0, 2)",
        Tool::Student => "student(5, -2, 2)",
        Tool::ChiSquare => "chisq(4, 0, 6)",
        _ => return None,
    })
}

/// Herramientas que parten de una tabla: la seleccionada o la primera.
fn from_table(
    t: Tool,
    m: &Model,
    doc: &Document,
    selected: Option<usize>,
) -> Option<Result<Vec<String>, S>> {
    if t < Tool::Fit(FitShape::Line) || t >= Tool::Normal {
        return None;
    }
    let names = |i: usize| -> Option<Vec<String>> {
        let c = doc.expressions.get(i)?.data.as_ref()?.columns();
        Some(c.iter().map(|c| c.name.clone()).collect())
    };
    // Con un ajuste seleccionado, la tabla de sus datos.
    let used = |i: usize| {
        let Kind::Calc(c) = &m.rows.get(i)?.kind else {
            return None;
        };
        let mathaxis_core::Calc::Study(s) = &**c else {
            return None;
        };
        let n = &s.data.first()?.name;
        let holds = |r: &mathaxis_core::document::Row| {
            let own = r.data.iter().flat_map(|t| t.columns());
            own.map(|c| &c.name)
                .any(|c| mathaxis_core::data::canonical_name(c).is_some_and(|c| *c == **n))
        };
        doc.expressions.iter().position(holds)
    };
    let c = selected
        .and_then(|i| names(i).or_else(|| names(used(i)?)))
        .or_else(|| (0..doc.expressions.len()).find_map(names));
    let Some(c) = c else {
        return Some(Err(S::WhyTableRow));
    };
    let last = c.get(1).unwrap_or(&c[0]);
    let two = |s: String| {
        if c.len() > 1 {
            Ok(vec![s])
        } else {
            Err(S::WhyTwoColumns)
        }
    };
    Some(match t {
        Tool::Fit(f) => {
            let taken = |n: &str| m.is_defined(n) || doc.is_taken(n);
            let k = if f == FitShape::Plane { 2 } else { 1 };
            let x: Vec<&str> = c.iter().take(k).map(String::as_str).collect();
            match c.get(k) {
                Some(y) => f.row(y, &x, &taken).map(|r| vec![r]).ok_or(S::WhyTableRow),
                None if k == 2 => Err(S::WhyThreeColumns),
                None => Err(S::WhyTwoColumns),
            }
        }
        Tool::Spline => two(format!("spline({}, {last})", c[0])),
        Tool::Interpolate => two(format!("interpolate({}, {last})", c[0])),
        Tool::Histogram => Ok(vec![format!("histogram({last})")]),
        Tool::Mean => Ok(vec![format!("mean({last})")]),
        Tool::Median => Ok(vec![format!("median({last})")]),
        _ => Ok(vec![format!("stdev({last})")]),
    })
}

/// Filas que añade la herramienta, o el motivo por el que no se puede usar.
pub fn rows(t: Tool, m: &Model, doc: &Document, selected: Option<usize>) -> Result<Vec<String>, S> {
    if let Some(r) = from_table(t, m, doc, selected) {
        return r;
    }
    from_row(t, m, doc, selected).or_else(|why| match starter(t) {
        Some(s) => Ok(vec![s.to_owned()]),
        None => Err(why),
    })
}

/// Deslizador que cuenta términos: su nombre y el máximo.
pub fn counter(t: Tool, rows: &[String]) -> Option<(String, f64)> {
    let top = match t {
        Tool::Riemann => 60.0,
        Tool::Fourier => 30.0,
        _ => return None,
    };
    let (name, _) = rows.first()?.split_once(" = ")?;
    Some((name.to_owned(), top))
}

/// Curva de la fila `i`: su texto y, si es paramétrica, su intervalo y si está
/// en el espacio.
fn curve(m: &Model, doc: &Document, i: usize) -> Option<(String, Option<String>, bool)> {
    let r = m.rows.get(i)?;
    let d = r.decimals;
    if let Kind::Curve(Curve::Param { var, pos, lo, hi }) = &r.kind {
        return Some((
            to_text(&Expr::Tuple(pos.clone()), d),
            Some(format!("{var} = {}..{}", to_text(lo, d), to_text(hi, d))),
            pos.len() == 3,
        ));
    }
    let g = target(m, doc, i)?;
    matches!(&g.subject, Subject::Scalar(v) if v.len() == 1 && matches!(r.kind, Kind::Func | Kind::Curve(Curve::Y(_))))
        .then_some((g.text, None, false))
}

fn from_row(t: Tool, m: &Model, doc: &Document, selected: Option<usize>) -> Result<Vec<String>, S> {
    use Tool::*;
    let need = match t {
        Partials | Gradient | Double | Extrema | Roots | Contour | Taylor | Integral => {
            S::WhyFunction
        }
        Jacobian => S::WhyField,
        Tangent | Intersect | Revolve => S::WhyOneVar,
        TangentPlane => S::WhyTwoVars,
        Triple | Expand | Primitive | Hessian | Laplacian | Sum | Product => S::WhyFunction,
        Divergence | Curl | LineIntegral | SurfaceIntegral | Flux => S::WhyField,
        Limit | Fourier | Riemann | Equations | PolyRoots | Newton | Factor | Apart => S::WhyOneVar,
        Critical | Lagrange => S::WhySeveralVars,
        Descent => S::WhyTwoVars,
        Length | Curvature | Frenet => S::WhyCurve,
        Torsion => S::WhySpaceCurve,
        SurfaceArea => S::WhySheet,
        ImplicitDiff => S::WhyImplicit,
        _ => S::WhyMatrix,
    };
    let i = selected.ok_or(S::WhySelect)?;
    match t {
        Length | Curvature | Torsion | Frenet => {
            let (f, over, solid) = curve(m, doc, i).ok_or(need)?;
            if t == Torsion && !solid {
                return Err(need);
            }
            return Ok(vec![match (t, over) {
                (Length, Some(o)) => format!("length({f}, {o})"),
                (Length, None) => format!("length({f}, x = 0..1)"),
                (Frenet, _) => format!("frenet({f}, {})", fresh(m, &mut Vec::new())),
                (Torsion, _) => format!("torsion({f})"),
                _ => format!("curvature({f})"),
            }]);
        }
        SurfaceArea => {
            if let Kind::Surface(s) = &m.rows[i].kind {
                let d = m.rows[i].decimals;
                if let (SurfaceForm::Param, [Dom::Fixed(a, b), Dom::Fixed(c, e)]) = (s.form, &s.dom)
                {
                    let t = |e: &Expr| to_text(e, d);
                    let pos = t(&Expr::Tuple(s.pos.to_vec()));
                    return Ok(vec![format!(
                        "area({pos}, {} = {}..{}, {} = {}..{})",
                        s.vars[0],
                        t(a),
                        t(b),
                        s.vars[1],
                        t(c),
                        t(e)
                    )]);
                }
            }
        }
        _ => {}
    }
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
        Hessian | Laplacian => match &g.subject {
            Subject::Scalar(v) if v.len() > 1 || t == Laplacian => {
                let o = if t == Hessian { "hessian" } else { "laplacian" };
                one(format!("{o}({f})"))
            }
            _ => Err(S::WhySeveralVars),
        },
        Divergence | Curl => match &g.subject {
            Subject::Field(v) if v.len() > 1 => {
                let o = if t == Curl { "curl" } else { "div" };
                one(format!("{o}({f})"))
            }
            _ => Err(need),
        },
        ImplicitDiff => match &m.rows[i].kind {
            Kind::Implicit { dim: 2, .. } => one(format!("implicitdiff({f} = 0, y, x)")),
            _ => Err(need),
        },
        Limit => {
            let v = vars(1)?;
            one(format!("limit({f}, {}, 0)", v[0]))
        }
        Sum | Product => Err(need),
        Fourier => {
            vars(1)?;
            let n = count(m, &mut used);
            Ok(vec![format!("{n} = 5"), format!("fourier({f}, {n})")])
        }
        Riemann => {
            vars(1)?;
            let n = count(m, &mut used);
            Ok(vec![
                format!("{n} = 10"),
                format!("riemann({f}, 0, 2, {n})"),
            ])
        }
        Primitive => match &g.subject {
            Subject::Scalar(v) => one(format!("integral({f}, {})", v[0])),
            _ => Err(need),
        },
        LineIntegral => match &g.subject {
            Subject::Field(v) if v.len() == 2 => {
                one(format!("lineintegral({f}, (cos(t), sin(t)), t = 0..2pi)"))
            }
            _ => Err(need),
        },
        SurfaceIntegral | Flux => match (&g.subject, t) {
            (Subject::Field(v), Flux) if v.len() == 3 => {
                one(format!("flux({f}, sphere((0, 0, 0), 1))"))
            }
            (Subject::Scalar(v), SurfaceIntegral) if v.len() == 3 => {
                one(format!("surfaceintegral({f}, sphere((0, 0, 0), 1))"))
            }
            _ => Err(need),
        },
        Equations => {
            let v = vars(1)?;
            one(format!("solve({f} = 0, {})", v[0]))
        }
        PolyRoots => {
            vars(1)?;
            one(format!("polyroots({f})"))
        }
        Newton => {
            vars(1)?;
            one(format!("newton({f}, 1, 5)"))
        }
        Critical | Lagrange => match &g.subject {
            Subject::Scalar(v) if v.len() == 2 || v.len() == 3 => one(if t == Critical {
                format!("critical({f})")
            } else if v.len() == 2 {
                format!("lagrange({f}, {}^2 + {}^2 = 1)", v[0], v[1])
            } else {
                format!("lagrange({f}, {}^2 + {}^2 + {}^2 = 1)", v[0], v[1], v[2])
            }),
            _ => Err(need),
        },
        Descent => {
            vars(2)?;
            one(format!("descent({f}, (1, 1), 0.1, 20)"))
        }
        SurfaceArea => {
            let v = vars(2)?;
            one(format!("area({f}, {} = -1..1, {} = -1..1)", v[0], v[1]))
        }
        Expand => match &g.subject {
            Subject::Scalar(_) => one(format!("expand({f})")),
            _ => Err(need),
        },
        Factor | Apart => {
            vars(1)?;
            let o = if t == Factor { "factor" } else { "apart" };
            one(format!("{o}({f})"))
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
                Rref => OpKind::Rref,
                Null => OpKind::Null,
                Col => OpKind::Col,
                GramSchmidt => OpKind::GramSchmidt,
                Diagonalize => OpKind::Diagonalize,
                Expm => OpKind::Expm,
                Pca => OpKind::Pca,
                _ => {
                    // Un vector de la misma altura, o uno nuevo de unos.
                    let known = (0..doc.expressions.len())
                        .filter(|j| *j != i)
                        .filter_map(|j| target(m, doc, j))
                        .find(|t| t.subject == Subject::Matrix(n, 1));
                    let o = if t == ChangeBasis {
                        "changebasis"
                    } else {
                        "solve"
                    };
                    if t == ChangeBasis && n != k {
                        return Err(S::WhySquare);
                    }
                    if let Some(b) = known {
                        return one(format!("{o}({f}, {})", b.text));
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
                    return Ok(vec![format!("{b} = {v}"), format!("{o}({f}, {b})")]);
                }
            };
            if matches!(t, Det | Inv | Trace | Eig | Diagonalize | Expm) && n != k {
                return Err(S::WhySquare);
            }
            if t == Transform && !(n == k && (n == 2 || n == 3)) {
                return Err(S::WhyTransform);
            }
            one(format!("{}({f})", op.name()))
        }
    }
}
