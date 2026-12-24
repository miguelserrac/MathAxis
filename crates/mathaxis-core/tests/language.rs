//! Lenguaje de expresiones: clasificación de filas, errores y entradas arbitrarias.

use mathaxis_core::{
    document::{Command, Document, ParamPatch, RowType, Session},
    expr::Expr,
    model::{Curve as C, Kind, Model, SurfaceForm},
    parser::{parse_expr, parse_row, ParseCtx},
    project,
    strings::Lang,
    Calc, S,
};

fn doc(rows: &[&str]) -> Session {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
        s.define_missing(None);
    }
    s
}

fn model(rows: &[&str]) -> Model {
    Model::build(doc(rows).doc())
}

fn kind(rows: &[&str]) -> Kind {
    let m = model(rows);
    let r = m.rows.last().unwrap();
    if let Some(e) = &r.error {
        panic!("{rows:?}: {}", e.msg.text(Lang::Es));
    }
    r.kind.clone()
}

fn error(rows: &[&str]) -> (S, usize) {
    let m = model(rows);
    let e = m.rows.last().unwrap().error.clone();
    let e = e.unwrap_or_else(|| panic!("{rows:?} debería fallar: {:?}", m.rows.last()));
    (e.msg.id, e.pos)
}

#[test]
fn every_object_in_the_specification_is_recognised() {
    use Kind::*;
    macro_rules! is {
        ($rows:expr, $p:pat) => {
            let k = kind(&$rows);
            assert!(matches!(k, $p), "{:?}: {k:?}", $rows);
        };
    }
    is!(["a = 1.5"], Param(..));
    is!(["f(x) = x^2 - 1"], Curve(C::Y(_)));
    is!(["g(x,y) = sin(x y)"], Surface(_));
    is!(["f(x) = x^2", "y = f(x)"], Curve(C::Y(_)));
    is!(["g(y) = y^2", "x = g(y)"], Curve(C::X(_)));
    is!(["r = 1 + cos(θ)"], Curve(C::R(_)));
    is!(["r = 1 + cos(theta)"], Curve(C::R(_)));
    for (row, form) in [
        ("z = a sin(x) cos(y)", SurfaceForm::Z),
        ("z = r cos(θ)", SurfaceForm::CylZ),
        ("r = 1 + sin(z)", SurfaceForm::CylR),
        ("ρ = 1 + cos(θ) sin(φ)", SurfaceForm::SphRho),
        ("x = y^2 + z^2", SurfaceForm::X),
        ("y = x^2 + z^2", SurfaceForm::Y),
        (
            "(cos(u) sin(v), sin(u) sin(v), cos(v)), u = 0..2pi, v = 0..pi",
            SurfaceForm::Param,
        ),
    ] {
        match kind(&[row]) {
            Surface(s) => assert_eq!(s.form, form, "{row}"),
            k => panic!("{row}: {k:?}"),
        }
    }
    is!(["x^2 + y^2 = 4"], Implicit { dim: 2, .. });
    is!(["x^2 + y^2 + z^2/4 = 9"], Implicit { dim: 3, .. });
    is!(["y > x^2"], Region(_));
    is!(["1 < x^2 + y^2 < 4"], Region(_));
    is!(["z = x^2 {x^2+y^2 < 4}"], Surface(_));
    is!(["y = {x < 0: -x, x}"], Curve(C::Y(_)));
    is!(["{x < 0: -x, x}"], Curve(C::Y(_)));
    is!(
        ["(cos(t), sin(t), t/5), t = 0..6pi"],
        Curve(C::Param { .. })
    );
    is!(["P = (1,2,3)"], Point(_));
    is!(["P = (1,2,3)", "v = vector(P, (1,0,1))"], Vector { .. });
    is!(["P = (1,2,3)", "plane(P, (0,0,1))"], Plane { .. });
    is!(["F(x,y,z) = (-y, x, 0.2)"], Field(_));
    is!(["F(x,y,t) = (-y, x sin(t))"], Field(_));
    is!(["A = [[2,1],[1,3]]"], Matrix(_));
    is!(["b = [1,2]"], Matrix(_));
    is!(["map: x -> r x (1 - x)"], Map { .. });
}

#[test]
fn every_command_in_the_specification_is_recognised() {
    let f = "f(x) = x^3 - 3x";
    let g = "g(x,y) = 1.5 sin(x) cos(y)";
    let a = "A = [[2,1],[1,3]]";
    for row in [
        "diff(f, x)",
        "diff(f, x, 2)",
        "grad(g)",
        "jacobian(G)",
        "tangent(f, 1)",
        "tangentplane(g, 1, 0)",
        "taylor(f, x, 0, 3)",
        "integral(f, x, 0, pi)",
        "integral2(x y, x, 0, 1, y, 0, x)",
        "integral3(1, x, 0, 1, y, 0, x, z, 0, inf)",
        "roots(f, -3, 3)",
        "extrema(f, -3, 3)",
        "intersect(f, x^2, -3, 3)",
        "revolve(sqrt(x), 0, 4, x)",
        "contour(g, 10)",
        "contour(g, [0, 0.5, 1])",
        "transpose(A)",
        "det(A)",
        "inv(A)",
        "rank(A)",
        "trace(A)",
        "solve(A, [1,2])",
        "eig(A)",
        "lu(A)",
        "qr(A)",
        "svd(A)",
        "transform(A)",
    ] {
        let k = kind(&[f, g, "G(x,y) = (x y, x - y)", a, row]);
        assert!(matches!(k, Kind::Calc(_)), "{row}: {k:?}");
    }
    assert!(matches!(kind(&[a, "A*A"]), Kind::Matrix(_)));
    assert!(matches!(kind(&[a, "A^-1"]), Kind::Matrix(_)));
}

#[test]
fn matrices_are_exact() {
    let get = |rows: &[&str]| match kind(rows) {
        Kind::Matrix(m) => Expr::Matrix(m).to_string(),
        k => panic!("{k:?}"),
    };
    let a = "A = [[2,1],[1,3]]";
    assert_eq!(get(&[a, "A^-1"]), "[[3/5, -1/5], [-1/5, 2/5]]");
    assert_eq!(get(&[a, "A*A"]), "[[5, 5], [5, 10]]");
    assert_eq!(get(&[a, "A - A"]), "[[0, 0], [0, 0]]");
    assert_eq!(get(&[a, "2A"]), "[[4, 2], [2, 6]]");
    assert_eq!(error(&[a, "A + 1"]).0, S::MatrixPlusNumber);
    assert_eq!(error(&["B = [[1,2],[2,4]]", "B^-1"]).0, S::SingularMatrix);
    assert_eq!(error(&["[[1,2],[3]]"]).0, S::RaggedMatrix);
}

#[test]
fn systems_are_reduced_to_first_order() {
    let m = model(&[
        "x' = σ(y-x)",
        "y' = x(ρ-z) - y",
        "z' = x y - β z",
        "x(0) = 1",
    ]);
    assert_eq!(m.systems.len(), 1);
    let s = &m.systems[0];
    assert_eq!(s.key(), "x,y,z");
    assert!(m.rows.iter().all(|r| r.error.is_none()), "{:?}", m.rows);
    assert!(m.is_param("ρ") && m.is_param("σ") && m.is_param("β"));
    assert!(s.init[0].is_some() && s.init[1].is_none());

    let m = model(&["θ'' = -(g/L) sin(θ) - k θ'", "θ(0) = 1", "θ'(0) = 0"]);
    let s = &m.systems[0];
    let names: Vec<&str> = s.states.iter().map(|s| &**s).collect();
    assert_eq!(names, ["θ", "θ'"]);
    assert!(s.init.iter().all(Option::is_some));

    // Dos sistemas independientes.
    assert_eq!(model(&["x' = -x", "y' = -y"]).systems.len(), 2);
    assert_eq!(error(&["x(0) = 1"]).0, S::NoEquationFor);
}

#[test]
fn implicit_products_and_calls() {
    let v = |s: &str, vals: &[(&str, f64)]| {
        let e = parse_expr(s, &ParseCtx::default()).unwrap();
        mathaxis_core::program::eval_const(&e, &|n| vals.iter().find(|v| v.0 == n).map(|v| v.1))
            .unwrap()
    };
    let xy = [("x", 3.0), ("y", 5.0), ("a", 2.0)];
    assert_eq!(v("2x", &xy), 6.0);
    assert_eq!(v("2(x+1)", &xy), 8.0);
    assert_eq!(v("(x+1)(x-1)", &xy), 8.0);
    assert_eq!(v("x y", &xy), 15.0);
    assert_eq!(v("xy", &xy), 15.0);
    assert_eq!(v("a(x)", &xy), 6.0);
    assert_eq!(v("-x^2", &xy), -9.0);
    assert_eq!(v("2^3^2", &xy), 512.0);
    assert_eq!(v("2^-1", &xy), 0.5);
    assert_eq!(v("|x-y|", &xy), 2.0);
    assert_eq!(v("2|x-y|", &xy), 4.0);
    assert_eq!(v("3!", &xy), 6.0);
    assert_eq!(v("1e-3", &xy), 0.001);
    assert_eq!(v(".5 x", &xy), 1.5);
    assert_eq!(v("log(100)", &xy), 2.0);
    assert_eq!(v("nthroot(3, -8)", &xy), -2.0);
    assert_eq!(v("sin(pi/2)", &xy), 1.0);
    assert_eq!(v("x sin(0) + 1", &xy), 1.0);
    // `f(x)` es llamada solo si `f` es una función definida.
    match kind(&["f(x) = x^2", "f(3)"]) {
        Kind::Value(e) => assert_eq!(mathaxis_core::program::eval_const(&e, &|_| None), Ok(9.0)),
        k => panic!("{k:?}"),
    }
}

#[test]
fn errors_are_located_and_explained() {
    assert_eq!(error(&["y = 2 +"]).0, S::UnexpectedEnd);
    assert_eq!(error(&["y = (x + 1"]).0, S::Expected);
    assert_eq!(error(&["y = x + 1)"]), (S::ExtraParen, 9));
    assert_eq!(error(&["y = x $ 1"]), (S::BadChar, 6));
    assert_eq!(error(&["y = sin()"]).0, S::Arity);
    assert_eq!(error(&["y = atan2(x)"]).0, S::Arity);
    assert_eq!(error(&["a = b + 1", "b = a + 1"]).0, S::Cycle);
    assert_eq!(error(&["f(x) = f(x) + 1"]).0, S::Cycle);
    assert_eq!(error(&["f(x) = x", "f(x) = 2x"]).0, S::Repeated);
    assert_eq!(error(&["f(x) = x", "y = f + 1"]).0, S::FunctionNeedsArgs);
    assert_eq!(error(&["x + y + z"]).0, S::UseEquation);
    assert_eq!(error(&["a = x^2"]).0, S::DefineAsFunction);
}

#[test]
fn free_symbols_become_parameters() {
    let s = doc(&["z = a sin(x) + b"]);
    let d = s.doc();
    assert_eq!(d.parameters.len(), 2);
    let a = d.param("a").unwrap();
    assert_eq!((a.value, a.min, a.max), (1.0, -10.0, 10.0));
}

#[test]
fn dependencies_propagate() {
    let mut s = doc(&["a = 2", "b = a^2", "y = b x"]);
    let val = |s: &Session| {
        let m = Model::build(s.doc());
        let Kind::Curve(C::Y(e)) = &m.rows[2].kind else {
            panic!()
        };
        let e = e.subst1("x", &Expr::int(1));
        mathaxis_core::program::eval_const(&e, &|n| s.doc().value(n)).unwrap()
    };
    assert_eq!(val(&s), 4.0);
    let patch = ParamPatch {
        value: Some(3.0),
        ..Default::default()
    };
    s.execute(
        Command::SetParam {
            name: "a".into(),
            patch,
        },
        "",
    )
    .unwrap();
    assert_eq!(val(&s), 9.0);
    // La fila se reescribe con el valor nuevo.
    assert_eq!(s.doc().expressions[0].input, "a = 3");
}

#[test]
fn undo_groups_a_slider_drag() {
    let mut s = doc(&["y = a x"]);
    let before = s.doc().clone();
    s.seal();
    for k in 0..50 {
        let patch = ParamPatch {
            value: Some(k as f64 / 10.0),
            ..Default::default()
        };
        s.execute(
            Command::SetParam {
                name: "a".into(),
                patch,
            },
            "a",
        )
        .unwrap();
    }
    let after = s.doc().clone();
    s.undo();
    assert_eq!(*s.doc(), before);
    s.redo();
    assert_eq!(*s.doc(), after);
    s.execute(
        Command::Remove {
            ids: vec!["e1".into()],
        },
        "",
    )
    .unwrap();
    assert!(s.doc().expressions.is_empty() && s.doc().parameters.is_empty());
    s.undo();
    assert_eq!(*s.doc(), after);
    while s.undo().is_some() {}
    assert!(s.doc().expressions.is_empty());
}

#[test]
fn failed_commands_change_nothing() {
    let mut s = doc(&["y = a x"]);
    let before = s.doc().clone();
    let r = s.execute(
        Command::Batch(vec![
            Command::add("y = 2"),
            Command::Remove {
                ids: vec!["nope".into()],
            },
        ]),
        "",
    );
    assert!(r.is_err());
    assert_eq!(*s.doc(), before);
}

#[test]
fn projects_survive_a_round_trip() {
    let mut s = doc(&["z = a sin(x) cos(y)", "x' = -k x", "A = [[1,2],[3,4]]"]);
    s.execute(
        Command::Add {
            input: "Nota con «comillas» y \"escape\"".into(),
            kind: RowType::Note,
            index: Some(0),
            folder: None,
            color: None,
        },
        "",
    )
    .unwrap();
    s.execute(Command::SetTitle("Título — prueba".into()), "")
        .unwrap();
    s.transient(|d| {
        d.view.camera.yaw = 12.345678901234567;
        d.view.clip_planes.push(mathaxis_core::document::ClipPlane {
            enabled: true,
            normal: [0.0, 0.1, 1.0 / 3.0],
            offset: 0.25,
        });
        d.simulations.push(d.simulation("x"));
    });
    let json = project::to_json(s.doc());
    assert_eq!(project::from_json(&json).unwrap(), **s.doc());
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["schema"], "mathaxis.project");
    assert_eq!(v["schema_version"], 2);
    assert_eq!(v["view"]["mode"], "3d");

    let newer = json.replace("\"schema_version\": 2", "\"schema_version\": 9");
    assert_ne!(newer, json);
    assert_eq!(project::from_json(&newer).unwrap_err().id, S::NewerProject);
    assert_eq!(project::from_json("{}").unwrap_err().id, S::NotAProject);
    assert!(project::from_json("no es json").is_err());
}

#[test]
fn the_specification_example_opens() {
    let json = r##"{
      "schema": "mathaxis.project", "schema_version": 1, "app_version": "0.1.0",
      "title": "Plano tangente",
      "expressions": [{ "id": "e1", "input": "z = a sin(x) cos(y)", "visible": true, "color": "#F57C24", "style": {} }],
      "parameters": [{ "name": "a", "value": 1.5, "min": -3, "max": 3, "step": 0.01, "animation": "loop", "speed": 1 }],
      "view": { "mode": "3d", "camera": {}, "bounds": {}, "clip_planes": [] },
      "simulations": []
    }"##;
    let d = project::from_json(json).unwrap();
    assert_eq!(d.param("a").unwrap().value, 1.5);
}

#[test]
fn arbitrary_input_never_panics() {
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let bits = [
        "x",
        "y",
        "z",
        "t",
        "a",
        "f",
        "θ",
        "φ",
        "ρ",
        "r",
        "1",
        "2.5",
        "1e9",
        "e",
        "pi",
        "inf",
        "+",
        "-",
        "*",
        "/",
        "^",
        "!",
        "|",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        ",",
        ";",
        ":",
        "=",
        "<",
        ">",
        "<=",
        "->",
        "..",
        "'",
        "_",
        " ",
        ".",
        "sin",
        "ln",
        "sqrt",
        "diff",
        "integral",
        "taylor",
        "grad",
        "jacobian",
        "roots",
        "det",
        "inv",
        "solve",
        "map:",
        "x'",
        "x(0)=",
        "f(x)=",
        "A=",
        "[[1,2],[3,4]]",
        "(1,2,3)",
        "vector",
        "plane",
        "tangent",
        "contour",
        "revolve",
        "∞",
        "é",
        "漢",
        "\u{0}",
        "\"",
        "nthroot",
        "atan2",
        "min",
        "factorial",
        "0",
        "99999999999999999999",
    ];
    for _ in 0..6000 {
        let rows: Vec<String> = (0..1 + next(3))
            .map(|_| {
                (0..1 + next(9))
                    .map(|_| bits[next(bits.len())])
                    .collect::<String>()
            })
            .collect();
        let mut d = Document::default();
        for (i, r) in rows.iter().enumerate() {
            let _ = parse_row(r, &ParseCtx::default());
            d.expressions.push(mathaxis_core::document::Row {
                id: format!("e{i}"),
                input: r.clone(),
                visible: true,
                color: "#FFFFFF".into(),
                style: Default::default(),
                kind: RowType::Expression,
                folder: None,
                collapsed: false,
                text_mode: false,
                data: None,
            });
        }
        let m = Model::build(&d);
        for r in &m.rows {
            // Lo que se muestra también debe poder escribirse.
            r.kind.exprs(&mut |e| {
                let _ = mathaxis_core::model::exact_text(e, r.decimals);
            });
            let _ = r.kind.dim();
            if let Kind::Calc(c) = &r.kind {
                let _: &Calc = c;
                let _ = mathaxis_core::model::calc_view(c);
            }
        }
    }
    // Anidamiento extremo.
    for s in ["(", "[", "{", "|", "-", "sin(", "2^", "1/("] {
        let _ = parse_row(&s.repeat(3000 / s.len()), &ParseCtx::default());
    }
}

#[test]
fn maps_take_an_initial_value() {
    let m = model(&["map: x -> r x (1 - x)", "x(0) = 0.2"]);
    assert!(matches!(&m.rows[0].kind, Kind::Map { start: Some(_), .. }));
    assert_eq!(m.rows[1].kind, Kind::Start(0));
}

/// Un final que aún no existe se crea como cualquier otro parámetro.
#[test]
fn unknown_orders_become_sliders() {
    for row in [
        "taylor(sin(x), x, 0, n)",
        "y = sum(sin(k x)/k, k, 1, n)",
        "fourier(sign(x), n)",
        "riemann(x^2, 0, 2, n)",
        "newton(x^2 - 2, 3, n)",
        "[k^2 for k = 1...n]",
    ] {
        let mut s = Session::default();
        s.execute(Command::add(row), "").unwrap();
        s.define_missing(None);
        let m = Model::build(s.doc());
        assert!(m.rows[0].error.is_none(), "{row}: {:?}", m.rows[0].error);
        assert_eq!(s.doc().parameters.len(), 1, "{row}");
        assert_eq!(s.doc().parameters[0].name, "n");
    }
    // `x` es la variable, no un parámetro.
    let mut s = Session::default();
    s.execute(Command::add("taylor(sin(x), x, 0, x)"), "")
        .unwrap();
    s.define_missing(None);
    assert!(s.doc().parameters.is_empty());
}
