//! Listas, sucesiones, números complejos y ángulos en la ventana.

mod common;

use common::{start, Window};
use mathaxis_app::actions::Cmd;
use mathaxis_core::document::ViewMode;

/// Ninguna fila tiene errores ni parámetros sin definir.
fn sound(w: &mut Window) {
    let m = w.app().engine.model.clone();
    for r in &m.rows {
        assert!(
            r.error.is_none() && r.missing.is_empty(),
            "{:?} {:?}",
            r.error,
            r.missing
        );
    }
}

#[test]
fn complex_functions_are_coloured() {
    let mut w = Window::open([1440.0, 900.0]);
    start(&mut w, &["complex: w = (z^2-1)/(z^2+1)"]);
    w.settle();
    sound(&mut w);
    w.shot("complejo-dominio");
}

#[test]
fn complex_numbers_points_and_curves() {
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "complex: c = (1+i)/sqrt(2)",
            "complex: [e^(2 pi i k/7) for k = 1...7]",
            "complex: 2 e^(i t) + e^(-3 i t)/2, t = 0..2pi",
            "complex: ln(-1)",
        ],
    );
    w.exec(Cmd::Mode(ViewMode::D2));
    w.exec(Cmd::Fit);
    sound(&mut w);
    w.shot("complejo-numeros");
}

#[test]
fn families_in_space() {
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "z = k + sin(x) cos(y)/2",
            "k = [-3, 0, 3]",
            "x^2 + y^2 + z^2 = [1, 2...4]",
        ],
    );
    w.exec(Cmd::Mode(ViewMode::D3));
    w.exec(Cmd::Fit);
    sound(&mut w);
    w.shot("familia-3d");
}

#[test]
fn sequences_are_drawn() {
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &["F_0 = 0", "F_1 = 1", "F_{n+1} = F_n/2 + F_{n-1}/3 + 1/2"],
    );
    w.exec(Cmd::Mode(ViewMode::D2));
    w.exec(Cmd::Fit);
    sound(&mut w);
    w.shot("sucesion");
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &["a_0 = 0.2", "λ = 3.4", "a_{n+1} = λ a_n (1 - a_n)"],
    );
    sound(&mut w);
    w.exec(Cmd::SimView(mathaxis_core::document::SimView::Trajectory));
    w.exec(Cmd::Fit);
    w.shot("sucesion-telarana");
}

#[test]
fn degrees_clock_and_samples_from_the_window() {
    use mathaxis_core::document::AngleUnit;
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "a = sin(30)",
            "y = sin(40 x - 40 t)",
            "randn(40)",
            "z_1 = angle((1, 0), (0, 0), (0, 1))",
        ],
    );
    w.exec(Cmd::Mode(ViewMode::D2));
    let value = |w: &mut Window, n: &str| {
        let a = w.app();
        let k = a.engine.model.classify_text(n).unwrap();
        let mathaxis_core::Kind::Value(e) = k else {
            panic!("{k:?}")
        };
        mathaxis_core::program::eval_const(&e, &|_| None).unwrap()
    };
    assert!((value(&mut w, "a") - 30f64.sin()).abs() < 1e-12);
    w.exec(Cmd::Angles);
    sound(&mut w);
    assert_eq!(w.app().doc.angles, AngleUnit::Degrees);
    assert!((value(&mut w, "a") - 0.5).abs() < 1e-12);
    assert!((value(&mut w, "sin(z_1)") - 1.0).abs() < 1e-12);
    w.shot("grados-reloj");

    // El reloj avanza sin fin y vuelve al principio.
    w.app().exec(Cmd::Clock);
    let hub = w.app().hub.clone();
    for _ in 0..30 {
        hub.animate(0.5);
    }
    w.app().exec(Cmd::Clock);
    w.settle();
    let t = w.app().doc.value("t").unwrap();
    assert!((15.0 - 1e-9..17.0).contains(&t), "{t}");
    w.exec(Cmd::Rewind);
    assert_eq!(w.app().doc.value("t"), Some(0.0));

    // Otra muestra es otra semilla, y se puede deshacer.
    let seed = w.app().doc.seed;
    w.exec(Cmd::Resample);
    assert_ne!(w.app().doc.seed, seed);
    w.exec(Cmd::Undo);
    assert_eq!(w.app().doc.seed, seed);
}

#[test]
fn fractals_in_the_window() {
    let mut w = Window::open([1440.0, 900.0]);
    for (row, name) in [
        ("complex: mandelbrot(z^2 + c)", "fractal-mandelbrot"),
        ("complex: julia(z^2 - 0.8 + 0.156i)", "fractal-julia"),
        ("complex: newton(z^5 - z^2 + 1)", "fractal-newton"),
    ] {
        start(&mut w, &[row]);
        w.settle();
        sound(&mut w);
        w.shot(name);
    }
    // Con mucho zoom, la imagen pasa a doble precisión.
    start(&mut w, &["complex: mandelbrot(z^2 + c, 600)"]);
    w.app().hub.session.lock().transient(|d| {
        d.view.plane.center = [-0.743643887037151, 0.131825904205330];
        d.view.plane.width = 4e-8;
    });
    w.settle();
    w.shot("fractal-profundo");
}
