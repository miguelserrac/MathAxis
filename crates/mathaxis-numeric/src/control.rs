//! Cancelación y progreso de los cálculos largos.

use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

/// Se comparte entre quien lanza un cálculo y quien lo ejecuta.
#[derive(Clone, Debug, Default)]
pub struct Control {
    stop: Arc<AtomicBool>,
    /// Milésimas completadas.
    progress: Arc<AtomicU32>,
    deadline: Option<Instant>,
}

impl Control {
    pub fn with_timeout(d: Duration) -> Control {
        Control {
            deadline: Some(Instant::now() + d),
            ..Default::default()
        }
    }

    /// Comparte la cancelación y añade un límite de tiempo.
    pub fn limited(&self, d: Duration) -> Control {
        let end = Instant::now() + d;
        Control {
            deadline: Some(self.deadline.map_or(end, |x| x.min(end))),
            ..self.clone()
        }
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        if self.stop.load(Ordering::Relaxed) {
            return true;
        }
        if self.deadline.is_some_and(|d| Instant::now() > d) {
            self.cancel();
            return true;
        }
        false
    }

    pub fn set_progress(&self, x: f64) {
        self.progress
            .store((x.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
    }

    pub fn progress(&self) -> f32 {
        self.progress.load(Ordering::Relaxed) as f32 / 1000.0
    }
}
