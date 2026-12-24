//! Herramientas de la escena: filas y parámetros.

use super::*;
use mathaxis_core::{
    document::{Animation, Dash, Document, Fill, ParamPatch, RowType, Style, ViewMode},
    Command,
};
use serde_json::json;
use std::collections::BTreeMap;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "get_scene",
            "Get scene",
            Effect::Read,
            "Describe everything open in the MathAxis window: expressions with their ids, kinds, \
             errors and computed results, parameters, view, simulations and project file. Call it \
             first to learn the ids used by the other tools.",
            get_scene,
        ),
        tool(
            "add_expression",
            "Add expressions",
            Effect::Edit,
            "Add one or more rows to the scene; they are drawn at once. Syntax examples: \
             \"z = a sin(x) cos(y)\", \"r = 1 + cos(θ)\", \"x^2 + y^2 + z^2 = 9\", \
             \"(cos(t), sin(t), t/4), t = 0..6pi\", \"f(x) = x^3 - 3x\", \"y > x^2\", \
             \"F(x, y, z) = (-y, x, 0.2)\", \"A = [[2, 1], [1, 3]]\", \"eig(A)\", \
             \"segment(A, B)\", \"circle(C, r)\", \"integral(sin(x), x, 0, pi)\", \"tangentplane(f, 1, 0)\", \"revolve(sqrt(x), 0, 4, x)\". \
             A system of differential equations is several rows sent together: \"x' = y\", \
             \"y' = -x\", \"x(0) = 1\". Undefined symbols become parameters with a slider. If any \
             row is invalid nothing is added and the error says why.",
            add,
        ),
        tool(
            "update_expression",
            "Update expression",
            Effect::Edit,
            "Change the text, color, style or position of a row.",
            update,
        ),
        tool(
            "remove_expression",
            "Remove expressions",
            Effect::Edit,
            "Remove rows and the parameters that nothing else uses. It can be undone.",
            remove,
        ),
        tool(
            "set_visibility",
            "Show or hide expressions",
            Effect::Edit,
            "Show or hide rows. Hiding a folder hides its contents.",
            visibility,
        ),
        tool(
            "set_parameter",
            "Set parameter",
            Effect::Edit,
            "Set the value or the slider range of a parameter. The picture updates live without \
             recompiling. Creates the parameter if it does not exist.",
            set_parameter,
        ),
        tool(
            "animate_parameter",
            "Animate parameter",
            Effect::Edit,
            "Start or stop the animation of a parameter between its minimum and maximum. At speed \
             1 it covers the whole range in 10 seconds.",
            animate,
        ),
    ]
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SceneArgs {
    /// Include the results of calculation rows. They may take a few seconds.
    #[serde(default = "yes")]
    include_results: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum RowKind {
    #[default]
    Expression,
    /// Plain text.
    Note,
    /// Groups other rows.
    Folder,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddArgs {
    /// Rows to add, in order. Equations of one system must go together.
    #[schemars(length(min = 1, max = 50))]
    inputs: Vec<String>,
    #[serde(default)]
    kind: RowKind,
    /// Zero-based position in the list. Appended at the end by default.
    index: Option<usize>,
    /// Id of the folder that will contain the rows.
    folder: Option<String>,
    /// Color as #RRGGBB. Chosen in turn from the palette by default.
    color: Option<String>,
    /// Aspect of the new rows.
    style: Option<StylePatch>,
    /// Create a slider parameter for each undefined symbol.
    #[serde(default = "yes")]
    create_parameters: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum FillArg {
    Solid,
    Mesh,
    Translucent,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DashArg {
    Solid,
    Dashed,
    Dotted,
}

/// Only the given fields change.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
struct StylePatch {
    /// Line width in pixels, 0.5 to 12.
    width: Option<f32>,
    dash: Option<DashArg>,
    /// Aspect of a surface.
    fill: Option<FillArg>,
    /// Opacity of translucent surfaces and regions, 0 to 1.
    opacity: Option<f32>,
    color_by_height: Option<bool>,
    /// Contour lines on the surface.
    contours: Option<bool>,
    /// Contour lines projected on the base of the box.
    projected_contours: Option<bool>,
    contour_count: Option<u32>,
    /// Grid lines on the surface.
    grid: Option<bool>,
    /// Arrows per side of a vector field.
    arrow_density: Option<u32>,
    arrows: Option<bool>,
    streamlines: Option<bool>,
    /// Leave a trail when the object moves.
    trail: Option<bool>,
    /// Animated particles carried by a vector field.
    flow: Option<bool>,
    label: Option<bool>,
    /// Progress of a linear transformation, from the identity (0) to the matrix (1).
    progress: Option<f32>,
    /// Show a linear transformation as the three steps of its SVD.
    svd_steps: Option<bool>,
    /// Limits that cut the object, as {"x": [min, max]}: x, y, z or the names of its
    /// parameters. null removes one.
    domain: Option<BTreeMap<String, Option<[f64; 2]>>>,
}

impl StylePatch {
    fn apply(&self, s: &mut Style) -> Result<(), String> {
        for (k, r) in self.domain.iter().flatten() {
            match r {
                Some(r) if !(r[0].is_finite() && r[1].is_finite() && r[0] < r[1]) => {
                    return Err(format!("domain.{k} must be [min, max] with min < max."))
                }
                Some(r) => s.domain.insert(k.clone(), *r),
                None => s.domain.remove(k),
            };
        }
        macro_rules! set {
            ($($from:ident => $to:ident),*) => { $(if let Some(x) = self.$from { s.$to = x; })* };
        }
        set!(width => width, opacity => opacity, color_by_height => by_height,
             contours => contours, projected_contours => projected,
             contour_count => contour_count, grid => grid, arrow_density => density,
             arrows => arrows, streamlines => streamlines, trail => trail, flow => flow, label => label,
             progress => progress, svd_steps => svd);
        if let Some(d) = self.dash {
            s.dash = match d {
                DashArg::Solid => Dash::Solid,
                DashArg::Dashed => Dash::Dashed,
                DashArg::Dotted => Dash::Dotted,
            };
        }
        if let Some(f) = self.fill {
            s.fill = match f {
                FillArg::Solid => Fill::Solid,
                FillArg::Mesh => Fill::Mesh,
                FillArg::Translucent => Fill::Translucent,
            };
        }
        Ok(())
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateArgs {
    id: String,
    /// New text of the row.
    input: Option<String>,
    /// Color as #RRGGBB.
    color: Option<String>,
    style: Option<StylePatch>,
    /// Move the row before this one; an empty string moves it to the end.
    before: Option<String>,
    /// Folder that contains the row; an empty string takes it out.
    folder: Option<String>,
    /// Create a slider parameter for each undefined symbol.
    #[serde(default = "yes")]
    create_parameters: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdsArgs {
    #[schemars(length(min = 1))]
    ids: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VisibilityArgs {
    #[schemars(length(min = 1))]
    ids: Vec<String>,
    visible: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ParamArgs {
    /// Name, such as a, ρ or m_1.
    name: String,
    value: Option<f64>,
    min: Option<f64>,
    max: Option<f64>,
    /// Slider step; 0 is continuous.
    step: Option<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AnimationArg {
    /// Back to the minimum after the maximum.
    Loop,
    /// Back and forth.
    Bounce,
    Once,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AnimateArgs {
    name: String,
    /// False stops the animation.
    #[serde(default = "yes")]
    playing: bool,
    mode: Option<AnimationArg>,
    speed: Option<f64>,
    min: Option<f64>,
    max: Option<f64>,
}

/// Descripción de una fila.
pub(super) fn describe(doc: &Document, m: &Model, i: usize, results: Option<&Control>) -> Value {
    let (row, r) = (&doc.expressions[i], &m.rows[i]);
    let mut v = json!({
        "id": row.id,
        "input": row.input,
        "kind": match row.kind {
            RowType::Note => "note",
            RowType::Folder => "folder",
            RowType::Table => "table",
            RowType::Expression => kind_name(&r.kind),
        },
        "visible": row.visible,
        "color": row.color,
    });
    if let Some(t) = &row.data {
        v["table"] = data::table_json(t);
    }
    if let Some(f) = &row.folder {
        v["folder"] = json!(f);
    }
    if row.style != Style::default() {
        v["style"] = json!(row.style);
    }
    if let Some(n) = &r.name {
        v["name"] = json!(&**n);
    }
    if let Some(e) = &r.error {
        v["error"] = json!({ "message": en(&e.msg), "character": e.pos + 1 });
    }
    if !r.missing.is_empty() {
        v["undefined_symbols"] = json!(r.missing.iter().map(|s| &**s).collect::<Vec<_>>());
    }
    if let (Some(ctl), true, true) = (results, r.error.is_none(), r.missing.is_empty()) {
        let value = known(doc, m, ctl);
        match mathaxis_numeric::answer::answer(&r.kind, r.decimals, &value, ctl) {
            Some(Ok(a)) => v["result"] = calc::answer_json(&a),
            Some(Err(e)) => v["error"] = json!({ "message": en(&e) }),
            None => {}
        }
    }
    v
}

fn rows_json(doc: &Document, ids: &[String], ctl: &Control) -> Vec<Value> {
    let m = Model::build(doc);
    ids.iter()
        .filter_map(|id| doc.index(id).ok())
        .map(|i| describe(doc, &m, i, Some(ctl)))
        .collect()
}

fn get_scene(c: &Ctx, a: SceneArgs) -> Res {
    let (doc, file, dirty, undo, redo) = {
        let s = c.hub.session.lock();
        (
            s.doc().clone(),
            s.file(),
            s.is_dirty(),
            s.can_undo().is_some(),
            s.can_redo().is_some(),
        )
    };
    let moving: Vec<String> = c.hub.animated.lock().keys().cloned().collect();
    let m = Model::build(&doc);
    let ctl = control(c, None);
    let rows: Vec<Value> = (0..doc.expressions.len())
        .map(|i| describe(&doc, &m, i, a.include_results.then_some(&ctl)))
        .collect();
    let params: Vec<Value> = doc
        .parameters
        .iter()
        .map(|p| {
            json!({
                "name": p.name, "value": p.value, "min": p.min, "max": p.max, "step": p.step,
                "animation": p.animation, "speed": p.speed, "playing": moving.contains(&p.name),
            })
        })
        .collect();
    let n = rows.len();
    Ok(Out::new(
        json!({
            "title": doc.title,
            "file": file,
            "unsaved_changes": dirty,
            "expressions": rows,
            "parameters": params,
            "view": doc.view,
            "simulations": doc.simulations,
            "can_undo": undo,
            "can_redo": redo,
        }),
        format!("{n}"),
    ))
}

fn add(c: &Ctx, a: AddArgs) -> Res {
    if a.inputs.is_empty() || a.inputs.len() > 50 {
        return Err("inputs must have between 1 and 50 rows.".into());
    }
    let o = Insert {
        kind: match a.kind {
            RowKind::Expression => RowType::Expression,
            RowKind::Note => RowType::Note,
            RowKind::Folder => RowType::Folder,
        },
        index: a.index,
        folder: a.folder,
        color: a.color,
        parameters: a.create_parameters,
    };
    if let Some(p) = &a.style {
        p.apply(&mut Style::default())?;
    }
    let (doc, ids, made) = {
        let mut s = c.hub.session.lock();
        check_folder(s.doc(), o.folder.as_deref())?;
        let blank = blank_row(s.doc()).filter(|_| o.index.is_none());
        let empty = Model::build(s.doc()).drawable().next().is_none();
        let (ids, made) = insert(&mut s, &a.inputs, &o, label("add_expression"))?;
        // Se unen al mismo paso de deshacer.
        let m = Model::build(s.doc());
        s.amend(|d| {
            // El primer objeto decide si se ve en el plano o en el espacio.
            if empty && m.drawable().next().is_some() && d.view.mode != ViewMode::Split {
                d.view.mode = m.natural_mode(d);
            }
            if let Some(b) = &blank {
                d.expressions.retain(|r| r.id != *b);
            }
            if let Some(p) = &a.style {
                for r in d.expressions.iter_mut().filter(|r| ids.contains(&r.id)) {
                    // Ya se ha comprobado antes de añadir nada.
                    let _ = p.apply(&mut r.style);
                    r.style.sanitize();
                }
            }
        });
        (s.doc().clone(), ids, made)
    };
    let rows = rows_json(&doc, &ids, &control(c, None));
    Ok(Out::new(
        json!({ "added": rows, "created_parameters": made }),
        a.inputs.join("; "),
    ))
}

/// La fila vacía del final, que se aprovecha al añadir otras.
fn blank_row(doc: &Document) -> Option<String> {
    let r = doc.expressions.last()?;
    (r.is_expression() && r.input.trim().is_empty()).then(|| r.id.clone())
}

fn check_folder(doc: &Document, id: Option<&str>) -> Result<(), String> {
    match id {
        None => Ok(()),
        Some(id) => match doc.row(id) {
            Ok(r) if r.kind == RowType::Folder => Ok(()),
            _ => Err(format!("\"{id}\" is not a folder.")),
        },
    }
}

fn update(c: &Ctx, a: UpdateArgs) -> Res {
    let doc = {
        let mut s = c.hub.session.lock();
        let row = s.doc().row(&a.id).map_err(fail)?.clone();
        let mut list = Vec::new();
        if let Some(t) = &a.input {
            list.push(Command::Edit {
                id: a.id.clone(),
                input: t.trim().to_owned(),
            });
        }
        if let Some(color) = a.color {
            list.push(Command::SetColor {
                id: a.id.clone(),
                color,
            });
        }
        if let Some(p) = &a.style {
            let mut style = row.style.clone();
            p.apply(&mut style)?;
            list.push(Command::SetStyle {
                id: a.id.clone(),
                style,
            });
        }
        if a.before.is_some() || a.folder.is_some() {
            let some = |x: &Option<String>| x.clone().filter(|x| !x.is_empty());
            let folder = match &a.folder {
                Some(_) => some(&a.folder),
                None => row.folder.clone(),
            };
            check_folder(s.doc(), folder.as_deref())?;
            let before = match &a.before {
                Some(_) => some(&a.before),
                // Sin indicar sitio conserva el que tenía.
                None => {
                    let i = s.doc().index(&a.id).map_err(fail)?;
                    s.doc().expressions.get(i + 1).map(|r| r.id.clone())
                }
            };
            if let Some(b) = &before {
                s.doc().row(b).map_err(fail)?;
            }
            list.push(Command::Move {
                id: a.id.clone(),
                before,
                folder,
            });
        }
        if list.is_empty() {
            return Err("Nothing to change: give input, color, style, before or folder.".into());
        }
        let cmd = Command::Batch(list);
        if let Some(t) = &a.input {
            let mut trial = Session::new((**s.doc()).clone());
            trial.execute(cmd.clone(), "").map_err(fail)?;
            if let Some(e) = Model::build(trial.doc())
                .row(&a.id)
                .and_then(|r| r.error.as_ref())
            {
                return Err(row_error(t, e));
            }
        }
        s.seal();
        s.execute(cmd, label("update_expression")).map_err(fail)?;
        if a.create_parameters {
            s.define_missing(Some(&a.id));
        }
        s.seal();
        s.doc().clone()
    };
    let rows = rows_json(&doc, std::slice::from_ref(&a.id), &control(c, None));
    let detail = a.input.unwrap_or(a.id);
    Ok(Out::new(json!({ "updated": rows }), detail))
}

/// Ejecuta un cambio en su propio paso de deshacer.
pub(super) fn edit(c: &Ctx, cmd: Command, tool: &str) -> Result<Arc<Document>, String> {
    let mut s = c.hub.session.lock();
    s.seal();
    s.execute(cmd, label(tool)).map_err(fail)?;
    s.seal();
    Ok(s.doc().clone())
}

fn remove(c: &Ctx, a: IdsArgs) -> Res {
    let detail = a.ids.join(", ");
    let ids = a.ids.clone();
    let doc = edit(c, Command::Remove { ids: a.ids }, "remove_expression")?;
    let left = doc.expressions.len();
    Ok(Out::new(
        json!({ "removed": ids, "remaining_expressions": left }),
        detail,
    ))
}

fn visibility(c: &Ctx, a: VisibilityArgs) -> Res {
    let detail = format!("{} → {}", a.ids.join(", "), a.visible);
    let ids = a.ids.clone();
    let cmd = Command::SetVisible {
        ids: a.ids,
        visible: a.visible,
    };
    edit(c, cmd, "set_visibility")?;
    Ok(Out::new(
        json!({ "ids": ids, "visible": a.visible }),
        detail,
    ))
}

fn param_json(doc: &Document, name: &str) -> Value {
    doc.param(name).map_or(Value::Null, |p| json!(p))
}

/// Nombre canónico, creando el parámetro si hace falta.
pub(super) fn with_param(
    doc: &Document,
    name: &str,
    patch: ParamPatch,
) -> Result<(String, Command), String> {
    let n = canonical(name);
    let set = Command::SetParam {
        name: n.clone(),
        patch,
    };
    if doc.param(&n).is_some() {
        return Ok((n, set));
    }
    if Model::build(doc).is_defined(&n) {
        return Err(format!(
            "\"{n}\" is defined by an expression; use update_expression to change it."
        ));
    }
    let list = vec![Command::AddParams(vec![n.clone()]), set];
    Ok((n, Command::Batch(list)))
}

fn set_parameter(c: &Ctx, a: ParamArgs) -> Res {
    if [a.value, a.min, a.max, a.step].iter().all(Option::is_none) {
        return Err("Give at least one of value, min, max or step.".into());
    }
    let patch = ParamPatch {
        value: a.value,
        min: a.min,
        max: a.max,
        step: a.step,
        ..Default::default()
    };
    let doc = c.hub.session.lock().doc().clone();
    let (n, cmd) = with_param(&doc, &a.name, patch)?;
    // Mientras se anima, el valor escrito duraría un solo fotograma.
    if a.value.is_some() {
        c.hub.set_animated(&n, false);
    }
    let doc = edit(c, cmd, "set_parameter")?;
    let v = param_json(&doc, &n);
    let detail = format!("{n} = {}", v["value"]);
    Ok(Out::new(json!({ "parameter": v }), detail))
}

fn animate(c: &Ctx, a: AnimateArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let patch = ParamPatch {
        min: a.min,
        max: a.max,
        speed: a.speed,
        animation: a.mode.map(|m| match m {
            AnimationArg::Loop => Animation::Loop,
            AnimationArg::Bounce => Animation::Bounce,
            AnimationArg::Once => Animation::Once,
        }),
        ..Default::default()
    };
    let (n, cmd) = with_param(&doc, &a.name, patch)?;
    let doc = edit(c, cmd, "animate_parameter")?;
    c.hub.set_animated(&n, a.playing);
    let detail = format!("{n} {}", if a.playing { "▶" } else { "■" });
    Ok(Out::new(
        json!({ "parameter": param_json(&doc, &n), "playing": a.playing }),
        detail,
    ))
}
