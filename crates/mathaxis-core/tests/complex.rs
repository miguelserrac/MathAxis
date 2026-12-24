//! Números complejos: valores exactos, funciones y el programa que los calcula.

use mathaxis_core::{
    model::{Calc, Curve},
    print::to_text,
    program::{eval_const, Program},
    Command, Expr, Kind, Model, Session,
};

fn last(rows: &[&str]) -> (Kind, Option<String>) {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    let m = Model::build(s.doc());
    let r = m.rows.last().unwrap();
    let e = r
        .error
        .as_ref()
        .map(|e| e.msg.text(mathaxis_core::strings::Lang::En));
    (r.kind.clone(), e)
}

fn number(row: &str) -> (Expr, Expr) {
    match last(&[row]) {
        (Kind::Calc(c), _) => match *c {
            Calc::Complex { re, im } => (re, im),
            c => panic!("{row}: {c:?}"),
        },
        k => panic!("{row}: {k:?}"),
    }
}

fn close(row: &str, re: f64, im: f64) {
    let (a, b) = number(row);
    let v = |e: &Expr| eval_const(e, &|_| None).unwrap();
    let (a, b) = (v(&a), v(&b));
    assert!(
        (a - re).abs() < 1e-12 * (1.0 + re.abs()) && (b - im).abs() < 1e-12 * (1.0 + im.abs()),
        "{row}: {a} + {b} i"
    );
}

/// Valor en `z = x + y i`.
fn at(row: &str, x: f64, y: f64) -> [f64; 2] {
    let k = last(&[row]);
    let (Kind::Complex(e), _) = &k else {
        panic!("{row}: {k:?}")
    };
    let p = Program::complex(e).unwrap();
    let b = p.bind(&|_| None);
    let mut out = [0.0; 2];
    b.evaluator().eval(&[x, y], &mut out);
    out
}

#[test]
fn exact_values() {
    for (row, re, im) in [
        ("complex: (1+2i)(3-i)", "5", "5"),
        ("complex: (1+i)^10", "0", "32"),
        ("complex: 1/(1+i)", "1/2", "-1/2"),
        ("complex: sqrt(-4)", "0", "2"),
        ("complex: e^(i pi)", "-1", "0"),
        ("complex: ln(-1)", "0", "π"),
        ("complex: i^i", "e^(-π/2)", "0"),
        ("complex: |3+4i|", "5", "0"),
        ("complex: arg(1+i)", "π/4", "0"),
        ("complex: conj(2-3i)", "2", "3"),
        ("complex: re(2-3i) + im(2-3i)", "-1", "0"),
    ] {
        let (a, b) = number(row);
        let t = |e: &Expr| to_text(e, false).replace(' ', "");
        assert_eq!((t(&a), t(&b)), (re.into(), im.into()), "{row}");
    }
}

#[test]
fn known_values() {
    use std::f64::consts::{E, PI};
    close("complex: sqrt(3+4i)", 2.0, 1.0);
    close("complex: (-8)^(1/3)", 1.0, 3f64.sqrt());
    close("complex: sin(i)", 0.0, 1f64.sinh());
    close(
        "complex: cos(1+i)",
        1f64.cos() * 1f64.cosh(),
        -1f64.sin() * 1f64.sinh(),
    );
    // La rama de −i ln(iz + √(1 − z²)).
    close("complex: asin(2)", PI / 2.0, -(2.0 + 3f64.sqrt()).ln());
    close("complex: exp(1 + i pi/2)", 0.0, E);
    close("complex: atan(2i)", PI / 2.0, 0.5 * 3f64.ln());
}

#[test]
fn functions_of_z() {
    let w = at("complex: w = (z^2-1)/(z^2+1)", 1.0, 1.0);
    // z² = 2i: (2i − 1)/(2i + 1) = (3 + 4i)/5
    assert!(
        (w[0] - 0.6).abs() < 1e-14 && (w[1] - 0.8).abs() < 1e-14,
        "{w:?}"
    );
    // Γ(1 + i), con y sin reflexión.
    let g = at("complex: gamma(z)", 1.0, 1.0);
    assert!((g[0] - 0.498_015_668_118_356).abs() < 1e-12, "{g:?}");
    assert!((g[1] + 0.154_949_828_301_810_7).abs() < 1e-12, "{g:?}");
    let g = at("complex: gamma(z)", -0.5, 0.0);
    assert!(
        (g[0] + 2.0 * std::f64::consts::PI.sqrt()).abs() < 1e-12,
        "{g:?}"
    );
    // Lejos del eje la tangente tiende a i.
    let t = at("complex: tan(z)", 0.3, 400.0);
    assert!(t[0].abs() < 1e-12 && (t[1] - 1.0).abs() < 1e-12, "{t:?}");
    // Una suma finita y una función a trozos.
    let s = at("complex: sum(z^n/n!, n, 0, 25)", 0.4, -0.7);
    let m = 0.4f64.exp();
    assert!((s[0] - m * 0.7f64.cos()).abs() < 1e-13, "{s:?}");
    assert!((s[1] + m * 0.7f64.sin()).abs() < 1e-13, "{s:?}");
    assert_eq!(at("complex: {|z| < 1: 1, i z}", 2.0, 0.0), [0.0, 2.0]);
}

#[test]
fn definitions_live_among_complex_rows() {
    let rows = [
        "complex: c = 1 + i",
        "complex: f(z) = z^2 + c",
        "complex: f(2i)",
    ];
    let (Kind::Calc(c), _) = last(&rows) else {
        panic!()
    };
    let Calc::Complex { re, im } = *c else {
        panic!()
    };
    assert_eq!((re, im), (Expr::int(-3), Expr::int(1)));
    let rows = ["complex: f(z) = z^3", "complex: f'(z)"];
    let (Kind::Complex(e), _) = last(&rows) else {
        panic!()
    };
    assert_eq!(to_text(&e, false).replace(' ', ""), "3z^2");
    // Una función real también vale, y una circular se explica.
    assert!(matches!(
        last(&["g(x) = x^2", "complex: g(z)"]).0,
        Kind::Complex(_)
    ));
    assert!(last(&["complex: a = b", "complex: b = a + 1"]).1.is_some());
}

#[test]
fn points_curves_and_roots() {
    assert!(matches!(
        last(&["complex: e^(i t), t = 0..2pi"]).0,
        Kind::Curve(Curve::Param { .. })
    ));
    let k = last(&["complex: [e^(2 pi i k/5) for k = 1...5]"]);
    assert!(
        matches!(&k.0, Kind::Each(p, _) if matches!(**p, Kind::Point(_))),
        "{k:?}"
    );
    let k = last(&["complex: [1+i, 2-i, 3]"]);
    assert!(
        matches!(&k.0, Kind::Each(p, _) if matches!(**p, Kind::Point(_))),
        "{k:?}"
    );
}

#[test]
fn the_letter_i_stays_free_elsewhere() {
    // `i` puede ser un parámetro y seguir siendo la unidad en las filas complejas.
    let k = last(&["i = 3", "complex: i^2"]);
    assert!(
        matches!(&k.0, Kind::Calc(c) if matches!(&**c, Calc::Complex { re, .. } if *re == Expr::int(-1)))
    );
    assert!(matches!(last(&["i = 3", "2 i"]).0, Kind::Value(_)));
    // Y `re` sigue siendo un producto.
    assert!(last(&["r = 1", "re"]).1.is_none());
}

#[test]
fn mistakes_are_explained() {
    for row in [
        "complex: z < 1",
        "complex: {z < 1: 1, 2}",
        "complex: floor(z)",
        "complex: z = 3",
        "complex: sum(z^n, n, 0, inf)",
        "complex: z^2, t = 0..1",
        "complex:",
    ] {
        let mut s = Session::default();
        let bad = s.execute(Command::add(row), "").is_err()
            || Model::build(s.doc())
                .rows
                .last()
                .is_none_or(|r| r.error.is_some());
        assert!(bad, "{row}");
    }
}
