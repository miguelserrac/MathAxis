//! Ventana sin pantalla para las pruebas de interfaz.
//!
//! Con `MATHAXIS_CAPTURAS=carpeta` guarda además una imagen de cada paso.
#![allow(dead_code)]

use egui::{vec2, Key, Modifiers};
use egui_kittest::Harness;
use mathaxis_app::{
    actions::Cmd,
    app::{App, Start},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub struct Window(pub Harness<'static, App>);

impl Window {
    pub fn open(size: [f32; 2]) -> Window {
        // Cada proceso de prueba usa su propia carpeta de ajustes.
        let dir = std::env::temp_dir().join(format!("mathaxis-ui-{}", std::process::id()));
        std::env::set_var("MATHAXIS_CONFIG_DIR", dir);
        let h = Harness::builder()
            .with_size(vec2(size[0], size[1]))
            .with_max_steps(4)
            .wgpu()
            .build_eframe(|cc| {
                let start = Start {
                    open: None,
                    quiet: true,
                    ..Default::default()
                };
                App::new(cc, start).expect("adaptador gráfico")
            });
        Window(h)
    }

    pub fn app(&mut self) -> &mut App {
        self.0.state_mut()
    }

    pub fn exec(&mut self, c: Cmd) {
        self.app().exec(c);
        self.settle();
    }

    /// Deja pasar fotogramas hasta que no queda ningún cálculo.
    pub fn settle(&mut self) {
        // Con margen: varias pruebas comparten procesador y GPU por software.
        let end = Instant::now() + Duration::from_secs(90);
        let mut calm = 0;
        while calm < 4 && Instant::now() < end {
            self.0.step();
            let a = self.0.state();
            let busy = a.engine.busy() > 0 || a.renderer.pending() || a.viewer.fit;
            calm = if busy { 0 } else { calm + 1 };
            std::thread::sleep(Duration::from_millis(if busy { 8 } else { 1 }));
        }
        assert!(calm >= 4, "los cálculos no terminan");
    }

    /// Contesta al próximo diálogo de archivos con esta ruta y espera al aviso.
    pub fn choose(&mut self, p: &Path, act: impl FnOnce(&mut Window)) -> String {
        // Los avisos caducan: se busca uno posterior, no uno más.
        let since = Instant::now();
        self.app().chosen = Some(p.to_owned());
        act(self);
        let end = Instant::now() + Duration::from_secs(20);
        while self.app().notices.last().is_none_or(|n| n.at < since) && Instant::now() < end {
            self.0.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.settle();
        let n = self.app().notices.last().expect("ningún aviso");
        assert!(!n.error, "{}", n.text);
        n.text.clone()
    }

    /// Queda alguna imagen del plano por terminar.
    pub fn painting(&mut self) -> bool {
        let gpu = self.app().gpu.renderer.clone();
        let r = gpu.read();
        let f = r.callback_resources.get::<mathaxis_render::Fields>();
        f.is_some_and(|f| f.pending())
    }

    pub fn key(&mut self, m: Modifiers, k: Key) {
        self.0.key_press_modifiers(m, k);
        self.settle();
    }

    pub fn write(&mut self, s: &str) {
        for c in s.chars() {
            self.0.event(egui::Event::Text(c.to_string()));
        }
        self.settle();
    }

    /// Fotogramas con la entrada tal como la reparte la ventana real.
    pub fn frames(&mut self, events: Vec<egui::Event>) {
        let ctx = self.0.ctx.clone();
        self.0.input_mut().events.extend(events);
        for _ in 0..12 {
            let mut i = std::mem::take(self.0.input_mut());
            eframe::App::raw_input_hook(self.app(), &ctx, &mut i);
            *self.0.input_mut() = i;
            self.0.step();
        }
        self.settle();
    }

    pub fn shot(&mut self, name: &str) {
        let Some(dir) = std::env::var_os("MATHAXIS_CAPTURAS") else {
            return;
        };
        // Fuera del periodo en que se dibuja con menos detalle.
        std::thread::sleep(Duration::from_millis(220));
        self.settle();
        let mut i = self.0.render().unwrap();
        // Las imágenes del plano se calculan al dibujar.
        let end = Instant::now() + Duration::from_secs(20);
        while self.painting() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
            self.0.step();
            i = self.0.render().unwrap();
        }
        let f = std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}.png")));
        let mut e = png::Encoder::new(f.unwrap(), i.width(), i.height());
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(&i).unwrap();
    }
}

/// Proyecto nuevo con estas filas y la primera seleccionada.
pub fn start(w: &mut Window, rows: &[&str]) {
    w.app().hub.session.lock().mark_saved();
    w.exec(Cmd::New);
    let ids = w.app().insert(
        rows.iter().map(|r| (*r).to_owned()).collect(),
        mathaxis_core::S::Paste,
    );
    w.app().selected = ids.first().cloned();
    w.settle();
}
