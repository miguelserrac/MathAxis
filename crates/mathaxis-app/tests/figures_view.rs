//! Figuras geométricas en la ventana: dibujo, arrastre y herramientas.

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
fn plane_figures_are_drawn() {
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "A = (-3, -1)",
            "B = (3, -2)",
            "C = (1, 3)",
            "T = polygon(A, B, C)",
            "k = circle(A, B, C)",
            "m = bisector(A, B)",
            "h = perpendicular(line(A, B), C)",
            "angle(B, A, C)",
            "distance(B, C)",
            "area(T)",
            "P = intersect(m, h)",
            "Q = intersect(k, h)",
        ],
    );
    w.exec(Cmd::Mode(ViewMode::D2));
    w.exec(Cmd::Fit);
    sound(&mut w);
    w.shot("geo-plano");
}

#[test]
fn space_figures_are_drawn() {
    let mut w = Window::open([1440.0, 900.0]);
    start(
        &mut w,
        &[
            "s = sphere((0, 0, 0), 1.5)",
            "c = cylinder((-4, 0, -1.5), (-4, 0, 1.5), 1)",
            "k = cone((4, 0, -1.5), (4, 0, 1.5), 1.2)",
            "d = dodecahedron((0, 4, 0), 1)",
            "q = prism(polygon((-1, -5), (1, -5), (1.5, -4), (0, -3), (-1.5, -4)), 2)",
            "l = line((-4, 0, 0), (4, 0, 0.5))",
            "intersect(c, plane((-4, 0, 0), (1, 0, 1)))",
            "A = intersect(l, s)",
            "distance((4, 0, 1.5), (0, 4, 0))",
        ],
    );
    w.exec(Cmd::Mode(ViewMode::D3));
    w.exec(Cmd::Fit);
    sound(&mut w);
    w.shot("geo-espacio");
    let row = w.app().doc.expressions[1].id.clone();
    w.app().selected = Some(row);
    w.exec(Cmd::Theme);
    w.shot("geo-espacio-claro");
}
