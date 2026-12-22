//! Cálculos en segundo plano con el último resultado siempre a mano.

use mathaxis_numeric::Control;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

/// Aviso de que ha terminado un cálculo: pide redibujar.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

struct Running<T> {
    key: u64,
    ctl: Control,
    rx: Receiver<T>,
    since: Instant,
}

struct Entry<T> {
    shown: Option<(u64, Arc<T>)>,
    running: Option<Running<T>>,
    used: bool,
}

/// Un cálculo por identificador. Mientras se rehace se sigue viendo el anterior.
pub struct Jobs<T> {
    map: HashMap<String, Entry<T>>,
    notify: Notify,
    /// Calcula en el hilo que pregunta: capturas y pruebas.
    pub sync: bool,
}

impl<T: Send + 'static> Jobs<T> {
    pub fn new(notify: Notify, sync: bool) -> Self {
        Jobs {
            map: HashMap::new(),
            notify,
            sync,
        }
    }

    /// Resultado más reciente de `id`. Si `key` ha cambiado lanza el cálculo y
    /// espera un instante, de modo que lo rápido no se ve con retraso.
    pub fn get(
        &mut self,
        id: &str,
        key: u64,
        patience: &mut Duration,
        f: impl FnOnce(&Control) -> T + Send + 'static,
    ) -> Option<Arc<T>> {
        if !self.map.contains_key(id) {
            self.map.insert(
                id.to_owned(),
                Entry {
                    shown: None,
                    running: None,
                    used: true,
                },
            );
        }
        let e = self.map.get_mut(id)?;
        e.used = true;
        if let Some(r) = &e.running {
            match r.rx.try_recv() {
                Ok(v) => {
                    e.shown = Some((r.key, Arc::new(v)));
                    e.running = None;
                }
                Err(TryRecvError::Disconnected) => e.running = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let fresh = e.shown.as_ref().is_some_and(|s| s.0 == key);
        if fresh {
            if let Some(r) = e.running.take() {
                r.ctl.cancel();
            }
            return e.shown.as_ref().map(|s| s.1.clone());
        }
        if e.running.as_ref().is_some_and(|r| r.key == key) {
            return e.shown.as_ref().map(|s| s.1.clone());
        }
        if let Some(r) = e.running.take() {
            r.ctl.cancel();
        }
        let ctl = Control::default();
        if self.sync {
            e.shown = Some((key, Arc::new(f(&ctl))));
            return e.shown.as_ref().map(|s| s.1.clone());
        }
        let (tx, rx) = channel();
        let (c, notify) = (ctl.clone(), self.notify.clone());
        rayon::spawn(move || {
            // Un fallo en un cálculo no debe cerrar la aplicación.
            let run = std::panic::AssertUnwindSafe(|| f(&c));
            if let Ok(v) = std::panic::catch_unwind(run) {
                // Si ya nadie espera el resultado, se descarta.
                let _ = tx.send(v);
            }
            notify();
        });
        let t = Instant::now();
        let got = rx.recv_timeout(*patience);
        *patience = patience.saturating_sub(t.elapsed());
        match got {
            Ok(v) => e.shown = Some((key, Arc::new(v))),
            Err(_) => {
                e.running = Some(Running {
                    key,
                    ctl,
                    rx,
                    since: t,
                })
            }
        }
        e.shown.as_ref().map(|s| s.1.clone())
    }

    /// Resultado ya calculado, sin pedir nada.
    pub fn peek(&self, id: &str) -> Option<&Arc<T>> {
        self.map.get(id)?.shown.as_ref().map(|s| &s.1)
    }

    /// Progreso de un cálculo que lleva tiempo suficiente para mostrarlo.
    pub fn progress(&self, id: &str) -> Option<f32> {
        let r = self.map.get(id)?.running.as_ref()?;
        (r.since.elapsed() > Duration::from_millis(250)).then(|| r.ctl.progress())
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.map.get(id).is_some_and(|e| e.running.is_some())
    }

    pub fn busy(&self) -> usize {
        self.map.values().filter(|e| e.running.is_some()).count()
    }

    pub fn cancel(&mut self, id: &str) {
        if let Some(r) = self.map.get(id).and_then(|e| e.running.as_ref()) {
            r.ctl.cancel();
        }
    }

    /// Olvida lo que no se ha pedido desde la última llamada.
    pub fn sweep(&mut self) {
        self.map.retain(|_, e| {
            if !e.used {
                if let Some(r) = &e.running {
                    r.ctl.cancel();
                }
            }
            std::mem::replace(&mut e.used, false)
        });
    }
}

/// Clave de un cálculo a partir de los datos que lo determinan.
pub fn key(f: impl FnOnce(&mut Key)) -> u64 {
    let mut k = Key(DefaultHasher::new());
    f(&mut k);
    k.0.finish()
}

pub struct Key(DefaultHasher);

impl Key {
    pub fn add(&mut self, x: impl Hash) -> &mut Self {
        x.hash(&mut self.0);
        self
    }
    pub fn num(&mut self, x: f64) -> &mut Self {
        x.to_bits().hash(&mut self.0);
        self
    }
    pub fn debug(&mut self, x: &dyn std::fmt::Debug) -> &mut Self {
        struct W<'a>(&'a mut DefaultHasher);
        impl std::fmt::Write for W<'_> {
            fn write_str(&mut self, s: &str) -> std::fmt::Result {
                self.0.write(s.as_bytes());
                Ok(())
            }
        }
        // Escribir en un resumen no puede fallar.
        let _ = std::fmt::Write::write_fmt(&mut W(&mut self.0), format_args!("{x:?}"));
        self
    }
}
