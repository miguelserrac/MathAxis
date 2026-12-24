//! Herramientas de la escena: filas y parámetros.

use super::*;
use mathaxis_core::{
    colormap::Colormap,
    document::{AngleUnit, Animation, Dash, Document, Fill, ParamPatch, RowType, Style, ViewMode},
    model::tint,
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
             \"y' = -x\", \"x(0) = 1\". Lists give families: \"y = k x for k = 1...5\", \"[n^2 for n = 1...10]\", \
             \"randn(100)\". Recursive sequences are \"a_{n+1} = 0.5 a_n + 1\" with \"a_0 = 1\". Rows \
             that start with \"complex:\" use i and z: \"complex: w = (z^2 - 1)/(z^2 + 1)\" is \
             coloured by domain, and \"complex: mandelbrot(z^2 + c)\", \"complex: julia(z^2 - 0.8)\" and \
             \"complex: newton(z^3 - 1)\" are fractals. Partial differential equations start with \
             \"pde:\", as in solve_pde. LaTeX is accepted too. Undefined symbols become parameters with \
             a slider. If any row is invalid nothing is added and the error says why.",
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
        tool(
            "set_clock",
            "Set global clock",
            Effect::Edit,
            "Control the global time t, a parameter that advances `speed` units per second and \
             never ends. Any formula that uses t moves with it, e.g. y = sin(x - t).",
            set_clock,
        ),
        tool(
            "set_angle_unit",
            "Set angle unit",
            Effect::Edit,
            "Choose radians (the default) or degrees for the trigonometric functions of the whole \
             project. In degrees sin(30) is 1/2 and asin(1) is 90. Rows starting with `complex:` \
             always use radians.",
            set_angle_unit,
        ),
        tool(
            "to_latex",
            "Rows as LaTeX",
            Effect::Read,
            "Write rows and their results in LaTeX, ready to paste in a document. Rows can also \
             be added or changed in LaTeX: add_expression and update_expression accept inputs \
             such as \\frac{x^2}{2} or \\int_0^1 x\\,dx.",
            to_latex,
        ),
        tool(
            "resample",
            "New random sample",
            Effect::Edit,
            "Change the seed of the project, so that random(n) and randn(n) without their own seed \
             give another sample. Samples are reproducible: the same seed gives the same numbers.",
            resample,
        ),
    ]
}

fn latex_rows(t: &str) -> Option<Vec<String>> {
    mathaxis_core::latex::read(t)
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

/// Every map but `balance` and `relief`, which have a neutral middle, goes from dark to light.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum MapArg {
    Ember,
    Viridis,
    Cividis,
    Magma,
    Gray,
    Balance,
    /// Blue, gray and burnt orange.
    Relief,
}

impl From<MapArg> for Colormap {
    fn from(m: MapArg) -> Colormap {
        match m {
            MapArg::Ember => Colormap::Ember,
            MapArg::Viridis => Colormap::Viridis,
            MapArg::Cividis => Colormap::Cividis,
            MapArg::Magma => Colormap::Magma,
            MapArg::Gray => Colormap::Gray,
            MapArg::Balance => Colormap::Balance,
            MapArg::Relief => Colormap::Relief,
        }
    }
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
    /// Text anchored to the object in the view. What is between `$` is typeset as a formula and
    /// what is between braces is replaced by its value: "Area $a^2$ = {a^2}". Empty to remove.
    caption: Option<String>,
    /// Place of the caption along a curve, 0 to 1.
    caption_position: Option<f64>,
    /// Colour each point of a surface or solid by a value: `height`, `curvature` (Gaussian),
    /// `mean_curvature`, or any expression of x, y, z, the parameters and the variables of a
    /// parametric surface, such as "x^2 + y^2". An empty string returns to the plain colour.
    color_by: Option<String>,
    /// Values at both ends of the colour scale; null adapts it to what is seen.
    #[serde(deserialize_with = "present")]
    #[schemars(with = "Option<[f64; 2]>")]
    color_range: Option<Option<[f64; 2]>>,
    /// Colours of `color_by`, of a fractal or of a colour map.
    colormap: Option<MapArg>,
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

/// Distingue un campo nulo de uno que falta.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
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
        set!(width => width, opacity => opacity, contours => contours, projected_contours => projected,
             contour_count => contour_count, grid => grid, arrow_density => density,
             arrows => arrows, streamlines => streamlines, trail => trail, flow => flow, label => label,
             progress => progress, svd_steps => svd);
        if let Some(t) = &self.caption {
            s.caption = t.trim().into();
        }
        if let Some(x) = self.caption_position {
            s.caption_at = x;
        }
        if let Some(on) = self.color_by_height {
            s.by_height = on;
            s.tint.clear();
        }
        if let Some(t) = &self.color_by {
            s.by_height = t.trim() == tint::HEIGHT;
            s.tint = if s.by_height {
                String::new()
            } else {
                t.trim().into()
            };
        }
        if let Some(r) = self.color_range {
            if r.is_some_and(|r| !(r[0].is_finite() && r[1].is_finite() && r[0] < r[1])) {
                return Err("color_range must be [min, max] with min < max, or null.".into());
            }
            s.tint_range = r;
        }
        if let Some(m) = self.colormap {
            s.colormap = m.into();
        }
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
    /// Never ends: advances `speed` units per second.
    Clock,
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
    if let Some(Err(e)) = row.style.paint().map(|t| m.tint(&r.kind, t)) {
        v["color_error"] = json!(en(&e));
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
            "saved_views": doc.views.iter().map(|v| &v.name).collect::<Vec<_>>(),
            "simulations": doc.simulations,
            "angle_unit": doc.angles,
            "seed": doc.seed,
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
    let mut a = a;
    if matches!(a.kind, RowKind::Expression) {
        a.inputs = a
            .inputs
            .into_iter()
            .flat_map(|t| latex_rows(&t).unwrap_or_else(|| vec![t]))
            .collect();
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
            let input = match row.is_expression().then(|| latex_rows(t)).flatten() {
                Some(l) if l.len() == 1 => l[0].clone(),
                Some(_) => return Err("input has several equations; give one.".into()),
                None => t.trim().to_owned(),
            };
            list.push(Command::Edit {
                id: a.id.clone(),
                input,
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

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ClockArgs {
    /// Start or pause it. Unchanged if omitted.
    playing: Option<bool>,
    /// Current time.
    time: Option<f64>,
    /// Units of t per second.
    speed: Option<f64>,
}

fn set_clock(c: &Ctx, a: ClockArgs) -> Res {
    if a.playing.is_none() && a.time.is_none() && a.speed.is_none() {
        return Err("Give at least one of playing, time or speed.".into());
    }
    let doc = c.hub.session.lock().doc().clone();
    let was = c.hub.animated.lock().contains_key("t");
    let old = doc.param("t").map_or(0.0, |p| p.min);
    let patch = ParamPatch {
        value: a.time,
        // El tiempo puede empezar antes de cero si se pide.
        min: a.time.filter(|t| *t < old),
        speed: a.speed,
        animation: Some(Animation::Clock),
        ..Default::default()
    };
    let (n, cmd) = with_param(&doc, "t", patch)?;
    c.hub.set_animated(&n, false);
    let doc = edit(c, cmd, "set_clock");
    // Se retoma desde el valor nuevo, o como estaba si ha fallado.
    let on = if doc.is_ok() {
        a.playing.unwrap_or(was)
    } else {
        was
    };
    c.hub.set_animated(&n, on);
    let doc = doc?;
    Ok(Out::new(
        json!({ "clock": param_json(&doc, &n), "playing": on }),
        format!("t {}", if on { "▶" } else { "■" }),
    ))
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum UnitArg {
    Radians,
    Degrees,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UnitArgs {
    unit: UnitArg,
}

fn set_angle_unit(c: &Ctx, a: UnitArgs) -> Res {
    let unit = match a.unit {
        UnitArg::Radians => AngleUnit::Radians,
        UnitArg::Degrees => AngleUnit::Degrees,
    };
    let doc = edit(c, Command::SetAngles(unit), "set_angle_unit")?;
    let detail = match unit {
        AngleUnit::Radians => "radians",
        AngleUnit::Degrees => "degrees",
    };
    Ok(Out::new(json!({ "angle_unit": doc.angles }), detail))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SeedArgs {
    /// Seed to use. The next one by default.
    seed: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LatexArgs {
    /// Rows to write. Every expression by default.
    #[serde(default)]
    ids: Vec<String>,
    /// Include the results of each row.
    #[serde(default = "yes")]
    results: bool,
}

fn to_latex(c: &Ctx, a: LatexArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let m = Model::build(&doc);
    let rows: Vec<usize> = if a.ids.is_empty() {
        let some = |i: &usize| {
            let r = &doc.expressions[*i];
            r.is_expression() && !r.input.trim().is_empty()
        };
        (0..doc.expressions.len()).filter(some).collect()
    } else {
        let find = |id: &String| doc.index(id).map_err(fail);
        a.ids.iter().map(find).collect::<Result<_, _>>()?
    };
    let value = known(&doc, &m, &c.ctl);
    let list: Vec<Value> = rows
        .iter()
        .map(|&i| {
            let (row, r) = (&doc.expressions[i], &m.rows[i]);
            let ready = a.results && r.error.is_none() && r.missing.is_empty();
            let found = ready
                .then(|| mathaxis_numeric::answer::answer(&r.kind, r.decimals, &value, &c.ctl));
            let found = found.flatten().and_then(Result::ok);
            let (latex, results) = c.host.latex(&m, &row.input, found.as_ref());
            let mut v = json!({ "id": row.id, "input": row.input, "latex": latex });
            if !results.is_empty() {
                v["results"] = json!(results);
            }
            v
        })
        .collect();
    let n = list.len();
    Ok(Out::new(json!({ "rows": list }), format!("{n}")))
}

fn resample(c: &Ctx, a: SeedArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let seed = a.seed.unwrap_or(doc.seed.wrapping_add(1));
    let doc = edit(c, Command::SetSeed(seed), "resample")?;
    let used = Model::build(&doc).sampled;
    let mut v = json!({ "seed": doc.seed });
    if !used {
        v["note"] = "No row uses random or randn without its own seed.".into();
    }
    Ok(Out::new(v, format!("seed {seed}")))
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
            AnimationArg::Clock => Animation::Clock,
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
