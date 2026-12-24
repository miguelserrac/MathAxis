//! Color de las superficies por expresiones y curvaturas.

use mathaxis_core::{
    document::{Command, Session},
    model::Kind,
    program::eval_const,
    Model, S,
};

fn model(rows: &[&str]) -> Model {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
        s.define_missing(None);
    }
    Model::build(s.doc())
}

fn at(row: &str, tint: &str, p: &[(&str, f64)]) -> f64 {
    let m = model(&[row]);
    let e = m.tint(&m.rows[0].kind, tint).unwrap();
    let v = |n: &str| p.iter().find(|q| q.0 == n).map(|q| q.1);
    eval_const(&e, &v).unwrap()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9 * (1.0 + b.abs()), "{a} != {b}");
}

#[test]
fn curvatures_match_known_surfaces() {
    // Paraboloide en el vértice: curvaturas principales 2 y 2.
    let o = [("x", 0.0), ("y", 0.0)];
    close(at("z = x^2 + y^2", "curvature", &o), 4.0);
    close(at("z = x^2 + y^2", "mean_curvature", &o), 2.0);
    close(at("z = x^2 - y^2", "curvature", &o), -4.0);
    close(at("z = x^2 - y^2", "mean_curvature", &o), 0.0);
    // Esfera de radio 2 como superficie implícita.
    let k = 1.0 / 3f64.sqrt() * 2.0;
    let p = [("x", k), ("y", k), ("z", -k)];
    close(at("x^2 + y^2 + z^2 = 4", "curvature", &p), 0.25);
    close(at("x^2 + y^2 + z^2 = 4", "mean_curvature", &p).abs(), 0.5);
    // Toro de radios 3 y 1: K = cos v / (r (R + r cos v)).
    let torus = "((3 + cos(v)) cos(u), (3 + cos(v)) sin(u), sin(v))";
    let v = 0.7f64;
    let p = [("u", 1.1), ("v", v)];
    close(at(torus, "curvature", &p), v.cos() / (3.0 + v.cos()));
}

#[test]
fn any_expression_of_the_point_is_a_color() {
    let p = [("x", 1.0), ("y", 2.0)];
    close(at("z = x + y", "height", &p), 3.0);
    close(at("z = x + y", "x z", &p), 3.0);
    let m = model(&["z = x + y", "k = 4", "f(s) = s^2"]);
    let e = m.tint(&m.rows[0].kind, "k f(y)").unwrap();
    let v = |n: &str| match n {
        "k" => Some(4.0),
        "y" => Some(3.0),
        _ => None,
    };
    close(eval_const(&e, &v).unwrap(), 36.0);
}

#[test]
fn impossible_colors_are_explained() {
    let m = model(&[
        "z = x + y",
        "sphere((0, 0, 0), 1)",
        "cone((0,0,0),(0,0,1),1)",
    ]);
    let k = |i: usize| &m.rows[i].kind;
    let id = |i: usize, t: &str| m.tint(k(i), t).unwrap_err().id;
    assert_eq!(id(0, "q x"), S::TintUnknown);
    assert_eq!(id(0, "x = 2"), S::TintScalar);
    assert!(matches!(k(2), Kind::Geo(_)));
    assert_eq!(id(2, "curvature"), S::TintMesh);
    assert!(m.tint(k(0), "(x, y)").is_err());
    assert!(m.tint(k(0), "sin(").is_err());
}
