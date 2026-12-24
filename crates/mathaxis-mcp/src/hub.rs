//! Estado que comparten la ventana y el servidor MCP.

use mathaxis_core::Session;
use parking_lot::Mutex;
use std::{
    collections::{HashMap, VecDeque},
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
};

/// La ventana y las herramientas trabajan sobre la misma sesión.
pub struct Hub {
    pub session: Mutex<Session>,
    /// Los demás proyectos abiertos. Se toma siempre después de `session`.
    others: Mutex<Shelf>,
    /// Parámetros animados con su valor sin redondear y su sentido.
    pub animated: Mutex<HashMap<String, Motion>>,
    /// Estado del servidor, para mostrarlo en la ventana.
    pub server: Mutex<ServerState>,
    /// Últimas llamadas de los clientes, de la más antigua a la más reciente.
    pub log: Mutex<VecDeque<LogEntry>>,
    /// Lo que la ventana debe hacer en el siguiente fotograma.
    pub requests: Mutex<Vec<Request>>,
    /// Pide a la ventana que vuelva a dibujar.
    pub repaint: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ServerState {
    #[default]
    Off,
    Running(SocketAddr),
    /// Otro programa, a menudo otra ventana de MathAxis, usa el puerto.
    PortTaken(u16),
    Failed(String),
}

/// Petición de un cliente externo que solo puede atender la ventana.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Reproduce la simulación de un sistema desde el principio.
    Play(String),
    /// Avisa de un cambio hecho por un cliente.
    Notice(String),
    /// Modo presentación.
    Present(Present),
}

/// Orden para el modo presentación de la ventana.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Present {
    Start,
    Next,
    Previous,
    Stop,
}

/// Llamada registrada de un cliente externo.
#[derive(Clone, Debug)]
pub struct LogEntry {
    /// Hora UTC, `HH:MM:SS`.
    pub time: String,
    pub tool: String,
    pub detail: String,
    pub ok: bool,
    pub ms: u64,
}

/// Llamadas que conserva el registro.
pub const MAX_LOG: usize = 500;

/// Avance de un parámetro animado.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub at: f64,
    /// 1 al avanzar y -1 al volver en el modo vaivén.
    pub sign: f64,
}

/// Proyectos abiertos que no están a la vista, en el orden de sus pestañas.
#[derive(Default)]
pub struct Shelf {
    list: Vec<Session>,
    /// Lugar que ocupa entre ellos el que está a la vista.
    at: usize,
}

/// Proyecto abierto.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub id: u64,
    /// Nombre del archivo o título; vacío si no tiene ninguno.
    pub name: Option<String>,
    pub file: Option<PathBuf>,
    pub dirty: bool,
    /// Es el que está a la vista.
    pub active: bool,
}

/// Proyectos que se pueden tener abiertos a la vez.
pub const MAX_PROJECTS: usize = 24;

impl Shelf {
    pub fn sessions(&self) -> &[Session] {
        &self.list
    }
}

impl Hub {
    /// Los proyectos abiertos, en orden.
    pub fn projects(&self) -> Vec<Project> {
        let s = self.session.lock();
        let o = self.others.lock();
        let of = |s: &Session, active| Project {
            id: s.project(),
            name: s.name(),
            file: s.file(),
            dirty: s.is_dirty(),
            active,
        };
        let mut v: Vec<Project> = o.list.iter().map(|x| of(x, false)).collect();
        v.insert(o.at.min(v.len()), of(&s, true));
        v
    }

    pub fn is_alone(&self) -> bool {
        self.others.lock().list.is_empty()
    }

    /// Añade un proyecto detrás del que está a la vista y pasa a él. Devuelve
    /// `false` si ya hay demasiados.
    pub fn add_project(&self, new: Session) -> bool {
        let mut s = self.session.lock();
        let mut o = self.others.lock();
        if o.list.len() + 1 >= MAX_PROJECTS {
            return false;
        }
        let old = std::mem::replace(&mut *s, new);
        let at = o.at;
        o.list.insert(at, old);
        o.at += 1;
        true
    }

    /// Pasa al proyecto de la pestaña `k`.
    pub fn show_project(&self, k: usize) -> bool {
        let mut s = self.session.lock();
        let mut o = self.others.lock();
        if k > o.list.len() {
            return false;
        }
        if k != o.at {
            let i = if k < o.at { k } else { k - 1 };
            let next = o.list.remove(i);
            let old = std::mem::replace(&mut *s, next);
            let back = if k < o.at { o.at - 1 } else { o.at };
            o.list.insert(back, old);
            o.at = k;
        }
        true
    }

    /// Cierra el proyecto de la pestaña `k`. El último lo sustituye `blank`.
    pub fn close_project(&self, k: usize, blank: impl FnOnce() -> Session) -> bool {
        let mut s = self.session.lock();
        let mut o = self.others.lock();
        if k > o.list.len() {
            return false;
        }
        if k != o.at {
            let i = if k < o.at { k } else { k - 1 };
            o.list.remove(i);
            o.at -= usize::from(k < o.at);
        } else if o.list.is_empty() {
            *s = blank();
        } else {
            let i = o.at.min(o.list.len() - 1);
            *s = o.list.remove(i);
            o.at = i;
        }
        true
    }

    /// Cambia un proyecto abierto por su identificador, esté o no a la vista.
    pub fn with_project<T>(&self, id: u64, f: impl FnOnce(&mut Session) -> T) -> Option<T> {
        let mut s = self.session.lock();
        if s.project() == id {
            return Some(f(&mut s));
        }
        let mut o = self.others.lock();
        o.list.iter_mut().find(|s| s.project() == id).map(f)
    }

    /// Entrega todos los proyectos, para pasarlos a otra ventana.
    pub fn take_projects(&self) -> (Session, Shelf) {
        let mut s = self.session.lock();
        let mut o = self.others.lock();
        (std::mem::take(&mut *s), std::mem::take(&mut *o))
    }

    /// Recorre todos los proyectos, el que está a la vista incluido.
    pub fn each(&self, mut f: impl FnMut(&Session)) {
        let s = self.session.lock();
        f(&s);
        self.others.lock().list.iter().for_each(f);
    }

    pub fn put_projects(&self, (s, o): (Session, Shelf)) {
        *self.session.lock() = s;
        *self.others.lock() = o;
    }

    pub fn new(repaint: Arc<dyn Fn() + Send + Sync>) -> Hub {
        Hub {
            session: Mutex::default(),
            others: Mutex::default(),
            animated: Mutex::default(),
            server: Mutex::default(),
            log: Mutex::default(),
            requests: Mutex::default(),
            repaint,
        }
    }

    pub fn ask(&self, r: Request) {
        let mut q = self.requests.lock();
        // Sin ventana que las atienda no se acumulan.
        if q.len() < 100 {
            q.push(r);
        }
    }

    pub fn record(&self, e: LogEntry) {
        let mut log = self.log.lock();
        if log.len() >= MAX_LOG {
            log.pop_front();
        }
        log.push_back(e);
    }

    /// Avanza los parámetros animados. Devuelve si alguno sigue en marcha.
    pub fn animate(&self, dt: f64) -> bool {
        use mathaxis_core::document::Animation;
        let mut a = self.animated.lock();
        if a.is_empty() {
            return false;
        }
        let mut s = self.session.lock();
        let doc = s.doc().clone();
        let mut values = Vec::new();
        a.retain(|name, m| {
            let Some(p) = doc.param(name) else {
                return false;
            };
            // A velocidad 1 recorre todo el intervalo en diez segundos.
            let span = p.max - p.min;
            m.at += if p.animation == Animation::Clock {
                dt * p.speed
            } else {
                m.sign * dt * p.speed * span / 10.0
            };
            let mut go = true;
            match p.animation {
                Animation::Clock => {}
                Animation::Loop => {
                    if m.at > p.max || m.at < p.min {
                        m.at = p.min + (m.at - p.min).rem_euclid(span);
                    }
                }
                Animation::Bounce => {
                    if m.at > p.max {
                        *m = Motion {
                            at: (2.0 * p.max - m.at).max(p.min),
                            sign: -1.0,
                        };
                    } else if m.at < p.min {
                        *m = Motion {
                            at: (2.0 * p.min - m.at).min(p.max),
                            sign: 1.0,
                        };
                    }
                }
                Animation::Once => {
                    if m.at >= p.max {
                        m.at = p.max;
                        go = false;
                    }
                }
            }
            values.push((name.clone(), p.snap(m.at)));
            go
        });
        s.animate(&values);
        !a.is_empty()
    }

    /// Pone en marcha un parámetro o lo detiene.
    pub fn set_animated(&self, name: &str, on: bool) {
        let mut a = self.animated.lock();
        if !on {
            a.remove(name);
            return;
        }
        let s = self.session.lock();
        if let Some(p) = s.doc().param(name) {
            // Una animación de una sola pasada empieza de nuevo al final.
            let clock = p.animation == mathaxis_core::document::Animation::Clock;
            let at = if p.value >= p.max && !clock {
                p.min
            } else {
                p.value
            };
            a.insert(name.to_owned(), Motion { at, sign: 1.0 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mathaxis_core::{
        document::{Animation, ParamPatch},
        Command,
    };

    #[test]
    fn animation_modes() {
        let h = Hub::new(Arc::new(|| {}));
        let set = |a| {
            let c = Command::SetParam {
                name: "a".into(),
                patch: ParamPatch {
                    value: Some(9.0),
                    min: Some(0.0),
                    max: Some(10.0),
                    animation: Some(a),
                    ..Default::default()
                },
            };
            h.session.lock().execute(c, "").unwrap();
            h.set_animated("a", true);
        };
        let value = || h.session.lock().doc().value("a").unwrap();
        h.session.lock().execute(Command::add("a = 9"), "").unwrap();
        set(Animation::Loop);
        assert!(h.animate(2.0));
        assert!((value() - 1.0).abs() < 1e-9);
        assert_eq!(h.session.lock().doc().expressions[0].input, "a = 1");
        set(Animation::Bounce);
        assert!(h.animate(2.0) && h.animate(1.0));
        assert!((value() - 8.0).abs() < 1e-9);
        set(Animation::Once);
        assert!(!h.animate(2.0));
        assert_eq!(value(), 10.0);
        assert!(!h.animate(1.0));
    }
}
