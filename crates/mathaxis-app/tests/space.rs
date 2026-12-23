//! El espacio sin caja en la ventana: navegación, avisos y paneles.

mod common;

use common::{start, Window};
use egui::{pos2, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, TouchPhase};
use egui_kittest::kittest::{NodeT, Queryable};
use mathaxis_app::{
    actions::{Cmd, MeshFormat},
    app::InspectorTab,
    engine::eye_of,
};
use mathaxis_core::document::SpaceMode;

/// Botones a la vista con este texto y su centro.
fn buttons(w: &Window, text: &str) -> Vec<Pos2> {
    w.0.query_all_by_label(text)
        .filter_map(|n| n.accesskit_node().bounding_box())
        .map(|b| pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
        .collect()
}

/// El del aviso, que está dentro del visor y no en la cinta.
fn chip(w: &Window, text: &str) -> Option<Pos2> {
    buttons(w, text)
        .into_iter()
        .find(|p| p.y > 100.0 && p.y < 220.0 && p.x < 1100.0)
}

fn click(w: &mut Window, at: Pos2) {
    let b = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    w.frames(vec![Event::PointerMoved(at)]);
    w.frames(vec![b(true), b(false)]);
}

fn wheel(w: &mut Window, y: f32) {
    w.frames(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: egui::vec2(0.0, y),
        phase: TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }]);
}

fn eye(w: &mut Window) -> mathaxis_render::Eye {
    let s = w.app().viewer.size.map(f64::from);
    eye_of(&w.app().doc.view, s)
}

#[test]
fn what_is_out_of_view_is_offered_and_never_imposed() {
    let mut w = Window::open([1280.0, 720.0]);
    start(&mut w, &["x^2+y^2+z^2=4"]);
    w.exec(Cmd::Mode(mathaxis_core::document::ViewMode::D3));
    let before = w.app().doc.view.camera;
    // Algo lejano no mueve la cámara: se ofrece encuadrarlo.
    w.app()
        .insert(vec!["(x-60)^2+y^2+z^2=9".into()], mathaxis_core::S::Paste);
    w.settle();
    assert_eq!(w.app().doc.view.camera, before);
    w.shot("abierto-aviso");
    let at = chip(&w, "Encuadrar").expect("no se ofrece encuadrar");
    click(&mut w, at);
    let e = eye(&mut w);
    let size = e.size;
    for x in [-2.0, 63.0] {
        let p = e.project([x, 0.0, 0.0]).unwrap();
        assert!(p[0] > 0.0 && p[0] < size[0] && p[1] > 0.0 && p[1] < size[1]);
    }
    assert!(chip(&w, "Encuadrar").is_none());
    // Con Mayús, solo la selección.
    w.app().selected = Some(w.app().doc.expressions[1].id.clone());
    w.key(Modifiers::SHIFT, Key::F);
    let e = eye(&mut w);
    assert!((e.center[0] - 60.0).abs() < 0.5, "{:?}", e.center);
    assert!(e.unit[0] < 4.0);
}

#[test]
fn the_wheel_zooms_towards_the_cursor_without_limits() {
    let mut w = Window::open([1280.0, 720.0]);
    start(&mut w, &["z = sin(x) cos(y)"]);
    w.key(Modifiers::NONE, Key::F);
    let at = pos2(560.0, 470.0);
    w.frames(vec![Event::PointerMoved(at)]);
    let first = eye(&mut w);
    for _ in 0..60 {
        wheel(&mut w, 120.0);
    }
    let last = eye(&mut w);
    let k = first.unit[0] / last.unit[0];
    assert!(k > 1e3, "{k}");
    // El centro se ha acercado a un punto de la superficie bajo el cursor.
    let c = last.center;
    assert!((c[2] - c[0].sin() * c[1].cos()).abs() < 0.02, "{c:?}");
    w.shot("abierto-acercado");
    for _ in 0..140 {
        wheel(&mut w, -120.0);
    }
    let far = eye(&mut w);
    assert!(far.unit[0] / first.unit[0] > 1e3, "{}", far.unit[0]);
    w.shot("abierto-alejado");
}

#[test]
fn a_box_is_optional_and_says_what_it_cuts() {
    let mut w = Window::open([1280.0, 720.0]);
    start(&mut w, &["x^2+y^2+z^2=4"]);
    w.exec(Cmd::Mode(mathaxis_core::document::ViewMode::D3));
    w.exec(Cmd::Space(SpaceMode::Box));
    let b = w.app().doc.view.bounds;
    assert!(b.x[1] > 2.0 && b.x[1] < 3.0, "{b:?}");
    assert!(chip(&w, "Ampliar").is_none());
    w.app()
        .insert(vec!["x^2+y^2+z^2=100".into()], mathaxis_core::S::Paste);
    w.settle();
    w.shot("caja-aviso");
    let at = chip(&w, "Ampliar").expect("no se ofrece ampliar");
    click(&mut w, at);
    let b = w.app().doc.view.bounds;
    assert!(b.x[1] >= 10.0 && b.z[0] <= -10.0, "{b:?}");
    assert!(chip(&w, "Ampliar").is_none());
    w.app().tab = InspectorTab::View;
    w.settle();
    w.shot("caja-inspector");
    w.exec(Cmd::Undo);
    w.exec(Cmd::Undo);
    w.exec(Cmd::Space(SpaceMode::Open));
    w.app().tab = InspectorTab::View;
    w.settle();
    w.shot("abierto-inspector");
}

#[test]
fn endless_surfaces_are_exported_by_region() {
    let mut w = Window::open([1280.0, 720.0]);
    start(&mut w, &["z = x^2/4 - y^2/4"]);
    w.app().tab = InspectorTab::Style;
    let id = w.app().doc.expressions[0].id.clone();
    w.exec(Cmd::Mesh(MeshFormat::StlBinary));
    std::thread::sleep(std::time::Duration::from_millis(500));
    w.settle();
    w.settle();
    assert!(w.app().engine.region.is_some());
    w.shot("abierto-exportar");
    w.app().dialog = None;
    w.settle();
    assert!(w.app().engine.region.is_none());
    // Con dominio propio en todos los ejes ya no hace falta región.
    w.app().style(&id, |s| {
        s.domain.insert("x".into(), [-2.0, 2.0]);
        s.domain.insert("y".into(), [-1.0, 1.0]);
    });
    w.settle();
    w.shot("abierto-estilo");
    w.exec(Cmd::Mesh(MeshFormat::StlBinary));
    std::thread::sleep(std::time::Duration::from_millis(500));
    w.settle();
    w.settle();
    assert!(w.app().engine.region.is_none());
}
