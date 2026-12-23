//! Copia de recuperación del trabajo sin guardar.
//!
//! Cada ventana mantiene bloqueado su archivo `.lock` mientras vive; una copia
//! cuyo bloqueo se puede tomar es de una ventana que se cerró de golpe.

use mathaxis_core::{project, Document};
use mathaxis_mcp::config::config_dir;
use std::{
    fs::File,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const EVERY: Duration = Duration::from_secs(8);

pub struct Recovery {
    file: PathBuf,
    /// Mantiene el bloqueo hasta que termina el proceso.
    lock: Option<File>,
    lost: Vec<PathBuf>,
    last: Instant,
    saved: Option<Arc<Document>>,
}

fn folder() -> PathBuf {
    config_dir().join("recovery")
}

impl Recovery {
    /// Reserva la copia de esta ventana y busca las de otras que ya no existen.
    pub fn start() -> Option<Recovery> {
        let dir = folder();
        std::fs::create_dir_all(&dir).ok()?;
        let mut lost = Vec::new();
        for e in std::fs::read_dir(&dir).ok()?.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "lock") {
                continue;
            }
            let free = File::options()
                .write(true)
                .open(&p)
                .is_ok_and(|f| f.try_lock().is_ok());
            if free {
                let doc = p.with_extension(project::EXTENSION);
                if doc.exists() {
                    lost.push(doc);
                } else {
                    // Un cierre normal que no llegó a borrar su marca.
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let base = dir.join(format!("{}-{stamp}", std::process::id()));
        let lock = File::create(base.with_extension("lock")).ok()?;
        lock.try_lock().ok()?;
        Some(Recovery {
            file: base.with_extension(project::EXTENSION),
            lock: Some(lock),
            lost,
            last: Instant::now(),
            saved: None,
        })
    }

    /// Siguiente copia perdida, si la hay.
    pub fn take_lost(&mut self) -> Option<PathBuf> {
        self.lost.pop()
    }

    /// Guarda la copia si toca. Devuelve cuánto falta para la siguiente.
    pub fn tick(&mut self, doc: &Arc<Document>, dirty: bool) -> Option<Duration> {
        if !dirty || self.saved.as_ref().is_some_and(|s| Arc::ptr_eq(s, doc)) {
            return None;
        }
        let since = self.last.elapsed();
        if since < EVERY {
            return Some(EVERY - since);
        }
        self.last = Instant::now();
        self.saved = Some(doc.clone());
        let (doc, file) = (doc.clone(), self.file.clone());
        // Sin copia de recuperación se sigue pudiendo trabajar.
        std::thread::spawn(move || drop(project::save(&file, &doc)));
        None
    }

    /// El trabajo está a salvo: la copia sobra.
    pub fn clear(&mut self) {
        self.saved = None;
        // Puede que nunca se escribiera.
        let _ = std::fs::remove_file(&self.file);
    }

    pub fn finish(&mut self) {
        self.clear();
        self.lock = None;
        let _ = std::fs::remove_file(self.file.with_extension("lock"));
    }
}

/// Olvida una copia perdida.
pub fn discard(p: &std::path::Path) {
    // Si no se puede borrar, se volverá a ofrecer al arrancar.
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_file(p.with_extension("lock"));
}
