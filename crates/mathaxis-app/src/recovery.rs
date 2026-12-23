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
        Recovery::start_in(folder())
    }

    fn start_in(dir: PathBuf) -> Option<Recovery> {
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
        let mut base = dir.join(format!("{}-{stamp}", std::process::id()));
        // Dos ventanas del mismo proceso en el mismo milisegundo.
        while base.with_extension("lock").exists() {
            base.as_mut_os_string().push("_");
        }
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

    /// Guarda ya la copia, para ofrecerla en el próximo arranque.
    pub fn keep(&mut self, doc: &Document) {
        // Si tampoco se puede escribir no queda nada más que hacer.
        let _ = project::save(&self.file, doc);
        self.lock = None;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crashed_window_is_offered_and_a_live_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let at = || Recovery::start_in(dir.path().to_owned()).unwrap();
        let doc = crate::app::new_document();
        let mut live = at();
        project::save(&live.file, &doc).unwrap();
        // Otra ventana no ve la copia mientras la primera sigue abierta.
        let mut other = at();
        assert_eq!(other.take_lost(), None);
        other.finish();
        // Cierre brusco: el sistema suelta el bloqueo y la copia se queda.
        let file = live.file.clone();
        live.lock = None;
        drop(live);
        let mut next = at();
        let lost = next.take_lost().unwrap();
        assert_eq!(lost, file);
        assert_eq!(project::load(&lost).unwrap().expressions, doc.expressions);
        discard(&lost);
        next.finish();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
