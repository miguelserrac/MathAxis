//! Figuras con números: cuerpos cerrados e intersecciones numéricas.

use mathaxis_core::{Command, Geo, Kind, Model, Session};
use mathaxis_geometry::figure::{self, line_length, Met};
use std::f64::consts::PI;

const ZONE: [[f64; 2]; 3] = [[-5.0, 5.0]; 3];

fn geo(rows: &[&str]) -> Geo {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    let m = Model::build(s.doc());
    let r = m.rows.last().unwrap();
    assert!(r.error.is_none(), "{:?}", r.error);
    match &r.kind {
        Kind::Geo(g) => (**g).clone(),
        k => panic!("{k:?}"),
    }
}

fn met(rows: &[&str]) -> Met {
    let g = geo(rows);
    let none = |_: &str| None;
    match figure::figure(&g, &none).unwrap() {
        Geo::Meet(a, b) => figure::meet(&a, &b, &none, &ZONE).unwrap(),
        g => panic!("{g:?}"),
    }
}

#[test]
fn bodies_enclose_their_volume() {
    for (row, volume, tol) in [
        ("cylinder((0, 0, 0), (1, 2, 2), 1)", 3.0 * PI, 1e-2),
        ("cone((1, 0, 0), (1, 0, 3), 2)", 4.0 * PI, 1e-2),
        ("cube((1, 2, 3), 2)", 8.0, 1e-12),
        ("dodecahedron((0, 0, 0), 1)", 7.663118960624632, 1e-12),
        // Las dos maneras de recorrer la base, y una base que no es convexa.
        (
            "prism(polygon((0, 0), (2, 0), (2, 2), (1, 1), (0, 2)), 3)",
            9.0,
            1e-12,
        ),
        (
            "prism(polygon((0, 2), (1, 1), (2, 2), (2, 0), (0, 0)), 3)",
            9.0,
            1e-12,
        ),
        (
            "pyramid(polygon((0, 0), (2, 0), (2, 2), (0, 2)), (1, 1, -3))",
            4.0,
            1e-12,
        ),
    ] {
        let g = figure::figure(&geo(&[row]), &|_| None).unwrap();
        let m = figure::body(&g);
        assert!(
            (m.volume() - volume).abs() < tol * volume,
            "{row}: {}",
            m.volume()
        );
        assert!(m.weld(1e-9).is_watertight(), "{row}");
    }
}

#[test]
fn polygons_are_split_without_gaps() {
    let g = geo(&["polygon((0, 0), (4, 0), (4, 3), (3, 3), (3, 1), (1, 1), (1, 3), (0, 3))"]);
    let Geo::Polygon(v) = figure::figure(&g, &|_| None).unwrap() else {
        panic!()
    };
    let p: Vec<_> = v.iter().map(|p| figure::p3(p)).collect();
    let area: f64 = figure::triangulate(&p)
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| p[i as usize]);
            let z = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            assert!(z >= 0.0);
            z / 2.0
        })
        .sum();
    assert!((area - 8.0).abs() < 1e-12);
}

#[test]
fn surfaces_meet_along_curves() {
    // Un plano oblicuo corta al cilindro en una elipse de semiejes 1 y √2.
    let m = met(&[
        "c = cylinder((0, 0, -4), (0, 0, 4), 1)",
        "intersect(c, plane((0, 0, 0), (1, 0, 1)))",
    ]);
    assert_eq!(m.curves.len(), 1);
    let l = line_length(&m.curves[0]);
    assert!((l - 7.640395578055424).abs() < 1e-2, "{l}");
    for p in &m.curves[0] {
        assert!(
            (p[0].hypot(p[1]) - 1.0).abs() < 1e-9 && (p[0] + p[2]).abs() < 1e-9,
            "{p:?}"
        );
    }
    // Una sección que llega a la tapa se cierra por ella.
    let m = met(&["intersect(cylinder((0, 0, 0), (0, 0, 1), 1), plane((0, 0, 0.5), (1, 0, 1)))"]);
    assert_eq!(
        m.curves.len(),
        1,
        "{:?}",
        m.curves.iter().map(Vec::len).collect::<Vec<_>>()
    );
    let c = &m.curves[0];
    let gap: f64 = (0..3).map(|k| (c[0][k] - c[c.len() - 1][k]).powi(2)).sum();
    assert!(gap.sqrt() < 1e-6);
    // El plano medio de un cubo por seis aristas: un hexágono.
    let m = met(&["intersect(cube((0, 0, 0), 2), plane((0, 0, 0), (1, 1, 1)))"]);
    assert_eq!(m.curves.len(), 1);
    assert!((line_length(&m.curves[0]) - 6.0 * 2f64.sqrt()).abs() < 1e-9);
    // Dos cilindros iguales que se cruzan: dos elipses que se cortan.
    let m =
        met(&["intersect(cylinder((-3, 0, 0), (3, 0, 0), 1), cylinder((0, -3, 0), (0, 3, 0), 1))"]);
    let l: f64 = m.curves.iter().map(|c| line_length(c)).sum();
    assert!((l - 2.0 * 7.640395578055424).abs() < 0.05, "{l}");
    // Esfera y gráfica de una función.
    let m = met(&[
        "f(x, y) = x^2 + y^2",
        "s = sphere((0, 0, 0), 2)",
        "intersect(s, f)",
    ]);
    assert_eq!(m.curves.len(), 1);
    let z = (17f64.sqrt() - 1.0) / 2.0;
    assert!(m.curves[0].iter().all(|p| (p[2] - z).abs() < 1e-9));
    // Dos poliedros y uno que no toca nada.
    let m = met(&["intersect(cube((0, 0, 0), 2), octahedron((1, 1, 1), 1))"]);
    assert!(!m.curves.is_empty());
    let m = met(&["intersect(cube((0, 0, 0), 2), cube((5, 0, 0), 2))"]);
    assert!(m.curves.is_empty());
}

#[test]
fn lines_and_curves_meet_at_points() {
    let m = met(&["intersect(cone((0, 0, 0), (0, 0, 2), 1), line((-5, 0, 1), (5, 0, 1)))"]);
    let mut x: Vec<f64> = m.points.iter().map(|p| p[0]).collect();
    x.sort_by(f64::total_cmp);
    assert!(
        x.len() == 2 && (x[0] + 0.5).abs() < 1e-12 && (x[1] - 0.5).abs() < 1e-12,
        "{x:?}"
    );
    let m = met(&["f(x) = x^2", "intersect(circle((0, 0), 1), f)"]);
    assert_eq!(m.points.len(), 2);
    let y = (5f64.sqrt() - 1.0) / 2.0;
    assert!(m.points.iter().all(|p| (p[1] - y).abs() < 1e-12));
    // El contacto también cuenta.
    let m = met(&["f(x) = x^2", "intersect(circle((0, -1), 1), f)"]);
    assert_eq!(m.points.len(), 1, "{:?}", m.points);
    // Un salto no es un corte.
    let m = met(&["f(x) = 1/x", "intersect(segment((-1, 0.5), (1, 0.5)), f)"]);
    assert!(m.points.is_empty(), "{:?}", m.points);
}
