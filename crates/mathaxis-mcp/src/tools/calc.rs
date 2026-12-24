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
             \"x^2 + y\" with at {\"x\": 2, \"y\": \"pi\"}. Every calculation of the language works \
             too: \"factor(x^4 - 1)\", \"expand((x + 1)^3)\", \"apart(1/(x^2 - 1))\", \
             \"implicitdiff(x^2 + y^2 = 1, y, x)\", \"critical(x^3 - 3x + y^2)\", \
             \"lagrange(x y, x^2 + y^2 = 1)\", \"descent(x^2 + y^2, (2, 1), 0.1, 20)\", \
             \"length(x^2, x = 0..1)\", \"lineintegral((-y, x), (cos(t), sin(t)), t = 0..2pi)\", \
             \"flux((x, y, z), sphere((0, 0, 0), 1))\", \"frenet((cos(t), sin(t), t), 1)\", \
             \"riemann(x^2, 0, 1, 10, left)\", \"newton(x^2 - 2, 1, 5)\".",
            evaluate,
        ),
        tool(
            "differentiate",
            "Differentiate",
            Effect::Read,
            "Symbolic derivative, partial derivative, gradient, Jacobian, Hessian, divergence, curl \
             or Laplacian, optionally evaluated at a point. steps explains a derivative rule by \
             rule.",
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
            "Definite integral, exact when an antiderivative is known and always with a numeric value \
             and its error estimate: single, double or triple. Limits \
             may be infinite (\"inf\") and inner limits may depend on the outer variables. \
             Integrable end-point singularities are supported; divergence is reported.",
            integrate,
        ),
        tool(
            "integrate_symbolic",
            "Find antiderivative",
            Effect::Read,
            "Antiderivative by rules: substitution, parts, partial fractions and trigonometric \
             identities. It is only returned after checking that its derivative is the integrand. \
             When none is found, \"found\" is false; use integrate for a numeric value.",
            antiderivative,
        ),
        tool(
            "limit",
            "Limit",
            Effect::Read,
            "Limit of a function at a point or at infinity, from both sides or from one. Says when \
             it does not exist and gives the one-sided values.",
            limit,
        ),
        tool(
            "series",
            "Sums, products and Fourier series",
            Effect::Read,
            "Sum or product of a sequence, finite or infinite, with its convergence test, or the \
             Fourier coefficients of a function.",
            series,
        ),
        tool(
            "solve",
            "Solve equations",
            Effect::Read,
            "Solve an equation or a system of up to three nonlinear equations. Exact when \
             possible; otherwise all the real solutions found in a region, which is -10 to 10 in \
             each variable unless given. With complex, all the real and complex roots of a \
             polynomial.",
            solve,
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
             SVD, reduced row echelon form, null and column spaces, Gram-Schmidt, diagonalization, \
             matrix exponential, change of basis, principal components of a point cloud, or the \
             solution of A x = b (least squares or a parametric family when there is no unique \
             solution). Rational matrices are computed exactly. steps lists the row operations of \
             determinant, inverse, rank, rref, null_space, column_space and solve.",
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
            MarkKind::Saddle => "saddle",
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
                    .filter(|n| !has_value(m, n)),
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
    explained(c, text, false, ctl)
}

/// Como [`compute`], con el desarrollo si se pide y lo hay.
fn explained(c: &Ctx, text: &str, steps: bool, ctl: &Control) -> Res {
    let (doc, m) = scene(c);
    let k = classify(&m, text)?;
    let decimals = text.contains('.') && !text.contains("..");
    let value = known(&doc, &m, ctl);
    match answer::answer(&k, decimals, &value, ctl) {
        Some(Ok(a)) => {
            if ctl.is_cancelled() {
                return Err(stopped());
            }
            let mut v = answer_json(&a);
            if steps {
                let all = a.steps.iter().flat_map(|d| d.to_text(Lang::En));
                v["steps"] = json!(all.collect::<Vec<_>>());
            }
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
        .filter(|n| !has_value(m, n))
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
    match answer::answer(&k, decimals, &known(doc, m, ctl), ctl) {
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
    Hessian,
    /// Of a tuple with two or three components.
    Divergence,
    /// Of a tuple with two or three components.
    Curl,
    Laplacian,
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
    /// Also return the rules used, one line per step.
    #[serde(default)]
    steps: bool,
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
        DiffKind::Hessian => format!("hessian({f})"),
        DiffKind::Divergence => format!("div({f})"),
        DiffKind::Curl => format!("curl({f})"),
        DiffKind::Laplacian => format!("laplacian({f})"),
    };
    let mut out = explained(c, &text, a.steps, &ctl)?;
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
    /// Also return the antiderivative step by step when the value is exact.
    #[serde(default)]
    steps: bool,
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
    explained(c, &text, a.steps, &control(c, a.timeout_ms))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrimitiveArgs {
    expression: String,
    /// Variable; x by default.
    variable: Option<String>,
    /// Also return the rules used, one line per step.
    #[serde(default)]
    steps: bool,
}

fn antiderivative(c: &Ctx, a: PrimitiveArgs) -> Res {
    let x = a.variable.as_deref().unwrap_or("x").trim();
    let text = format!("integral({}, {x})", a.expression.trim());
    let mut out = explained(c, &text, a.steps, &control(c, None))?;
    let found = out.value["lines"][0]["exact"] == true;
    out.value["found"] = json!(found);
    Ok(out)
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum LimitSide {
    #[default]
    Both,
    Left,
    Right,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LimitArgs {
    expression: String,
    /// Variable; x by default.
    variable: Option<String>,
    /// Where it tends: number, expression, "inf" or "-inf".
    to: Scalar,
    #[serde(default)]
    side: LimitSide,
}

fn limit(c: &Ctx, a: LimitArgs) -> Res {
    let x = a.variable.as_deref().unwrap_or("x").trim();
    let side = match a.side {
        LimitSide::Both => "",
        LimitSide::Left => ", left",
        LimitSide::Right => ", right",
    };
    let text = format!("limit({}, {x}, {}{side})", a.expression.trim(), a.to.text());
    compute(c, &text, &control(c, None))
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SeriesKind {
    #[default]
    Sum,
    Product,
    /// Coefficients up to "terms" of the function with period 2 half_period.
    Fourier,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SeriesArgs {
    /// General term such as "1/n^2", or the function for a Fourier series.
    expression: String,
    #[serde(default)]
    kind: SeriesKind,
    /// Index of a sum or product; n by default.
    variable: Option<String>,
    /// First index; 1 by default.
    from: Option<Scalar>,
    /// Last index; "inf" by default.
    to: Option<Scalar>,
    /// Harmonics of a Fourier series; 5 by default.
    #[schemars(range(min = 1, max = 100))]
    terms: Option<u32>,
    /// Half of the period of a Fourier series; pi by default.
    half_period: Option<Scalar>,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn series(c: &Ctx, a: SeriesArgs) -> Res {
    let f = a.expression.trim();
    let text = match a.kind {
        SeriesKind::Sum | SeriesKind::Product => {
            if a.terms.is_some() || a.half_period.is_some() {
                return Err("terms and half_period are only for kind fourier.".into());
            }
            let op = if matches!(a.kind, SeriesKind::Sum) {
                "sum"
            } else {
                "product"
            };
            let n = a.variable.as_deref().unwrap_or("n").trim();
            let from = a.from.map_or("1".into(), |x| x.text());
            let to = a.to.map_or("inf".into(), |x| x.text());
            format!("{op}({f}, {n}, {from}, {to})")
        }
        SeriesKind::Fourier => {
            if a.variable.is_some() || a.from.is_some() || a.to.is_some() {
                return Err("A Fourier series takes terms and half_period, not an index.".into());
            }
            let l = a.half_period.map_or("pi".into(), |x| x.text());
            format!("fourier({f}, {}, {l})", a.terms.unwrap_or(5))
        }
    };
    compute(c, &text, &control(c, a.timeout_ms))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SolveArgs {
    /// One to three equations, such as ["x^2 + y^2 = 4", "y = sin(x)"]. Without an equals sign the
    /// expression is set equal to zero.
    #[schemars(length(min = 1, max = 3))]
    equations: Vec<String>,
    /// Unknowns, as many as equations; by default the symbols that are not parameters.
    #[serde(default)]
    variables: Vec<String>,
    /// Interval of each variable where numeric solutions are searched, such as {"x": [0, 5]}.
    #[serde(default)]
    region: BTreeMap<String, [Scalar; 2]>,
    /// All the real and complex roots of one polynomial equation.
    #[serde(default)]
    complex: bool,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn solve(c: &Ctx, a: SolveArgs) -> Res {
    if !(1..=3).contains(&a.equations.len()) {
        return Err("equations must have one to three entries.".into());
    }
    let ctl = control(c, a.timeout_ms);
    let names = a.variables.iter().map(|v| v.trim().to_owned());
    if a.complex {
        let [e] = &a.equations[..] else {
            return Err("complex takes a single polynomial equation.".into());
        };
        if !a.region.is_empty() {
            return Err("complex returns every root: it takes no region.".into());
        }
        let f = match e.split_once('=') {
            Some((l, r)) => format!("({}) - ({})", l.trim(), r.trim()),
            None => e.trim().to_owned(),
        };
        let args: Vec<String> = std::iter::once(f).chain(names).collect();
        return compute(c, &format!("polyroots({})", args.join(", ")), &ctl);
    }
    let mut args: Vec<String> = a.equations.iter().map(|e| e.trim().to_owned()).collect();
    args.extend(names);
    for (v, [lo, hi]) in &a.region {
        args.push(format!("{} = {}..{}", v.trim(), lo.text(), hi.text()));
    }
    compute(c, &format!("solve({})", args.join(", ")), &ctl)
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
    /// Reduced row echelon form.
    Rref,
    NullSpace,
    ColumnSpace,
    /// Orthonormal basis from the columns.
    GramSchmidt,
    Diagonalize,
    Exponential,
    /// Coordinates of the vector "b" in the basis formed by the columns.
    ChangeOfBasis,
    /// Principal components; one point per row.
    Pca,
    /// Solve A x = b; needs "b".
    Solve,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LinearArgs {
    operation: MatrixOp,
    /// Name of a scene matrix, matrix text or rows of numbers. Up to 32 × 32.
    matrix: MatrixArg,
    /// Right-hand side for solve, or the vector for change_of_basis.
    b: Option<MatrixArg>,
    /// Also return the row operations, one line per step.
    #[serde(default)]
    steps: bool,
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
        MatrixOp::Rref => "rref",
        MatrixOp::NullSpace => "null",
        MatrixOp::ColumnSpace => "col",
        MatrixOp::GramSchmidt => "gramschmidt",
        MatrixOp::Diagonalize => "diagonalize",
        MatrixOp::Exponential => "expm",
        MatrixOp::Pca => "pca",
        MatrixOp::Solve => "solve",
        MatrixOp::ChangeOfBasis => "changebasis",
    };
    let text = match (a.operation, a.b) {
        (MatrixOp::Solve | MatrixOp::ChangeOfBasis, Some(b)) => format!("{op}({m}, {})", b.text()),
        (MatrixOp::Solve, None) => {
            return Err("solve needs the right-hand side in \"b\".".into());
        }
        (MatrixOp::ChangeOfBasis, None) => {
            return Err("change_of_basis needs the vector in \"b\".".into());
        }
        _ => format!("{op}({m})"),
    };
    explained(c, &text, a.steps, &control(c, None))
}
