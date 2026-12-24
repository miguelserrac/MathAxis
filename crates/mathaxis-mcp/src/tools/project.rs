//! Herramientas de proyecto e historial.

use super::*;
use crate::{hub::MAX_PROJECTS, paths};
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
            "new_project",
            "New project",
            Effect::Files,
            "Start an empty project in its own tab and show it. The others stay open.",
            fresh,
        ),
        tool(
            "list_projects",
            "List open projects",
            Effect::Read,
            "List the projects open in tabs. Every other tool works on the active one.",
            projects,
        ),
        tool(
            "switch_project",
            "Switch project",
            Effect::Files,
            "Show another open project, by its index in list_projects.",
            show_project,
        ),
        tool(
            "close_project",
            "Close project",
            Effect::Files,
            "Close an open project, the active one by default. Refuses to lose unsaved changes \
             unless discard_unsaved is true.",
            close,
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
    (discard, new_tab): (bool, bool),
    tool: &str,
) -> Result<Value, String> {
    if new_tab {
        let mut doc = doc;
        doc.validate().map_err(fail)?;
        let mut s = Session::default();
        s.open(doc, file);
        add_tab(c, s)?;
        return Ok(brief(&c.hub.session.lock()));
    }
    let mut s = c.hub.session.lock();
    if s.is_dirty() && !discard {
        return Err(
            "The open project has unsaved changes. Save it with save_project or pass \
             discard_unsaved: true, or new_tab: true to keep it open."
                .into(),
        );
    }
    s.switch(doc, file, label(tool)).map_err(fail)?;
    Ok(brief(&s))
}

fn brief(s: &Session) -> Value {
    let d = s.doc();
    json!({
        "title": d.title,
        "file": s.file(),
        "expressions": d.expressions.iter()
            .map(|r| json!({ "id": r.id, "input": r.input })).collect::<Vec<_>>(),
    })
}

/// Abre una sesión en una pestaña nueva, sin tocar las demás.
fn add_tab(c: &Ctx, s: Session) -> Result<(), String> {
    if !c.hub.add_project(s) {
        return Err(format!(
            "There are already {MAX_PROJECTS} projects open: close one first."
        ));
    }
    c.hub.animated.lock().clear();
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

fn fresh(c: &Ctx, _: NoArgs) -> Res {
    add_tab(c, Session::default())?;
    projects(c, NoArgs {})
}

fn projects(c: &Ctx, _: NoArgs) -> Res {
    let list: Vec<Value> = c
        .hub
        .projects()
        .into_iter()
        .enumerate()
        .map(|(k, p)| {
            json!({ "index": k, "name": p.name, "file": p.file, "active": p.active,
                    "unsaved_changes": p.dirty })
        })
        .collect();
    let n = list.len();
    Ok(Out::new(json!({ "projects": list }), format!("{n}")))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TabArgs {
    /// Index in list_projects, from 0.
    index: usize,
}

fn show_project(c: &Ctx, a: TabArgs) -> Res {
    if !c.hub.show_project(a.index) {
        return Err(no_tab(c, a.index));
    }
    c.hub.animated.lock().clear();
    projects(c, NoArgs {})
}

fn no_tab(c: &Ctx, k: usize) -> String {
    let n = c.hub.projects().len();
    format!("There is no project {k}; {n} are open, numbered from 0.")
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CloseArgs {
    /// Index in list_projects, from 0; the active project by default.
    index: Option<usize>,
    #[serde(default)]
    discard_unsaved: bool,
}

fn close(c: &Ctx, a: CloseArgs) -> Res {
    let list = c.hub.projects();
    let active = list.iter().position(|p| p.active).unwrap_or(0);
    let k = a.index.unwrap_or(active);
    let p = list.get(k).ok_or_else(|| no_tab(c, k))?;
    if p.dirty && !a.discard_unsaved {
        return Err(
            "That project has unsaved changes. Save it with save_project or pass \
             discard_unsaved: true."
                .into(),
        );
    }
    c.hub.close_project(k, Session::default);
    if k == active {
        c.hub.animated.lock().clear();
    }
    projects(c, NoArgs {})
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
    /// Open it in its own tab, keeping the current project open.
    #[serde(default)]
    new_tab: bool,
}

fn open(c: &Ctx, a: OpenArgs) -> Res {
    let p = paths::check(&a.path, &[project::EXTENSION], &c.folders)?;
    let doc = project::load(&p).map_err(fail)?;
    let detail = show(&p);
    let v = switch(
        c,
        doc,
        Some(p),
        (a.discard_unsaved, a.new_tab),
        "open_project",
    )?;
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
    /// Open it in its own tab, keeping the current project open.
    #[serde(default)]
    new_tab: bool,
}

fn example(c: &Ctx, a: ExampleArgs) -> Res {
    let list = || -> Vec<Value> {
        examples::ALL
            .iter()
            .map(|e| {
                let t = |s: mathaxis_core::S| s.text(Lang::En);
                json!({ "id": e.id, "name": t(e.name), "group": t(e.group.name()),
                        "about": t(e.note) })
            })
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
    let v = switch(
        c,
        e.document(Lang::En),
        None,
        (a.discard_unsaved, a.new_tab),
        "load_example",
    )?;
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
