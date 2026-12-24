//! La ventana completa, manejada con ratón y teclado sin pantalla.

mod common;

use common::Window;
use egui::{vec2, Key, Modifiers};
use egui_kittest::kittest::Queryable;
use mathaxis_app::{
    actions::{BottomTab, Cmd},
    app::{InspectorTab, RibbonTab},
};
use mathaxis_core::{
    document::{SimView, ViewMode},
    examples, Lang,
};
use std::time::Duration;

/// En reposo no se dibuja: ni la ventana vacía ni un ejemplo ya calculado.
#[test]
fn nothing_is_redrawn_at_rest() {
    let mut w = Window::open([1280.0, 720.0]);
    for example in [None, Some("silla-de-montar"), Some("atractor-de-lorenz")] {
        if let Some(e) = example {
            w.exec(Cmd::Example(e));
        }
        w.app().notices.clear();
        std::thread::sleep(std::time::Duration::from_millis(300));
        w.settle();
        w.settle();
        let wait = w.0.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(
            wait > std::time::Duration::from_millis(500),
            "{example:?}: {wait:?} {:?}",
            w.0.ctx.repaint_causes()
        );
    }
}

#[test]
fn every_example_opens_in_both_themes_and_sizes() {
    let mut w = Window::open([1440.0, 900.0]);
    w.shot("vacia");
    for (k, e) in examples::ALL.iter().enumerate() {
        w.app().hub.session.lock().mark_saved();
        w.app().settings.dark = k % 2 == 0;
        w.app().apply_theme();
        w.0.set_size(if k % 3 == 2 {
            vec2(1280.0, 720.0)
        } else {
            vec2(1440.0, 900.0)
        });
        w.exec(Cmd::Example(e.id));
        let a = w.app();
        assert!(a.dialog.is_none(), "{}", e.id);
        let wrong: Vec<_> = a
            .engine
            .model
            .rows
            .iter()
            .filter_map(|r| r.error.clone())
            .collect();
        assert!(wrong.is_empty(), "{}: {wrong:?}", e.id);
        assert!(!a.is_dirty(), "{} queda modificado al abrirlo", e.id);
        w.shot(&format!("ejemplo-{}", e.id));
    }
}

#[test]
fn typing_creates_rows_and_parameters() {
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::New);
    w.write("z=a sin(x)cos(y)");
    w.shot("escribiendo");
    w.key(Modifiers::NONE, Key::Enter);
    w.write("x^2+y^2=4");
    let a = w.app();
    assert_eq!(a.doc.expressions.len(), 2);
    assert_eq!(
        a.doc.expressions[0].input.replace(' ', ""),
        "z=asin(x)cos(y)"
    );
    assert!(a.doc.param("a").is_some(), "falta el parámetro");
    assert_eq!(a.doc.view.mode, ViewMode::D3);
    w.shot("dos-filas");
    // Deshacer con el teclado dentro del editor y fuera de él.
    let id = w.app().doc.expressions[1].id.clone();
    w.app().remove(&id);
    w.settle();
    assert_eq!(w.app().doc.expressions.len(), 1);
    w.app().editing = None;
    w.exec(Cmd::Undo);
    assert_eq!(w.app().doc.expressions.len(), 2);
}

#[test]
fn panels_keep_their_size() {
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::Example("silla-de-montar"));
    let size = w.app().viewer.size;
    for tab in [
        InspectorTab::Analysis,
        InspectorTab::Style,
        InspectorTab::View,
    ] {
        w.app().tab = tab;
        for _ in 0..30 {
            w.0.step();
        }
        assert_eq!(w.app().viewer.size, size);
    }
}

/// La búsqueda recibe todo lo que se teclea detrás de `Ctrl+K`.
#[test]
fn the_palette_misses_no_letter() {
    let mut w = Window::open([1280.0, 720.0]);
    let mut v = vec![egui::Event::Key {
        key: Key::K,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND | Modifiers::CTRL,
    }];
    v.extend("lorenz".chars().map(|c| egui::Event::Text(c.to_string())));
    w.frames(v);
    assert_eq!(w.app().palette.query, "lorenz");
}

#[test]
fn changing_the_study_reframes() {
    let mut w = Window::open([1280.0, 720.0]);
    common::start(&mut w, &["x'=y", "y'=-sin(x)-k y"]);
    w.app().selected = Some(w.app().doc.expressions[0].id.clone());
    w.app().ribbon = RibbonTab::Dynamics;
    w.settle();
    for name in ["Series", "Fases", "Series", "Trayectoria"] {
        w.0.get_by_role_and_label(egui::accesskit::Role::Button, name)
            .click();
        w.0.step();
        w.0.step();
        w.settle();
        let p = w.app().doc.view.plane;
        assert_eq!(p.width > 30.0, name == "Series", "{name}: {p:?}");
    }
}

/// Todo llega en el mismo fotograma, como al teclear deprisa o con un equipo lento.
#[test]
fn a_fast_typist_fills_each_row() {
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::New);
    let l = ["x'=y", "y'=z-x", "z'=-z"];
    let burst = |rows: &[&str]| {
        let mut v = Vec::new();
        for row in rows {
            v.extend(row.chars().map(|c| egui::Event::Text(c.to_string())));
            v.extend([true, false].map(|pressed| egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }));
        }
        v
    };
    w.frames(burst(&l[..2]));
    assert_eq!(w.app().doc.view.mode, ViewMode::D2);
    w.frames(burst(&l[2..]));
    let a = w.app();
    let rows: Vec<String> = a
        .doc
        .expressions
        .iter()
        .map(|r| r.input.replace(' ', ""))
        .collect();
    assert_eq!(rows, ["x'=y", "y'=z-x", "z'=-z", ""]);
    assert_eq!(a.doc.view.mode, ViewMode::D3);
}

#[test]
fn panels_menus_and_dialogs() {
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::Example("plano-tangente"));
    w.app().selected = w.app().doc.expressions.get(1).map(|r| r.id.clone());
    for (tab, name) in [
        (RibbonTab::Graph, "grafica"),
        (RibbonTab::Geometry, "geometria"),
        (RibbonTab::Calculus, "calculo"),
        (RibbonTab::Algebra, "algebra"),
        (RibbonTab::Dynamics, "dinamica"),
        (RibbonTab::Data, "datos"),
        (RibbonTab::Export, "exportar"),
    ] {
        w.app().ribbon = tab;
        w.settle();
        w.shot(&format!("cinta-{name}"));
    }
    for (tab, name) in [
        (InspectorTab::Style, "estilo"),
        (InspectorTab::View, "visor"),
    ] {
        w.app().tab = tab;
        w.settle();
        w.shot(&format!("inspector-{name}"));
    }
    for (tab, name) in [
        (BottomTab::Table, "tabla"),
        (BottomTab::Results, "resultados"),
        (BottomTab::Log, "registro"),
    ] {
        w.exec(Cmd::BottomTab(tab));
        w.shot(&format!("inferior-{name}"));
    }
    w.exec(Cmd::Bottom);
    for (c, name) in [
        (Cmd::Settings, "ajustes"),
        (Cmd::Syntax, "sintaxis"),
        (Cmd::Shortcuts, "atajos"),
        (Cmd::Mcp, "mcp"),
        (Cmd::About, "acerca"),
        (Cmd::Image, "imagen"),
        (Cmd::Movie, "animacion"),
        (Cmd::Mesh(mathaxis_app::actions::MeshFormat::Obj), "malla"),
    ] {
        w.exec(c);
        assert!(w.app().dialog.is_some());
        std::thread::sleep(Duration::from_millis(400));
        w.shot(&format!("dialogo-{name}"));
        w.key(Modifiers::NONE, Key::Escape);
        assert!(w.app().dialog.is_none(), "{name} no se cierra con Escape");
    }
    w.key(Modifiers::COMMAND, Key::K);
    w.write("gradi");
    w.shot("paleta");
    w.key(Modifiers::NONE, Key::Escape);
    assert!(!w.app().palette.open);
    w.0.get_by_label("Archivo").click();
    w.settle();
    w.shot("menu");
    w.key(Modifiers::NONE, Key::Escape);
    w.app().settings.lang = Lang::En;
    w.settle();
    w.0.get_by_label("View").click();
    w.settle();
    w.shot("menu-en");
}

#[test]
fn dynamics_views() {
    let mut w = Window::open([1440.0, 900.0]);
    for p in mathaxis_core::presets::ALL {
        w.app().hub.session.lock().mark_saved();
        w.exec(Cmd::New);
        w.exec(Cmd::Preset(p.id));
        w.shot(&format!("sistema-{}", p.id));
        let solid = ["lorenz", "rossler", "membrane"].contains(&p.id);
        let mode = w.app().doc.view.mode;
        assert_eq!(mode == ViewMode::D3, solid, "{}: {mode:?}", p.id);
        w.app().viewer.fit = true;
        w.settle();
        let a = w.app();
        let (_, s) = a.system().expect(p.id);
        let e = if s.is_pde() {
            let r = a.engine.last_pde(&s.key()).expect(p.id);
            r.as_ref().as_ref().err()
        } else {
            let r = a.engine.solution(&s.key()).expect(p.id);
            r.as_ref().as_ref().err()
        };
        assert!(e.is_none(), "{}: {e:?}", p.id);
        w.shot(&format!("encuadre-{}", p.id));
    }
    w.app().hub.session.lock().mark_saved();
    w.exec(Cmd::New);
    w.exec(Cmd::Preset("lorenz"));
    for (v, name) in [
        (SimView::Series, "series"),
        (SimView::Sweep, "barrido"),
        (SimView::Bifurcation, "bifurcacion"),
    ] {
        w.exec(Cmd::SimView(v));
        w.shot(&format!("lorenz-{name}"));
    }
}
