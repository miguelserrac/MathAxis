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

#[test]
fn surfaces_with_an_equation_are_intersected() {
    let torus = "T(u, v) = ((2 + cos v) cos u, (2 + cos v) sin u, sin v), u = 0..2pi, v = 0..2pi";
    let torus = torus.split(", u =").next().unwrap();
    for (rows, length, pieces, tol) in [
        // Ventana de Viviani: 8 √2 E(1/√2).
        (
            &["intersect(x^2 + y^2 + z^2 = 4, (x - 1)^2 + y^2 = 1)"][..],
            15.280791,
            0,
            1e-3,
        ),
        (
            &["intersect(x^2 + y^2 + z = 5, x^2 + y^2/4 = 1)"],
            0.0,
            0,
            0.0,
        ),
        (&["intersect(z = x^2 + y^2, z = 1)"], 2.0 * PI, 1, 1e-3),
        (
            &["intersect(z = 4 - x^2 - y^2, z = x^2 + y^2)"],
            2.0 * PI * 2f64.sqrt(),
            1,
            1e-3,
        ),
        (&["intersect(x^2 + y^2 = 1 {y > 0}, z = 1)"], PI, 1, 1e-3),
        (&["intersect(r = 1, z = 1)"], 2.0 * PI, 1, 1e-3),
        // Media vuelta del toro, que en `v` solo llega a pi: círculos en z = 0,5.
        (&[torus, "intersect(T, z = 1/2)"], 8.0 * PI, 2, 1e-3),
        (
            &[
                "S(u, v) = (cos u, sin u, v)",
                "intersect(S, x^2 + y^2 + z^2 = 2)",
            ],
            2.0 * PI,
            1,
            1e-3,
        ),
        // Dos superficies paramétricas.
        (
            &[
                "S(u, v) = (cos u, sin u, v)",
                "T(u, v) = (2 sin v cos u, 2 sin v sin u, 2 cos v)",
                "intersect(S, T)",
            ],
            2.0 * PI,
            1,
            1e-3,
        ),
    ] {
        let m = met(rows);
        let l: f64 = m.curves.iter().map(|c| line_length(c)).sum();
        if length == 0.0 {
            assert!(l > 4.0, "{rows:?}: {l}");
            continue;
        }
        assert!(
            (l - length).abs() < tol * length,
            "{rows:?}: {l} y no {length}"
        );
        if pieces > 0 {
            assert_eq!(m.curves.len(), pieces, "{rows:?}");
        }
    }
}

#[test]
fn planes_and_spheres_are_recognized() {
    let circle = geo(&["intersect(x^2 + y^2 + z^2 - 2x = 3, x + y + z = 1)"]);
    let Geo::Circle { c, r, .. } = &circle else {
        panic!("{circle:?}")
    };
    // El plano pasa por el centro (1, 0, 0).
    let c: Vec<String> = c.iter().map(|e| e.to_string()).collect();
    assert_eq!((c.join(","), r.to_string()), ("1,0,0".into(), "2".into()));
    assert!(matches!(
        geo(&["intersect(x + y = 1, z = 2 x)"]),
        Geo::Line { .. }
    ));
}

#[test]
fn lines_pierce_every_surface() {
    for (rows, want) in [
        (
            &[
                "S(u, v) = (cos u, sin u, v)",
                "intersect(S, line((-3, 0, 1), (3, 0, 2)))",
            ][..],
            vec![-1.0, 1.0],
        ),
        (
            &["intersect(x^2 + y^2/4 + z^2 = 1, line((0, 0, 0), (1, 0, 0)))"],
            vec![-1.0, 1.0],
        ),
        (
            &["intersect(z = x^3 {x > 1/2}, line((0, 0, 0), (1, 0, 1)))"],
            vec![1.0],
        ),
    ] {
        let mut x: Vec<f64> = met(rows).points.iter().map(|p| p[0]).collect();
        x.sort_by(f64::total_cmp);
        assert_eq!(x.len(), want.len(), "{rows:?}: {x:?}");
        assert!(
            x.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-9),
            "{x:?}"
        );
    }
}

#[test]
fn cuts_along_an_edge_of_the_mesh_are_whole() {
    use mathaxis_core::geo::Geo;
    use mathaxis_geometry::figure::{line_length, meet};
    // El plano pasa por los nudos del cilindro.
    let c = Geo::Cylinder {
        a: vec![0.0, 0.0, -2.0],
        b: vec![0.0, 0.0, 2.0],
        r: 1.0,
    };
    for n in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]] {
        let p = Geo::Plane {
            p: vec![0.0; 3],
            n: n.to_vec(),
        };
        let m = meet(&c, &p, &|_| None, &[[-5.0, 5.0]; 3]).unwrap();
        let all: f64 = m.curves.iter().map(|l| line_length(l)).sum();
        assert!((all - 12.0).abs() < 1e-6, "{n:?} {all}");
    }
    // Por la costura del medio toro que se dibuja por defecto, donde empieza y termina una de sus variables.
    let m = met(&[
        "intersect(((2 + cos(v)) cos(u), (2 + cos(v)) sin(u), sin(v)), plane((0, 0, 0), (0, 1, 0)))",
    ]);
    let all: f64 = m.curves.iter().map(|l| line_length(l)).sum();
    assert!((all - 2.0 * std::f64::consts::PI).abs() < 1e-2, "{all}");
}
