//! Motor simbólico: resultados conocidos y propiedades en puntos aleatorios.

use mathaxis_core::{
    calculus,
    expr::Expr,
    interval::Interval,
    parser::{parse_expr, ParseCtx},
    program::Program,
    simplify::simplify,
    strings::Lang,
};

/// Generador congruencial: las pruebas son reproducibles.
pub struct Rng(pub u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn p(s: &str) -> Expr {
    parse_expr(s, &ParseCtx::default()).unwrap_or_else(|e| panic!("{s}: {}", e.msg.text(Lang::En)))
}

fn show(s: &str) -> String {
    simplify(&p(s)).expr.to_string()
}

fn eval(e: &Expr, at: &[f64]) -> f64 {
    let prog = Program::one(e, &["x", "y"]).unwrap();
    prog.bind(&|_| None).evaluator().at(at)
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    a == b || (a - b).abs() <= tol * (1.0 + a.abs().max(b.abs()))
}

#[test]
fn simplification() {
    for (input, want) in [
        ("x + x", "2x"),
        ("2x + 3x - 5x", "0"),
        ("1/2 + 1/3", "5/6"),
        ("x*x*x", "x^3"),
        ("x^2 x^3", "x^5"),
        ("sqrt(x^2)", "abs(x)"),
        ("sqrt(8)", "2sqrt(2)"),
        ("sin(0)", "0"),
        ("cos(pi)", "-1"),
        ("sin(pi/6)", "1/2"),
        ("ln(e)", "1"),
        ("exp(0)", "1"),
        ("0 x", "0"),
        ("x^0", "1"),
        ("sin(x)^2 + cos(x)^2", "1"),
        ("(x+1)(x-1)", "x^2 - 1"),
        ("5!", "120"),
        ("--x", "x"),
        ("x - (x - 1)", "1"),
        ("2^10", "1024"),
        ("abs(-3)", "3"),
        ("ln(exp(x))", "x"),
        ("sin(-x)", "-sin(x)"),
        ("cos(-x)", "cos(x)"),
    ] {
        assert_eq!(show(input), want, "{input}");
    }
}

#[test]
fn cancelling_keeps_the_domain() {
    let s = simplify(&p("x/x"));
    assert_eq!(s.expr.to_string(), "1");
    assert_eq!(s.conds.len(), 1, "{:?}", s.conds);
    let whole = s.into_expr();
    assert!(eval(&whole, &[0.0, 0.0]).is_nan());
    assert_eq!(eval(&whole, &[2.0, 0.0]), 1.0);
    // Sin denominador no se inventa ninguna restricción.
    assert!(simplify(&p("x + x")).conds.is_empty());
    // exp(ln(x)) solo existe para x > 0.
    let s = simplify(&p("exp(ln(x))"));
    assert_eq!(s.expr.to_string(), "x");
    assert!(eval(&s.into_expr(), &[-1.0, 0.0]).is_nan());
}

#[test]
fn known_derivatives() {
    let d = |s: &str, n| {
        simplify(&calculus::diff(&p(s), "x", n).unwrap())
            .expr
            .to_string()
    };
    let same = |a: &str, b: &str| {
        for k in 0..20 {
            let x = 0.13 + 0.21 * k as f64;
            let (u, v) = (eval(&p(a), &[x, 0.7]), eval(&p(b), &[x, 0.7]));
            assert!(close(u, v, 1e-12), "{a} / {b} en {x}: {u} {v}");
        }
    };
    same(&d("x^2 sin(x)", 1), "2x sin(x) + x^2 cos(x)");
    same(&d("x^x", 1), "x^x (ln(x) + 1)");
    same(&d("atan2(y, x)", 1), "-y/(x^2+y^2)");
    same(&d("ln(x)", 2), "-1/x^2");
    same(&d("erf(x)", 1), "2 exp(-x^2)/sqrt(pi)");
    assert_eq!(d("x^3", 1), "3x^2");
    assert_eq!(d("x^3", 3), "6");
    assert_eq!(d("sin(x)", 4), "sin(x)");
    assert_eq!(d("7", 1), "0");
}

#[test]
fn taylor_series() {
    let t = |s: &str, at: &str, n| {
        calculus::taylor(&p(s), &"x".into(), &p(at), n).map(|e| simplify(&e).expr.to_string())
    };
    let at = |s: &str, x: f64| eval(&p(s), &[x, 0.0]);
    let sin = t("sin(x)", "0", 5).unwrap();
    assert!(
        close(at(&sin, 0.5), 0.5 - 0.125 / 6.0 + 0.03125 / 120.0, 1e-15),
        "{sin}"
    );
    // Singularidad evitable.
    let s = t("sin(x)/x", "0", 4).unwrap();
    assert!(
        close(at(&s, 0.5), 1.0 - 0.25 / 6.0 + 0.0625 / 120.0, 1e-15),
        "{s}"
    );
    let e = t("exp(x)", "1", 2).unwrap();
    assert!(close(at(&e, 2.0), std::f64::consts::E * 2.5, 1e-14), "{e}");
    assert!(t("1/x", "0", 3).is_err());
    assert!(t("ln(x)", "0", 3).is_err());
    assert!(t("sqrt(x)", "0", 3).is_err());
    assert!(t("abs(x)", "0", 3).is_err());
}

/// Expresión aleatoria. `smooth` evita funciones no derivables.
fn random(r: &mut Rng, depth: usize, smooth: bool) -> String {
    if depth == 0 {
        return match r.below(5) {
            0 | 1 => "x".into(),
            2 => "y".into(),
            3 => format!("{}", r.below(5) + 1),
            _ => format!("{}/{}", r.below(5) + 1, r.below(4) + 2),
        };
    }
    let mut sub = || random(r, depth - 1, smooth);
    let (a, b) = (sub(), sub());
    match r.below(if smooth { 14 } else { 18 }) {
        0 | 1 => format!("({a}) + ({b})"),
        2 => format!("({a}) - ({b})"),
        3 | 4 => format!("({a})({b})"),
        5 => format!("({a})/({b})"),
        6 => format!("({a})^{}", r.below(4) as i64 - 1),
        7 => format!("sin({a})"),
        8 => format!("cos({a})"),
        9 => format!("sqrt({a})"),
        10 => format!("ln({a})"),
        11 => format!("atan({a})"),
        12 => format!("tanh({a})"),
        13 => format!("exp(sin({a}))"),
        14 => format!("abs({a})"),
        15 => format!("max({a},{b})"),
        16 => format!("floor({a})"),
        _ => format!("({a})^({b})"),
    }
}

#[test]
fn simplifying_never_changes_value_or_domain() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let mut checked = 0;
    for _ in 0..3000 {
        let s = {
            let d = 1 + r.below(3);
            random(&mut r, d, false)
        };
        let e = p(&s);
        let t = simplify(&e).into_expr();
        for _ in 0..6 {
            let at = [r.range(-3.0, 3.0), r.range(-3.0, 3.0)];
            let (a, b) = (eval(&e, &at), eval(&t, &at));
            if !a.is_finite() || a.abs() > 1e8 {
                // Fuera del dominio (o desbordado) no puede aparecer un valor nuevo.
                if a.is_nan() && b.is_finite() && !edge(&e, &at) {
                    panic!("{s} -> {t}: dominio ampliado en {at:?}: {b}");
                }
                continue;
            }
            if edge(&e, &at) {
                continue;
            }
            checked += 1;
            assert!(close(a, b, 1e-7), "{s} -> {t} en {at:?}: {a} {b}");
        }
        // Puntos enteros: donde aparecen los ceros exactos.
        for k in -2..=2 {
            let at = [k as f64, 1.0];
            let (a, b) = (eval(&e, &at), eval(&t, &at));
            if a.is_nan() && b.is_finite() && !edge(&e, &at) {
                panic!("{s} -> {t}: dominio ampliado en {at:?}: {b}");
            }
        }
    }
    assert!(checked > 5000, "{checked}");
}

/// El redondeo puede decidir el resultado: hay un salto o un borde muy cerca.
fn edge(e: &Expr, at: &[f64; 2]) -> bool {
    let h = 1e-9;
    let prog = Program::one(e, &["x", "y"]).unwrap();
    let b = prog.bind(&|_| None);
    let iv = b.interval(&[
        Interval::new(at[0] - h, at[0] + h),
        Interval::new(at[1] - h, at[1] + h),
    ])[0];
    iv.is_empty() != eval(e, at).is_nan() || !iv.cont || iv.hi - iv.lo > 1e-3
}

#[test]
fn derivatives_match_automatic_differentiation() {
    let mut r = Rng(42);
    let mut checked = 0;
    for _ in 0..1500 {
        let s = {
            let d = 1 + r.below(3);
            random(&mut r, d, true)
        };
        let e = p(&s);
        let d = calculus::diff(&e, "x", 1).unwrap();
        let prog = Program::one(&e, &["x", "y"]).unwrap();
        for _ in 0..4 {
            let at = [r.range(-3.0, 3.0), r.range(-3.0, 3.0)];
            let dual = prog.bind(&|_| None).dual(&at, 0)[0];
            let v = eval(&d, &at);
            if !dual.v.is_finite() || !dual.d.is_finite() || dual.d.abs() > 1e7 || edge(&d, &at) {
                continue;
            }
            checked += 1;
            assert!(
                close(dual.d, v, 1e-6),
                "d/dx {s} = {d} en {at:?}: {} {v}",
                dual.d
            );
        }
    }
    assert!(checked > 2500, "{checked}");
}

#[test]
fn intervals_enclose_values() {
    let mut r = Rng(7);
    let mut checked = 0;
    for _ in 0..3000 {
        let s = {
            let d = 1 + r.below(3);
            random(&mut r, d, false)
        };
        let e = p(&s);
        let prog = Program::one(&e, &["x", "y"]).unwrap();
        let b = prog.bind(&|_| None);
        let (x, y) = (r.range(-3.0, 3.0), r.range(-3.0, 3.0));
        let w = r.range(0.0, 1.0);
        let iv = b.interval(&[Interval::new(x, x + w), Interval::new(y, y + w)])[0];
        let mut ev = b.evaluator();
        let mut last: Option<f64> = None;
        for _ in 0..10 {
            let v = ev.at(&[x + w * r.range(0.0, 1.0), y + w * r.range(0.0, 1.0)]);
            if v.is_nan() {
                assert!(!iv.cont, "{s}: hay huecos y dice ser continua");
                continue;
            }
            checked += 1;
            assert!(iv.contains(v), "{s}: {v} fuera de {iv:?}");
            last = Some(v);
        }
        if iv.is_empty() {
            assert!(last.is_none(), "{s}");
        }
    }
    assert!(checked > 10_000, "{checked}");
}

#[test]
fn batches_match_single_values() {
    let mut r = Rng(99);
    for _ in 0..400 {
        let s = random(&mut r, 3, false);
        let prog = Program::one(&p(&s), &["x", "y"]).unwrap();
        let b = prog.bind(&|_| None);
        let mut ev = b.evaluator();
        let x: Vec<f64> = (0..101).map(|_| r.range(-3.0, 3.0)).collect();
        let y: Vec<f64> = (0..101).map(|_| r.range(-3.0, 3.0)).collect();
        let mut out = vec![Vec::new()];
        ev.batch(&[&x, &y], &mut out);
        assert_eq!(out[0].len(), 101);
        for i in 0..101 {
            let v = ev.at(&[x[i], y[i]]);
            assert!(v == out[0][i] || (v.is_nan() && out[0][i].is_nan()), "{s}");
        }
    }
}

#[test]
fn printed_text_parses_back() {
    let mut r = Rng(2024);
    for _ in 0..3000 {
        let s = {
            let d = 1 + r.below(3);
            random(&mut r, d, false)
        };
        for e in [p(&s), simplify(&p(&s)).expr] {
            let t = e.to_string();
            let back = parse_expr(&t, &ParseCtx::default())
                .unwrap_or_else(|x| panic!("{s} -> {t}: {}", x.msg.text(Lang::En)));
            let at = [r.range(-3.0, 3.0), r.range(-3.0, 3.0)];
            let (a, b) = (eval(&e, &at), eval(&back, &at));
            assert!(
                close(a, b, 1e-9) || (a.is_nan() && b.is_nan()) || edge(&e, &at),
                "{s} -> {t}: {a} {b}"
            );
        }
    }
}
