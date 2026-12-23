//! Rutas que pueden usar los clientes externos.

use std::path::{Component, Path, PathBuf, Prefix};

/// Comprueba una ruta escrita por un cliente: absoluta, local, sin `..`, con la
/// extensión esperada y dentro de las carpetas permitidas.
pub fn check(text: &str, extensions: &[&str], folders: &[PathBuf]) -> Result<PathBuf, String> {
    let text = text.trim();
    // `//servidor` también es una ruta de red aunque el sistema la acepte.
    if text.starts_with("\\\\") || text.starts_with("//") {
        return Err("Network and device paths are not allowed; use a local path.".into());
    }
    let p = PathBuf::from(text);
    if !p.is_absolute() {
        return Err(format!("\"{text}\" is not an absolute path."));
    }
    for c in p.components() {
        match c {
            Component::ParentDir => return Err("Paths with \"..\" are not allowed.".into()),
            Component::Prefix(x) if !matches!(x.kind(), Prefix::Disk(_)) => {
                return Err("Network and device paths are not allowed; use a local path.".into())
            }
            // En Windows `archivo:flujo` abre un flujo alternativo.
            Component::Normal(n) if cfg!(windows) && n.to_string_lossy().contains(':') => {
                return Err("Invalid character \":\" in the path.".into())
            }
            _ => {}
        }
    }
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !extensions.contains(&ext.as_str()) {
        let list: Vec<String> = extensions.iter().map(|e| format!(".{e}")).collect();
        return Err(format!("The file must end in {}.", list.join(" or ")));
    }
    let dir = p.parent().ok_or("The path has no folder.")?;
    // Se resuelven los enlaces para que no lleven a otro sitio.
    let real = dir
        .canonicalize()
        .map_err(|e| format!("Folder \"{}\": {e}", dir.display()))?;
    if is_remote(&real) {
        return Err("Network folders are not allowed.".into());
    }
    let target = p.canonicalize().ok();
    if !folders.is_empty() {
        let allowed: Vec<PathBuf> = folders
            .iter()
            .filter_map(|f| f.canonicalize().ok())
            .collect();
        let inside = |x: &Path| allowed.iter().any(|f| x.starts_with(f));
        if !inside(&real) || !target.as_deref().is_none_or(inside) {
            return Err(format!(
                "\"{}\" is outside the folders allowed in the MCP settings.",
                p.display()
            ));
        }
    }
    Ok(p)
}

fn is_remote(p: &Path) -> bool {
    matches!(
        p.components().next(),
        Some(Component::Prefix(x)) if matches!(
            x.kind(),
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(_)
        )
    )
}

/// Ruta de escritura: no pisa un archivo sin permiso expreso.
pub fn check_new(
    text: &str,
    extensions: &[&str],
    folders: &[PathBuf],
    overwrite: bool,
) -> Result<PathBuf, String> {
    let p = check(text, extensions, folders)?;
    if p.is_dir() {
        return Err(format!("\"{}\" is a folder.", p.display()));
    }
    if p.exists() && !overwrite {
        return Err(format!(
            "\"{}\" already exists. Pass overwrite: true to replace it.",
            p.display()
        ));
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_paths_in_allowed_folders() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let text = |p: &Path| p.to_str().unwrap().to_owned();
        let file = text(&a.join("x.stl"));
        assert!(check(&file, &["stl"], &[]).is_ok());
        assert!(check(&file, &["stl"], std::slice::from_ref(&a)).is_ok());
        assert!(check(&file, &["stl"], std::slice::from_ref(&b)).is_err());
        assert!(check(&file, &["obj"], &[]).is_err());
        let up = format!("{}/../b/x.stl", text(&a));
        for bad in [
            "x.stl",
            "\\\\srv\\c\\x.stl",
            "//srv/c/x.stl",
            "\\\\?\\C:\\x.stl",
            &up,
        ] {
            assert!(check(bad, &["stl"], &[]).is_err(), "{bad}");
        }
        std::fs::write(&file, "").unwrap();
        assert!(check_new(&file, &["stl"], &[], false).is_err());
        assert!(check_new(&file, &["stl"], &[], true).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn links_do_not_escape() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("x.stl"), "").unwrap();
        std::os::unix::fs::symlink(&b, a.join("link")).unwrap();
        std::os::unix::fs::symlink(b.join("x.stl"), a.join("y.stl")).unwrap();
        for p in ["link/x.stl", "y.stl"] {
            let p = a.join(p);
            let r = check(p.to_str().unwrap(), &["stl"], std::slice::from_ref(&a));
            assert!(r.is_err(), "{}", p.display());
        }
    }
}
