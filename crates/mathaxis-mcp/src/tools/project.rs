//! Herramientas de proyecto e historial.

use super::*;
use crate::paths;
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

pub(super) fn show(p: &Path) -> String {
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
