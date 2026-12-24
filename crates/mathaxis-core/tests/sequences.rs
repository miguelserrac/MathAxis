//! Sucesiones recursivas y ángulos en grados.

use mathaxis_core::{document::AngleUnit, program::eval_const, Command, Kind, Model, Session};

fn build(rows: &[&str]) -> Model {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    Model::build(s.doc())
}

fn value(rows: &[&str]) -> f64 {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    let m = Model::build(s.doc());
    let r = m.rows.last().unwrap();
    let val = |n: &str| s.doc().param(n).map(|p| p.value);
    match &r.kind {
        Kind::Value(e) => eval_const(e, &val).unwrap(),
        k => panic!("{rows:?}: {k:?} {:?}", r.error),
    }
}

#[test]
fn a_recurrence_on_the_previous_term_is_a_map() {
    let m = build(&["a_0 = 0.2", "r = 3.2", "a_{n+1} = r a_n (1 - a_n)"]);
    let Kind::Map { start, first, .. } = &m.rows[2].kind else {
        panic!("{:?} {:?}", m.rows[2].kind, m.rows[2].error)
    };
    assert!(start.is_some());
    assert_eq!(*first, 0);
}

#[test]
fn longer_recurrences_keep_their_terms() {
    let fib = ["F_0 = 0", "F_1 = 1", "F_{n+1} = F_n + F_{n-1}"];
    let m = build(&fib);
    assert!(matches!(&m.rows[2].kind, Kind::Sequence(s) if s.back.len() == 2 && s.first == 0));
    let mut rows = fib.to_vec();
    rows.push("F_{30}");
    assert_eq!(value(&rows), 832_040.0);
    // Escrita desde el término nuevo y empezando en 1.
    let other = ["F_1 = 1", "F_2 = 1", "F_n = F_{n-1} + F_{n-2}", "F_{10}"];
    assert_eq!(value(&other), 55.0);
}

#[test]
fn the_place_of_a_term_can_appear() {
    // Factorial: n! = n (n−1)!
    assert_eq!(
        value(&["a_0 = 1", "a_n = n a_{n-1}", "a_{10}"]),
        3_628_800.0
    );
    assert_eq!(value(&["a_0 = 1", "a_{n+1} = (n+1) a_n", "a_5"]), 120.0);
}

#[test]
fn mistakes_in_a_recurrence_are_explained() {
    for rows in [
        &["a_0 = 1", "a_{n+1} = a_{n+2}"][..],
        &["a_0 = 1", "a_{n+1} = a_{n-20}"][..],
    ] {
        let m = build(rows);
        assert!(m.rows.last().unwrap().error.is_some(), "{rows:?}");
    }
}

#[test]
fn degrees_change_angles_and_nothing_else() {
    let run = |row: &str| {
        let mut s = Session::default();
        s.execute(Command::add(row), "").unwrap();
        let mut d = (**s.doc()).clone();
        d.angles = AngleUnit::Degrees;
        let m = Model::build(&d);
        match &m.rows[0].kind {
            Kind::Value(e) => eval_const(e, &|_| None).unwrap(),
            k => panic!("{row}: {k:?}"),
        }
    };
    for (row, want) in [
        ("sin(30)", 0.5),
        ("cos(60)", 0.5),
        ("tan(45)", 1.0),
        ("asin(1)", 90.0),
        ("atan2(1, 1)", 45.0),
        ("sinh(0)", 0.0),
        ("exp(0)", 1.0),
    ] {
        assert!((run(row) - want).abs() < 1e-12, "{row}: {}", run(row));
    }
}

/// Los términos que falten son parámetros, como cualquier símbolo sin definir.
#[test]
fn missing_first_terms_become_parameters() {
    for (row, names) in [
        ("a_{n+1} = 0.5 a_n + 1", vec!["a_{0}"]),
        ("F_{n+1} = F_n + F_{n-1}", vec!["F_{0}", "F_{1}"]),
    ] {
        let m = build(&[row]);
        assert!(m.rows[0].error.is_none(), "{:?}", m.rows[0].error);
        let mut missing: Vec<String> = m.missing().iter().map(|s| s.to_string()).collect();
        missing.sort();
        assert_eq!(missing, names, "{row}");
    }
    let rows = ["F_{n+1} = F_n + F_{n-1}", "F_7"];
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(r), "").unwrap();
    }
    s.define_missing(None);
    let m = Model::build(s.doc());
    assert!(m
        .rows
        .iter()
        .all(|r| r.error.is_none() && r.missing.is_empty()));
}
