//! Estado que comparten la ventana y el servidor MCP.

use mathaxis_core::Session;
use parking_lot::Mutex;
use std::{
    collections::{HashMap, VecDeque},
    net::SocketAddr,
    sync::Arc,
};

/// La ventana y las herramientas trabajan sobre la misma sesión.
pub struct Hub {
    pub session: Mutex<Session>,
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

impl Hub {
    pub fn new(repaint: Arc<dyn Fn() + Send + Sync>) -> Hub {
        Hub {
            session: Mutex::default(),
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
