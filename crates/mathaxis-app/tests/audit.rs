//! Un caso por cada fallo encontrado al revisar la versión 0.1.0.

mod common;

use common::{start, Window};
use egui::{pos2, vec2, Rect};
use mathaxis_app::{actions::Cmd, bottom, inspector::eigenvalues, stage};
use mathaxis_core::document::{Mechanism, ViewMode};

fn ode(w: &Window) -> String {
    w.0.state().engine.leaders(&w.0.state().doc)[0].to_string()
}

/// El encuadre de un péndulo incluye el pivote y todo el recorrido posible.
#[test]
fn pendulums_are_framed_with_their_pivot() {
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::Example("pendulo-doble"));
    assert_eq!(ode(&w), "0");
    let key = w.app().system().unwrap().1.key();
    w.app().simulate(&key, |s| {
        s.mechanism = Mechanism::DoublePendulum;
        s.view = mathaxis_core::document::SimView::Trajectory;
    });
    w.app().view(|v| v.mode = ViewMode::D2);
    w.exec(Cmd::Fit);
    let a = w.app();
    let len: f64 = ["L_1", "L_2"]
        .iter()
        .map(|n| a.engine.values.get(*n).copied().unwrap_or(1.0))
        .sum();
    let p = a.doc.view.plane;
    let size = a.viewer.size;
    let half = [
        p.width / 2.0,
        p.width * p.stretch * f64::from(size[1] / size[0]) / 2.0,
    ];
    for k in 0..2 {
        assert!(p.center[k].abs() < 0.05 * len, "{p:?}");
        assert!(half[k] > len, "{p:?}");
    }
    assert!(half[1] < 1.6 * len, "{p:?}");
}

/// Una telaraña se encuadra por la órbita, no por la función entera.
#[test]
fn a_cobweb_fills_the_view() {
    let mut w = Window::open([1280.0, 720.0]);
    start(&mut w, &["map: x -> r x (1 - x)", "r = 3.7", "x(0) = 0.2"]);
    w.exec(Cmd::Fit);
    let p = w.app().doc.view.plane;
    let size = w.app().viewer.size;
    let h = p.width * p.stretch * f64::from(size[1] / size[0]);
    assert!(h < 2.0, "{p:?}");
    assert!((p.center[1] - 0.5).abs() < 0.3, "{p:?}");
}

#[test]
fn conjugate_eigenvalues_are_short() {
    assert_eq!(eigenvalues(&[(0.0, 1.0), (0.0, -1.0)]), "±i");
    assert_eq!(
        eigenvalues(&[(0.75, 0.6614), (0.75, -0.6614)]),
        "0.75 ± 0.6614i"
    );
    assert_eq!(eigenvalues(&[(0.0, -1.0)]), "−i");
    assert_eq!(
        eigenvalues(&[(-2.0, 0.0), (1.0, 2.0), (1.0, -2.0)]),
        "-2,  1 ± 2i"
    );
}

/// La tabla de una superficie recorre `x` y después `y`.
#[test]
fn surface_tables_follow_the_grid() {
    let mut w = Window::open([1280.0, 720.0]);
    start(&mut w, &["z = x + y"]);
    let t = bottom::table(w.app()).unwrap();
    assert_eq!(t.rows.len(), 41 * 41);
    for (a, b) in t.rows.iter().zip(&t.rows[1..]) {
        assert!(
            b[1] > a[1] || (b[1] == a[1] && b[0] > a[0]),
            "{a:?} antes que {b:?}"
        );
    }
}

/// Ningún rótulo del inspector se recorta en su ancho habitual.
#[test]
fn inspector_labels_fit() {
    for lang in [mathaxis_core::Lang::Es, mathaxis_core::Lang::En] {
        let ctx = egui::Context::default();
        mathaxis_app::theme::install(&ctx);
        let labels = [
            mathaxis_core::S::KeepPoints,
            mathaxis_core::S::DiscardSteps,
            mathaxis_core::S::DiscardTime,
            mathaxis_core::S::ValuesCount,
            mathaxis_core::S::RelTolerance,
        ];
        for pass in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                for l in labels {
                    let f = egui::FontId::proportional(12.5);
                    let g = ui.painter().layout_no_wrap(
                        l.text(lang).to_owned(),
                        f,
                        egui::Color32::WHITE,
                    );
                    let room = 276.0 * 0.58;
                    assert!(pass == 0 || g.size().x + 6.0 <= room, "{}", l.text(lang));
                }
            });
            out.textures_delta.clear();
        }
    }
}

/// Los controles del visor no tapan el nombre del eje ni la leyenda.
#[test]
fn viewer_controls_leave_the_axis_name_free() {
    let mut w = Window::open([1280.0, 720.0]);
    start(&mut w, &["y = x"]);
    w.app().view(|v| v.mode = ViewMode::Split);
    w.settle();
    w.shot("dividida-ejes");
    let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 500.0));
    let (flat, _) = stage::split(full, ViewMode::Split);
    let ctx = egui::Context::default();
    mathaxis_app::theme::install(&ctx);
    let doc = w.app().doc.clone();
    let t = mathaxis_app::theme::Tokens::get(true);
    let bar = Rect::from_min_max(
        pos2(full.right() - stage::CONTROLS.x, 0.0),
        pos2(full.right(), stage::CONTROLS.y),
    );
    for _ in 0..2 {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let p = ui.ctx().layer_painter(egui::LayerId::background());
            stage::paint_plane(
                &p,
                flat.unwrap(),
                &doc,
                &mut w.app().engine,
                &t,
                true,
                stage::CONTROLS,
            );
        });
        out.textures_delta.clear();
        let texts = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(x) => Some((x.visual_bounding_rect(), x.galley.text().to_owned())),
            _ => None,
        });
        for (r, s) in texts {
            assert!(!r.intersects(bar), "«{s}» queda bajo los controles");
        }
    }
}
