//! Cálculo y álgebra: valores de referencia y mensajes.

use mathaxis_core::{Command, Lang, Model, Session};
use mathaxis_numeric::{
    answer::{answer, Answer, Body, MarkKind, Rel},
    Control,
};

fn build(rows: &[&str]) -> Model {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "")
            .unwrap_or_else(|e| panic!("{r}: {}", e.text(Lang::En)));
    }
    Model::build(s.doc())
}

/// Respuesta de la última fila; las anteriores `a = 2` dan valor a parámetros.
fn run(rows: &[&str]) -> Answer {
    let m = build(rows);
    let r = m.rows.last().unwrap();
    assert!(r.error.is_none(), "{rows:?}: {:?}", r.error);
    let value = |n: &str| {
        rows.iter().find_map(|r| {
            let (a, b) = r.split_once(" = ")?;
            (a == n).then(|| b.parse().ok()).flatten()
        })
    };
    answer(&r.kind, r.decimals, &value, &Control::default())
        .unwrap_or_else(|| panic!("{rows:?}: sin respuesta"))
        .unwrap_or_else(|e| panic!("{rows:?}: {}", e.text(Lang::En)))
}

fn text(rows: &[&str]) -> String {
    run(rows).to_text(Lang::En)
}

/// Primer valor numérico de la respuesta.
fn number(row: &str) -> f64 {
    let a = run(&[row]);
    let l = a.lines.iter().find(|l| l.rel == Rel::Approx).unwrap();
    let Body::Expr(e) = &l.body else { panic!() };
    e.as_num().unwrap().to_f64()
}

fn error(rows: &[&str]) -> String {
    let m = build(rows);
    let r = m.rows.last().unwrap();
    if let Some(e) = &r.error {
        return e.msg.text(Lang::En);
    }
    match answer(&r.kind, r.decimals, &|_| None, &Control::default()) {
        Some(Err(e)) => e.text(Lang::En),
        a => panic!("{rows:?}: {a:?}"),
    }
}

#[test]
fn reference_values() {
    for (row, want) in [
        ("sum(1/n^2, n, 1, inf)", 1.644_934_066_848_226),
        ("limit((1 + 1/n)^n, n, inf)", std::f64::consts::E),
        ("length(x^2, 0, 1)", 1.478_942_857_544_597),
        ("area(sphere((0, 0, 0), 2))", 50.265_482_457_436_69),
        (
            "area((2sin(u)cos(v), 2sin(u)sin(v), 2cos(u)), u = 0..pi, v = 0..2pi)",
            50.265_482_457_436_69,
        ),
        (
            "lineintegral((-y, x), (cos(t), sin(t)), t = 0..2pi)",
            std::f64::consts::TAU,
        ),
        (
            "flux((x, y, z), sphere((0, 0, 0), 1))",
            12.566_370_614_359_172,
        ),
        ("sum(1/n^3, n, 1, inf)", 1.202_056_903_159_594),
        ("sum((-1)^n/(2n+1), n, 0, inf)", std::f64::consts::FRAC_PI_4),
        (
            "surfaceintegral(z^2, sphere((0, 0, 0), 1))",
            4.188_790_204_786_391,
        ),
        (
            "length((cos(t), sin(t), t), t = 0..2pi)",
            8.885_765_876_316_732,
        ),
        ("solve(cos(x) = x, x)", 0.739_085_133_215_160_6),
        ("product(1 + 1/n^2, n, 1, inf)", 3.676_077_910_374_978),
        ("limit(erf(x)/x, x, 0)", std::f64::consts::FRAC_2_SQRT_PI),
    ] {
        let x = number(row);
        let tol = if row.starts_with("product") {
            1e-7
        } else {
            1e-13
        };
        assert!((x - want).abs() <= tol * want, "{row}: {x} != {want}");
    }
}

#[test]
fn exact_results() {
    for (rows, want) in [
        (&["integral(x e^x, x)"][..], "= (x - 1) e^x + C"),
        (&["limit(sin(x)/x, x, 0)"], "= 1"),
        (&["limit(x^x, x, 0, right)"], "= 1"),
        (
            &["limit(|x|/x, x, 0)"],
            "It does not exist: the one-sided limits differ\nFrom the left: = -1\nFrom the right: = 1",
        ),
        (&["integral(x^2, x, 0, 2)"], "= 8/3\n≈ 2.6666666666666665"),
        (&["integral(|sin(x)|, x, 0, 2pi)"], "= 4"),
        (&["sum(k^2, k, 1, 10)"], "= 385"),
        (&["product(k, k, 1, 5)"], "= 120"),
        (&["solve(x^2 + y^2 = 25, x + y = 7)"], "P_{1} = (3, 4)\nP_{2} = (4, 3)"),
        (&["solve(x + y = 3, x - y = 1)"], "P_{1} = (2, 1)"),
        (&["a = 9", "solve(x^2 = a, x)"], "x_{1} = -3\nx_{2} = 3"),
        (&["f(x) = x^2 - 3", "solve(f(x) = 1, x)"], "x_{1} = -2\nx_{2} = 2"),
        (
            &["critical(x^3 - 3x + y^2)"],
            "Saddle point: = (-1, 0, 2)\nLocal minimum: = (1, 0, -2)",
        ),
        (&["lagrange(x y, x + y = 1)"], "Local maximum: = (1/2, 1/2, 1/4)\nλ = 1/2"),
        (
            &["curvature((cos(t), sin(t), t), 1)"],
            "Curvature: κ = 1/2\nRadius of curvature: = 2",
        ),
        (&["curvature(x^2)"], "= 2/(4x^2 + 1)^(3/2)"),
        (&["torsion((cos(t), sin(t), t))"], "= 1/2"),
        (&["length((t - sin(t), 1 - cos(t)), t = 0..2pi)"], "Arc length: = 8"),
        (&["factor(x^4 - 1)"], "= (x + 1) (x - 1) (x^2 + 1)"),
        (&["apart((x^3 + 1)/(x^2 - x))"], "= x + 1 - 1/x + 2/(x - 1)"),
        (&["expand((x + 1)^3)"], "= x^3 + 3x^2 + 3x + 1"),
        (&["implicitdiff(x^3 + y^3 = 6x y, y, x)"], "= (2y - x^2)/(y^2 - 2x)"),
        (&["hessian(x^2 y + y^3)"], "= [[2y, 2x], [2x, 6y]]"),
        (&["div((x^2, y^2, z^2))"], "= 2x + 2y + 2z"),
        (&["curl((-y, x))"], "= 2"),
        (&["laplacian(ln(x^2 + y^2))"], "= 0"),
        (
            &["rref([1,2,3;4,5,6;7,8,9])"],
            "= [[1, 0, -1], [0, 1, 2], [0, 0, 0]]\nRank: = 2",
        ),
        (&["null([1,2,3;4,5,6;7,8,9])"], "Dimension: = 1\nn_{1} = [1, -2, 1]"),
        (
            &["gramschmidt([1,1;1,0])"],
            "q_{1} = [sqrt(2)/2, sqrt(2)/2]\nq_{2} = [sqrt(2)/2, -sqrt(2)/2]",
        ),
        (
            &["diagonalize([2,1;1,2])"],
            "A = P D P⁻¹\nD = [[1, 0], [0, 3]]\nP = [[-1, 1], [1, 1]]",
        ),
        (&["diagonalize([1,1;0,1])"], "The matrix is not diagonalizable"),
        (&["expm([0,1,2;0,0,3;0,0,0])"], "= [[1, 1, 7/2], [0, 1, 3], [0, 0, 1]]"),
        (
            &["det([2,1,0,0,0;1,2,1,0,0;0,1,2,1,0;0,0,1,2,1;0,0,0,1,2])"],
            "= 6",
        ),
        (&["rank([1,2,3,4;2,4,6,8;1,1,1,1])"], "= 2"),
        (&["N = 5", "taylor(sin(x), x, 0, N)"], "= x^5/120 - x^3/6 + x"),
        (&["sum(k, k, 1, 3) + 2"], "= 8"),
    ] {
        assert_eq!(text(rows), want, "{rows:?}");
    }
}

#[test]
fn what_cannot_be_found_is_said() {
    let t = text(&["integral(x^x, x)"]);
    assert!(t.starts_with("No antiderivative of x^x was found"), "{t}");
    assert!(t.contains("integral(x^x, x, a, b)"), "{t}");
    for (row, want) in [
        ("sum(1/n, n, 1, inf)", "diverges"),
        ("sum(sin(n)/n, n, 1, inf)", "No test decides"),
        ("product(1 - 1/n, n, 2, inf)", "diverges to 0"),
        ("limit(sin(1/x), x, 0)", "oscillates"),
        ("limit(gamma(x), x, 0, right)", "grow without bound"),
        ("limit(sqrt(x), x, 0)", "undefined on that side"),
        ("solve(sin(x) = 2, x)", "no real solutions"),
        (
            "solve(x^2 + y^2 = 1, 2x^2 + 2y^2 = 2)",
            "too many solutions",
        ),
        ("solve(x = x)", "always holds"),
        ("critical(e^x)", "There are no critical points"),
        ("newton(x^2 + 1, 0, 5)", "The method stops"),
        ("descent(x^2, 1, 5, 20)", "the step is too large"),
        ("solve(sin(20x) = 0, x)", "24 of the 127 solutions"),
        ("frenet((t^2, t^3), 0)", "no tangent"),
        ("null([1,0;0,1])", "only contains the zero vector"),
    ] {
        let t = text(&[row]);
        assert!(t.contains(want), "{row}: {t}");
    }
}

#[test]
fn wrong_uses_are_explained() {
    for (row, want) in [
        ("integral(x^2, x, 0)", "2, 4"),
        ("limit(x, x, 0, foo)", "left, right"),
        ("sum(1/n, n, 1.5, 3)", "integers"),
        ("solve(x + y = 1)", "1 equations and 2 unknowns"),
        (
            "lagrange(x y, x^2 + y^2 = 1, x = 0, y = 0)",
            "fewer constraints",
        ),
        ("length(x^2)", "t = 0..1"),
        ("flux(x, sphere((0, 0, 0), 1))", "vector field"),
        ("torsion((t, t^2), 0)", "three coordinates"),
        ("changebasis([1,2;2,4], [1;1])", "not a basis"),
        ("polyroots(sin(x))", "not a polynomial"),
        ("factor(sin(x))", "not a quotient"),
        ("riemann(x^2, 0, 1, 0)", "from 1 to"),
        ("implicitdiff(x^2, y, x)", "does not depend"),
        ("diagonalize([1,2,3;4,5,6])", "square"),
    ] {
        let e = error(&[row]);
        assert!(e.contains(want), "{row}: {e}");
    }
}

#[test]
fn points_are_marked_in_the_drawing() {
    let a = run(&["critical(x^3 - 3x + y^2)"]);
    let m: Vec<_> = a.marks.iter().map(|m| (m.at.clone(), m.kind)).collect();
    assert_eq!(
        m,
        [
            (vec![-1.0, 0.0, 2.0], MarkKind::Saddle),
            (vec![1.0, 0.0, -2.0], MarkKind::Min)
        ]
    );
    let a = run(&["polyroots(x^3 - 1)"]);
    assert_eq!(a.marks.len(), 3);
    assert_eq!(a.marks[0].at, [1.0, 0.0]);
}

#[test]
fn random_input_never_panics() {
    // Argumentos en orden y forma equivocados.
    let ops = [
        "integral",
        "limit",
        "sum",
        "product",
        "fourier",
        "solve",
        "polyroots",
        "critical",
        "lagrange",
        "descent",
        "lineintegral",
        "surfaceintegral",
        "flux",
        "length",
        "area",
        "curvature",
        "torsion",
        "frenet",
        "riemann",
        "newton",
        "rref",
        "null",
        "col",
        "gramschmidt",
        "diagonalize",
        "expm",
        "changebasis",
        "pca",
        "expand",
        "factor",
        "apart",
        "implicitdiff",
        "hessian",
        "div",
        "curl",
        "laplacian",
        "taylor",
    ];
    let args = [
        "x",
        "0",
        "inf",
        "(x, y)",
        "[1,2;3,4]",
        "x = 1",
        "x = 0..1",
        "1/0",
        "-3",
        "sphere((0,0,0),1)",
        "x^2 y",
        "left",
        "t",
        "10^30",
    ];
    let mut seed = 7usize;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    for op in ops {
        for _ in 0..60 {
            let n = 1 + next(4);
            let v: Vec<&str> = (0..n).map(|_| args[next(args.len())]).collect();
            let row = format!("{op}({})", v.join(", "));
            let mut s = Session::default();
            if s.execute(Command::add(row.as_str()), "").is_err() {
                continue;
            }
            let m = Model::build(s.doc());
            let r = &m.rows[0];
            if r.error.is_none() && r.missing.is_empty() {
                let c = Control::with_timeout(std::time::Duration::from_secs(3));
                let _ = answer(&r.kind, false, &|_| None, &c);
            }
        }
    }
}

#[test]
fn steps_follow_the_rules() {
    let steps = |row: &str| -> Vec<String> {
        let a = run(&[row]);
        a.steps.iter().flat_map(|d| d.to_text(Lang::En)).collect()
    };
    let s = steps("diff(x^2 sin(3x), x)");
    assert_eq!(
        s[0],
        "Product rule: d/dx(x^2 sin(3x)) = 3x^2 cos(3x) + 2x sin(3x)"
    );
    assert!(s.iter().any(|l| l.starts_with("  Chain rule")), "{s:?}");
    let s = steps("integral(x cos(x), x)");
    assert!(s[0].starts_with("By parts (u = x, v' = cos(x))"), "{s:?}");
    // El último paso de una reducción es el resultado que se enseña.
    for (row, end) in [
        ("rref([1,2;3,4])", "[[1, 0], [0, 1]]"),
        ("det([2,1;1,3])", ": 5"),
        ("integral(x e^x, x, 0, 1)", "F(1) − F(0): 1"),
    ] {
        let s = steps(row);
        assert!(s.last().unwrap().ends_with(end), "{row}: {s:?}");
    }
    // Sin primitiva no hay nada que explicar.
    assert!(steps("integral(e^(-x^2) sin(x)^x, x, 0, 1)").is_empty());
    assert_eq!(text(&["factor(x^3 - x)"]), "= x*(x + 1) (x - 1)");
}
