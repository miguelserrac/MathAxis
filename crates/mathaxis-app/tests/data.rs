//! Tablas de datos en la ventana: se escriben, se pegan y se ajustan.

mod common;
use common::Window;
use egui::{Event, Key, Modifiers};
use mathaxis_app::{actions::Cmd, app::RibbonTab, tools::Tool};
use mathaxis_core::data::FitShape;

const LINE: &str = "x\ty\n1\t2.1\n2\t3.9\n3\t6.2\n4\t7.8\n5\t10.1";

fn paste(w: &mut Window, t: &str) {
    w.frames(vec![Event::Paste(t.into())]);
    w.settle();
}

fn healthy(w: &mut Window) {
    for r in &w.app().engine.model.rows {
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(r.missing.is_empty(), "{:?}", r.missing);
    }
    assert!(w.app().notices.iter().all(|n| !n.error));
}

/// Valores de una columna de la primera tabla.
fn column(w: &mut Window, k: usize) -> Vec<f64> {
    let doc = w.app().doc.clone();
    let t = doc.expressions.iter().find_map(|r| r.data.clone()).unwrap();
    t.columns()[k].values.to_vec()
}

#[test]
fn a_block_is_a_table_also_with_the_cursor_in_a_formula() {
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::New);
    assert!(w.app().is_typing());
    paste(&mut w, LINE);
    assert_eq!(column(&mut w, 1), [2.1, 3.9, 6.2, 7.8, 10.1]);
    // La fila vacía se aprovecha.
    assert_eq!(w.app().doc.expressions.len(), 1);
    // En una fórmula a medias, las celdas van a una tabla nueva y un texto sin
    // tabuladores se inserta donde está el cursor.
    w.exec(Cmd::NewRow);
    w.write("y = ");
    paste(&mut w, "1\t2\n3\t4");
    let doc = w.app().doc.clone();
    assert_eq!(
        doc.expressions.iter().filter(|r| r.data.is_some()).count(),
        2
    );
    assert!(doc.expressions.iter().all(|r| r.input != "y = 12"));
}

#[test]
fn a_pasted_block_becomes_a_table_and_fits() {
    let mut w = Window::open([1280.0, 720.0]);
    w.settle();
    paste(&mut w, LINE);
    assert_eq!(column(&mut w, 1), [2.1, 3.9, 6.2, 7.8, 10.1]);
    // Los datos pegados quedan a la vista.
    let v = w.app().doc.view.plane;
    assert!(v.center[1] > 3.0, "{v:?}");
    w.shot("d-pasted");
    w.app().ribbon = RibbonTab::Data;
    w.exec(Cmd::Tool(Tool::Fit(FitShape::Line)));
    w.settle();
    healthy(&mut w);
    let m = w.app().engine.values.get("m").copied();
    assert!(m.is_none_or(|m| (m - 1.99).abs() < 1e-9));
    w.exec(Cmd::Residuals);
    w.settle();
    assert!(w.app().doc.expressions[1].style.residuals);
    w.shot("d-fit");
    w.exec(Cmd::Theme);
    w.settle();
    w.shot("d-fit-theme");
}

#[test]
fn cells_are_written_with_the_keyboard() {
    let mut w = Window::open([1440.0, 900.0]);
    w.exec(Cmd::Table);
    w.settle();
    for t in ["1", "4", "2", "pi/2", "3", "9"] {
        w.write(t);
        w.key(Modifiers::NONE, Key::Tab);
        w.frames(Vec::new());
    }
    w.settle();
    assert_eq!(column(&mut w, 0), [1.0, 2.0, 3.0]);
    assert_eq!(column(&mut w, 1), [4.0, std::f64::consts::FRAC_PI_2, 9.0]);
    w.key(Modifiers::NONE, Key::ArrowUp);
    w.write("8");
    w.key(Modifiers::NONE, Key::Enter);
    w.settle();
    assert_eq!(column(&mut w, 0), [1.0, 2.0, 8.0]);
    // Un bloque sobre la tabla la amplía.
    paste(&mut w, "7\t1\n8\t2\n9\t3");
    healthy(&mut w);
    w.exec(Cmd::Undo);
    w.settle();
    assert_eq!(column(&mut w, 0), [1.0, 2.0, 8.0]);
    w.key(Modifiers::NONE, Key::Escape);
    w.shot("d-table");
}

#[test]
fn data_views() {
    let scenes: [(&str, &[&str]); 9] = [
        ("d-exp", &["y_1 ~ a e^(b x_1)", "a b"]),
        ("d-hist", &["histogram(y_1)"]),
        ("d-spline", &["spline(x_1, y_1)"]),
        ("d-linear", &["interpolate(x_1, y_1, 2.5)"]),
        ("d-normal", &["normal(0, 1, -1, 1)"]),
        ("d-binomial", &["binomial(10, 1/2, 4, 6)"]),
        ("d-chi", &["chisq(4, 0, 6)"]),
        ("d-list", &["(x_1, y_1^2)", "mean(y_1)"]),
        ("d-family", &["y = x_1 x^2/9"]),
    ];
    for (name, rows) in scenes {
        let mut w = Window::open([1280.0, 720.0]);
        if !["d-normal", "d-binomial", "d-chi"].contains(&name) {
            paste(
                &mut w,
                "x_1,y_1\n0,2.1\n1,3.2\n2,4.4\n3,7.1\n4,10.2\n5,15.9\n6,22.8",
            );
        }
        w.app().ribbon = RibbonTab::Data;
        w.app().insert(
            rows.iter().map(|r| (*r).to_owned()).collect(),
            mathaxis_core::S::AddRow,
        );
        w.settle();
        w.exec(Cmd::Fit);
        w.settle();
        healthy(&mut w);
        w.shot(name);
    }
}

#[test]
fn space_and_long_tables() {
    let mut w = Window::open([1440.0, 900.0]);
    let mut t = String::from("x_1,y_1,z_1\n");
    for k in 0..3000 {
        let a = f64::from(k) / 100.0;
        t += &format!(
            "{},{},{}\n",
            a.cos() * a / 10.0,
            a.sin() * a / 10.0,
            a / 10.0
        );
    }
    paste(&mut w, &t);
    healthy(&mut w);
    w.shot("d-cloud");
    for c in [Cmd::Tool(Tool::Fit(FitShape::Plane)), Cmd::Join] {
        w.exec(c);
        w.settle();
    }
    w.shot("d-plane");
}

#[test]
fn files_come_and_go() {
    use mathaxis_app::actions::DataFormat;
    let dir = std::env::temp_dir().join(format!("mathaxis-tablas-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut w = Window::open([1280.0, 720.0]);
    w.settle();
    // CSV con punto y coma y coma decimal, como los guarda Excel en español.
    let csv = dir.join("datos.csv");
    std::fs::write(
        &csv,
        "Tiempo (s);Altura\r\n0;1,5\r\n1;2,5\r\n2;;\r\n3;4,5\r\n",
    )
    .unwrap();
    w.app().import_file(csv);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while w.app().doc.expressions.iter().all(|r| r.data.is_none()) {
        assert!(std::time::Instant::now() < end);
        w.settle();
    }
    healthy(&mut w);
    assert_eq!(column(&mut w, 0), [0.0, 1.0, 2.0, 3.0]);
    assert!(column(&mut w, 1)[2].is_nan());
    // Lo exportado se vuelve a importar igual.
    let json = dir.join("datos.json");
    w.choose(&json, |w| w.exec(Cmd::Data(DataFormat::Json)));
    let text = std::fs::read_to_string(&json).unwrap();
    let again = mathaxis_core::data::read(&text).unwrap();
    assert_eq!(again.columns[0], [0.0, 1.0, 2.0, 3.0]);
    assert_eq!(again.columns[1][3], 4.5);
    // El proyecto guarda la tabla.
    let doc = w.app().doc.clone();
    let text = mathaxis_core::project::to_json(&doc);
    let same = mathaxis_core::project::from_json(&text).unwrap();
    let data = |d: &mathaxis_core::Document| {
        let t = d.expressions.iter().find_map(|r| r.data.clone()).unwrap();
        format!("{:?}", t.columns())
    };
    assert_eq!(data(&same), data(&doc));
    std::fs::remove_dir_all(&dir).unwrap();
}
