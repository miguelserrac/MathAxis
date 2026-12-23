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
fn panels_menus_and_dialogs() {
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::Example("plano-tangente"));
    w.app().selected = w.app().doc.expressions.get(1).map(|r| r.id.clone());
    for (tab, name) in [
        (RibbonTab::Graph, "grafica"),
        (RibbonTab::Calculus, "calculo"),
        (RibbonTab::Algebra, "algebra"),
        (RibbonTab::Dynamics, "dinamica"),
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
        w.app().viewer.fit = true;
        w.settle();
        let a = w.app();
        let (_, s) = a.system().expect(p.id);
        let r = a.engine.solution(&s.key()).expect(p.id);
        assert!(r.is_ok(), "{}: {:?}", p.id, r.as_ref().as_ref().err());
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
