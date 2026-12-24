//! Aspecto de las superficies: color por expresión, transparencia y sombras.

mod common;
use common::*;

use mathaxis_app::app::{App, InspectorTab};
use mathaxis_core::{
    colormap::Colormap,
    document::{Fill, Style},
};
use mathaxis_render::Eye;

/// Cambia el estilo de la fila `i` y espera a que se vea.
fn style(w: &mut Window, i: usize, f: impl FnOnce(&mut Style)) {
    let id = w.app().doc.expressions[i].id.clone();
    w.app().style(&id, f);
    w.settle();
}

/// Mira la fila `i` en la pestaña de estilo.
fn inspect(w: &mut Window, i: usize) {
    let id = w.app().doc.expressions[i].id.clone();
    let a = w.app();
    a.selected = Some(id);
    a.tab = InspectorTab::Style;
    w.settle();
}

fn scales(a: &mut App) -> Vec<(String, [f64; 2])> {
    let v = &a.doc.view;
    let eye = Eye::new(&v.camera, &v.bounds, v.equal, true, [800.0, 800.0]);
    let doc = a.doc.clone();
    let s = a.engine.scales(&doc, Some(&eye));
    s.into_iter().map(|s| (s.name, s.range)).collect()
}

#[test]
fn surfaces_are_colored_by_an_expression() {
    let mut w = Window::open([1440.0, 900.0]);
    start(&mut w, &["z = x^2/4 - y^2/4 {-3<=x<=3, -3<=y<=3}"]);
    inspect(&mut w, 0);
    style(&mut w, 0, |s| s.tint = "x + k y".into());
    // Un parámetro sin definir se explica y no deja la superficie sin dibujar.
    let e = w.app().engine.tint_error(0).expect("falta k").clone();
    assert!(e.text(mathaxis_core::strings::Lang::Es).contains('k'));
    assert!(scales(w.app()).is_empty());
    style(&mut w, 0, |s| s.tint = "x + 1".into());
    assert!(w.app().engine.tint_error(0).is_none());
    let s = scales(w.app());
    assert_eq!(s.len(), 1);
    assert!(s[0].1[0] < -1.9 && s[0].1[1] > 3.9, "{s:?}");
    w.shot("tinte-expresion");
    // La silla se curva sobre todo en el centro: −1/4 en el origen.
    style(&mut w, 0, |s| {
        s.tint = "curvature".into();
        s.colormap = Colormap::Viridis;
    });
    let s = scales(w.app());
    assert!((s[0].1[0] + 0.25).abs() < 0.01, "{s:?}");
    w.shot("tinte-curvatura");
    style(&mut w, 0, |s| s.tint_range = Some([-1.0, 1.0]));
    assert_eq!(scales(w.app())[0].1, [-1.0, 1.0]);
}

#[test]
fn crossing_glass_and_shadows_are_shown() {
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "x^2 + y^2 + z^2 = 4",
            "z = x/2 {-3<=x<=3, -3<=y<=3}",
            "((2.6 + 0.5cos v)cos u, (2.6 + 0.5cos v)sin u, 0.5sin v)",
        ],
    );
    for i in 0..2 {
        style(&mut w, i, |s| {
            s.fill = Fill::Translucent;
            s.opacity = 0.45;
        });
    }
    w.app().view(|v| v.occlusion = true);
    w.settle();
    w.app().tab = InspectorTab::View;
    w.shot("cristales");
    style(&mut w, 0, |s| s.fill = Fill::Solid);
    w.shot("sombras");
}

#[test]
fn a_section_is_dragged_and_seen_in_the_plane() {
    use mathaxis_app::{actions::Cmd, engine::section::Slice};
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "x^2 + y^2 + z^2 = 9",
            "z = x y / 3",
            "((2 + cos(v)) cos(u), (2 + cos(v)) sin(u), sin(v)), u = 0..2pi, v = 0..2pi",
            "cylinder((0, 0, -2), (0, 0, 2), 1)",
        ],
    );
    w.exec(Cmd::Slice);
    w.settle();
    w.shot("seccion");
    let doc = w.app().doc.clone();
    let s = Slice::of(&doc.view.section.unwrap());
    // Cada punto del corte está en el plano y en su superficie.
    let seen = |w: &mut Window, s: &Slice| {
        let doc = w.app().doc.clone();
        let mut far = [0.0f64; 4];
        let mut count = [0; 4];
        for (i, l) in w.app().engine.slice(&doc, s, None) {
            for p in l.as_ref().as_ref().unwrap() {
                let mathaxis_app::pieces::Prim::Line(l) = &p.prim else {
                    continue;
                };
                for q in l {
                    let [x, y, z] = s.lift([q[0], q[1]]);
                    let r = x.hypot(y);
                    let e = match i {
                        0 => (x * x + y * y + z * z).sqrt() - 3.0,
                        1 => z - x * y / 3.0,
                        2 => (r - 2.0).hypot(z) - 1.0,
                        _ => (r - 1.0).abs().min((z.abs() - 2.0).abs()),
                    };
                    far[i] = far[i].max(e.abs());
                    count[i] += 1;
                }
            }
        }
        assert!(count.iter().all(|n| *n > 3), "{count:?}");
        assert!(far.iter().all(|e| *e < 2e-3), "{far:?}");
    };
    seen(&mut w, &s);
    // El tirador está en el centro de la vista del espacio.
    let [wide, high] = w.app().viewer.size;
    let whole = egui::Rect::from_center_size(w.app().viewer.center, egui::vec2(wide, high));
    let (_, solid) = mathaxis_app::stage::split(whole, doc.view.mode);
    let c = solid.unwrap().center();
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    w.frames(vec![egui::Event::PointerMoved(c), press(c, true)]);
    for k in 1..=6 {
        let to = c + egui::vec2(3.0, 2.0) * k as f32;
        w.frames(vec![egui::Event::PointerMoved(to)]);
    }
    w.frames(vec![press(c + egui::vec2(18.0, 12.0), false)]);
    w.settle();
    let moved = Slice::of(&w.app().doc.view.section.unwrap());
    assert!((moved.d - s.d).abs() > 0.3, "{} {}", moved.d, s.d);
    seen(&mut w, &moved);
    w.shot("seccion_movida");
    // Un arrastre es un solo paso del historial.
    w.exec(Cmd::Undo);
    w.settle();
    assert_eq!(Slice::of(&w.app().doc.view.section.unwrap()), s);
    let oblique = |v: &mut mathaxis_core::document::View| {
        let s = v.section.as_mut().unwrap();
        (s.normal, s.offset, s.cut) = ([1.0, 1.0, 1.0], 0.5, false);
    };
    w.app().view(oblique);
    w.settle();
    let s = Slice::of(&w.app().doc.view.section.unwrap());
    seen(&mut w, &s);
    w.shot("seccion_oblicua");
    w.exec(Cmd::Slice);
    w.settle();
    assert!(w.app().doc.view.section.is_none());
}

#[test]
fn captions_follow_their_objects() {
    use mathaxis_app::formula::layout::Draw;
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "y = a x^2 / 4",
            "P = (-3, 2)",
            "polygon((1, -4), (5, -4), (3, -1))",
        ],
    );
    let mut s = w.app().hub.session.lock();
    s.define_missing(None);
    drop(s);
    w.settle();
    style(&mut w, 0, |s| {
        s.caption = "Parábola $y = a x^2/4$ con a = {a}".into();
        s.caption_at = 0.8;
    });
    style(&mut w, 1, |s| {
        s.caption = "Punto de partida, ñ y {q}".into()
    });
    style(&mut w, 2, |s| {
        s.caption = r"$\frac{b h}{2}$ = {4*3/2}".into()
    });
    let read = |w: &mut Window, i: usize| -> String {
        let doc = w.app().doc.clone();
        let l = w.app().engine.caption(&doc, i).unwrap();
        let c = l.items.iter().filter_map(|i| match i.draw {
            Draw::Glyph { c, .. } => Some(c),
            _ => None,
        });
        c.collect()
    };
    assert!(read(&mut w, 0).ends_with("cona=1"), "{}", read(&mut w, 0));
    // Lo que no tiene valor se dice, y no hace fallar el dibujo.
    assert!(read(&mut w, 1).ends_with("ñy?"));
    assert!(read(&mut w, 2).ends_with("=6"));
    w.shot("textos_plano");
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "z = sin(x) cos(y) {-3<=x<=3, -3<=y<=3}",
            "(4 cos(t), 4 sin(t), t / 3), t = 0..4pi",
            "(0, 0, 3)",
        ],
    );
    style(&mut w, 0, |s| {
        s.caption = "Superficie $z = sin(x) cos(y)$".into()
    });
    style(&mut w, 1, |s| s.caption = "Hélice".into());
    style(&mut w, 2, |s| s.caption = "$P_0$".into());
    w.shot("textos_espacio");
}

#[test]
fn two_surfaces_meet_along_a_drawn_curve() {
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "x^2 + y^2 + z^2 = 9",
            "z = x y / 3 {-3<=x<=3, -3<=y<=3}",
            "intersect(x^2 + y^2 + z^2 = 9, z = x y / 3)",
        ],
    );
    for i in 0..2 {
        style(&mut w, i, |s| {
            s.fill = Fill::Translucent;
            s.opacity = 0.4;
        });
    }
    let doc = w.app().doc.clone();
    let c = w.app().engine.cloud(&doc, 2);
    assert!(c.len() > 20);
    for [x, y, z] in c {
        assert!((x * x + y * y + z * z - 9.0).abs() < 1e-6 && (z - x * y / 3.0).abs() < 1e-6);
    }
    w.shot("corte_superficies");
}
