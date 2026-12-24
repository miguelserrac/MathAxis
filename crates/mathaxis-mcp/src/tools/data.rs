//! Tablas de datos y ajuste de modelos.

use super::*;
use crate::paths;
use mathaxis_core::{
    data::{self, Column, DataTable, FitShape},
    model::{Calc, Study},
    Command,
};
use mathaxis_numeric::fit;
use serde_json::json;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "import_data",
            "Import data",
            Effect::Edit,
            "Add a data table to the scene, or replace the contents of one with id, from a local \
             CSV, TSV or JSON file, from text in those formats, or from rows of numbers. Columns \
             become lists that any expression can use by name: \"y_1^2\", \"mean(y_1)\", \
             \"histogram(y_1)\", \"spline(x_1, y_1)\" or \"y_1 ~ m x_1 + b\". The first two \
             columns are drawn as points; name a third one z_1 to draw them in space.",
            import,
        ),
        tool(
            "fit_model",
            "Fit a model",
            Effect::Edit,
            "Fit a model to columns of a table by least squares: linear models directly and any \
             other with Levenberg-Marquardt from many starting points. Returns the parameters \
             with their standard errors, R², and a warning if the fit did not converge or the \
             data do not determine every parameter. Adds the fit to the scene, where other rows \
             can use its parameters, unless add is false.",
            fit_model,
        ),
    ]
}

/// Celdas de una columna que se devuelven.
const PREVIEW: usize = 5;

pub(super) fn table_json(t: &DataTable) -> Value {
    let cols: Vec<Value> = t
        .columns()
        .iter()
        .map(|c| {
            let mut v = json!({ "name": c.name });
            if !c.label.is_empty() {
                v["label"] = json!(c.label);
            }
            if c.is_formula() {
                v["formula"] = json!(c.formula);
            } else {
                // Una celda vacía se escribe como null.
                v["first_values"] = json!(c.values.iter().take(PREVIEW).collect::<Vec<_>>());
            }
            v
        })
        .collect();
    json!({ "columns": cols, "rows": t.rows() })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ImportArgs {
    /// Absolute local path ending in .csv, .tsv, .txt or .json.
    path: Option<String>,
    /// CSV, TSV or JSON text, instead of path.
    text: Option<String>,
    /// Rows of numbers, instead of path or text. null leaves a cell empty.
    rows: Option<Vec<Vec<Option<f64>>>>,
    /// Column names, such as "x_1" or "T". By default, taken from the headers.
    columns: Option<Vec<String>>,
    /// Extra columns computed from the others, such as {"w_1": "ln(y_1)"}.
    #[serde(default)]
    formulas: std::collections::BTreeMap<String, String>,
    /// Table to replace. By default a new one is added.
    id: Option<String>,
    /// Join the points with lines.
    connect: Option<bool>,
}

/// Archivo más grande que se lee.
const MAX_FILE: u64 = 64 << 20;

fn import(c: &Ctx, a: ImportArgs) -> Res {
    let given = [a.path.is_some(), a.text.is_some(), a.rows.is_some()];
    if given.iter().filter(|x| **x).count() != 1 {
        return Err("Give exactly one of path, text or rows.".into());
    }
    let mut read = match (&a.path, &a.text, a.rows) {
        (Some(p), ..) => {
            let p = paths::check(p, &["csv", "tsv", "txt", "json"], &c.folders)?;
            let size = std::fs::metadata(&p).map_err(|e| e.to_string())?.len();
            if size > MAX_FILE {
                return Err("The file is larger than 64 MB.".into());
            }
            let b = std::fs::read(&p).map_err(|e| format!("Cannot read the file: {e}."))?;
            data::read(&data::decode(&b)).map_err(fail)?
        }
        (_, Some(t), _) => data::read(t).map_err(fail)?,
        (.., rows) => {
            let rows = rows.unwrap_or_default();
            let n = rows.iter().map(Vec::len).max().unwrap_or(0);
            if n == 0 {
                return Err("rows is empty.".into());
            }
            let cell = |r: &Vec<Option<f64>>, k: usize| r.get(k).copied().flatten();
            data::Import {
                columns: (0..n)
                    .map(|k| {
                        rows.iter()
                            .map(|r| cell(r, k).unwrap_or(f64::NAN))
                            .collect()
                    })
                    .collect(),
                ..Default::default()
            }
        }
    };
    if let Some(n) = &a.columns {
        if n.len() != read.columns.len() {
            return Err(format!(
                "The data have {} columns and columns has {} names.",
                read.columns.len(),
                n.len()
            ));
        }
    }
    let skipped = read.skipped;
    let mut s = c.hub.session.lock();
    let doc = s.doc().clone();
    let old = match &a.id {
        Some(id) => {
            let i = doc.index(id).map_err(fail)?;
            let t = doc.expressions[i].data.clone();
            Some(t.ok_or_else(|| format!("\"{id}\" is not a table."))?)
        }
        None => None,
    };
    let own = |n: &str| {
        old.iter()
            .flat_map(|t| t.columns())
            .any(|c| data::canonical_name(&c.name).as_deref() == Some(n))
    };
    let taken = |n: &str| doc.is_taken(n) && !own(n);
    // Al sustituir una tabla sin indicar nombres se conservan los que tenía.
    let plain = |t: &DataTable| -> Vec<String> {
        let c = t.columns().iter().filter(|c| !c.is_formula());
        c.map(|c| c.name.clone()).collect()
    };
    let names = a.columns.clone().or_else(|| {
        let n = plain(old.as_ref()?);
        (n.len() == read.columns.len()).then_some(n)
    });
    let labels = std::mem::take(&mut read.headers);
    if names.is_none() {
        read.headers.clone_from(&labels);
    }
    let mut t = read.table(&taken).map_err(fail)?;
    let formulas = |cols: &mut Vec<Column>| {
        if a.formulas.is_empty() && names.is_some() && a.columns.is_none() {
            let o = old.iter().flat_map(|t| t.columns());
            cols.extend(o.filter(|c| c.is_formula()).cloned());
        }
        cols.extend(a.formulas.iter().map(|(n, f)| Column {
            name: n.clone(),
            formula: f.clone(),
            ..Default::default()
        }));
    };
    t = t
        .with(|cols| {
            if let Some(n) = &names {
                for (k, (c, n)) in cols.iter_mut().zip(n).enumerate() {
                    c.name.clone_from(n);
                    c.label = labels
                        .get(k)
                        .filter(|l| *l != n)
                        .cloned()
                        .unwrap_or_default();
                }
            }
            formulas(cols);
        })
        .map_err(fail)?;
    for c in t.columns() {
        if data::canonical_name(&c.name).is_some_and(|n| taken(&n)) {
            return Err(format!("\"{}\" is already defined in the scene.", c.name));
        }
    }
    let data = Arc::new(t);
    let cmd = match &a.id {
        Some(id) => Command::SetTable {
            id: id.clone(),
            data,
        },
        None => Command::AddTable {
            data,
            index: None,
            folder: None,
        },
    };
    // Una fórmula que no se entiende no debe dejar la tabla a medias.
    let mut trial = Session::new((*doc).clone());
    let ids = trial.execute(cmd.clone(), "").map_err(fail)?;
    let id = a.id.clone().or(ids.first().cloned()).unwrap_or_default();
    let m = Model::build(trial.doc());
    if let Some(e) = m.row(&id).and_then(|r| r.error.as_ref()) {
        return Err(en(&e.msg));
    }
    s.seal();
    let ids = s.execute(cmd, label("import_data")).map_err(fail)?;
    let id = a.id.or(ids.first().cloned()).unwrap_or_default();
    let made = s.define_missing(Some(&id));
    let first = doc.expressions.iter().all(|r| r.input.trim().is_empty());
    s.amend(|d| {
        let m = Model::build(d);
        if first {
            d.expressions
                .retain(|r| r.id == id || !r.input.trim().is_empty() || r.data.is_some());
            if d.view.mode != mathaxis_core::document::ViewMode::Split {
                d.view.mode = m.natural_mode(d);
            }
        }
        if let Some(on) = a.connect {
            if let Some(r) = d.expressions.iter_mut().find(|r| r.id == id) {
                r.style.join = on;
            }
        }
    });
    s.seal();
    let doc = s.doc().clone();
    drop(s);
    let i = doc.index(&id).map_err(fail)?;
    let m = Model::build(&doc);
    let mut v = json!({ "added": scene::describe(&doc, &m, i, None) });
    if !made.is_empty() {
        v["created_parameters"] = json!(made);
    }
    if skipped > 0 {
        v["warning"] = json!(format!(
            "{skipped} cells with text that is not a number were left empty."
        ));
    }
    let rows = doc.expressions[i].data.as_ref().map_or(0, |t| t.rows());
    Ok(Out::new(v, format!("{id} · {rows}")))
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ShapeArg {
    /// m x + b
    Line,
    /// a x^2 + b x + c
    Quadratic,
    /// a x^3 + b x^2 + c x + d
    Cubic,
    /// a e^(b x)
    Exponential,
    /// a + b ln(x)
    Logarithmic,
    /// a x^b
    Power,
    /// a sin(b x + c) + d
    Sine,
    /// c/(1 + a e^(-b x))
    Logistic,
    /// a x + b y + c, with two predictors
    Plane,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FitArgs {
    /// Any model, such as "y_1 ~ a e^(-b x_1) + c". Symbols not defined in the scene are fitted
    /// and parameters keep their value. A restriction selects rows: "y_1 ~ m x_1 + b {x_1 < 5}".
    model: Option<String>,
    /// Common model, instead of model.
    shape: Option<ShapeArg>,
    /// Table for shape; by default the only one of the scene.
    id: Option<String>,
    /// Predictor columns for shape; by default the first ones.
    x: Option<Vec<String>>,
    /// Fitted column for shape; by default the one after the predictors.
    y: Option<String>,
    /// False only returns the result.
    #[serde(default = "yes")]
    add: bool,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn yes() -> bool {
    true
}

/// Fila que ajusta un modelo habitual.
fn shaped(doc: &Document, m: &Model, s: ShapeArg, a: &FitArgs) -> Result<String, String> {
    let shape = match s {
        ShapeArg::Line => FitShape::Line,
        ShapeArg::Quadratic => FitShape::Quadratic,
        ShapeArg::Cubic => FitShape::Cubic,
        ShapeArg::Exponential => FitShape::Exponential,
        ShapeArg::Logarithmic => FitShape::Logarithmic,
        ShapeArg::Power => FitShape::Power,
        ShapeArg::Sine => FitShape::Sine,
        ShapeArg::Logistic => FitShape::Logistic,
        ShapeArg::Plane => FitShape::Plane,
    };
    let need = if shape == FitShape::Plane { 2 } else { 1 };
    let names = |i: usize| -> Vec<String> {
        let t = doc.expressions[i].data.iter();
        t.flat_map(|t| t.columns())
            .map(|c| c.name.clone())
            .collect()
    };
    let (x, y) = match (&a.x, &a.y) {
        (Some(x), Some(y)) => (x.clone(), y.clone()),
        (x, y) => {
            let i = match &a.id {
                Some(id) => doc.index(id).map_err(fail)?,
                None => {
                    let all: Vec<usize> = (0..doc.expressions.len())
                        .filter(|i| doc.expressions[*i].data.is_some())
                        .collect();
                    match all[..] {
                        [i] => i,
                        [] => return Err("The scene has no table: use import_data first.".into()),
                        _ => {
                            return Err("The scene has several tables: give id, or x and y.".into())
                        }
                    }
                }
            };
            let c = names(i);
            if c.len() <= need {
                return Err(format!("The table needs at least {} columns.", need + 1));
            }
            (
                x.clone().unwrap_or_else(|| c[..need].to_vec()),
                y.clone().unwrap_or_else(|| c[need].clone()),
            )
        }
    };
    if x.len() != need {
        return Err(format!("This model has {need} predictor columns."));
    }
    let x: Vec<&str> = x.iter().map(String::as_str).collect();
    shape
        .row(&y, &x, &|n| m.is_defined(n) || doc.is_taken(n))
        .ok_or_else(|| "Cannot write this model.".into())
}

fn study(k: &Kind) -> Option<&Study> {
    match k {
        Kind::Calc(c) => match &**c {
            Calc::Study(s) if s.op == mathaxis_core::expr::OpKind::Regression => Some(s),
            _ => None,
        },
        _ => None,
    }
}

fn fit_model(c: &Ctx, a: FitArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let m = Model::build(&doc);
    let text = match (&a.model, a.shape) {
        (Some(t), None) => t.trim().to_owned(),
        (None, Some(s)) => shaped(&doc, &m, s, &a)?,
        _ => return Err("Give either model or shape.".into()),
    };
    let k = m.classify_text(&text).map_err(|e| row_error(&text, &e))?;
    let s = study(&k).ok_or("Write the model with ~, such as \"y_1 ~ m x_1 + b\".")?;
    let ctl = control(c, a.timeout_ms);
    let value = known(&doc, &m, &ctl);
    let r = fit::cached(s, &value, &ctl);
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    let f = r
        .as_ref()
        .as_ref()
        .map_err(|e| format!("{text}: {}", en(e)))?;
    let params: Map<String, Value> = f
        .names
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let mut v = json!({ "value": f.values[k] });
            if let Some(e) = &f.errors {
                v["standard_error"] = json!(e[k]);
            }
            (n.to_string(), v)
        })
        .collect();
    let mut v = json!({
        "model": text,
        "parameters": params,
        "points": f.points,
        "converged": f.converged,
    });
    if let Some(x) = f.r2 {
        v["r_squared"] = json!(x);
    }
    if let Some(x) = f.deviation {
        v["residual_standard_error"] = json!(x);
    }
    if f.skipped > 0 {
        v["skipped_rows"] = json!(f.skipped);
    }
    if !f.converged {
        v["warning"] = json!(
            "The fit did not converge: these are the best values found, not a verified minimum."
        );
    } else if f.dependent {
        v["warning"] = json!(
            "The data do not determine every parameter: infinitely many values are equally good."
        );
    }
    if a.add {
        let mut s = c.hub.session.lock();
        let o = Insert::default();
        let (ids, _) = insert(&mut s, std::slice::from_ref(&text), &o, label("fit_model"))?;
        v["id"] = json!(ids.first());
    }
    let short = f.names.iter().zip(&f.values);
    let short: Vec<String> = short
        .map(|(n, x)| format!("{n} ≈ {}", mathaxis_core::num::fmt_sig(*x, 5)))
        .collect();
    Ok(Out::new(v, format!("{text} → {}", short.join(", "))))
}
