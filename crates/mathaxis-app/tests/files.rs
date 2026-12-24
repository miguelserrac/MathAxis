//! Herramientas de la cinta, proyectos y exportaciones, con la ventana real.

mod common;

use common::Window;
use egui_kittest::kittest::Queryable;
use mathaxis_app::{
    actions::{Cmd, DataFormat, MeshFormat},
    dialogs::Dialog,
    export::Solid,
    movie::What,
    tools::Tool,
};
use mathaxis_core::{
    document::{RowType, ViewMode},
    project,
};

/// Comprueba que ninguna fila da error y que todas las de cálculo responden.
fn healthy(w: &mut Window, what: &str) {
    let a = w.app();
    let rows = a.engine.model.rows.clone();
    for (r, row) in rows.iter().zip(a.doc.clone().expressions.iter()) {
        assert!(r.error.is_none(), "{what}: {}: {:?}", row.input, r.error);
        assert!(r.missing.is_empty(), "{what}: {}", row.input);
        let i = a.doc.index(&row.id).unwrap();
        if let Some(x) = a.engine.answer(i, &row.id) {
            match &*x {
                Some(Ok(_)) => {}
                x => panic!("{what}: {}: {x:?}", row.input),
            }
        }
    }
}

#[test]
fn every_tool_works_on_its_kind_of_row() {
    use Tool::*;
    let mut w = Window::open([1280.0, 720.0]);
    let cases: &[(&[&str], &[Tool])] = &[
        (
            &["f(x) = x^3 - 2x", "g(x) = x"],
            &[
                Partials, Tangent, Taylor, Integral, Roots, Extrema, Intersect, Revolve, Limit,
                Fourier, Riemann, Equations, PolyRoots, Newton, Primitive, Expand, Factor, Apart,
                Length, Curvature, Frenet, Sum, Product,
            ],
        ),
        (
            &["z = x^2 - y^2"],
            &[
                Partials,
                Gradient,
                TangentPlane,
                Double,
                Contour,
                Hessian,
                Laplacian,
                Critical,
                Lagrange,
                Descent,
                SurfaceArea,
            ],
        ),
        (
            &["f(x, y, z) = x y + z^2"],
            &[Gradient, Triple, Critical, SurfaceIntegral],
        ),
        (
            &["F(x, y) = (-y, x)"],
            &[Jacobian, Divergence, Curl, LineIntegral],
        ),
        (&["G(x, y, z) = (x y, y z, z x)"], &[Divergence, Curl, Flux]),
        (&["x^2 + y^2 = 1"], &[ImplicitDiff]),
        (
            &["(cos(t), sin(t), t/3), t = 0..6"],
            &[Length, Curvature, Torsion, Frenet],
        ),
        (&["(u, v, u v), u = 0..1, v = 0..1"], &[SurfaceArea]),
        (
            &["A = [[2, 1], [1, 3]]"],
            &[
                Det,
                Inv,
                Transpose,
                Rank,
                Trace,
                Solve,
                Eig,
                Lu,
                Qr,
                Svd,
                Transform,
                Rref,
                Null,
                Col,
                GramSchmidt,
                ChangeBasis,
                Diagonalize,
                Expm,
                Pca,
            ],
        ),
    ];
    let mut seen = 0;
    for (rows, tools) in cases {
        for t in *tools {
            common::start(&mut w, rows);
            let before = w.app().doc.expressions.len();
            assert_eq!(w.app().why(&Cmd::Tool(*t)), None, "{t:?} en {}", rows[0]);
            w.exec(Cmd::Tool(*t));
            assert!(
                w.app().doc.expressions.len() > before,
                "{t:?} no añade nada"
            );
            healthy(&mut w, &format!("{t:?}"));
            // Un solo paso de deshacer.
            w.app().editing = None;
            w.exec(Cmd::Undo);
            assert_eq!(w.app().doc.expressions.len(), before, "{t:?}");
            seen += 1;
        }
    }
    assert!(seen >= 65);
    // Sin una fila adecuada la herramienta explica por qué no se puede usar.
    common::start(&mut w, &["y = x^2"]);
    for t in [
        Det,
        Eig,
        TangentPlane,
        Jacobian,
        Torsion,
        ImplicitDiff,
        Critical,
        Rref,
    ] {
        assert!(w.app().why(&Cmd::Tool(t)).is_some(), "{t:?}");
    }
}

#[test]
fn projects_are_saved_opened_and_protected() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Mi superficie.mathaxis");
    let mut w = Window::open([1280.0, 720.0]);
    common::start(&mut w, &["z = a x y", "nota"]);
    assert!(w.app().is_dirty());
    w.choose(&file, |w| w.exec(Cmd::Save));
    assert!(!w.app().is_dirty());
    assert_eq!(w.app().path().as_deref(), Some(file.as_path()));
    assert_eq!(w.app().name(), "Mi superficie");
    let doc = project::load(&file).unwrap();
    assert_eq!(doc.expressions, w.app().doc.expressions);

    // Con cambios sin guardar se pregunta antes de perderlos.
    w.app()
        .insert(vec!["y = x".into()], mathaxis_core::S::Paste);
    w.settle();
    w.exec(Cmd::CloseTab);
    assert!(matches!(w.app().dialog, Some(Dialog::Unsaved(..))));
    w.0.get_by_label("Cancelar").click();
    w.settle();
    assert!(w.app().dialog.is_none());
    assert_eq!(w.app().doc.expressions.len(), 3);
    w.exec(Cmd::CloseTab);
    w.0.get_by_label("Descartar").click();
    w.settle();
    assert!(!w.app().is_dirty());
    assert_eq!(w.app().path(), None);

    w.choose(&file, |w| w.exec(Cmd::Open));
    assert_eq!(w.app().doc.expressions, doc.expressions);
    assert_eq!(w.app().settings.recent.first(), Some(&file));

    // Un archivo dañado no toca el proyecto abierto.
    let bad = dir.path().join("roto.mathaxis");
    std::fs::write(&bad, "{\"format\": 1").unwrap();
    w.exec(Cmd::OpenPath(bad));
    for _ in 0..40 {
        w.0.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(w.app().notices.last().unwrap().error);
    assert_eq!(w.app().path().as_deref(), Some(file.as_path()));
    assert_eq!(w.app().doc.expressions, doc.expressions);
}

#[test]
fn everything_is_exported() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::Example("silla-de-montar"));
    let at = w.app().exportable().unwrap();
    w.app().selected = Some(w.app().doc.expressions[at].id.clone());
    w.settle();
    for (format, solid, name) in [
        (MeshFormat::StlBinary, Solid::Base, "base.stl"),
        (MeshFormat::StlAscii, Solid::Thick, "lamina.stl"),
        (MeshFormat::Obj, Solid::Open, "abierta.obj"),
    ] {
        w.exec(Cmd::Mesh(format));
        if let Some(Dialog::Mesh(d)) = &mut w.app().dialog {
            d.options.solid = solid;
            d.options.cells = 32;
            // Lo que hubiera era con las opciones de partida.
            d.done = None;
        }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            w.settle();
            if let Some(Dialog::Mesh(d)) = &w.app().dialog {
                if let Some(r) = &d.done {
                    let p = r.as_ref().expect("malla");
                    assert!(p.open);
                    assert_eq!(p.summary.watertight, solid != Solid::Open, "{name}");
                    break;
                }
            }
            assert!(std::time::Instant::now() < end);
        }
        let file = dir.path().join(name);
        // El diálogo cambia de alto al llegar la malla.
        w.settle();
        w.choose(&file, |w| {
            w.0.get_by_label("Elegir destino").click();
            w.0.step();
            w.0.step();
        });
        assert!(std::fs::metadata(&file).unwrap().len() > 10_000, "{name}");
    }
    let stl = std::fs::read(dir.path().join("base.stl")).unwrap();
    let n = u32::from_le_bytes(stl[80..84].try_into().unwrap()) as usize;
    assert_eq!(stl.len(), 84 + 50 * n);

    let png = dir.path().join("vista.png");
    w.exec(Cmd::Image);
    w.choose(&png, |w| {
        w.0.get_by_label("Elegir destino").click();
        w.0.step();
        w.0.step();
    });
    let bytes = std::fs::read(&png).unwrap();
    let info = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    assert!(info.info().width > 1000);

    // Vectores, animación e informe se escriben en segundo plano.
    w.exec(Cmd::Mode(ViewMode::Split));
    let done = |w: &mut Window| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(40);
        while w.app().exporting() {
            w.0.step();
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(std::time::Instant::now() < end);
        }
        w.settle();
    };
    let svg = dir.path().join("v.svg");
    w.exec(Cmd::Svg);
    w.shot("exportar-svg");
    w.choose(&svg, |w| {
        w.0.get_by_label("Elegir destino").click();
        w.0.step();
        w.0.step();
    });
    done(&mut w);
    assert!(std::fs::read_to_string(&svg).unwrap().ends_with("</svg>"));
    let gif = dir.path().join("v.gif");
    w.exec(Cmd::Movie);
    if let Some(Dialog::Movie(d)) = &mut w.app().dialog {
        d.what = What::Camera;
        d.seconds = 0.5;
        d.fps = 10;
        d.width = 480;
    }
    w.settle();
    w.shot("exportar-animacion");
    w.choose(&gif, |w| {
        w.0.get_by_label("Elegir destino").click();
        w.0.step();
        w.0.step();
    });
    done(&mut w);
    assert!(std::fs::read(&gif).unwrap().starts_with(b"GIF89a"));
    // Una larga se puede parar, y no deja nada.
    let long = dir.path().join("larga.gif");
    w.exec(Cmd::Movie);
    if let Some(Dialog::Movie(d)) = &mut w.app().dialog {
        d.what = What::Camera;
        d.seconds = 60.0;
        d.width = 1920;
    }
    w.settle();
    w.app().chosen = Some(long.clone());
    w.0.get_by_label("Elegir destino").click();
    while !w.app().exporting() {
        w.0.step();
    }
    w.settle();
    w.shot("exportando");
    assert!(w.app().exporting());
    w.0.get_by_label("Cancelar").click();
    done(&mut w);
    assert!(!long.exists());
    let html = dir.path().join("v.html");
    w.choose(&html, |w| w.exec(Cmd::Report));
    done(&mut w);
    let text = std::fs::read_to_string(&html).unwrap();
    assert!(text.starts_with("<!DOCTYPE html>") && text.contains("<figure>"));

    for (f, name) in [(DataFormat::Csv, "t.csv"), (DataFormat::Json, "t.json")] {
        let file = dir.path().join(name);
        w.choose(&file, |w| w.exec(Cmd::Data(f)));
        let text = std::fs::read_to_string(&file).unwrap();
        if f == DataFormat::Json {
            serde_json::from_str::<serde_json::Value>(&text).unwrap();
        } else {
            assert!(text.lines().count() > 100);
        }
    }
}

#[test]
fn notes_folders_and_clipboard() {
    let mut w = Window::open([1280.0, 720.0]);
    common::start(&mut w, &["y = x^2"]);
    w.exec(Cmd::Copy);
    w.exec(Cmd::Duplicate);
    assert_eq!(w.app().doc.expressions.len(), 2);
    w.exec(Cmd::Note);
    w.exec(Cmd::Folder);
    let kinds: Vec<RowType> = w.app().doc.expressions.iter().map(|r| r.kind).collect();
    assert!(kinds.contains(&RowType::Note) && kinds.contains(&RowType::Folder));
    w.app().editing = None;
    for _ in 0..4 {
        w.exec(Cmd::Undo);
    }
    for _ in 0..4 {
        w.exec(Cmd::Redo);
    }
    let again: Vec<RowType> = w.app().doc.expressions.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, again);
}
