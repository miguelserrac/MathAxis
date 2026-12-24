//! Tablas, listas, ajustes y distribuciones.

use mathaxis_core::{
    data::{read, DataTable},
    model::{Kind, Study},
    Calc, Command, Document, Lang, Model, Session,
};
use mathaxis_numeric::{
    answer::{answer, Answer},
    fit, Control,
};
use std::sync::Arc;

fn session(csv: &str, rows: &[&str]) -> Session {
    let mut s = Session::default();
    if !csv.is_empty() {
        let doc = s.doc().clone();
        let t = read(csv).unwrap().table(&|n| doc.is_taken(n)).unwrap();
        add_table(&mut s, t);
    }
    for r in rows {
        s.execute(Command::add(*r), "")
            .unwrap_or_else(|e| panic!("{r}: {}", e.text(Lang::En)));
    }
    s
}

fn add_table(s: &mut Session, t: DataTable) {
    let c = Command::AddTable {
        data: Arc::new(t),
        index: None,
        folder: None,
    };
    s.execute(c, "").unwrap();
}

fn value(d: &Document) -> impl Fn(&str) -> Option<f64> + '_ {
    |n| d.param(n).map(|p| p.value)
}

fn last(s: &Session) -> Result<Answer, String> {
    let m = Model::build(s.doc());
    let r = m.rows.last().unwrap();
    if let Some(e) = &r.error {
        return Err(e.msg.text(Lang::En));
    }
    answer(&r.kind, r.decimals, &value(s.doc()), &Control::default())
        .unwrap()
        .map_err(|e| e.text(Lang::En))
}

fn text(csv: &str, rows: &[&str]) -> String {
    match last(&session(csv, rows)) {
        Ok(a) => a.to_text(Lang::En),
        Err(e) => e,
    }
}

fn study(m: &Model, i: usize) -> Study {
    let Kind::Calc(c) = &m.rows[i].kind else {
        panic!("{:?}", m.rows[i])
    };
    let Calc::Study(s) = &**c else { panic!() };
    s.clone()
}

fn fitted(csv: &str, model: &str) -> fit::Fit {
    let s = session(csv, &[model]);
    let m = Model::build(s.doc());
    assert!(m.rows[1].error.is_none(), "{:?}", m.rows[1].error);
    let v = value(s.doc());
    fit::fit(&study(&m, 1), &v, &Control::default()).unwrap()
}

fn close(a: f64, b: f64, tol: f64) {
    assert!((a / b - 1.0).abs() < tol, "{a} != {b}");
}

const LINE: &str = "1,2.1\n2,3.9\n3,6.2\n4,7.8\n5,10.1";

#[test]
fn a_straight_line() {
    let f = fitted(LINE, "y_1 ~ m x_1 + b");
    let get = |n: &str| f.values[f.names.iter().position(|x| **x == *n).unwrap()];
    close(get("m"), 1.99, 1e-13);
    close(get("b"), 0.05, 1e-12);
    close(f.r2.unwrap(), 0.997_305, 1e-6);
    // s² = Σr²/3 y Var(m) = s²/10.
    let s2 = f.deviation.unwrap().powi(2);
    close(s2 * 3.0, 0.107, 1e-10);
    let e = f.errors.as_ref().unwrap();
    let m = f.names.iter().position(|x| **x == *"m").unwrap();
    close(e[m], (s2 / 10.0).sqrt(), 1e-12);
    close(e[1 - m], (s2 * 55.0 / 50.0).sqrt(), 1e-12);
    let t = text(LINE, &["y_1 ~ m x_1 + b"]);
    assert!(t.contains("m ≈ 1.99 ± 0.06"), "{t}");
    assert!(t.contains("R^2 ≈ 0.997305"), "{t}");
}

#[test]
fn certified_nonlinear_values() {
    // Misra1a, del NIST.
    let x = [
        77.6, 114.9, 141.1, 190.8, 239.9, 289.0, 332.8, 378.4, 434.8, 477.3, 536.8, 593.1, 689.1,
        760.0,
    ];
    let y = [
        10.07, 14.73, 17.94, 23.93, 29.61, 35.18, 40.02, 44.82, 50.76, 55.05, 61.01, 66.40, 75.47,
        81.78,
    ];
    let csv: Vec<String> = x.iter().zip(y).map(|(x, y)| format!("{x},{y}")).collect();
    let f = fitted(&csv.join("\n"), "y_1 ~ a (1 - e^(-b x_1))");
    assert!(f.converged && !f.dependent);
    close(f.values[0], 238.942_129_18, 1e-8);
    close(f.values[1], 5.501_564_318_1e-4, 1e-8);
    let e = f.errors.unwrap();
    close(e[0], 2.707_007_524_1, 1e-6);
    close(e[1], 7.266_868_843_6e-6, 1e-6);
}

#[test]
fn nonlinear_models_find_their_way() {
    let make = |f: &dyn Fn(f64) -> f64, lo: f64, hi: f64| -> String {
        (0..40)
            .map(|i| {
                let x = lo + (hi - lo) * i as f64 / 39.0;
                format!("{x},{}\n", f(x))
            })
            .collect()
    };
    for (csv, model, want) in [
        (
            make(&|x| 3.0 * (1.7 * x + 0.4).sin() + 1.0, 0.0, 12.0),
            "y_1 ~ a sin(b x_1 + c) + d",
            1.7,
        ),
        (
            make(&|x| 2.5 * (0.31 * x).exp(), 0.0, 9.0),
            "y_1 ~ a e^(b x_1)",
            0.31,
        ),
        (
            make(&|x| 4.0 * x.powf(1.6), 0.5, 20.0),
            "y_1 ~ a x_1^b",
            1.6,
        ),
        (
            make(&|x| 1000.0 / (1.0 + 50.0 * (-0.8 * x).exp()), 0.0, 15.0),
            "y_1 ~ a/(1 + c e^(-b x_1))",
            0.8,
        ),
        (
            make(
                &|x| 7.0 * (-(x - 90.0f64).powi(2) / 18.0).exp(),
                60.0,
                120.0,
            ),
            "y_1 ~ a e^(-(x_1 - b)^2/(2 c^2))",
            90.0,
        ),
    ] {
        let f = fitted(&csv, model);
        assert!(f.converged, "{model}: {f:?}");
        assert!(1.0 - f.r2.unwrap() < 1e-12, "{model}: {f:?}");
        let b = f.values[f.names.iter().position(|n| **n == *"b").unwrap()];
        close(b.abs(), want, 1e-6);
    }
}

#[test]
fn fits_say_what_they_cannot_do() {
    let t = |m: &str| text(LINE, &[m]);
    assert!(t("y_1 ~ a x_1 + b x_1").contains("infinitely many"));
    assert!(t("y_1 ~ a + b x_1 + c x_1^2 + d x_1^3 + g x_1^4").contains("as many parameters"));
    assert!(t("y_1 ~ m x + b").contains("x_1 instead of x"));
    assert!(t("y ~ m x_1").contains("data column"));
    assert!(t("y_1 ~ 2 x_1").contains("no parameters"));
    assert!(t("y_1 ~ a ln(x_1 - 3)").contains("no value"));
    assert!(text("1,2", &["y_1 ~ m x_1 + b"]).contains("At least 2"));
    // Una restricción elige las filas y un parámetro definido queda fijo.
    assert!(t("y_1 ~ m x_1 + b {x_1 < 4}").contains("Rows not used: 2"));
    let fixed = text(LINE, &["b = 0", "y_1 ~ m x_1 + b"]);
    assert!(
        !fixed.contains("b ≈") && fixed.contains("m ≈ 2.0036"),
        "{fixed}"
    );
    let gaps = text("1,2\n2,\n3,6\n4,8.1", &["y_1 ~ m x_1"]);
    assert!(gaps.contains("Rows not used: 1"), "{gaps}");
}

#[test]
fn fitted_parameters_feed_other_rows() {
    let s = session(LINE, &["y_1 ~ m x_1 + b", "f(x) = m x + b", "f(10)"]);
    let m = Model::build(s.doc());
    assert!(m.missing().is_empty(), "{:?}", m.missing());
    let v = fit::values(&m, &value(s.doc()), &Control::default());
    let get = |n: &str| v.iter().find(|(k, _)| **k == *n).map(|p| p.1);
    let a = answer(&m.rows[3].kind, false, &get, &Control::default());
    assert_eq!(a.unwrap().unwrap().to_text(Lang::En), "≈ 19.95");
}

#[test]
fn lists_and_statistics() {
    let t = |r: &str| text(LINE, &[r]);
    assert_eq!(t("mean(y_1)"), "= 301/50\n≈ 6.02");
    assert_eq!(t("median(x_1)"), "= 3");
    assert_eq!(t("total(x_1)"), "= 15");
    assert_eq!(t("count(x_1)"), "= 5");
    assert!(
        t("stdev(x_1)").contains("sqrt(10)/2"),
        "{}",
        t("stdev(x_1)")
    );
    assert_eq!(t("max(y_1) - min(y_1)"), "= 8");
    assert_eq!(t("x_1^2"), "[1, 4, 9, 16, 25], 5 elements");
    assert_eq!(text(LINE, &["a = 2", "mean(a x_1)"]), "= 6");
    assert!(t("integral(x_1 x, x, 0, 1)").contains("cannot be used here"));
    assert!(text(LINE, &["x_1 = 3"]).contains("already defined"));
    assert!(text(LINE, &["x' = x_1"]).contains("cannot be used"));
    assert_eq!(
        text("", &["normal(0, 1, -1, 1)"]).lines().next(),
        Some("P(-1 ≤ X ≤ 1): ≈ 0.682689492137")
    );
    assert!(text("", &["binomial(10, 1/2, 4, 6)"]).contains("≈ 0.65625"));
    assert!(text("", &["student(1)"]).contains("does not exist"));
    assert!(text("", &["normal(0, -1)"]).contains("not valid"));
    assert!(text("", &["poisson(3, 1)"]).contains("both ends"));
    assert!(t("histogram(y_1, 0)").contains("from 1 to"));
    assert!(t("histogram(x_1, 2)").contains("Mean: ≈ 3"));
    assert!(t("histogram(3)").contains("data column"));
}

#[test]
fn interpolation_as_a_function() {
    assert_eq!(
        text("0,0\n1,1\n2,4", &["interpolate(x_1, y_1, 1.5)"])
            .lines()
            .next(),
        Some("≈ 2.5")
    );
    // La spline natural por (0,0), (1,1), (2,4) vale 2.3125 en 1.5.
    let csv = "0,0\n1,1\n2,4";
    assert!(text(csv, &["spline(x_1, y_1, 1.5)"]).starts_with("≈ 2.3125"));
    assert!(text(csv, &["spline(x_1, y_1, 3)"]).contains("no extrapolation"));
    let s = session(csv, &["g(x) = spline(x_1, y_1, x)", "g(3/2)", "g'(1)"]);
    let m = Model::build(s.doc());
    let at = |i: usize| {
        let a = answer(&m.rows[i].kind, false, &|_| None, &Control::default());
        a.unwrap().unwrap().to_text(Lang::En)
    };
    assert_eq!(at(2), "= 37/16\n≈ 2.3125");
    assert_eq!(at(3), "= 2");
}

#[test]
fn formula_columns_and_renames() {
    let mut s = session(LINE, &[]);
    let id = s.doc().expressions[0].id.clone();
    let t = s.doc().expressions[0].data.clone().unwrap();
    let t = t
        .with(|c| {
            c.push(mathaxis_core::data::Column {
                name: "y_2".into(),
                formula: "k ln(y_1)".into(),
                ..Default::default()
            })
        })
        .unwrap();
    s.execute(
        Command::SetTable {
            id: id.clone(),
            data: Arc::new(t),
        },
        "",
    )
    .unwrap();
    let m = Model::build(s.doc());
    assert!(matches!(m.rows[0].kind, Kind::Table(_)), "{:?}", m.rows[0]);
    assert_eq!(m.rows[0].missing.len(), 1);
    // La copia usa sus propias columnas.
    s.execute(Command::Duplicate { id }, "").unwrap();
    let c = s.doc().expressions[1].data.clone().unwrap();
    let names: Vec<&str> = c.columns().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["x_3", "y_3", "y_4"]);
    assert!(
        c.columns()[2].formula.contains("y_{3}"),
        "{:?}",
        c.columns()[2]
    );
    // Ida y vuelta por el archivo.
    let back =
        mathaxis_core::project::from_json(&mathaxis_core::project::to_json(s.doc())).unwrap();
    assert_eq!(back.expressions, s.doc().expressions);
}

#[test]
fn large_tables_are_quick() {
    let csv: String = (0..50_000)
        .map(|i| {
            let x = i as f64 / 1000.0;
            format!(
                "{x},{}\n",
                2.0 * (0.05 * x).exp() + ((i * 7919) % 101) as f64 / 1e3
            )
        })
        .collect();
    let from = std::time::Instant::now();
    let f = fitted(&csv, "y_1 ~ a e^(b x_1) + c");
    assert!(f.converged);
    close(f.values[1], 0.05, 1e-2);
    // Muy holgado: solo detecta que el coste se dispare.
    assert!(from.elapsed().as_secs() < 60);
}
