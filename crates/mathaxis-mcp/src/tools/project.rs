//! Herramientas de proyecto, exportación e historial.

use super::*;
use crate::{
    host::{MeshFormat, MeshRequest, MeshSolid, TableRequest},
    paths,
};
use mathaxis_core::{document::Document, examples, project};
use serde_json::json;
use std::path::Path;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "open_project",
            "Open project",
            Effect::Files,
            "Open a .mathaxis project in the window. Refuses to discard unsaved changes unless \
             discard_unsaved is true. It can be undone.",
            open,
        ),
        tool(
            "save_project",
            "Save project",
            Effect::Files,
            "Save the project, to its own file or to a new path.",
            save,
        ),
        tool(
            "load_example",
            "Load example",
            Effect::Files,
            "Open one of the built-in examples, or list them when no id is given.",
            example,
        ),
        tool(
            "export_mesh",
            "Export mesh",
            Effect::Files,
            "Export a surface for 3D printing or other programs. The path decides the format: .stl \
             or .obj. Open surfaces can be thickened or closed with a flat base.",
            mesh,
        ),
        tool(
            "export_data",
            "Export data",
            Effect::Files,
            "Export the values of a curve, surface, matrix, simulation or bifurcation diagram as \
             .csv or .json.",
            data,
        ),
        tool(
            "undo",
            "Undo",
            Effect::Edit,
            "Undo the last changes, made by a client or in the window.",
            undo,
        ),
        tool(
            "redo",
            "Redo",
            Effect::Edit,
            "Redo changes that were undone.",
            redo,
        ),
    ]
}

/// Abre un documento salvo que se pierdan cambios sin guardar.
fn switch(
    c: &Ctx,
    doc: Document,
    file: Option<PathBuf>,
    discard: bool,
    tool: &str,
) -> Result<Value, String> {
    let mut s = c.hub.session.lock();
    if s.is_dirty() && !discard {
        return Err(
            "The open project has unsaved changes. Save it with save_project or pass \
             discard_unsaved: true."
                .into(),
        );
    }
    s.switch(doc, file, label(tool)).map_err(fail)?;
    let d = s.doc();
    Ok(json!({
        "title": d.title,
        "file": s.file(),
        "expressions": d.expressions.iter()
            .map(|r| json!({ "id": r.id, "input": r.input })).collect::<Vec<_>>(),
    }))
}

fn show(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenArgs {
    /// Absolute local path of a .mathaxis file.
    path: String,
    #[serde(default)]
    discard_unsaved: bool,
}

fn open(c: &Ctx, a: OpenArgs) -> Res {
    let p = paths::check(&a.path, &[project::EXTENSION], &c.folders)?;
    let doc = project::load(&p).map_err(fail)?;
    let detail = show(&p);
    let v = switch(c, doc, Some(p), a.discard_unsaved, "open_project")?;
    Ok(Out::new(v, detail))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    /// Absolute local path ending in .mathaxis. By default, the file of the open project.
    path: Option<String>,
    /// Replace an existing file other than the open project.
    #[serde(default)]
    overwrite: bool,
}

fn save(c: &Ctx, a: SaveArgs) -> Res {
    let (doc, file, id) = {
        let s = c.hub.session.lock();
        (s.doc().clone(), s.file(), s.project())
    };
    let target = match (&a.path, &file) {
        (Some(p), _) => p.clone(),
        (None, Some(f)) => f.to_string_lossy().into_owned(),
        (None, None) => return Err("The project has no file yet: give a path.".into()),
    };
    let own = file.as_deref() == Some(Path::new(target.trim()));
    let p = paths::check_new(
        &target,
        &[project::EXTENSION],
        &c.folders,
        a.overwrite || own,
    )?;
    project::save(&p, &doc).map_err(fail)?;
    {
        let mut s = c.hub.session.lock();
        if s.project() == id {
            s.set_file(Some(p.clone()));
            s.mark_saved_as(doc);
        }
    }
    let detail = show(&p);
    Ok(Out::new(json!({ "path": p }), detail))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExampleArgs {
    /// Id of the example. Omit it to get the list.
    id: Option<String>,
    #[serde(default)]
    discard_unsaved: bool,
}

fn example(c: &Ctx, a: ExampleArgs) -> Res {
    let list = || -> Vec<Value> {
        examples::ALL
            .iter()
            .map(|e| json!({ "id": e.id, "name": e.name.text(Lang::En) }))
            .collect()
    };
    let Some(id) = a.id else {
        return Ok(Out::new(json!({ "examples": list() }), ""));
    };
    let Some(e) = examples::find(id.trim()) else {
        let ids: Vec<&str> = examples::ALL.iter().map(|e| e.id).collect();
        return Err(format!(
            "There is no example \"{id}\". Available: {}.",
            ids.join(", ")
        ));
    };
    let v = switch(c, e.document(), None, a.discard_unsaved, "load_example")?;
    Ok(Out::new(v, id))
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SolidArg {
    /// Leave open surfaces open.
    #[default]
    Open,
    /// Give the surface a thickness.
    Thicken,
    /// Close it with walls and a flat base below.
    Base,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MeshArgs {
    /// Row with a surface.
    id: String,
    /// Absolute local path ending in .stl or .obj.
    path: String,
    /// ASCII STL instead of binary.
    #[serde(default)]
    ascii: bool,
    /// Millimetres per unit, 0.001 to 10000; 10 by default.
    scale: Option<f64>,
    /// Cells per side, 16 to 384; 128 by default.
    #[schemars(range(min = 16, max = 384))]
    resolution: Option<usize>,
    #[serde(default)]
    solid: SolidArg,
    /// Thickness of the shell or of the base, in millimetres, 0.1 to 100; 2 by default.
    thickness: Option<f64>,
    /// Part of an endless surface to export, as [[x min, x max], [y min, y max], [z min, z max]].
    /// Finite surfaces are always exported whole in open space. By default, -5 to 5 on each axis.
    region: Option<[[f64; 2]; 3]>,
    #[serde(default)]
    overwrite: bool,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn mesh(c: &Ctx, a: MeshArgs) -> Res {
    let p = paths::check_new(&a.path, &["stl", "obj"], &c.folders, a.overwrite)?;
    let obj = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj"));
    let r = MeshRequest {
        format: match (obj, a.ascii) {
            (true, _) => MeshFormat::Obj,
            (false, true) => MeshFormat::StlAscii,
            (false, false) => MeshFormat::StlBinary,
        },
        scale: a.scale.unwrap_or(10.0),
        cells: a.resolution.unwrap_or(128),
        solid: match a.solid {
            SolidArg::Open => MeshSolid::Open,
            SolidArg::Thicken => MeshSolid::Thicken,
            SolidArg::Base => MeshSolid::Base,
        },
        thickness: a.thickness.unwrap_or(2.0),
        region: a.region,
    };
    if !(16..=384).contains(&r.cells)
        || !(1e-3..=1e4).contains(&r.scale)
        || !(0.1..=100.0).contains(&r.thickness)
    {
        return Err(
            "Out of range: resolution 16 to 384, scale 0.001 to 10000, thickness 0.1 to \
                    100."
                .into(),
        );
    }
    let sound = |r: &[f64; 2]| r[0].is_finite() && r[1].is_finite() && r[0] < r[1];
    if a.region.is_some_and(|r| !r.iter().all(sound)) {
        return Err("Each interval of region must be [min, max] with min < max.".into());
    }
    let doc = c.hub.session.lock().doc().clone();
    let row = doc.index(&a.id).map_err(fail)?;
    let ctl = control(c, a.timeout_ms);
    let m = c.host.mesh(&doc, row, &r, &ctl)?;
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    project::write_atomic(&p, &m.bytes).map_err(fail)?;
    let detail = format!("{} · {}", show(&p), m.triangles);
    let mut v = json!({
        "path": p, "bytes": m.bytes.len(), "triangles": m.triangles,
        "size_mm": m.size, "watertight": m.watertight,
    });
    if let Some(r) = m.region {
        v["region"] = json!(r);
    }
    Ok(Out::new(v, detail))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DataArgs {
    /// Row with a curve, surface, matrix or dynamic system. It may be omitted if the scene has
    /// only one system.
    id: Option<String>,
    /// Absolute local path ending in .csv or .json.
    path: String,
    /// Start of the sampled interval of an explicit curve; -5 by default.
    from: Option<f64>,
    /// End of the sampled interval of an explicit curve; 5 by default.
    to: Option<f64>,
    /// Samples of a curve, or per side of a surface, 2 to 1000; 101 by default.
    #[schemars(range(min = 2, max = 1000))]
    samples: Option<usize>,
    #[serde(default)]
    overwrite: bool,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn data(c: &Ctx, a: DataArgs) -> Res {
    let p = paths::check_new(&a.path, &["csv", "json"], &c.folders, a.overwrite)?;
    let (from, to) = (a.from.unwrap_or(-5.0), a.to.unwrap_or(5.0));
    let rows = a.samples.unwrap_or(101);
    if !(from.is_finite() && to.is_finite() && from < to) || !(2..=1000).contains(&rows) {
        return Err("from must be less than to, and samples must be 2 to 1000.".into());
    }
    let doc = c.hub.session.lock().doc().clone();
    let row = match &a.id {
        Some(id) => Some(doc.index(id).map_err(fail)?),
        None => None,
    };
    let ctl = control(c, a.timeout_ms);
    let r = TableRequest {
        row,
        from,
        to,
        rows,
    };
    let t = c.host.table(&doc, &r, &ctl)?;
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    let json_file = p
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let text = if json_file { t.to_json() } else { t.to_csv() };
    project::write_atomic(&p, text.as_bytes()).map_err(fail)?;
    let detail = format!("{} · {}", show(&p), t.rows.len());
    Ok(Out::new(
        json!({ "path": p, "columns": t.columns, "rows": t.rows.len() }),
        detail,
    ))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StepsArgs {
    /// Number of steps, 1 to 100; 1 by default.
    #[schemars(range(min = 1, max = 100))]
    steps: Option<usize>,
}

fn history(c: &Ctx, a: &StepsArgs, back: bool) -> Res {
    let n = a.steps.unwrap_or(1);
    if !(1..=100).contains(&n) {
        return Err("steps must be between 1 and 100.".into());
    }
    let mut s = c.hub.session.lock();
    let mut done = Vec::new();
    for _ in 0..n {
        match if back { s.undo() } else { s.redo() } {
            Some(l) => done.push(l),
            None => break,
        }
    }
    if done.is_empty() {
        return Err(format!(
            "There is nothing to {}.",
            if back { "undo" } else { "redo" }
        ));
    }
    let detail = done.join(", ");
    Ok(Out::new(
        json!({
            "steps": done,
            "can_undo": s.can_undo().is_some(),
            "can_redo": s.can_redo().is_some(),
        }),
        detail,
    ))
}

fn undo(c: &Ctx, a: StepsArgs) -> Res {
    history(c, &a, true)
}

fn redo(c: &Ctx, a: StepsArgs) -> Res {
    history(c, &a, false)
}
