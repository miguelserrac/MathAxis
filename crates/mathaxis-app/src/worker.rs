//! Cálculos en segundo plano con el último resultado siempre a mano.

use mathaxis_numeric::Control;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        mpsc::{channel, Receiver, Sender, TryRecvError},
        Arc, Mutex, OnceLock, PoisonError,
    },
    time::{Duration, Instant},
};

/// Aviso de que ha terminado un cálculo: pide redibujar.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// Lo que se deja terminar a un cálculo ya anticuado. Al arrastrar un slider la
/// clave cambia en cada fotograma: sin este margen nunca acabaría ninguno.
const GRACE: Duration = Duration::from_millis(300);

type Job = Box<dyn FnOnce() + Send>;

/// Encola un trabajo en los hilos de cálculo. No son los de rayon: allí, un
/// trabajo que espera a sus partes empieza otros encima y la pila crece sin fin.
fn spawn(job: Job) {
    static QUEUE: OnceLock<Sender<Job>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        let n = std::thread::available_parallelism().map_or(2, |n| n.get());
        for _ in 0..n.clamp(2, 8) {
            let rx = rx.clone();
            let run = move || loop {
                let job = rx.lock().unwrap_or_else(PoisonError::into_inner).recv();
                match job {
                    Ok(job) => job(),
                    Err(_) => break,
                }
            };
            // Sin hilos nuevos quedan los que ya haya.
            let _ = std::thread::Builder::new()
                .name("cálculo".into())
                .stack_size(8 << 20)
                .spawn(run);
        }
        tx
    });
    let _ = queue.send(job);
}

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
        if e.running
            .as_ref()
            .is_some_and(|r| r.key == key || r.since.elapsed() < GRACE)
        {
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
        spawn(Box::new(move || {
            // Un fallo en un cálculo no debe cerrar la aplicación.
            let run = std::panic::AssertUnwindSafe(|| f(&c));
            if let Ok(v) = std::panic::catch_unwind(run) {
                // Si ya nadie espera el resultado, se descarta.
                let _ = tx.send(v);
            }
            notify();
        }));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn jobs() -> Jobs<u64> {
        Jobs::new(Arc::new(|| {}), false)
    }

    /// Un cálculo que tarda varios fotogramas.
    fn ask(j: &mut Jobs<u64>, key: u64) -> Option<u64> {
        j.sweep();
        let mut patience = Duration::ZERO;
        let v = j.get("a", key, &mut patience, move |ctl| {
            std::thread::sleep(Duration::from_millis(60));
            if ctl.is_cancelled() {
                0
            } else {
                key
            }
        });
        std::thread::sleep(Duration::from_millis(5));
        v.map(|v| *v)
    }

    #[test]
    fn a_slow_job_survives_the_frames_it_takes() {
        let mut j = jobs();
        assert!((0..200).any(|_| ask(&mut j, 7) == Some(7)));
    }

    #[test]
    fn a_value_that_never_stops_still_gives_results() {
        let mut j = jobs();
        assert!((1..200).any(|k| ask(&mut j, k).is_some_and(|v| v > 0)));
    }

    /// Cientos de trabajos con partes en paralelo no se apilan unos en otros.
    #[test]
    fn many_parallel_jobs_do_not_pile_up() {
        use rayon::prelude::*;
        let mut j = jobs();
        let mut patience = Duration::ZERO;
        for i in 0..400 {
            j.get(&i.to_string(), 1, &mut patience, |_| {
                // Cada nivel de más ocuparía otros 64 KB.
                let weight = std::hint::black_box([1u8; 1 << 16]);
                let s: u64 = (0..200u64).into_par_iter().map(|x| x & 1).sum();
                s + u64::from(weight[7])
            });
        }
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            patience = Duration::ZERO;
            let done = (0..400)
                .filter(|i| {
                    let v = j.get(&i.to_string(), 1, &mut patience, |_| 0);
                    v.is_some_and(|v| *v == 101)
                })
                .count();
            if done == 400 {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("los trabajos no terminan");
    }

    #[test]
    fn what_nobody_asks_for_is_cancelled() {
        let mut j = jobs();
        ask(&mut j, 1);
        let ctl = j.map["a"].running.as_ref().unwrap().ctl.clone();
        j.sweep();
        j.sweep();
        assert!(ctl.is_cancelled() && j.busy() == 0);
    }
}
