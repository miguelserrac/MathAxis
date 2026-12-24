//! Construcciones geométricas: datos exactos, dependencias y errores.

use mathaxis_core::{
    geo::Geo, model::Curve, print::to_text, program::eval_const, project, simplify::simplify,
    strings::S, Command, Expr, Kind, Model, Session,
};

fn model(rows: &[&str]) -> Model {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    Model::build(s.doc())
}

fn last(rows: &[&str]) -> Kind {
    let m = model(rows);
    for r in &m.rows {
        assert!(r.error.is_none(), "{:?}", r.error);
    }
    m.rows.last().unwrap().kind.clone()
}

fn error(rows: &[&str]) -> S {
    let m = model(rows);
    m.rows
        .last()
        .unwrap()
        .error
        .clone()
        .expect("sin error")
        .msg
        .id
}

fn num(e: &Expr) -> f64 {
    eval_const(e, &|_| None).unwrap()
}

fn text(e: &Expr) -> String {
    to_text(&simplify(e).expr, false)
}

fn near(k: &Kind, want: &[f64]) {
    let Kind::Point(p) = k else {
        panic!("no es un punto: {k:?}")
    };
    assert_eq!(p.len(), want.len());
    for (p, w) in p.iter().zip(want) {
        assert!((num(p) - w).abs() < 1e-12, "{} ≠ {w}", num(p));
    }
}

fn measure(rows: &[&str]) -> Expr {
    match last(rows) {
        Kind::Geo(g) => match *g {
            Geo::Measure { value, .. } => value,
            g => panic!("{g:?}"),
        },
        k => panic!("{k:?}"),
    }
}

#[test]
fn measures_are_exact() {
    let t = ["A = (0, 0)", "B = (4, 0)", "C = (0, 3)"];
    let with = |x: &str| {
        let mut v = t.to_vec();
        v.push(x);
        text(&measure(&v))
    };
    assert_eq!(with("distance(B, C)"), "5");
    assert_eq!(with("angle(B, A, C)"), "π/2");
    assert_eq!(with("perimeter(polygon(A, B, C))"), "12");
    assert_eq!(with("area(polygon(A, B, C))"), "6");
    assert_eq!(with("area(circle(A, B, C))"), "25π/4");
    assert_eq!(with("length(segment(midpoint(A, B), C))"), "sqrt(13)");
    assert_eq!(with("distance(A, line(B, C))"), "12/5");
    assert_eq!(text(&measure(&["distance((0, 0), (1, 1))"])), "sqrt(2)");
    assert_eq!(text(&measure(&["volume(sphere((0, 0, 0), 2))"])), "32π/3");
    assert_eq!(text(&measure(&["area(sphere((0, 0, 0), 2))"])), "16π");
    assert_eq!(
        text(&measure(&[
            "volume(prism(polygon((0, 0), (1, 0), (0, 1)), 3))"
        ])),
        "3/2"
    );
    assert_eq!(
        text(&measure(&[
            "volume(pyramid(polygon((0, 0), (3, 0), (0, 3)), (0, 0, 2)))"
        ])),
        "3"
    );
    assert_eq!(
        text(&measure(&["volume(cone((0, 0, 0), (0, 0, 3), 1))"])),
        "π"
    );
}

#[test]
fn triangle_centers_come_from_constructions() {
    let t = ["A = (0, 0)", "B = (4, 0)", "C = (1, 3)"];
    let with = |x: &[&str]| {
        let mut v = t.to_vec();
        v.extend(x);
        last(&v)
    };
    // Circuncentro: corte de dos mediatrices y centro de la circunferencia.
    near(
        &with(&["intersect(bisector(A, B), bisector(B, C))"]),
        &[2.0, 1.0],
    );
    near(&with(&["center(circle(A, B, C))"]), &[2.0, 1.0]);
    // Ortocentro.
    near(
        &with(&[
            "h = perpendicular(line(A, B), C)",
            "k = perpendicular(line(B, C), A)",
            "intersect(h, k)",
        ]),
        &[1.0, 1.0],
    );
    near(&with(&["center(polygon(A, B, C))"]), &[5.0 / 3.0, 1.0]);
    // Incentro.
    let (a, b, c) = (18f64.sqrt(), 10f64.sqrt(), 4.0);
    let s = a + b + c;
    near(
        &with(&["intersect(bisector(B, A, C), bisector(A, B, C))"]),
        &[(4.0 * b + c) / s, 3.0 * c / s],
    );
}

#[test]
fn intersections_have_closed_forms() {
    let two = |rows: &[&str]| -> Vec<Vec<f64>> {
        match last(rows) {
            Kind::Geo(g) => match *g {
                Geo::Many(v) => v
                    .iter()
                    .map(|g| match g {
                        Geo::Point(p) => p.iter().map(num).collect(),
                        g => panic!("{g:?}"),
                    })
                    .collect(),
                g => panic!("{g:?}"),
            },
            k => panic!("{k:?}"),
        }
    };
    let l = two(&[
        "c = circle((0, 0), 5)",
        "l = line((-9, 3), (9, 3))",
        "intersect(c, l)",
    ]);
    assert_eq!(l, vec![vec![-4.0, 3.0], vec![4.0, 3.0]]);
    // Un segmento solo tiene lo que abarca.
    let l = two(&[
        "c = circle((0, 0), 5)",
        "s = segment((0, 3), (9, 3))",
        "intersect(c, s)",
    ]);
    assert_eq!(l, vec![vec![4.0, 3.0]]);
    let l = two(&["intersect(circle((0, 0), 5), circle((6, 0), 5))"]);
    assert_eq!(l, vec![vec![3.0, 4.0], vec![3.0, -4.0]]);
    let l = two(&["intersect(polygon((0, 0), (4, 0), (4, 4), (0, 4)), line((0, 0), (1, 1)))"]);
    assert_eq!(l.len(), 2, "{l:?}");
    // Tangentes: dos, y una sola desde la propia circunferencia.
    assert!(matches!(
        last(&["tangent(circle((0, 0), 3), (5, 0))"]),
        Kind::Geo(g) if matches!(&*g, Geo::Many(v) if v.len() == 2)
    ));
    assert!(matches!(
        last(&["tangent(circle((0, 0), 3), (3, 0))"]),
        Kind::Geo(g) if matches!(*g, Geo::Line { .. })
    ));
    near(
        &last(&["intersect(line((0, 0, 0), (1, 1, 1)), plane((0, 0, 2), (0, 0, 1)))"]),
        &[2.0; 3],
    );
    near(
        &last(&["intersect(line((0, 0, 0), (1, 1, 1)), line((0, 2, 0), (2, 0, 2)))"]),
        &[1.0; 3],
    );
    // Dos rectas que se cruzan sin tocarse no tienen punto común.
    let Kind::Point(p) =
        last(&["intersect(line((0, 0, 0), (1, 0, 0)), line((0, 1, 1), (0, 2, 1)))"])
    else {
        panic!()
    };
    assert!(num(&p[0]).is_nan());
    let Kind::Geo(g) = last(&["intersect(sphere((0, 0, 0), 5), plane((0, 0, 3), (0, 0, 2)))"])
    else {
        panic!()
    };
    assert!(
        matches!(&*g, Geo::Circle { r, .. } if num(r) == 4.0),
        "{g:?}"
    );
    let Kind::Geo(g) =
        last(&["intersect(plane((1, 0, 0), (1, 0, 0)), plane((0, 2, 0), (0, 1, 0)))"])
    else {
        panic!()
    };
    let Geo::Line { p, .. } = *g else { panic!() };
    assert_eq!([num(&p[0]), num(&p[1])], [1.0, 2.0]);
}

#[test]
fn dependencies_reach_formulas_and_parameters() {
    let m = model(&[
        "a = 3",
        "A = (a, 0)",
        "B = (0, 4)",
        "d = distance(A, B)",
        "2 d + 1",
    ]);
    assert!(m.rows.iter().all(|r| r.error.is_none()));
    let Kind::Value(e) = &m.rows[4].kind else {
        panic!("{:?}", m.rows[4].kind)
    };
    let x = eval_const(e, &|n| (n == "a").then_some(3.0)).unwrap();
    assert!((x - 11.0).abs() < 1e-12);
    assert_eq!(m.rows[4].uses.len(), 1);
    // Un radio puede llamarse `r`.
    let m = model(&["r = 2", "C = (1, 1)", "circle(C, r)"]);
    assert!(matches!(m.rows[0].kind, Kind::Param(..)), "{:?}", m.rows[0]);
    assert!(m.rows[2].error.is_none() && m.rows[2].uses.len() == 1);
    // Y si falta, se ofrece como parámetro.
    let m = model(&["C = (1, 1)", "circle(C, r)"]);
    assert_eq!(m.rows[1].missing.len(), 1);
}

#[test]
fn a_locus_is_a_curve() {
    // El punto medio entre un punto fijo y otro que recorre una circunferencia
    // describe otra de radio mitad.
    let k = last(&[
        "P = pointon(circle((0, 0), 2), 0.3)",
        "M = midpoint(P, (4, 0))",
        "locus(M, P)",
    ]);
    let Kind::Curve(Curve::Param { var, pos, lo, hi }) = &k else {
        panic!("{k:?}")
    };
    assert_eq!([num(lo), num(hi)], [0.0, 1.0]);
    for i in 0..=8 {
        let t = f64::from(i) / 8.0;
        let q: Vec<f64> = pos
            .iter()
            .map(|e| eval_const(e, &|n| (n == &**var).then_some(t)).unwrap())
            .collect();
        assert!(((q[0] - 2.0).hypot(q[1]) - 1.0).abs() < 1e-12, "{q:?}");
    }
    let k = last(&[
        "a = 1",
        "P = (a, a^2)",
        "M = midpoint(P, (0, 1))",
        "locus(M, a, 0, 2)",
    ]);
    assert!(matches!(&k, Kind::Curve(Curve::Param { var, .. }) if &**var == "a"));
}

#[test]
fn mistakes_are_explained() {
    assert_eq!(error(&["segment(A, B)"]), S::UnknownObject);
    assert_eq!(error(&["A = (1, 2)", "segment(A, 3)"]), S::NotAnObject);
    assert_eq!(error(&["segment((1, 2), (1, 2, 3))"]), S::MixedDimensions);
    assert_eq!(error(&["sphere((1, 2), 3)"]), S::Needs3D);
    assert_eq!(
        error(&["f(x) = x^2", "intersect(f, line((0, 0), (1, 1)))"]),
        S::NeedsInterval
    );
    assert_eq!(
        error(&[
            "P = intersect(circle((0, 0), 2), line((0, 0), (1, 1)))",
            "segment(P, (0, 0))"
        ]),
        S::WhichOne
    );
    assert_eq!(
        error(&["c = circle((0, 0), 1)", "c + 1"]),
        S::FigureInFormula
    );
    assert_eq!(
        error(&["A = midpoint(B, (0, 0))", "B = midpoint(A, (1, 1))"]),
        S::Cycle
    );
    assert_eq!(error(&["area(line((0, 0), (1, 1)))"]), S::WrongObject);
    assert_eq!(error(&["circle((0, 0, 0), 1)"]), S::CircleNormal);
    // La solución elegida sí sirve para seguir construyendo.
    last(&[
        "P = intersect(circle((0, 0), 2), line((0, 0), (1, 1)), 2)",
        "segment(P, (0, 0))",
    ]);
    // La recta con nombre entra en las órdenes de cálculo.
    last(&[
        "f(x) = x^2",
        "l = line((0, 0), (1, 1))",
        "intersect(f, l, -5, 5)",
    ]);
}

#[test]
fn old_projects_keep_their_products_of_letters() {
    let old = |input: &str| {
        let s = serde_json::json!({
            "schema": "mathaxis.project", "schema_version": 1,
            "expressions": [{"id": "e1", "input": input}]
        });
        let d = project::from_json(&s.to_string()).unwrap();
        let m = Model::build(&d);
        assert!(m.rows[0].error.is_none(), "{:?}", m.rows[0]);
        m.rows[0].missing.len()
    };
    // a · r · e · a con `e` constante; `cube` y `line` igual.
    assert_eq!(old("area (x + 1)"), 2);
    assert_eq!(old("line x"), 3);
    assert_eq!(old("segment(3)"), 5);
    assert_eq!(old("sin(x) + det([[1, 2], [3, 4]])"), 0);
    // Lo nuevo no afecta a quien escribe un producto que lo contiene.
    assert_eq!(model(&["areas"]).rows[0].missing.len(), 3);
}
