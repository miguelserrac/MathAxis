//! Listas: rangos, comprensiones, índices, muestras y ángulos en grados.

use mathaxis_core::{
    model::Curve, print::to_text, program::eval_const, project, strings::S, Command, Document,
    Expr, Kind, Model, Session,
};

fn doc(rows: &[&str]) -> Document {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    (**s.doc()).clone()
}

fn model(rows: &[&str]) -> Model {
    Model::build(&doc(rows))
}

fn last(rows: &[&str]) -> Kind {
    let m = model(rows);
    for r in &m.rows {
        assert!(r.error.is_none(), "{rows:?}: {:?}", r.error);
    }
    m.rows.last().unwrap().kind.clone()
}

fn error(rows: &[&str]) -> S {
    let m = model(rows);
    let e = m.rows.last().unwrap().error.clone();
    e.unwrap_or_else(|| panic!("{rows:?}: sin error")).msg.id
}

/// Valores de cada elemento, con los parámetros dados.
fn items(rows: &[&str], at: &[(&str, f64)]) -> Vec<Vec<f64>> {
    let k = last(rows);
    let Kind::Each(k, data) = k else {
        panic!("{rows:?}: {k:?}")
    };
    let n = mathaxis_core::model::length(&data);
    let one = |e: &Expr, r: usize| {
        let v = |name: &str| {
            let own = data.iter().find(|s| *s.name == *name).map(|s| s.values[r]);
            own.or_else(|| at.iter().find(|a| a.0 == name).map(|a| a.1))
        };
        eval_const(e, &v).unwrap()
    };
    let mut e = Vec::new();
    match &*k {
        Kind::Value(v) => e.push(v),
        Kind::Point(p) => e.extend(p),
        Kind::Curve(Curve::Y(f)) => e.push(f),
        k => panic!("{rows:?}: {k:?}"),
    }
    (0..n)
        .map(|r| e.iter().map(|e| one(e, r)).collect::<Vec<f64>>())
        .filter(|v| v.iter().all(|x| x.is_finite()))
        .collect()
}

fn numbers(rows: &[&str]) -> Vec<f64> {
    items(rows, &[]).concat()
}

fn value(rows: &[&str]) -> String {
    match last(rows) {
        Kind::Value(e) => to_text(&e, false),
        k => panic!("{rows:?}: {k:?}"),
    }
}

#[test]
fn ranges_and_comprehensions() {
    assert_eq!(numbers(&["[1...4]"]), [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(numbers(&["[0, 0.1...0.3]"]), [0.0, 0.1, 0.2, 0.3]);
    assert_eq!(numbers(&["[3...1]"]), [3.0, 2.0, 1.0]);
    assert_eq!(numbers(&["[10, 7...0]"]), [10.0, 7.0, 4.0, 1.0]);
    assert_eq!(numbers(&["[n^2 for n = 1...4]"]), [1.0, 4.0, 9.0, 16.0]);
    assert_eq!(numbers(&["[n^2 for n = [2, 5]]"]), [4.0, 25.0]);
    assert_eq!(
        numbers(&["[a b for a = 1...2, b = 1...3]"]),
        [1.0, 2.0, 3.0, 2.0, 4.0, 6.0]
    );
    // El nombre de la variable no choca con otro del documento.
    assert_eq!(numbers(&["n = 7", "[n + 1 for n = 1...2]"]), [2.0, 3.0]);
    assert_eq!(
        items(&["[(n, 1/n) for n = 1...2]"], &[]),
        [[1.0, 1.0], [2.0, 0.5]]
    );
    // Una orden que depende de la variable se calcula elemento a elemento.
    assert_eq!(
        numbers(&["[total([1...n]) for n = 1...4]"]),
        [1.0, 3.0, 6.0, 10.0]
    );
    assert_eq!(numbers(&["[2 for n = 1...3]"]), [2.0, 2.0, 2.0]);
    assert_eq!(
        numbers(&["list(1, [2, 3], [4...5])"]),
        [1.0, 2.0, 3.0, 4.0, 5.0]
    );
}

#[test]
fn a_range_follows_its_parameters() {
    let rows = ["n = 3", "[k^2 for k = 1...n]"];
    assert_eq!(items(&rows, &[("n", 3.0)]).concat(), [1.0, 4.0, 9.0]);
    assert_eq!(items(&rows, &[("n", 5.4)]).len(), 5);
    assert_eq!(items(&rows, &[("n", 0.0)]).len(), 0);
    assert_eq!(error(&["n = 3", "mean([1...n])"]), S::ListLive);
    assert_eq!(error(&["[1...x]"]), S::ListEnds);
}

#[test]
fn elements_are_exact() {
    assert_eq!(value(&["L = [1/n for n = 1...5]", "L[3]"]), "1/3");
    assert_eq!(value(&["total([1/n for n = 1...10])"]), "7381/2520");
    assert_eq!(value(&["v = [4, 5, 6]", "v[2]"]), "5");
    assert_eq!(value(&["P = (3, 8)", "P[2]"]), "8");
    assert_eq!(numbers(&["L = [1...9]", "L[2...4]"]), [2.0, 3.0, 4.0]);
    assert_eq!(numbers(&["L = [10, 20, 30]", "L[[3, 1]]"]), [30.0, 10.0]);
    assert_eq!(error(&["L = [1...5]", "L[6]"]), S::IndexRange);
    assert_eq!(error(&["L = [1...5]", "L[0]"]), S::IndexRange);
    let Kind::Point(p) = last(&["L = [(n, n^2) for n = 1...5]", "L[3]"]) else {
        panic!()
    };
    assert_eq!(p, [Expr::int(3), Expr::int(9)]);
    // Con un parámetro, el elemento cambia al moverlo.
    let Kind::Value(e) = last(&["k = 2", "L = [1...5]^2", "L[k]"]) else {
        panic!()
    };
    let at = |k: f64| eval_const(&e, &|_| Some(k)).unwrap();
    assert_eq!([at(2.0), at(5.0)], [4.0, 25.0]);
    assert!(at(7.0).is_nan());
}

#[test]
fn a_list_makes_a_family() {
    let at = |rows: &[&str], x: f64| items(rows, &[("x", x)]).concat();
    assert_eq!(at(&["y = [1...3] x"], 2.0), [2.0, 4.0, 6.0]);
    assert_eq!(at(&["y = [1, 2, 3] x"], 2.0), [2.0, 4.0, 6.0]);
    assert_eq!(at(&["y = [1, 2] + x"], 2.0), [3.0, 4.0]);
    assert_eq!(at(&["y = x^[1, 2, 3]"], 2.0), [2.0, 4.0, 8.0]);
    assert_eq!(at(&["y = list(x, x^2, 1/x)"], 2.0), [2.0, 4.0, 0.5]);
    assert_eq!(at(&["f(x) = x^2", "y = f([1, 2] x)"], 3.0), [9.0, 36.0]);
    assert!(matches!(
        last(&["x^2 + y^2 = [1, 4, 9]"]),
        Kind::Each(k, _) if matches!(*k, Kind::Implicit { dim: 2, .. })
    ));
    assert!(matches!(
        last(&["z = [1...3] (x^2 + y^2)"]),
        Kind::Each(k, _) if matches!(*k, Kind::Surface(_))
    ));
}

/// `[1, 2]` sigue siendo un vector columna en todo lo que ya tenía sentido.
#[test]
fn column_vectors_keep_their_meaning() {
    let matrix = |rows: &[&str]| match last(rows) {
        Kind::Matrix(m) => m
            .iter()
            .map(|r| r.iter().map(|e| to_text(e, false)).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        k => panic!("{rows:?}: {k:?}"),
    };
    assert_eq!(matrix(&["[1, 2]"]), [["1"], ["2"]]);
    assert_eq!(matrix(&["2 [1, 2] + [3, 4]"]), [["5"], ["8"]]);
    assert_eq!(
        matrix(&["A = [[1, 2], [3, 4]]", "A [1, 2]"]),
        [["5"], ["11"]]
    );
    assert_eq!(
        matrix(&["A = [[1, 2], [3, 4]]", "A[1, 2]"]),
        [["5"], ["11"]]
    );
    // En un proyecto antiguo, `a[3]` era un producto y lo sigue siendo.
    let old = r#"{"schema":"mathaxis.project","schema_version":1,
        "expressions":[{"id":"e1","type":"expression","input":"v = [5, 6]"},
                       {"id":"e2","type":"expression","input":"v[3]"}]}"#;
    let m = Model::build(&project::from_json(old).unwrap());
    let Kind::Matrix(m) = &m.rows[1].kind else {
        panic!("{:?}", m.rows[1])
    };
    assert_eq!(m.concat(), [Expr::int(15), Expr::int(18)]);
}

#[test]
fn samples_repeat_with_their_seed() {
    let a = numbers(&["random(50)"]);
    assert_eq!(a, numbers(&["random(50)"]));
    assert!(a.iter().all(|x| (0.0..1.0).contains(x)));
    // Dos muestras de la misma fila o de nombres distintos no coinciden.
    let p = items(&["(random(50), random(50))"], &[]);
    assert!(p.iter().all(|p| p[0] != p[1]));
    assert_ne!(numbers(&["a_1 = random(5)"]), numbers(&["b_1 = random(5)"]));
    assert_eq!(
        numbers(&["a_1 = random(5, 3)"]),
        numbers(&["b_1 = random(5, 3)"])
    );
    let mut d = doc(&["random(5)", "random(5, 3)"]);
    let old = Model::build(&d);
    d.seed = 9;
    let new = Model::build(&d);
    assert_ne!(old.rows[0].kind, new.rows[0].kind);
    assert_eq!(old.rows[1].kind, new.rows[1].kind);
    let n = numbers(&["randn(20000)"]);
    let mean = n.iter().sum::<f64>() / n.len() as f64;
    let var = n.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n.len() as f64;
    assert!(
        mean.abs() < 0.03 && (var - 1.0).abs() < 0.04,
        "{mean} {var}"
    );
    assert_eq!(error(&["random(3, x)"]), S::BadSeed);
}

#[test]
fn mistakes_say_what_is_wrong() {
    assert_eq!(error(&["[1...3"]), S::Expected);
    assert_eq!(error(&["[n for]"]), S::ExpectedVariable);
    assert_eq!(error(&["[1, 1...5]"]), S::ListStep);
    assert_eq!(error(&["[1...10^9]"]), S::ListTooBig);
    assert_eq!(
        error(&["[n for n = 1...10^4, m = 1...10^4]"]),
        S::ListTooBig
    );
    assert_eq!(error(&["list(1, (2, 3))"]), S::ListMixed);
    assert_eq!(error(&["[[1, 2] for n = 1...3]"]), S::Expected);
}

#[test]
fn reciprocal_functions() {
    let at = |r: &str, x: f64| match last(&[r]) {
        Kind::Curve(Curve::Y(e)) => eval_const(&e, &|_| Some(x)).unwrap(),
        k => panic!("{k:?}"),
    };
    assert!((at("sec x", 1.0) - 1.0 / 1f64.cos()).abs() < 1e-15);
    assert!((at("csc(x)^2", 1.0) - 1f64.sin().powi(-2)).abs() < 1e-14);
    assert!(at("cot(x)", std::f64::consts::FRAC_PI_2).abs() < 1e-15);
    // En un proyecto antiguo eran productos de letras.
    let old = r#"{"schema":"mathaxis.project","schema_version":1,
        "expressions":[{"id":"e1","type":"expression","input":"y = s e c x"},
                       {"id":"e2","type":"expression","input":"y = sec x"}]}"#;
    let m = Model::build(&project::from_json(old).unwrap());
    assert_eq!(m.rows[0].kind, m.rows[1].kind);
}

/// `for` al final de la fila vale igual que entre corchetes.
#[test]
fn families_without_brackets() {
    for (a, b) in [
        ("y = k x for k = 1...3", "y = [k x for k = 1...3]"),
        (
            "x^2 + y^2 = k for k = 1...3",
            "x^2 + y^2 = [k for k = 1...3]",
        ),
        (
            "(cos(k), sin(k)) for k = [1, 2]",
            "[(cos(k), sin(k)) for k = [1, 2]]",
        ),
        ("n^2 for n = 1...4", "[n^2 for n = 1...4]"),
        (
            "complex: e^(i k) for k = 1...5",
            "complex: [e^(i k) for k = 1...5]",
        ),
    ] {
        assert_eq!(last(&[a]), last(&[b]), "{a}");
    }
    let Kind::Each(k, d) = last(&["k x^2 + y^2 = 1 for k = 1...4"]) else {
        panic!()
    };
    assert!(matches!(*k, Kind::Implicit { dim: 2, .. }), "{k:?}");
    assert_eq!(&d[0].values[..], [1.0, 2.0, 3.0, 4.0]);
    // Un parámetro llamado igual no se crea.
    assert!(model(&["k x^2 + y^2 = 1 for k = 1...4"])
        .missing()
        .is_empty());
}

#[test]
fn families_of_figures() {
    for row in [
        "circle((k, 0), 1) for k = 1...3",
        "[sphere((5k, 0, 0), 1) for k = 1...3]",
        "segment((0, 0), (cos(k), sin(k))) for k = 1...3",
    ] {
        let Kind::Each(k, d) = last(&[row]) else {
            panic!("{row}")
        };
        assert!(matches!(*k, Kind::Geo(_)), "{row}");
        assert_eq!(d[0].values.len(), 3);
    }
    // Una medida sigue dando un número por elemento.
    let v = items(&["[distance((0, 0), (k, 0)) for k = 1...3]"], &[]);
    assert_eq!(v, [[1.0], [2.0], [3.0]]);
}
