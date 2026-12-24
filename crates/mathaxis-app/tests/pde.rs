//! Ecuaciones en derivadas parciales en la ventana.

mod common;

use common::*;
use mathaxis_app::{
    actions::Cmd,
    app::InspectorTab,
    engine::{field::Reading, Engine, Play},
};
use mathaxis_core::{
    document::{PdeLook, ViewMode},
    presets, Kind,
};

fn play(e: &mut Engine, key: &str, time: f64) {
    let p = Play {
        time,
        playing: false,
    };
    e.play.insert(key.into(), p);
}

fn preset(w: &mut Window, id: &'static str) -> String {
    w.exec(Cmd::Preset(id));
    w.app().viewer.fit = true;
    w.app().settings.inspector = true;
    w.app().tab = InspectorTab::Analysis;
    w.settle();
    presets::find(id).unwrap().system.to_owned()
}

fn read(w: &mut Window, at: [f64; 2]) -> Vec<(String, f64)> {
    let a = w.app();
    let doc = a.doc.clone();
    let i = a.engine.picture_row(&doc, None).expect("hay imagen");
    match a.engine.read_picture(&doc, i, at) {
        Some(Reading::Values(v, _)) => v,
        _ => panic!("sin lectura en {at:?}"),
    }
}

#[test]
fn heat_profile_map_and_surface() {
    let mut w = Window::open([1440.0, 900.0]);
    w.exec(Cmd::Pde);
    w.settle();
    w.app().settings.inspector = true;
    w.settle();
    w.shot("edp-calor");
    let key = "pde u";
    let a = w.app();
    assert_eq!(a.doc.view.mode, ViewMode::D2);
    assert_eq!(a.engine.span(key), Some((0.0, 2.0)));
    // Sin reproducir se resume la evolución; al moverse, un solo perfil.
    let p = a.doc.view.plane;
    assert!((p.center[0] - 0.5).abs() < 0.2, "{p:?}");
    play(&mut a.engine, key, 0.5);
    w.settle();
    w.shot("edp-calor-instante");
    w.app().simulate(key, |s| s.pde.look = PdeLook::Map);
    w.app().viewer.fit = true;
    w.settle();
    w.shot("edp-calor-mapa");
    let v = read(&mut w, [0.5, 1.0]);
    let exact = (-0.1 * std::f64::consts::PI.powi(2)).exp();
    assert!((v[0].1 - exact).abs() < 1e-5, "{v:?}");
    w.exec(Cmd::Mode(ViewMode::D3));
    w.exec(Cmd::Fit);
    w.settle();
    w.shot("edp-calor-superficie");
}

#[test]
fn playing_a_pde_takes_eight_seconds() {
    let mut w = Window::open([1280.0, 720.0]);
    let key = preset(&mut w, "heat");
    let a = w.app();
    assert!((a.engine.pace(&key) - 1.0 / 8.0).abs() < 1e-12);
    // Al reproducir llega al final y se detiene.
    play(&mut w.app().engine, &key, 0.9);
    w.exec(Cmd::Play);
    let p = w.app().engine.play[&key];
    assert!(p.time > 0.9 && p.time < 1.0, "{p:?}");
    w.settle();
    let p = w.app().engine.play[&key];
    assert!(!p.playing && p.time == 1.0, "{p:?}");
    w.shot("edp-1280");
    // Un equilibrio no se puede reproducir, y se dice.
    w.app().hub.session.lock().mark_saved();
    w.exec(Cmd::New);
    let key = preset(&mut w, "laplace");
    assert!(w.app().why(&Cmd::Play).is_some());
    assert_eq!(w.app().engine.span(&key), None);
    w.shot("edp-laplace");
    let v = read(&mut w, [0.5, 0.5]);
    // sinh(π/2)/sinh(π)
    let pi = std::f64::consts::PI;
    assert!(
        (v[0].1 - (pi / 2.0).sinh() / pi.sinh()).abs() < 1e-6,
        "{v:?}"
    );
}

#[test]
fn waves_in_one_and_two_dimensions() {
    let mut w = Window::open([1440.0, 900.0]);
    preset(&mut w, "string");
    w.shot("edp-cuerda");
    w.app().hub.session.lock().mark_saved();
    w.exec(Cmd::New);
    let key = preset(&mut w, "membrane");
    assert_eq!(w.app().doc.view.mode, ViewMode::D3);
    for (t, name) in [(0.0, "0"), (0.25, "1"), (0.8, "2")] {
        play(&mut w.app().engine, &key, t);
        w.settle();
        w.shot(&format!("edp-membrana-{name}"));
    }
    w.exec(Cmd::Mode(ViewMode::Split));
    w.settle();
    w.shot("edp-membrana-dividida");
}

#[test]
fn problems_are_explained_in_the_row() {
    let mut w = Window::open([1440.0, 900.0]);
    // El calor al revés no tiene solución estable.
    start(&mut w, &["pde: u_t = -u_xx", "u(x, 0) = sin(pi x)"]);
    w.shot("edp-mal-planteada");
    let a = w.app();
    let id = a.doc.expressions[0].id.clone();
    assert!(matches!(a.engine.model.rows[0].kind, Kind::Pde(_)));
    assert!(a.engine.draw_error(&id).is_some());
    assert!(!a.run_warnings("pde u").is_empty());
}

#[test]
fn a_system_in_the_plane() {
    let mut w = Window::open([1440.0, 900.0]);
    preset(&mut w, "burgers");
    w.shot("edp-burgers");
    w.app().hub.session.lock().mark_saved();
    w.exec(Cmd::New);
    let rows = [
        "pde: u_t = 0.01 u_xx + u (1 - u - v), x = 0..5, t = 0..20",
        "pde: v_t = 0.02 v_xx + v (u - 0.4)",
        "u(x, 0) = 1",
        "v(x, 0) = exp(-10 x^2)",
    ];
    start(&mut w, &rows);
    w.app().viewer.fit = true;
    w.settle();
    w.shot("edp-sistema");
    play(&mut w.app().engine, "pde u,v", 8.0);
    w.settle();
    w.shot("edp-sistema-instante");
    let a = w.app();
    let doc = a.doc.clone();
    assert_eq!(a.engine.legend(&doc).len(), 2);
}

#[test]
fn patterns_in_the_plane() {
    let mut w = Window::open([1440.0, 900.0]);
    preset(&mut w, "gray-scott");
    w.shot("edp-gray-scott");
    let v = read(&mut w, [64.0, 60.0]);
    assert_eq!(v.len(), 2);
    w.app().hub.session.lock().mark_saved();
    w.exec(Cmd::New);
    preset(&mut w, "double-well");
    w.shot("doble-pozo");
}
