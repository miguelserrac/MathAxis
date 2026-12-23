//! Pérdida del dispositivo gráfico o fallo de la ventana: se vuelve a crear en
//! el mismo proceso con el proyecto y su historial.

use crate::{app::App, recovery::Recovery};
use egui::ViewportCommand;
use mathaxis_core::{Session, S};
use mathaxis_mcp::LogEntry;
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

/// Lo que pasa de la ventana perdida a la nueva.
#[derive(Default)]
pub struct Heir {
    pub session: Session,
    pub log: VecDeque<LogEntry>,
    pub recovery: Option<Recovery>,
}

/// Hueco por el que la ventana que se cierra deja su trabajo a la siguiente.
pub type Slot = Arc<Mutex<Option<Heir>>>;

/// Avisos que el controlador gráfico da desde cualquier hilo.
#[derive(Default)]
pub struct Health {
    lost: AtomicBool,
    error: Mutex<Option<String>>,
}

impl Health {
    pub fn watch(device: &wgpu::Device, ctx: &egui::Context) -> Arc<Health> {
        let h = Arc::new(Health::default());
        let (me, c) = (h.clone(), ctx.clone());
        device.set_device_lost_callback(move |_, _| {
            me.lost.store(true, Ordering::Relaxed);
            c.request_repaint();
        });
        let (me, c) = (h.clone(), ctx.clone());
        // Un error del controlador no debe cerrar la ventana.
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            *me.error.lock() = Some(e.to_string());
            c.request_repaint();
        }));
        h
    }
}

impl App {
    /// Comprueba el dispositivo; devuelve `true` si la ventana se está cerrando
    /// para crearla de nuevo.
    pub fn check_device(&mut self) -> bool {
        #[cfg(debug_assertions)]
        self.lose_device_on_demand();
        let failed = self.health.error.lock().take();
        if let Some(e) = failed {
            // El mismo fallo se repite en cada fotograma: basta con la causa.
            let line = e.lines().find(|l| !l.trim().is_empty()).unwrap_or("wgpu");
            let text = self.tf(S::GpuError, &[line.trim()]);
            self.error(text);
        }
        if !self.health.lost.load(Ordering::Relaxed) {
            return false;
        }
        self.leave_work();
        self.ctx.send_viewport_cmd(ViewportCommand::Close);
        true
    }

    /// Deja el trabajo para la ventana que sustituirá a esta.
    fn leave_work(&mut self) {
        if self.reviving {
            return;
        }
        self.reviving = true;
        // Suelta el puerto para que lo tome la ventana nueva.
        self.server = None;
        *self.heir.lock() = Some(Heir {
            session: std::mem::take(&mut *self.hub.session.lock()),
            log: std::mem::take(&mut *self.hub.log.lock()),
            recovery: self.recovery.take(),
        });
    }

    /// Solo al desarrollar: `MATHAXIS_PERDER_GPU=1` simula una pérdida.
    #[cfg(debug_assertions)]
    fn lose_device_on_demand(&mut self) {
        static DONE: AtomicBool = AtomicBool::new(false);
        if std::env::var_os("MATHAXIS_PERDER_GPU").is_some()
            && self.engine.busy() == 0
            && self.ctx.cumulative_frame_nr() > 30
            && !DONE.swap(true, Ordering::Relaxed)
        {
            self.gpu.device.destroy();
        }
    }
}

impl Drop for App {
    /// Si el dispositivo se pierde a mitad de un fotograma, el pintor entra en
    /// pánico sin pasar por `check_device`.
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.leave_work();
        }
    }
}
