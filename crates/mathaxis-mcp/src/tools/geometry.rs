//! Herramientas de geometría: construcciones con nombres y puntos que se mueven.

use super::*;
use mathaxis_core::{
    build::{assemble, taken, Pick},
    document::{RowType, ViewMode},
    drag::{Goal, Handle},
    expr::OpKind,
    parser::parse_expr,
    Command,
};
use serde_json::json;
use std::collections::BTreeSet;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "construct",
            "Construct geometry",
            Effect::Edit,
            "Build geometric objects from points and other objects. Each step names one object and \
             what it is built from: names (\"A\"), ids of rows, coordinates (\"(1, 2)\" or \
             \"(1, 2, 3)\"), numbers or expressions (\"2\", \"r\", \"distance(A, B)\"). Coordinates \
             become named points that can be moved later with move_point; everything built on them \
             follows. Later steps can use the names given in earlier ones. intersect also takes \
             surfaces: rows with an equation in x, y, z, or parametric ones. Example: \
             [{\"object\": \"polygon\", \"from\": [\"(0, 0)\", \"(4, 0)\", \"(1, 3)\"], \"name\": \"T\"}, \
             {\"object\": \"area\", \"from\": [\"T\"]}]. All the steps are one undo step; if one is \
             not valid nothing changes.",
            construct,
        ),
        tool(
            "move_point",
            "Move point",
            Effect::Edit,
            "Move a point as if it were dragged in the window. Its coordinates are rewritten, or \
             the parameters it depends on change; a point on an object stays on it. The answer \
             says where it ended, which may not be exactly where you asked.",
            move_point,
        ),
    ]
}

/// Objetos que se pueden construir.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Object {
    /// From its coordinates.
    Point,
    /// From an object and a number: a point that stays on the object.
    PointOn,
    /// From two points, or from a segment.
    Midpoint,
    /// From a circle, sphere, polygon or solid.
    Center,
    /// From two objects, and optionally which solution (1, 2...).
    Intersect,
    Segment,
    Line,
    Ray,
    /// From a line or plane and a point.
    Perpendicular,
    /// From a line or plane and a point.
    Parallel,
    /// Perpendicular bisector from two points, or angle bisector from three.
    Bisector,
    /// From a circle and a point.
    Tangent,
    /// From center and radius (a number or a point), or three points. In space
    /// add the normal: center, radius, normal.
    Circle,
    Polygon,
    /// From three points, or from a point and a normal.
    Plane,
    /// From center and radius (a number or a point).
    Sphere,
    /// From the centers of its ends and the radius.
    Cylinder,
    /// From the center of its base, the apex and the radius.
    Cone,
    /// From a polygon and a height.
    Prism,
    /// From a polygon and a height or an apex.
    Pyramid,
    /// From its center and the edge length.
    Tetrahedron,
    /// From its center and the edge length.
    Cube,
    /// From its center and the edge length.
    Octahedron,
    /// From its center and the edge length.
    Dodecahedron,
    /// From its center and the edge length.
    Icosahedron,
    /// Between two objects.
    Distance,
    /// From three points (the second is the vertex) or two lines or planes.
    Angle,
    Length,
    Perimeter,
    Area,
    Volume,
    /// From the traced point and the point or parameter that moves.
    Locus,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Step {
    object: Object,
    /// What it is built from, in order.
    #[schemars(length(min = 1, max = 32))]
    from: Vec<Scalar>,
    /// Name of the new object. One is chosen if omitted.
    name: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConstructArgs {
    #[schemars(length(min = 1, max = 50))]
    steps: Vec<Step>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
    /// Name or id of the point.
    point: String,
    /// Destination: x, y and, in space, z.
    #[schemars(length(min = 2, max = 3))]
    to: Vec<f64>,
}

fn op_name(o: Object) -> Option<String> {
    match o {
        Object::Point => None,
        o => Some(format!("{o:?}").to_lowercase()),
    }
}

/// Los datos de un paso: las coordenadas sueltas serán puntos con nombre.
fn picks(s: &Session, step: &Step) -> Result<Vec<Pick>, String> {
    let m = Model::build(s.doc());
    let text: Vec<String> = step.from.iter().map(Scalar::text).collect();
    let tuple = |t: &str| matches!(parse_expr(t, &m.ctx), Ok(Expr::Tuple(_)));
    text.iter()
        .enumerate()
        .map(|(k, t)| {
            if let Ok(i) = s.doc().index(t.trim()) {
                // Un identificador que además es un nombre vale como nombre.
                if !m.is_defined(t.trim()) {
                    return Ok(Pick::Row(s.doc().expressions[i].id.clone()));
                }
            }
            let normal = match step.object {
                Object::Circle => k == 2 && !tuple(&text[1]),
                Object::Plane => k == 1 && text.len() == 2,
                _ => false,
            };
            Ok(if tuple(t) && !normal {
                Pick::Free(t.trim().to_owned())
            } else {
                Pick::Value(t.trim().to_owned())
            })
        })
        .collect()
}

fn construct(c: &Ctx, a: ConstructArgs) -> Res {
    if a.steps.is_empty() || a.steps.len() > 50 {
        return Err("steps must have between 1 and 50 objects.".into());
    }
    let mut session = c.hub.session.lock();
    let mut trial = Session::new((**session.doc()).clone());
    let mut list: Vec<Command> = Vec::new();
    for (n, step) in a.steps.iter().enumerate() {
        let at = |m: String| format!("Step {}: {m}", n + 1);
        let op = op_name(step.object);
        if op.is_none() && step.from.len() != 1 {
            return Err(at(
                "a point is built from one pair or triple, such as \"(1, 2)\".".into(),
            ));
        }
        if let Some(o) = op.as_deref().and_then(OpKind::from_name) {
            let (lo, hi) = o.arity();
            if !(lo..=hi).contains(&step.from.len()) {
                return Err(at(format!("{} takes {lo} to {hi} values.", o.name())));
            }
        }
        let list_of = picks(&trial, step).map_err(at)?;
        let rhs = |a: &[String]| match &op {
            Some(o) => format!("{o}({})", a.join(", ")),
            None => a[0].clone(),
        };
        // Un punto solo es su propia fila.
        let free = op.is_none() && matches!(list_of[..], [Pick::Free(_)]);
        let f: &dyn Fn(&[String]) -> String = &rhs;
        let mut plan =
            assemble(trial.doc(), &list_of, (!free).then_some(f), 1e-9).map_err(|m| at(fail(m)))?;
        if let (Some(name), Some(last)) = (&step.name, plan.rows.last_mut()) {
            let name = canonical(name);
            if taken(trial.doc()).contains(&name) {
                return Err(at(format!("the name \"{name}\" is already in use.")));
            }
            let body = last.split_once('=').map_or("", |x| x.1).trim().to_owned();
            *last = format!("{name} = {body}");
        }
        for row in &plan.rows {
            plan.edits.push(Command::add(row));
        }
        for x in plan.edits {
            trial.execute(x.clone(), "").map_err(|m| at(fail(m)))?;
            list.push(x);
        }
        let m = Model::build(trial.doc());
        if let Some((i, e)) = m
            .rows
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, r)| Some((i, r.error.as_ref()?)))
        {
            // Los errores que ya había no son de este paso.
            let row = &trial.doc().expressions[i];
            if session.doc().index(&row.id).is_err() {
                return Err(at(row_error(&row.input, e)));
            }
        }
    }
    let before: BTreeSet<String> = session
        .doc()
        .expressions
        .iter()
        .map(|r| r.id.clone())
        .collect();
    let empty = Model::build(session.doc()).drawable().next().is_none();
    let blank: Vec<String> = session
        .doc()
        .expressions
        .last()
        .filter(|r| r.kind == RowType::Expression && r.input.trim().is_empty())
        .map(|r| r.id.clone())
        .into_iter()
        .collect();
    session.seal();
    session
        .execute(Command::Batch(list), label("construct"))
        .map_err(fail)?;
    let m = Model::build(session.doc());
    session.amend(|d| {
        if empty && d.view.mode != ViewMode::Split {
            d.view.mode = m.natural_mode(d);
        }
        d.expressions.retain(|r| !blank.contains(&r.id));
    });
    session.seal();
    let doc = session.doc().clone();
    drop(session);
    let m = Model::build(&doc);
    let ctl = control(c, None);
    let rows: Vec<Value> = (0..doc.expressions.len())
        .filter(|i| !before.contains(&doc.expressions[*i].id))
        .map(|i| scene::describe(&doc, &m, i, Some(&ctl)))
        .collect();
    let names: Vec<String> = a.steps.iter().filter_map(|s| op_name(s.object)).collect();
    Ok(Out::new(json!({ "added": rows }), names.join(", ")))
}

fn move_point(c: &Ctx, a: MoveArgs) -> Res {
    if !a.to.iter().all(|x| x.is_finite()) || !(2..=3).contains(&a.to.len()) {
        return Err("to must have two or three finite numbers.".into());
    }
    let mut s = c.hub.session.lock();
    let doc = s.doc().clone();
    let m = Model::build(&doc);
    let name = canonical(&a.point);
    let i = doc
        .index(a.point.trim())
        .ok()
        .or_else(|| {
            m.rows
                .iter()
                .position(|r| r.name.as_deref() == Some(name.as_str()))
        })
        .ok_or_else(|| format!("There is no point named \"{}\".", a.point))?;
    let row = &doc.expressions[i];
    if !matches!(m.rows[i].kind, Kind::Point(_)) {
        return Err(format!("\"{}\" is not a point.", row.input));
    }
    let h = Handle::of(&m, &doc, i).ok_or_else(|| {
        format!(
            "\"{}\" cannot be moved: it is computed from other objects. Move those instead.",
            row.input
        )
    })?;
    if h.dim != a.to.len() {
        return Err(format!("The point has {} coordinates.", h.dim));
    }
    let mut to = [0.0; 3];
    to[..a.to.len()].copy_from_slice(&a.to);
    let size = to.iter().fold(1.0f64, |m, x| m.max(x.abs()));
    if let Some(cmd) = h.drag(&doc, Goal::At(to), 1e-9 * size) {
        s.seal();
        s.execute(cmd, label("move_point")).map_err(fail)?;
        s.seal();
    }
    let now = s.doc().clone();
    drop(s);
    let m = Model::build(&now);
    let at = Handle::of(&m, &now, i).map_or(h.at(), |h| h.at());
    let off = (0..3).map(|k| (at[k] - to[k]).powi(2)).sum::<f64>().sqrt();
    let moved: Vec<Value> = now
        .parameters
        .iter()
        .filter(|p| doc.value(&p.name) != Some(p.value))
        .map(|p| json!({ "name": p.name, "value": p.value }))
        .collect();
    Ok(Out::new(
        json!({
            "point": scene::describe(&now, &m, i, Some(&control(c, None))),
            "position": &at[..h.dim],
            "reached": off <= 1e-6 * size,
            "changed_parameters": moved,
        }),
        format!("{} → {:?}", a.point, &at[..h.dim]),
    ))
}
