//! Herramientas de cálculo simbólico, numérico y matricial.

use super::*;
use mathaxis_core::{
    document::Document, matrix::Mat, model::Calc, print::to_text, program::eval_const,
    simplify::simplify as reduce,
};
use mathaxis_numeric::answer::{self, Answer, Body, MarkKind, Rel};
use serde_json::json;
use std::collections::BTreeMap;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "evaluate",
            "Evaluate",
            Effect::Read,
            "Evaluate an expression, matrix or calculation with the functions, matrices and \
             parameters of the open scene. Results are exact when possible and always include a \
             decimal value. Examples: \"sin(pi/3)\", \"f(2) + a\", \"A * B\", \"inv(A)\", \
             \"x^2 + y\" with at {\"x\": 2, \"y\": \"pi\"}.",
            evaluate,
        ),
        tool(
            "differentiate",
            "Differentiate",
            Effect::Read,
            "Symbolic derivative, partial derivative, gradient or Jacobian, optionally evaluated \
             at a point.",
            differentiate,
        ),
        tool(
            "simplify",
            "Simplify",
            Effect::Read,
            "Simplify an expression without changing its value or its domain. Restrictions that a \
             cancellation would lose are returned as conditions.",
            simplify,
        ),
        tool(
            "taylor_series",
            "Taylor series",
            Effect::Read,
            "Taylor polynomial of a function of one variable around a point.",
            taylor,
        ),
        tool(
            "integrate",
            "Integrate",
            Effect::Read,
            "Numeric definite integral with an error estimate: single, double or triple. Limits \
             may be infinite (\"inf\") and inner limits may depend on the outer variables. \
             Integrable end-point singularities are supported; divergence is reported.",
            integrate,
        ),
        tool(
            "find_features",
            "Find roots, extrema and intersections",
            Effect::Read,
            "Find the roots or extrema of a function of one variable in an interval, or the \
             intersections of two functions.",
            features,
        ),
        tool(
            "linear_algebra",
            "Linear algebra",
            Effect::Read,
            "Determinant, inverse, rank, trace, transpose, eigenvalues and eigenvectors, LU, QR, \
             SVD, or the solution of A x = b (least squares or a parametric family when there is \
             no unique solution).",
            linear,
        ),
    ]
}

/// Valor numérico de un resultado: número, `[re, im]`, lista o matriz.
fn number(e: &Expr) -> Value {
    match e {
        Expr::Matrix(m) => {
            let rows = m.iter().map(|r| r.iter().map(number).collect::<Vec<_>>());
            json!(rows.collect::<Vec<_>>())
        }
        Expr::Tuple(v) => json!(v.iter().map(number).collect::<Vec<_>>()),
        e => {
            let at = |i: f64| eval_const(e, &|n| (n == "i").then_some(i)).ok();
            if !e.has_var("i") {
                return json!(at(0.0));
            }
            match (at(0.0), at(1.0)) {
                (Some(re), Some(x)) => json!({ "re": re, "im": x - re }),
                _ => Value::Null,
            }
        }
    }
}

pub(super) fn answer_json(a: &Answer) -> Value {
    let lines: Vec<Value> = a
        .lines
        .iter()
        .map(|l| {
            let mut v = json!({});
            if let Some(m) = &l.label {
                v["label"] = json!(en(m));
            }
            if let Some(n) = &l.name {
                v["name"] = json!(to_text(n, false));
            }
            match &l.body {
                Body::Text(m) => v["message"] = json!(en(m)),
                Body::Expr(e) => {
                    v["exact"] = json!(l.rel == Rel::Eq);
                    v["expression"] = json!(to_text(e, a.decimals && l.rel == Rel::Eq));
                    if e.vars().iter().all(|s| &**s == "i") {
                        v["value"] = number(e);
                    }
                }
            }
            if let Some(e) = l.error {
                v["error_estimate"] = json!(e);
            }
            v
        })
        .collect();
    let mut v = json!({ "text": a.to_text(Lang::En), "lines": lines });
    if !a.notes.is_empty() {
        v["notes"] = json!(a.notes.iter().map(en).collect::<Vec<_>>());
    }
    if !a.marks.is_empty() {
        let kind = |k| match k {
            MarkKind::Contact => "contact",
            MarkKind::Root => "root",
            MarkKind::Max => "maximum",
            MarkKind::Min => "minimum",
            MarkKind::Cross => "intersection",
        };
        v["points"] = a
            .marks
            .iter()
            .map(|m| json!({ "kind": kind(m.kind), "at": m.at }))
            .collect();
    }
    v
}

/// Documento abierto y su modelo, sin retener la sesión.
fn scene(c: &Ctx) -> (Arc<Document>, Model) {
    let doc = c.hub.session.lock().doc().clone();
    let m = Model::build(&doc);
    (doc, m)
}

/// Clasifica una orden y comprueba que todo lo que usa está definido.
fn classify(m: &Model, text: &str) -> Result<Kind, String> {
    let k = m.classify_text(text).map_err(|e| row_error(text, &e))?;
    if let Kind::Calc(_) | Kind::Value(_) | Kind::Matrix(_) | Kind::Geo(_) = &k {
        let bound: Vec<String> = k.coords().iter().map(|s| (*s).to_owned()).collect();
        let mut free: Vec<String> = Vec::new();
        k.exprs(&mut |e| {
            free.extend(
                e.vars()
                    .iter()
                    .map(|s| s.to_string())
                    .filter(|n| !m.is_param(n)),
            )
        });
        free.retain(|n| !bound.contains(n) && !["x", "y", "z", "t"].contains(&n.as_str()));
        free.sort();
        free.dedup();
        // En un resultado simbólico los símbolos libres son lo normal.
        if !free.is_empty() && !matches!(&k, Kind::Calc(c) if matches!(**c, Calc::Symbolic { .. }))
        {
            return Err(format!(
                "Undefined symbols: {}. Define them as parameters with set_parameter or give \
                 their values.",
                free.join(", ")
            ));
        }
    }
    Ok(k)
}

/// Calcula una orden escrita en el lenguaje de MathAxis.
fn compute(c: &Ctx, text: &str, ctl: &Control) -> Res {
    let (doc, m) = scene(c);
    let k = classify(&m, text)?;
    let decimals = text.contains('.') && !text.contains("..");
    match answer::answer(&k, decimals, &|n| doc.value(n), ctl) {
        Some(Ok(a)) => {
            if ctl.is_cancelled() {
                return Err(stopped());
            }
            let mut v = answer_json(&a);
            // Lo que hay que escribir para tener el mismo cálculo en la escena.
            v["input"] = json!(text);
            let detail = format!("{text} → {}", a.to_text(Lang::En).replace('\n', "; "));
            Ok(Out::new(v, detail))
        }
        Some(Err(e)) => Err(format!("{text}: {}", en(&e))),
        None => Err(format!("\"{text}\" is not a calculation.")),
    }
}

pub(super) fn stopped() -> String {
    "Stopped: the call was cancelled or reached its time limit. Try a smaller problem or a larger \
     timeout_ms."
        .into()
}

type Point = BTreeMap<String, Scalar>;

/// Expresión con las variables sustituidas por sus valores.
fn at_point(m: &Model, e: &Expr, at: &Point) -> Result<Expr, String> {
    let mut out = e.clone();
    for (n, v) in at {
        let text = v.text();
        let v = m.resolve_text(&text).map_err(|e| row_error(&text, &e))?;
        out = out.subst1(&canonical(n), &v);
    }
    Ok(out)
}

/// Evalúa una expresión sin variables libres.
fn value_of(
    doc: &Document,
    m: &Model,
    e: &Expr,
    decimals: bool,
    ctl: &Control,
) -> Result<Value, String> {
    if let Expr::Tuple(v) = e {
        let parts: Vec<Value> = v
            .iter()
            .map(|e| value_of(doc, m, e, decimals, ctl))
            .collect::<Result<_, _>>()?;
        let texts: Vec<&str> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
        return Ok(json!({ "text": texts.join("\n"), "components": parts }));
    }
    let mut free: Vec<String> = e
        .vars()
        .iter()
        .map(|s| s.to_string())
        .filter(|n| !m.is_param(n))
        .collect();
    free.sort();
    if !free.is_empty() {
        return Err(format!(
            "The result depends on {}: give values in \"at\", for example {{\"{}\": 1}}.",
            free.join(", "),
            free[0]
        ));
    }
    let k = match e {
        Expr::Matrix(rows) => Kind::Matrix(rows.clone() as Mat),
        e => Kind::Value(e.clone()),
    };
    match answer::answer(&k, decimals, &|n| doc.value(n), ctl) {
        Some(Ok(a)) => Ok(answer_json(&a)),
        Some(Err(e)) => Err(en(&e)),
        None => Err("Nothing to evaluate.".into()),
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EvaluateArgs {
    expression: String,
    /// Values of the variables, such as {"x": 2, "y": "pi/3"}.
    #[serde(default)]
    at: Point,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn evaluate(c: &Ctx, a: EvaluateArgs) -> Res {
    let ctl = control(c, a.timeout_ms);
    let text = a.expression.trim();
    if a.at.is_empty() {
        let (_, m) = scene(c);
        let k = m.classify_text(text).map_err(|e| row_error(text, &e))?;
        if matches!(
            k,
            Kind::Calc(_) | Kind::Value(_) | Kind::Matrix(_) | Kind::Geo(_)
        ) {
            return compute(c, text, &ctl);
        }
    }
    let (doc, m) = scene(c);
    let e = m.resolve_text(text).map_err(|e| row_error(text, &e))?;
    let e = at_point(&m, &e, &a.at)?;
    let v = value_of(&doc, &m, &e, text.contains('.'), &ctl)?;
    let short = v["text"].as_str().unwrap_or_default().replace('\n', "; ");
    Ok(Out::new(v, format!("{text} → {short}")))
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DiffKind {
    #[default]
    Derivative,
    Gradient,
    Jacobian,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DiffArgs {
    /// Function to differentiate: an expression, the name of a scene function, or a tuple such as
    /// "(x y, x + z)" for a Jacobian.
    expression: String,
    #[serde(default)]
    kind: DiffKind,
    /// Variable of the derivative; x by default.
    variable: Option<String>,
    /// Order of the derivative, 1 to 10.
    #[schemars(range(min = 1, max = 10))]
    order: Option<u32>,
    /// Point where the result is also evaluated.
    #[serde(default)]
    at: Point,
}

fn differentiate(c: &Ctx, a: DiffArgs) -> Res {
    let ctl = control(c, None);
    let f = a.expression.trim();
    let text = match a.kind {
        DiffKind::Derivative => {
            let n = a.order.unwrap_or(1);
            if !(1..=10).contains(&n) {
                return Err("order must be between 1 and 10.".into());
            }
            let x = a.variable.as_deref().unwrap_or("x").trim().to_owned();
            if n == 1 {
                format!("diff({f}, {x})")
            } else {
                format!("diff({f}, {x}, {n})")
            }
        }
        DiffKind::Gradient => format!("grad({f})"),
        DiffKind::Jacobian => format!("jacobian({f})"),
    };
    let mut out = compute(c, &text, &ctl)?;
    if !a.at.is_empty() {
        let (doc, m) = scene(c);
        let Kind::Calc(k) = classify(&m, &text)? else {
            return Ok(out);
        };
        if let Calc::Symbolic { result, .. } = *k {
            let e = at_point(&m, &result, &a.at)?;
            out.value["value_at_point"] = value_of(&doc, &m, &e, false, &ctl)?;
        }
    }
    Ok(out)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExpressionArgs {
    expression: String,
}

fn simplify(c: &Ctx, a: ExpressionArgs) -> Res {
    let (_, m) = scene(c);
    let text = a.expression.trim();
    let e = m.resolve_text(text).map_err(|e| row_error(text, &e))?;
    let s = reduce(&e);
    let r = to_text(&s.expr, text.contains('.'));
    let conds: Vec<String> = s
        .conds
        .iter()
        .map(|c| {
            format!(
                "{} {} {}",
                to_text(&c.lhs, false),
                c.op.text(),
                to_text(&c.rhs, false)
            )
        })
        .collect();
    let detail = format!("{text} → {r}");
    Ok(Out::new(
        json!({ "input": text, "expression": r, "conditions": conds }),
        detail,
    ))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TaylorArgs {
    expression: String,
    /// Variable; x by default.
    variable: Option<String>,
    /// Centre of the expansion; 0 by default.
    around: Option<Scalar>,
    /// Degree of the polynomial, 0 to 20; 4 by default.
    #[schemars(range(max = 20))]
    order: Option<u32>,
}

fn taylor(c: &Ctx, a: TaylorArgs) -> Res {
    let at = a.around.map_or("0".into(), |x| x.text());
    let x = a.variable.as_deref().unwrap_or("x").trim().to_owned();
    let n = a.order.unwrap_or(4);
    if n > 20 {
        return Err("order must be at most 20.".into());
    }
    let text = format!("taylor({}, {x}, {at}, {n})", a.expression.trim());
    compute(c, &text, &control(c, None))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Limit {
    variable: String,
    /// Number or expression; "-inf" is allowed.
    from: Scalar,
    /// Number or expression; "inf" is allowed.
    to: Scalar,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IntegrateArgs {
    expression: String,
    /// One to three limits, from the outermost to the innermost integral.
    #[schemars(length(min = 1, max = 3))]
    limits: Vec<Limit>,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn integrate(c: &Ctx, a: IntegrateArgs) -> Res {
    let op = match a.limits.len() {
        1 => "integral",
        2 => "integral2",
        3 => "integral3",
        _ => return Err("limits must have one to three entries.".into()),
    };
    let over: Vec<String> = a
        .limits
        .iter()
        .map(|l| format!("{}, {}, {}", l.variable.trim(), l.from.text(), l.to.text()))
        .collect();
    let text = format!("{op}({}, {})", a.expression.trim(), over.join(", "));
    compute(c, &text, &control(c, a.timeout_ms))
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Feature {
    Roots,
    Extrema,
    /// Needs "other".
    Intersections,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FeatureArgs {
    /// Function of one variable.
    expression: String,
    find: Feature,
    /// Second function, for intersections.
    other: Option<String>,
    /// Start of the interval.
    from: Scalar,
    /// End of the interval.
    to: Scalar,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn features(c: &Ctx, a: FeatureArgs) -> Res {
    let (f, lo, hi) = (a.expression.trim(), a.from.text(), a.to.text());
    let text = match (a.find, &a.other) {
        (Feature::Roots, _) => format!("roots({f}, {lo}, {hi})"),
        (Feature::Extrema, _) => format!("extrema({f}, {lo}, {hi})"),
        (Feature::Intersections, Some(g)) => format!("intersect({f}, {}, {lo}, {hi})", g.trim()),
        (Feature::Intersections, None) => {
            return Err("intersections needs the second function in \"other\".".into())
        }
    };
    compute(c, &text, &control(c, a.timeout_ms))
}

/// Text such as "A" or "[[1, 2], [3, 4]]", or rows of numbers.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
enum MatrixArg {
    Text(String),
    Rows(Vec<Vec<Scalar>>),
    Column(Vec<Scalar>),
}

impl MatrixArg {
    fn text(&self) -> String {
        let row = |r: &[Scalar]| {
            let cells: Vec<String> = r.iter().map(Scalar::text).collect();
            format!("[{}]", cells.join(", "))
        };
        match self {
            MatrixArg::Text(s) => s.trim().to_owned(),
            MatrixArg::Rows(m) => {
                let rows: Vec<String> = m.iter().map(|r| row(r)).collect();
                format!("[{}]", rows.join(", "))
            }
            MatrixArg::Column(v) => {
                let rows: Vec<String> = v.iter().map(|x| row(std::slice::from_ref(x))).collect();
                format!("[{}]", rows.join(", "))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MatrixOp {
    Determinant,
    Inverse,
    Rank,
    Trace,
    Transpose,
    /// Eigenvalues, eigenvectors and whether the matrix is diagonalizable.
    Eigen,
    Lu,
    Qr,
    Svd,
    /// Solve A x = b; needs "b".
    Solve,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LinearArgs {
    operation: MatrixOp,
    /// Name of a scene matrix, matrix text or rows of numbers. Up to 32 × 32.
    matrix: MatrixArg,
    /// Right-hand side for solve.
    b: Option<MatrixArg>,
}

fn linear(c: &Ctx, a: LinearArgs) -> Res {
    let m = a.matrix.text();
    let op = match a.operation {
        MatrixOp::Determinant => "det",
        MatrixOp::Inverse => "inv",
        MatrixOp::Rank => "rank",
        MatrixOp::Trace => "trace",
        MatrixOp::Transpose => "transpose",
        MatrixOp::Eigen => "eig",
        MatrixOp::Lu => "lu",
        MatrixOp::Qr => "qr",
        MatrixOp::Svd => "svd",
        MatrixOp::Solve => {
            let b =
                a.b.ok_or("solve needs the right-hand side in \"b\".")?
                    .text();
            return compute(c, &format!("solve({m}, {b})"), &control(c, None));
        }
    };
    compute(c, &format!("{op}({m})"), &control(c, None))
}
