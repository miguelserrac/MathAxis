//! Copiar como LaTeX y pegar LaTeX.

use mathaxis_app::formula::{latex, parse};
use mathaxis_core::parser::{parse_row, ParseCtx, RowAst};

fn out(s: &str) -> String {
    latex::write(&parse(s, &ParseCtx::default()))
}
fn one(s: &str) -> String {
    let v = latex::read(s).unwrap_or_else(|| panic!("{s}"));
    assert_eq!(v.len(), 1, "{v:?}");
    v[0].clone()
}

fn meaning<E: std::fmt::Debug>(r: Result<RowAst, E>) -> String {
    let s = |e: &_| mathaxis_core::simplify::simplify(e).expr.to_string();
    match r {
        Ok(RowAst::Expr(e, _)) => s(&e),
        Ok(RowAst::Eq(a, b, _)) => format!("{} = {}", s(&a), s(&b)),
        r => format!("{r:?}"),
    }
}

#[test]
fn formulas_are_written() {
    for (a, b) in [
        ("y = x^2/3 + sqrt(x)", "y=\\frac{x^{2}}{3}+\\sqrt{x}"),
        ("sin(alpha x) <= pi", "\\sin(\\alpha x)\\le \\pi"),
        ("asin(x)", "\\arcsin(x)"),
        (
            "[1, 2; 3, 4]",
            "\\begin{bmatrix} 1 & 2 \\\\ 3 & 4 \\end{bmatrix}",
        ),
        ("integral(x^2, x, 0, 1)", "\\int_{0}^{1} x^{2}\\,dx"),
        (
            "sum(1/n^2, n, 1, inf)",
            "\\sum_{n=1}^{\\infty} \\frac{1}{n^{2}}",
        ),
        (
            "limit(sin(x)/x, x, 0)",
            "\\lim_{x \\to 0} \\frac{\\sin(x)}{x}",
        ),
        ("diff(x + 1, x, 2)", "\\frac{d^{2}}{dx^{2}} (x+1)"),
        ("a_{10} abs(x)", "a_{10}|x|"),
        (
            "{x < 0: -x, x}",
            "\\begin{cases} -x & x<0 \\\\ x & \\text{otherwise} \\end{cases}",
        ),
        (
            "eig([1; 2])",
            "\\operatorname{eig}\\left(\\begin{bmatrix} 1 \\\\ 2 \\end{bmatrix}\\right)",
        ),
    ] {
        assert_eq!(out(a), b, "{a}");
    }
}

#[test]
fn pasted_latex_is_understood() {
    assert_eq!(latex::read("y = x^2"), None);
    assert_eq!(latex::read("cuesta 5$"), None);
    for (a, b) in [
        (r"\frac{1}{2}", "1/2"),
        (r"$y = \frac12 x^{2}$", "y = x^2/2"),
        (r"\sqrt[3]{x+1} \cdot \sqrt{2}", "nthroot(3, x+1)*sqrt(2)"),
        (r"\left(\frac{x}{y}\right)^{2}", "(x/y)^2"),
        (r"\sin^{2}x + \cos^2(x)", "sin^2 x + cos(x)^2"),
        (r"x\sin x", "x sin(x)"),
        (r"\sin{x}\,e^{-x}", "sin(x) e^(-x)"),
        (r"\arctan\left(x\right)", "atan(x)"),
        (r"\tan^{-1} x", "atan(x)"),
        (r"\log_{2}(x) + \log_3 x", "log2(x) + ln(x)/ln(3)"),
        (r"\int_{0}^{1} x^2 \, dx", "integral(x^2, x, 0, 1)"),
        (r"\int \frac{dx}{x}", "integral(1/x, x)"),
        (
            r"\int_0^\pi \sin(\theta) \,\mathrm{d}\theta",
            "integral(sin(θ), θ, 0, pi)",
        ),
        (
            r"\int_0^1\int_0^x x y \,dy\,dx",
            "integral2(x y, x, 0, 1, y, 0, x)",
        ),
        (
            r"\sum_{n=1}^{\infty} \frac{1}{n^2} + 1",
            "sum(1/n^2, n, 1, inf) + 1",
        ),
        (r"\prod_{k=1}^{5} k", "product(k, k, 1, 5)"),
        (
            r"\lim_{x \to 0^+} \frac{\sin x}{x}",
            "limit(sin(x)/x, x, 0, right)",
        ),
        (r"\frac{d}{dx}\left(x^2+1\right)", "diff(x^2+1, x)"),
        (r"\frac{\partial^2 f}{\partial x^2}", "diff(f, x, 2)"),
        (r"\begin{pmatrix}1 & 2\\ 3 & 4\end{pmatrix}", "[1, 2; 3, 4]"),
        (r"\begin{pmatrix}1\\ 2\\ 3\end{pmatrix}", "[1; 2; 3]"),
        (
            r"\begin{vmatrix}1 & 2\\ 3 & 4\end{vmatrix}",
            "det([1, 2; 3, 4])",
        ),
        (
            r"f(x) = \begin{cases} x^2 & \text{si } x < 0 \\ x & \text{otherwise} \end{cases}",
            "f(x) = {x < 0: x^2, x}",
        ),
        (r"z \geq x^2 + y^2", "z >= x^2 + y^2"),
        (r"\left|x\right| + |y|", "abs(x) + abs(y)"),
        (r"\operatorname{sinh}(x) + \alpha\beta", "sinh(x) + α β"),
        (r"\sin 30^\circ", "sin(30 pi/180)"),
        (r"\lfloor x \rfloor", "floor(x)"),
        (r"\binom{5}{2}", "5!/(2! (5-2)!)"),
    ] {
        let got = one(a);
        let read = |s: &str| {
            let ctx = ParseCtx::default();
            parse_row(s, &ctx).map_err(|e| format!("{s}: {}", e.msg))
        };
        let (x, y) = (read(&got), read(b));
        assert!(x.is_ok() && y.is_ok(), "{a} -> {got}: {x:?} {y:?}");
        // Se compara el significado: la forma escrita puede variar.
        assert_eq!(meaning(x), meaning(y), "{a} -> {got}");
    }
}

#[test]
fn several_equations_give_several_rows() {
    let v =
        latex::read("\\begin{align*}\ny &= x^2 \\\\\nz &= \\frac{x}{y}\n\\end{align*}").unwrap();
    assert_eq!(v.len(), 2, "{v:?}");
    let v = latex::read("$y = \\sin x$\n$y = \\cos x$").unwrap();
    assert_eq!(v, ["y=sin x", "y=cos x"]);
}

/// Nada de lo que se pegue puede bloquear ni hacer fallar el programa.
#[test]
fn broken_latex_never_panics() {
    let base = r"\frac{\int_0^{x} \left( \begin{cases} a & b \\ \sqrt[3]{\sum_{n=1}^";
    for k in 0..base.len() {
        let _ = latex::read(&base[k..]);
        let _ = latex::read(&base[..k]);
        let _ = latex::read(&format!("{}{}", &base[k..], &base[..k]));
    }
    let _ = latex::read(&r"\frac{".repeat(5000));
    let _ = latex::read(&r"\left(".repeat(5000));
    let _ = latex::read(r"^\circ 30^{\circ}^\circ \right \end{x} } } _");
}

/// Lo que se copia se puede volver a pegar.
#[test]
fn copied_formulas_can_be_pasted() {
    for s in [
        "y = x^2/3 + sqrt(x)",
        "integral2(x y, x, 0, 1, y, 0, x)",
        "sum(1/n^2, n, 1, inf)",
        "[1, 2; 3, x/2]",
        "f(x) = {x < 0: -x, x}",
        "diff(sin(x), x, 2)",
        "limit(1/x, x, 0, right)",
        "nthroot(3, x) + abs(x - 1)",
        "det([1, 2; 3, 4])",
    ] {
        let ctx = ParseCtx::default();
        let back = one(&out(s));
        let (a, b) = (parse_row(&back, &ctx), parse_row(s, &ctx));
        assert_eq!(
            format!("{a:?}"),
            format!("{b:?}"),
            "{s} -> {} -> {back}",
            out(s)
        );
    }
}
