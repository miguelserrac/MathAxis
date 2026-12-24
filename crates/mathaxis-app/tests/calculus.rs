//! Órdenes de cálculo y álgebra en la ventana: se dibujan, responden y no
//! dejan errores.

mod common;
use common::{start, Window};

fn scene(name: &str, rows: &[&str]) {
    let mut w = Window::open([1280.0, 760.0]);
    start(&mut w, rows);
    w.settle();
    let app = w.app();
    for r in &app.engine.model.rows {
        assert!(r.error.is_none(), "{name}: {:?}", r.error);
        assert!(r.missing.is_empty(), "{name}: {:?}", r.missing);
    }
    w.shot(name);
}

#[test]
fn calculus_views() {
    for (name, rows) in [
        ("c-primitive", &["integral(x cos(x), x)"][..]),
        ("c-limit", &["limit(sin(3x)/x, x, 0)"]),
        ("c-limit-inf", &["limit((2x^2 + 1)/(x^2 + 1), x, inf)"]),
        ("c-sum", &["sum(1/n^2, n, 1, inf)"]),
        (
            "c-riemann",
            &["n = 12", "riemann(x^2/4 + 1, 0, 4, n, left)"],
        ),
        ("c-newton", &["newton(x^2 - 2, 4, 5)"]),
        ("c-fourier", &["n = 5", "fourier(sign(x), n)"]),
        (
            "c-taylor",
            &["n = 5", "f(x) = sin(x)", "taylor(f, x, 0, n)"],
        ),
    ] {
        scene(name, rows);
    }
}

#[test]
fn equation_views() {
    for (name, rows) in [
        ("e-solve", &["solve(cos(x) = x/4, x)"][..]),
        ("e-system", &["solve(x^2 + y^2 = 9, x y = 2)"]),
        ("e-roots", &["polyroots(x^5 - 1)"]),
        ("e-lagrange", &["lagrange(x y, x^2/8 + y^2/2 = 1)"]),
        ("e-critical", &["critical(x^3 - 3x + y^2)"]),
        ("e-descent", &["descent(x^2/4 + y^2, (3, 2), 0.2, 15)"]),
    ] {
        scene(name, rows);
    }
}

#[test]
fn vector_views() {
    for (name, rows) in [
        (
            "v-frenet",
            &["a = 2", "frenet((2cos(t), 2sin(t), t/2), a)"][..],
        ),
        ("v-osculating", &["frenet(x^2/2, 1)"]),
        (
            "v-line",
            &["lineintegral((-y, x), (2cos(t), sin(t)), t = 0..2pi)"],
        ),
        ("v-flux", &["flux((x, y, z), sphere((0, 0, 0), 2))"]),
        ("v-area", &["area((u, v, u^2 - v^2), u = -1..1, v = -1..1)"]),
        (
            "v-lagrange3",
            &["lagrange(x + 2y + z, x^2 + y^2 + z^2 = 4)"],
        ),
    ] {
        scene(name, rows);
    }
}

#[test]
fn algebra_views() {
    for (name, rows) in [
        ("a-null", &["null([1,2,3;2,4,6])"][..]),
        ("a-col", &["col([1,2,3;0,1,1;1,1,2])"]),
        ("a-gram", &["gramschmidt([2,1;1,2])"]),
        ("a-basis", &["changebasis([2,1;0.5,2], [4;3])"]),
        (
            "a-pca",
            &["pca([1,2;2,2.6;3,4.4;4,4.1;5,6;6,6.3;2.5,3.6;4.5,5.5])"],
        ),
        ("a-rref", &["rref([1,2,3;4,5,6;7,8,10])"]),
        ("a-expand", &["y = expand((x - 1)^3)", "factor(x^3 - x)"]),
        ("a-curl", &["curl((y z, x z, x y^2))"]),
    ] {
        scene(name, rows);
    }
}

#[test]
fn steps_unfold_in_the_inspector() {
    let mut w = Window::open([1440.0, 900.0]);
    let rows = [
        "diff(x^2 sin(3x)/(x + 1), x)",
        "integral(x^2 cos(x), x)",
        "inv([[2, 1], [1, 1]])",
        "integral(x e^x, x, 0, 1)",
    ];
    start(&mut w, &rows);
    for (k, name) in ["diff", "integral", "inv", "barrow"].iter().enumerate() {
        let id = w.app().doc.expressions[k].id.clone();
        w.app().focus = Some(id.clone());
        w.app().forms.steps.insert(id);
        w.settle();
        w.shot(&format!("p-{name}"));
    }
}

#[test]
fn ribbons_fit_in_both_themes() {
    use mathaxis_app::{actions::Cmd, app::RibbonTab};
    for (size, name) in [([1280.0, 720.0], "s"), ([1440.0, 900.0], "m")] {
        let mut w = Window::open(size);
        start(&mut w, &["critical(x^3 - 3x + y^2)", "f(x) = x^2 {x > 0}"]);
        for (tab, t) in [
            (RibbonTab::Calculus, "calculo"),
            (RibbonTab::Algebra, "algebra"),
        ] {
            w.app().ribbon = tab;
            w.exec(Cmd::Theme);
            w.settle();
            w.shot(&format!("cinta-{t}-{name}"));
        }
    }
}
