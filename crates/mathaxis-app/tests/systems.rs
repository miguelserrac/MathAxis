//! Integrador implícito, sucesos y secciones de Poincaré en la ventana.

mod common;
use common::*;
use mathaxis_app::actions::Cmd;
use mathaxis_core::{
    document::{Crossing, Event, Method, SimView, ViewMode},
    presets,
    strings::Lang,
    Session,
};
use mathaxis_numeric::system::{suggest_section, Source};

fn preset(w: &mut Window, id: &'static str) -> String {
    w.app().hub.session.lock().mark_saved();
    w.exec(Cmd::New);
    w.exec(Cmd::Preset(id));
    w.app().viewer.fit = true;
    w.settle();
    let (_, s) = w.app().system().unwrap();
    s.key()
}

#[test]
fn stiff_systems_switch_and_say_so() {
    let mut w = Window::open([1440.0, 900.0]);
    for id in ["robertson", "relaxation"] {
        let key = preset(&mut w, id);
        let a = w.app();
        assert_eq!(a.doc.simulation(&key).method, Method::Auto);
        let r = a.engine.solution(&key).unwrap().clone();
        let r = r.as_ref().as_ref().unwrap();
        assert!(r.tracks[0].switched.is_some(), "{id}");
        a.settings.lang = Lang::Es;
        let all = a.run_warnings(&key);
        assert!(all.iter().any(|s| s.contains("Radau")), "{all:?}");
        w.settle();
        w.shot(&format!("rigido-{id}"));
        // A mano, el explícito avisa y el implícito resuelve sin avisos.
        w.exec(Cmd::Method(Method::Radau));
        w.settle();
        assert!(w.app().run_warnings(&key).is_empty());
    }
    let key = preset(&mut w, "lorenz");
    assert!(w.app().run_warnings(&key).is_empty());
}

#[test]
fn events_are_marked_on_the_solution() {
    let mut w = Window::open([1440.0, 900.0]);
    let key = preset(&mut w, "lorenz");
    w.app().simulate(&key, |s| {
        s.events = vec![Event {
            expr: "z = ρ - 1".into(),
            direction: Crossing::Up,
            stop: false,
        }];
    });
    w.settle();
    let hits = |w: &mut Window| {
        let r = w.app().engine.solution(&key).unwrap().clone();
        r.as_ref().as_ref().unwrap().tracks[0].hits.clone()
    };
    let first = hits(&mut w);
    assert!(first.len() > 30);
    assert!(first.iter().all(|h| (h.y[2] - 27.0).abs() < 1e-6));
    w.shot("sucesos-lorenz");
    // Un error se explica sin romper nada y se puede deshacer.
    w.app().hub.session.lock().seal();
    w.app().simulate(&key, |s| s.events[0].expr = "z +".into());
    w.settle();
    assert!(!w.app().run_warnings(&key).is_empty());
    w.exec(Cmd::Undo);
    w.settle();
    assert_eq!(hits(&mut w).len(), first.len());
    w.app().simulate(&key, |s| s.events[0].stop = true);
    w.settle();
    let r = w.app().engine.solution(&key).unwrap().clone();
    let r = r.as_ref().as_ref().unwrap();
    assert_eq!(r.tracks[0].t.last(), Some(&first[0].t));
    w.exec(Cmd::SimView(SimView::Series));
    w.shot("suceso-final");
}

#[test]
fn poincare_section_in_the_window() {
    let mut w = Window::open([1280.0, 720.0]);
    let key = preset(&mut w, "duffing");
    let points = |w: &mut Window| {
        let r = w.app().engine.solution(&key).unwrap().clone();
        let r = r.as_ref().as_ref().unwrap();
        r.tracks.iter().map(|t| t.len()).sum::<usize>()
    };
    assert_eq!(points(&mut w), 4000);
    w.shot("poincare-duffing");
    let key = preset(&mut w, "lorenz");
    w.exec(Cmd::SimView(SimView::Poincare));
    let sim = w.app().doc.simulation(&key);
    assert!(sim.poincare.expr.starts_with("z = "), "{:?}", sim.poincare);
    assert_eq!(w.app().doc.view.mode, ViewMode::D2);
    w.shot("poincare-lorenz");
    w.exec(Cmd::Mode(ViewMode::D3));
    w.exec(Cmd::Fit);
    w.settle();
    w.shot("poincare-lorenz-3d");
    // El plano de la sección no se estira hasta ver el redondeo.
    let z = w.app().doc.view.bounds.z;
    assert!(z[1] - z[0] > 1.0, "{z:?}");
}

#[test]
fn a_section_is_suggested_for_every_preset() {
    for p in presets::ALL {
        let mut s = Session::default();
        s.execute(p.commands(s.doc()), "").unwrap();
        let m = mathaxis_core::Model::build(s.doc());
        let Some(Source::Ode(sys)) = Source::of(&m, 0) else {
            continue;
        };
        if sys.states.len() < 2 {
            continue;
        }
        let (text, d) = suggest_section(&sys, &[]);
        let mut sim = s.doc().simulation(p.system);
        sim.view = SimView::Poincare;
        (sim.poincare.expr, sim.poincare.direction) = (text.clone(), d);
        let cuts = mathaxis_numeric::system::Cuts::of(&m, &Source::Ode(sys), &sim);
        assert!(cuts.is_ok(), "{}: {text}", p.id);
        if ["duffing", "driven-pendulum"].contains(&p.id) {
            assert!(text.starts_with("sin("), "{text}");
        }
    }
}

#[test]
fn basins_and_exponents() {
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &["x' = y", "y' = x - x^3 - 0.15 y + 0.3 x^2", "x(0) = 2"],
    );
    w.exec(Cmd::SimView(SimView::Basins));
    w.settle();
    w.shot("cuencas");
    start(
        &mut w,
        &[
            "theta'' = -sin(theta) - 0.2 theta' + 0.3 cos(t)",
            "theta(0) = 1",
        ],
    );
    w.exec(Cmd::SimView(SimView::Basins));
    w.settle();
    w.shot("cuencas-forzado");
    start(&mut w, &["map: x -> r x (1 - x)", "r = 3.7", "x(0) = 0.4"]);
    w.exec(Cmd::SimView(SimView::Lyapunov));
    w.settle();
    w.shot("lyapunov-mapa");
    start(
        &mut w,
        &[
            "x' = 10 (y - x)",
            "y' = x (r - z) - y",
            "z' = x y - 8/3 z",
            "r = 28",
            "x(0) = 1",
            "y(0) = 1",
            "z(0) = 1",
        ],
    );
    let key = w.app().engine.source(0).unwrap().key();
    w.app().forms.exponents.insert(key);
    w.settle();
    w.shot("lyapunov-lorenz");
}
