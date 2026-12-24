//! Puntos que se arrastran y herramientas de geometría con el ratón.

mod common;

use common::{start, Window};
use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, Rect};
use mathaxis_app::{
    actions::Cmd, app::RibbonTab, engine::eye_of, geometry::Make, plane::Map, stage,
};
use mathaxis_core::document::{SpaceMode, ViewMode};

const SIZE: [f32; 2] = [1440.0, 900.0];

/// Rectángulos del plano y del espacio en la ventana.
fn views(w: &mut Window) -> (Option<Rect>, Option<Rect>) {
    let c = w.app().viewer.center;
    let s = w.app().viewer.size;
    let full = Rect::from_center_size(c, vec2(s[0], s[1]));
    stage::split(full, w.app().doc.view.mode)
}

fn flat(w: &mut Window, p: [f64; 2]) -> Pos2 {
    let r = views(w).0.unwrap();
    Map::new(r, &w.app().doc.view.plane).to_screen(p)
}

fn solid(w: &mut Window, p: [f64; 3]) -> Pos2 {
    let r = views(w).1.unwrap();
    let v = w.app().doc.view.clone();
    let q = eye_of(&v, [f64::from(r.width()), f64::from(r.height())]).project(p);
    let q = q.unwrap();
    r.min + vec2(q[0] as f32, q[1] as f32)
}

fn button(p: Pos2, pressed: bool, m: Modifiers) -> Event {
    Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed,
        modifiers: m,
    }
}

fn click(w: &mut Window, p: Pos2) {
    w.frames(vec![Event::PointerMoved(p)]);
    let m = Modifiers::NONE;
    w.frames(vec![button(p, true, m), button(p, false, m)]);
}

fn drag(w: &mut Window, a: Pos2, b: Pos2, m: Modifiers) {
    w.frames(vec![Event::ModifiersChanged(m), Event::PointerMoved(a)]);
    w.frames(vec![button(a, true, m)]);
    for k in 1..=4 {
        w.frames(vec![Event::PointerMoved(a + (b - a) * (k as f32 / 4.0))]);
    }
    w.frames(vec![button(b, false, m)]);
    w.frames(vec![Event::ModifiersChanged(Modifiers::NONE)]);
}

fn rows(w: &mut Window) -> Vec<String> {
    let d = w.app().doc.clone();
    d.expressions.iter().map(|r| r.input.clone()).collect()
}

#[test]
fn a_point_is_dragged_on_the_plane() {
    let mut w = Window::open(SIZE);
    start(
        &mut w,
        &[
            "A = (1, 2)",
            "B = (-3, 1)",
            "segment(A, B)",
            "M = midpoint(A, B)",
            "C = (c, 2 c)",
        ],
    );
    w.exec(Cmd::Mode(ViewMode::D2));
    w.exec(Cmd::Fit);
    let view = w.app().doc.view.clone();
    let (a, b) = (flat(&mut w, [1.0, 2.0]), flat(&mut w, [2.02, -0.98]));
    drag(&mut w, a, b, Modifiers::NONE);
    // El imán lo lleva a la rejilla.
    assert_eq!(rows(&mut w)[0], "A = (2, -1)");
    assert_eq!(w.app().doc.view.plane, view.plane, "la vista no se mueve");
    // Un solo paso de deshacer para todo el arrastre.
    w.exec(Cmd::Undo);
    assert_eq!(rows(&mut w)[0], "A = (1, 2)");
    // Sin imán queda donde se suelta.
    drag(&mut w, a, b, Modifiers::ALT);
    let t = rows(&mut w)[0].clone();
    assert!(t.starts_with("A = (2.0") && t.contains("-0.9"), "{t}");
    // Un punto calculado no se arrastra: se desplaza la vista.
    let m = w.app().doc.view.plane;
    let p = {
        let v = w.app().engine.values.clone();
        assert!(v.contains_key("c"));
        let (x, y) = (-0.5, 0.0);
        flat(&mut w, [x, y])
    };
    drag(&mut w, p, p + vec2(60.0, 0.0), Modifiers::NONE);
    assert_ne!(w.app().doc.view.plane, m);
}

#[test]
fn dragging_changes_the_parameters_it_uses() {
    let mut w = Window::open(SIZE);
    start(&mut w, &["C = (c, 2 c)"]);
    w.exec(Cmd::Mode(ViewMode::D2));
    let a = flat(&mut w, [1.0, 2.0]);
    let b = flat(&mut w, [2.0, 4.0]);
    drag(&mut w, a, b, Modifiers::NONE);
    let c = w.app().doc.value("c").unwrap();
    assert!((c - 2.0).abs() < 1e-9, "{c}");
    assert_eq!(rows(&mut w)[0], "C = (c, 2 c)");
}

#[test]
fn a_point_is_dragged_in_space() {
    let mut w = Window::open(SIZE);
    start(&mut w, &["A = (1, 1, 1)", "B = (0, 0, c)"]);
    w.exec(Cmd::Mode(ViewMode::D3));
    let (a, b) = (
        solid(&mut w, [1.0, 1.0, 1.0]),
        solid(&mut w, [2.0, 0.0, 1.0]),
    );
    drag(&mut w, a, b, Modifiers::NONE);
    assert_eq!(rows(&mut w)[0], "A = (2, 0, 1)");
    let c = solid(&mut w, [2.0, 0.0, 2.0]);
    let v = w.app().doc.view.clone();
    drag(&mut w, b, c, Modifiers::SHIFT);
    assert_eq!(w.app().doc.view, v, "la vista no se mueve");
    assert_eq!(rows(&mut w)[0], "A = (2, 0, 2)");
    // Con un parámetro se mueve por su recta.
    let (a, b) = (
        solid(&mut w, [0.0, 0.0, 1.0]),
        solid(&mut w, [0.0, 0.0, 2.0]),
    );
    drag(&mut w, a, b, Modifiers::NONE);
    let v = w.app().doc.value("c").unwrap();
    assert!((v - 2.0).abs() < 0.02, "{v}");
}

#[test]
fn tools_build_with_clicks() {
    let mut w = Window::open(SIZE);
    start(&mut w, &["A = (1, 2)"]);
    w.exec(Cmd::Mode(ViewMode::D2));
    w.app().ribbon = RibbonTab::Geometry;
    let at = |w: &mut Window, x: f64, y: f64| {
        let p = flat(w, [x, y]);
        click(w, p);
    };
    w.exec(Cmd::Make(Make::Segment));
    at(&mut w, 1.0, 2.0);
    at(&mut w, -2.0, 1.0);
    assert_eq!(
        rows(&mut w),
        ["A = (1, 2)", "B = (-2, 1)", "l = segment(A, B)"]
    );
    w.exec(Cmd::Undo);
    assert_eq!(rows(&mut w), ["A = (1, 2)"], "un solo paso");
    w.exec(Cmd::Redo);
    // La herramienta sigue activa hasta que se deja.
    at(&mut w, 1.0, 2.0);
    at(&mut w, 2.0, -1.0);
    assert_eq!(rows(&mut w)[4], "m = segment(A, C)");
    w.exec(Cmd::Make(Make::Polygon));
    for (x, y) in [(3.0, 3.0), (4.0, 3.0), (4.0, 4.0)] {
        at(&mut w, x, y);
    }
    w.shot("geo-herramienta");
    at(&mut w, 3.0, 3.0);
    assert_eq!(rows(&mut w).last().unwrap(), "c = polygon(D, E, F)");
    w.exec(Cmd::Make(Make::Perpendicular));
    at(&mut w, -0.5, 1.5);
    at(&mut w, 3.0, 3.0);
    assert_eq!(rows(&mut w).last().unwrap(), "n = perpendicular(l, D)");
    // Un punto nuevo encima de un objeto queda sujeto a él.
    w.exec(Cmd::Make(Make::Point));
    at(&mut w, -0.5, 1.5);
    let t = rows(&mut w).last().unwrap().clone();
    assert!(t.starts_with("G = pointon(l, 0.5"), "{t}");
    w.exec(Cmd::Make(Make::Area));
    at(&mut w, 3.8, 3.2);
    assert_eq!(rows(&mut w).last().unwrap(), "d = area(c)");
    w.key(Modifiers::NONE, Key::Escape);
    assert!(w.app().viewer.draft.is_none());
    let m = w.app().engine.model.clone();
    assert!(m.rows.iter().all(|r| r.error.is_none()));
    // Pulsar una figura la selecciona.
    at(&mut w, 1.0, 2.0);
    let first = w.app().doc.expressions[0].id.clone();
    assert_eq!(w.app().selected, Some(first));
    w.shot("geo-cinta");
}

#[test]
fn bodies_are_built_in_space() {
    let mut w = Window::open([1280.0, 720.0]);
    start(&mut w, &[]);
    w.app().ribbon = RibbonTab::Geometry;
    w.exec(Cmd::Mode(ViewMode::D3));
    w.exec(Cmd::Space(SpaceMode::Open));
    let at = |w: &mut Window, p: [f64; 3]| {
        let p = solid(w, p);
        click(w, p);
    };
    w.exec(Cmd::Make(Make::Sphere));
    at(&mut w, [2.0, 2.0, 0.0]);
    at(&mut w, [3.0, 2.0, 0.0]);
    w.exec(Cmd::Make(Make::Polygon));
    for p in [[-2.0, -2.0], [0.0, -2.0], [0.0, 0.0], [-2.0, -2.0]] {
        at(&mut w, [p[0], p[1], 0.0]);
    }
    w.exec(Cmd::Make(Make::Prism));
    at(&mut w, [-1.0, -2.0, 0.0]);
    let p = solid(&mut w, [-2.0 / 3.0, -4.0 / 3.0, 1.5]);
    w.frames(vec![Event::PointerMoved(p)]);
    w.shot("geo-prisma");
    click(&mut w, p);
    let r = rows(&mut w);
    assert!(r.iter().any(|t| t == "c = sphere(A, B)"), "{r:?}");
    let last = r.last().unwrap();
    assert!(last.contains("= prism(") && last.contains(", 1.5"), "{r:?}");
    let m = w.app().engine.model.clone();
    assert!(m.rows.iter().all(|r| r.error.is_none()), "{r:?}");
}

#[test]
fn trails_remember_the_way() {
    let mut w = Window::open(SIZE);
    start(
        &mut w,
        &[
            "A = (3, 0)",
            "k = circle((0, 0), 2)",
            "P = pointon(k, 0.5)",
            "l = bisector(A, P)",
        ],
    );
    w.exec(Cmd::Mode(ViewMode::D2));
    let ids: Vec<String> = {
        let d = w.app().doc.clone();
        d.expressions.iter().map(|r| r.id.clone()).collect()
    };
    for i in [2, 3] {
        w.app().selected = Some(ids[i].clone());
        w.exec(Cmd::Trail);
    }
    let on = |a: f64| [-2.0 * a.cos(), 2.0 * a.sin()];
    for k in 0..12 {
        let (a, b) = (
            flat(&mut w, on(0.4 * f64::from(k))),
            flat(&mut w, on(0.4 + 0.4 * f64::from(k))),
        );
        drag(&mut w, a, b, Modifiers::ALT);
    }
    assert!(w.app().engine.trails.len() == 2);
    assert!(rows(&mut w)[2] != "P = pointon(k, 0.5)");
    w.frames(vec![Event::PointerMoved(pos2(700.0, 700.0))]);
    w.shot("geo-rastro");
    w.exec(Cmd::ClearTrails);
    w.settle();
}
