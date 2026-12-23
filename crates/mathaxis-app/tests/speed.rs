//! Medida de fotogramas al girar la cámara. No es una prueba de corrección: se
//! ejecuta a mano con `cargo test --release --test speed -- --ignored --nocapture`.

mod common;

use common::Window;
use mathaxis_app::actions::Cmd;
use std::time::Instant;

#[test]
#[ignore = "medida, no prueba"]
fn frames_per_second() {
    let mut w = Window::open([1440.0, 900.0]);
    for e in [
        "silla-de-montar",
        "toro-parametrico",
        "atractor-de-lorenz",
        "esfera-y-giroide",
        "campo-vectorial",
    ] {
        w.app().hub.session.lock().mark_saved();
        w.exec(Cmd::Example(e));
        const N: u32 = 24;
        let mut spent = 0.0;
        for k in 0..N + 4 {
            let start = Instant::now();
            w.app().navigate(|v| v.camera.yaw += 3.0);
            w.0.step();
            w.0.render().unwrap();
            if k >= 4 {
                spent += start.elapsed().as_secs_f64();
            }
        }
        println!("{e}: {:.1} fotogramas/s", f64::from(N) / spent);
    }
}
