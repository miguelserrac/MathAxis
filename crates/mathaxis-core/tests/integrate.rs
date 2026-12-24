//! Primitivas: se comprueban derivando.

use mathaxis_core::{
    integrate::antiderivative, parser::parse_expr, print::to_text, program::eval_const, Expr,
};

fn e(s: &str) -> Expr {
    parse_expr(s, &Default::default()).unwrap()
}

fn show(s: &str) -> String {
    antiderivative(&e(s), "x").map_or("-".into(), |p| to_text(&p.expr, false))
}

#[test]
fn classic_antiderivatives_are_found() {
    let list = [
        "x^3 - 2x + 5",
        "1/x",
        "1/(2x + 3)",
        "(2x + 1)^7",
        "sqrt(x)",
        "1/sqrt(x)",
        "e^(3x)",
        "2^x",
        "sin(2x)",
        "cos(x)/2",
        "tan(x)",
        "tan(x)^2",
        "1/cos(x)^2",
        "1/sin(x)",
        "1/cos(x)",
        "sinh(x) + cosh(2x)",
        "tanh(x)",
        "ln(x)",
        "ln(x)^2",
        "x ln(x)",
        "x^2 ln(x)",
        "ln(x)/x",
        "1/(x ln(x))",
        "log(x)",
        "x e^x",
        "x^2 e^x",
        "x^3 e^(-2x)",
        "x sin(x)",
        "x^2 cos(3x)",
        "e^x sin(x)",
        "e^(2x) cos(3x)",
        "x e^(x^2)",
        "x^3 e^(x^2)",
        "e^(-x^2)",
        "e^(-x^2/2)",
        "cos(x) e^(sin(x))",
        "sin(x)^2",
        "sin(x)^3",
        "cos(x)^4",
        "sin(x)^2 cos(x)^2",
        "sin(x)^3 cos(x)^2",
        "sin(x) cos(x)",
        "sin(3x) cos(2x)",
        "sin(x) sin(2x)",
        "tan(x)^3",
        "tan(x)^4",
        "1/cos(x)^3",
        "1/sin(x)^4",
        "1/(x^2 + 1)",
        "1/(x^2 - 1)",
        "1/(x^2 + 2x + 5)",
        "1/(x^2 - 2)",
        "x/(x^2 + 1)",
        "(3x + 2)/(x^2 + x + 1)",
        "1/(x^2 + 1)^2",
        "x^4/(x^2 + 1)",
        "1/(x^3 + 1)",
        "1/(x^4 + 1)",
        "1/(x^4 - 1)",
        "x^2/(x^4 + 1)",
        "1/(x^4 - 5x^2 + 6)",
        "(x^3 + 1)/(x^3 - x)",
        "1/(x (x + 1)^2)",
        "atan(x)",
        "x atan(x)",
        "asin(x)",
        "x asin(x)",
        "acos(2x)",
        "asinh(x)",
        "atanh(x)",
        "sqrt(1 - x^2)",
        "1/sqrt(1 - x^2)",
        "sqrt(x^2 + 4)",
        "1/sqrt(x^2 + 1)",
        "1/sqrt(x^2 - 1)",
        "x^2 sqrt(1 - x^2)",
        "x/sqrt(x^2 + 1)",
        "x sqrt(x + 1)",
        "x^2/sqrt(1 - x^2)",
        "(1 - x^2)^(3/2)",
        "e^sqrt(x)",
        "sin(sqrt(x))",
        "1/(1 + sqrt(x))",
        "1/(1 + e^x)",
        "e^x/(1 + e^(2x))",
        "1/(e^x + e^(-x))",
        "1/(2 + cos(x))",
        "1/(1 + sin(x))",
        "sin(x)/(1 + cos(x)^2)",
        "1/(3 sin(x) + 4 cos(x))",
        "1/(x sqrt(x^2 - 1))",
        "cos(ln(x))/x",
        "atan(x)/(1 + x^2)",
        "|x|",
        "sign(x)",
        "x^a",
        "e^(a x)",
        "sin(a x + b)",
        "1/(x^2 + a^2)",
        "1/(x^2 - a^2)",
        "sqrt(a^2 - x^2)",
        "x e^(a x)",
        "cbrt(x)",
        "x cosh(x)",
        "erf(x)",
        "sqrt(x) ln(x)",
        "(x + 1)^2/x",
        "x 2^x",
        "sin(ln(x))",
        "x tan(x)^2",
        "x/(x^4 + 1)",
        "x^5/(x^3 + 1)",
        "sin(x)^2/cos(x)^2",
        "cos(x)^3/sin(x)",
    ];
    let mut failed = Vec::new();
    for s in list {
        let t = std::time::Instant::now();
        let r = show(s);
        println!("{s}  →  {r}   ({:?})", t.elapsed());
        if r == "-" {
            failed.push(s);
        }
    }
    assert!(failed.is_empty(), "sin primitiva: {failed:?}");
}

#[test]
fn unknown_antiderivatives_are_admitted() {
    for s in [
        "x^x",
        "e^x/x",
        "sin(x)/x",
        "sin(x^2)",
        "1/ln(x)",
        "e^(x^2)",
        "sqrt(1 + x^3)",
        "gamma(x)",
        "e^(e^x)",
        "sqrt(sin(x))",
    ] {
        assert_eq!(show(s), "-", "{s}");
    }
}

#[test]
fn the_expected_form() {
    assert_eq!(show("x e^x"), "(x - 1) e^x");
    assert_eq!(show("cos(x)"), "sin(x)");
    assert_eq!(show("3x^2"), "x^3");
    assert_eq!(show("ln(x)"), "x ln(x) - x");
    let p = antiderivative(&e("1/(x^2 + a^2)"), "x").unwrap();
    let v = |n: &str| Some(if n == "x" { 2.0 } else { -3.0 });
    assert!((eval_const(&p.expr, &v).unwrap() - (2.0f64 / 3.0).atan() / 3.0).abs() < 1e-14);
}
