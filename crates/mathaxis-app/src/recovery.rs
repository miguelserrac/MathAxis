//! Copias de recuperación del trabajo sin guardar.
//!
//! Cada proyecto con cambios mantiene bloqueado su archivo `.lock` mientras está
//! abierto; una copia cuyo bloqueo se puede tomar es de una ventana que se cerró
//! de golpe.

use mathaxis_core::{project, Document};
use mathaxis_mcp::{config::config_dir, Hub};
use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const EVERY: Duration = Duration::from_secs(8);

fn folder() -> PathBuf {
    config_dir().join("recovery")
}

/// Copia de un proyecto abierto.
struct Copy {
    file: PathBuf,
    /// Mantiene el bloqueo hasta que termina el proceso.
    lock: Option<File>,
    last: Instant,
    saved: Option<Arc<Document>>,
}

impl Copy {
    fn new(dir: &Path) -> Option<Copy> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let mut base = dir.join(format!("{}-{stamp}", std::process::id()));
        // Dos proyectos del mismo proceso en el mismo milisegundo.
        while base.with_extension("lock").exists() {
            base.as_mut_os_string().push("_");
        }
        let lock = File::create(base.with_extension("lock")).ok()?;
        lock.try_lock().ok()?;
        Some(Copy {
            file: base.with_extension(project::EXTENSION),
            lock: Some(lock),
            last: Instant::now(),
            saved: None,
        })
    }

    /// Guarda la copia si toca. Devuelve cuánto falta para la siguiente.
    fn tick(&mut self, doc: &Arc<Document>) -> Option<Duration> {
        if self.saved.as_ref().is_some_and(|s| Arc::ptr_eq(s, doc)) {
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

    /// El trabajo está a salvo o ya no existe: la copia sobra.
    fn finish(mut self) {
        // Puede que nunca se escribiera.
        let _ = std::fs::remove_file(&self.file);
        self.lock = None;
        let _ = std::fs::remove_file(self.file.with_extension("lock"));
    }
}

/// Copias de los proyectos de esta ventana.
pub struct Safety {
    dir: PathBuf,
    copies: HashMap<u64, Copy>,
    lost: Vec<PathBuf>,
}

impl Safety {
    /// Busca las copias de ventanas que ya no existen.
    pub fn start() -> Option<Safety> {
        Safety::start_in(folder())
    }

    fn start_in(dir: PathBuf) -> Option<Safety> {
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
        Some(Safety {
            dir,
            copies: HashMap::new(),
            lost,
        })
    }

    /// Siguiente copia perdida, si la hay.
    pub fn take_lost(&mut self) -> Option<PathBuf> {
        self.lost.pop()
    }

    /// Guarda las copias que tocan y olvida las que sobran. Devuelve cuánto
    /// falta para la siguiente.
    pub fn tick(&mut self, hub: &Hub) -> Option<Duration> {
        let mut dirty = HashMap::new();
        hub.each(|s| {
            if s.is_dirty() {
                dirty.insert(s.project(), s.doc().clone());
            }
        });
        let old = std::mem::take(&mut self.copies);
        for (id, c) in old {
            if dirty.contains_key(&id) {
                self.copies.insert(id, c);
            } else {
                c.finish();
            }
        }
        let mut wait: Option<Duration> = None;
        for (id, doc) in dirty {
            if !self.copies.contains_key(&id) {
                let Some(c) = Copy::new(&self.dir) else {
                    continue;
                };
                self.copies.insert(id, c);
            }
            let next = self.copies.get_mut(&id).and_then(|c| c.tick(&doc));
            wait = [wait, next].into_iter().flatten().min();
        }
        wait
    }

    /// Guarda ya una copia de cada proyecto, para ofrecerla en el próximo
    /// arranque.
    pub fn keep(&mut self, hub: &Hub) {
        hub.each(|s| {
            if !s.is_dirty() {
                return;
            }
            let c = self.copies.remove(&s.project());
            if let Some(c) = c.or_else(|| Copy::new(&self.dir)) {
                // Si tampoco se puede escribir no queda nada más que hacer.
                let _ = project::save(&c.file, s.doc());
            }
        });
    }

    pub fn finish(&mut self) {
        for (_, c) in self.copies.drain() {
            c.finish();
        }
    }
}

/// Olvida una copia perdida.
pub fn discard(p: &Path) {
    // Si no se puede borrar, se volverá a ofrecer al arrancar.
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_file(p.with_extension("lock"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use mathaxis_core::{Command, Session};

    fn dirty(text: &str) -> Session {
        let mut s = Session::default();
        s.execute(Command::add(text), "").unwrap();
        s
    }

    #[test]
    fn every_project_of_a_crashed_window_is_offered() {
        let dir = tempfile::tempdir().unwrap();
        let at = || Safety::start_in(dir.path().to_owned()).unwrap();
        let hub = Hub::new(Arc::new(|| {}));
        *hub.session.lock() = dirty("y = x");
        hub.add_project(dirty("y = 2x"));
        hub.add_project(Session::default());
        let mut live = at();
        assert!(live.tick(&hub).is_some());
        // Solo hay copia de los que tienen cambios.
        assert_eq!(live.copies.len(), 2);
        for c in live.copies.values_mut() {
            c.last -= EVERY;
        }
        assert_eq!(live.tick(&hub), None);
        let end = Instant::now() + Duration::from_secs(20);
        while !live.copies.values().all(|c| project::load(&c.file).is_ok()) {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        // Otra ventana no las ve mientras la primera sigue abierta.
        assert_eq!(at().take_lost(), None);
        // Cerrar un proyecto retira su copia.
        hub.close_project(0, Session::default);
        live.tick(&hub);
        assert_eq!(live.copies.len(), 1);
        // Cierre brusco: el sistema suelta el bloqueo y la copia se queda.
        drop(live);
        let mut next = at();
        let lost = next.take_lost().unwrap();
        assert_eq!(next.take_lost(), None);
        assert_eq!(project::load(&lost).unwrap().expressions[0].input, "y = 2x");
        discard(&lost);
        // Una ventana que falla una y otra vez las guarda al rendirse.
        next.keep(&hub);
        assert!(at().take_lost().is_some_and(|p| project::load(&p).is_ok()));
        next.finish();
    }
}
