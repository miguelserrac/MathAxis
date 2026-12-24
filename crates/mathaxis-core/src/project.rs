//! Lectura y escritura de proyectos `.mathaxis`.

use crate::{
    colormap::Colormap,
    document::{Bounds, Document, RowType, SpaceMode},
    lexer::protect,
    strings::{Msg, S},
};
use serde::{Deserialize, Serialize};
use std::{io::Write, path::Path};

pub const SCHEMA: &str = "mathaxis.project";
pub const SCHEMA_VERSION: u32 = 2;
pub const EXTENSION: &str = "mathaxis";
/// Tamaño máximo de un proyecto.
const MAX_BYTES: u64 = 16 << 20;

#[derive(Serialize)]
struct Out<'a> {
    schema: &'a str,
    schema_version: u32,
    app_version: &'a str,
    #[serde(flatten)]
    doc: &'a Document,
}

#[derive(Deserialize)]
struct Head {
    #[serde(default)]
    schema: String,
    #[serde(default)]
    schema_version: u32,
}

pub fn to_json(doc: &Document) -> String {
    let out = Out {
        schema: SCHEMA,
        schema_version: SCHEMA_VERSION,
        app_version: env!("CARGO_PKG_VERSION"),
        doc,
    };
    // Un documento validado solo contiene números finitos y cadenas.
    serde_json::to_string_pretty(&out).unwrap_or_default()
}

pub fn from_json(s: &str) -> Result<Document, Msg> {
    let bad = |e: serde_json::Error| Msg::with(S::BadProject, [e.to_string()]);
    let head: Head = serde_json::from_str(s).map_err(bad)?;
    if head.schema != SCHEMA {
        return Err(S::NotAProject.into());
    }
    if head.schema_version > SCHEMA_VERSION {
        return Err(Msg::with(
            S::NewerProject,
            [head.schema_version.to_string(), SCHEMA_VERSION.to_string()],
        ));
    }
    let mut doc: Document = serde_json::from_str(s).map_err(bad)?;
    if head.schema_version < 2 {
        // La caja era obligatoria: se conserva solo si alguien la había ajustado.
        doc.view.space = if doc.view.bounds == Bounds::default() {
            SpaceMode::Open
        } else {
            SpaceMode::Box
        };
        for r in &mut doc.expressions {
            r.style.colormap = Colormap::Relief;
            if r.kind == RowType::Expression {
                r.input = protect(&r.input);
            }
        }
    }
    doc.validate()?;
    Ok(doc)
}

pub fn load(path: &Path) -> Result<Document, Msg> {
    let io = |e: std::io::Error| Msg::with(S::CannotRead, [show(path), e.to_string()]);
    let size = std::fs::metadata(path).map_err(io)?.len();
    if size > MAX_BYTES {
        return Err(S::ProjectTooBig.into());
    }
    let bytes = std::fs::read(path).map_err(io)?;
    let text = String::from_utf8(bytes).map_err(|_| Msg::from(S::NotAProject))?;
    let mut doc = from_json(text.trim_start_matches('\u{feff}'))?;
    if doc.title.is_empty() {
        if let Some(n) = path.file_stem() {
            doc.title = n.to_string_lossy().into_owned();
        }
    }
    Ok(doc)
}

pub fn save(path: &Path, doc: &Document) -> Result<(), Msg> {
    write_atomic(path, to_json(doc).as_bytes())
}

fn show(p: &Path) -> String {
    p.display().to_string()
}

/// Escribe en un archivo temporal contiguo y lo renombra al terminar.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Msg> {
    write_with(path, |f| f.write_all(bytes).map_err(|e| failed(path, &e)))
}

fn failed(path: &Path, e: &std::io::Error) -> Msg {
    Msg::with(S::CannotWrite, [show(path), e.to_string()])
}

/// Lo mismo, con el contenido escrito poco a poco por `fill`. Si algo falla no
/// queda nada a medias.
pub fn write_with<T>(
    path: &Path,
    fill: impl FnOnce(&mut dyn Write) -> Result<T, Msg>,
) -> Result<T, Msg> {
    let name = path
        .file_name()
        .ok_or_else(|| Msg::with(S::CannotWrite, [show(path), String::new()]))?;
    let tmp = path.with_file_name(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let write = || -> Result<T, Msg> {
        let io = |e: std::io::Error| failed(path, &e);
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp).map_err(io)?);
        let r = fill(&mut f)?;
        let f = f.into_inner().map_err(|e| failed(path, e.error()))?;
        f.sync_all().map_err(io)?;
        drop(f);
        std::fs::rename(&tmp, path).map_err(io)?;
        Ok(r)
    };
    write().inspect_err(|_| {
        // El original sigue intacto; solo sobra el temporal.
        let _ = std::fs::remove_file(&tmp);
    })
}
