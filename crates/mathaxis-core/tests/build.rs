//! Construcciones que preparan las herramientas de la ventana y el servidor.

use mathaxis_core::{
    build::{assemble, dependents, Pick},
    drag::Goal,
    Command, Model, Session,
};

fn session(rows: &[&str]) -> Session {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    s
}

fn id(s: &Session, k: usize) -> String {
    s.doc().expressions[k].id.clone()
}

/// Texto de todas las filas después de aplicar una construcción.
fn built(s: &mut Session, picks: &[Pick], f: &dyn Fn(&[String]) -> String) -> Vec<String> {
    let p = assemble(s.doc(), picks, Some(f), 0.01).unwrap();
    for c in p
        .edits
        .into_iter()
        .chain(p.rows.into_iter().map(Command::add))
    {
        s.execute(c, "").unwrap();
    }
    let m = Model::build(s.doc());
    assert!(m.rows.iter().all(|r| r.error.is_none()), "{:?}", m.rows);
    s.doc()
        .expressions
        .iter()
        .map(|r| r.input.clone())
        .collect()
}

fn call(f: &'static str) -> impl Fn(&[String]) -> String {
    move |a| format!("{f}({})", a.join(", "))
}

#[test]
fn free_points_get_names_and_the_figure_uses_them() {
    let mut s = session(&["A = (5, 5)"]);
    let picks = [Pick::Free("(1, 2)".into()), Pick::Free("(3, 4)".into())];
    assert_eq!(
        built(&mut s, &picks, &call("segment")),
        [
            "A = (5, 5)",
            "B = (1, 2)",
            "C = (3, 4)",
            "l = segment(B, C)"
        ]
    );
}

#[test]
fn unnamed_rows_are_named_once() {
    let mut s = session(&["(1, 2)", "y = x^2"]);
    let (a, f) = (id(&s, 0), id(&s, 1));
    let picks = [Pick::Row(a.clone()), Pick::Row(a)];
    assert_eq!(
        built(&mut s, &picks, &call("distance")),
        ["A = (1, 2)", "y = x^2", "d = distance(A, A)"]
    );
    let on = Pick::On(f, Goal::At([1.02, 1.0, 0.0]));
    let rows = built(&mut s, &[on, Pick::Value("2".into())], &call("circle"));
    assert_eq!(rows[1], "f(x) = x^2");
    assert!(rows[3].starts_with("B = pointon(f, 1.0"), "{rows:?}");
    assert_eq!(rows[4], "c = circle(B, 2)");
}

#[test]
fn one_solution_of_several_becomes_a_point() {
    let mut s = session(&["intersect(circle((0, 0), 5), line((0, 3), (1, 3)))"]);
    let picks = [Pick::Nth(id(&s, 0), 2), Pick::Free("(0, 0)".into())];
    let rows = built(&mut s, &picks, &call("segment"));
    assert_eq!(
        rows[1],
        "A = intersect(circle((0, 0), 5), line((0, 3), (1, 3)), 2)"
    );
    assert_eq!(rows[3], "l = segment(A, B)");
}

#[test]
fn a_wrong_construction_is_refused_without_changes() {
    let s = session(&["A = (1, 2)", "B = (1, 2, 3)"]);
    let picks = [Pick::Row(id(&s, 0)), Pick::Row(id(&s, 1))];
    assert!(assemble(s.doc(), &picks, Some(&call("segment")), 0.01).is_err());
}

#[test]
fn dependents_follow_names_and_parameters() {
    let mut s = session(&[
        "A = (a, 1)",
        "B = (0, 0)",
        "l = line(A, B)",
        "h = perpendicular(l, B)",
        "y = a x",
        "y = x",
    ]);
    s.define_missing(None);
    let m = Model::build(s.doc());
    let v: Vec<usize> = dependents(&m, s.doc(), 0).into_iter().collect();
    assert_eq!(v, [0, 2, 3, 4]);
}
