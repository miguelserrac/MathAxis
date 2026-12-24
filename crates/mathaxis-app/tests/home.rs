//! Pantalla de inicio, pestañas, vistas guardadas, presentación, preferencias,
//! archivos que se sueltan y gestos.

mod common;

use common::Window;
use egui::{pos2, Key, Modifiers, Pos2};
use egui_kittest::kittest::Queryable;
use mathaxis_app::{actions::Cmd, app::RibbonTab, dialogs::Dialog, settings::Detail};
use mathaxis_core::{document::ViewMode, project};
use std::path::PathBuf;

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn names(w: &mut Window) -> Vec<(String, bool, bool)> {
    let list = w.app().hub.projects();
    list.into_iter()
        .map(|p| (p.name.unwrap_or_default(), p.active, p.dirty))
        .collect()
}

#[test]
fn the_home_screen_opens_examples_and_recent_projects() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Mis curvas.mathaxis");
    let mut w = Window::open([1280.0, 720.0]);
    common::start(&mut w, &["y = x^2"]);
    w.choose(&file, |w| w.exec(Cmd::Save));
    w.exec(Cmd::Home);
    assert!(w.app().home.open);
    w.shot("inicio-oscuro");
    w.exec(Cmd::Theme);
    w.shot("inicio-claro");
    w.exec(Cmd::Theme);
    // Escape vuelve al proyecto, que no ha cambiado.
    w.key(Modifiers::NONE, Key::Escape);
    assert!(!w.app().home.open);
    w.exec(Cmd::Home);
    w.0.get_by_label("Silla de montar con curvas de nivel")
        .click();
    w.settle();
    assert!(!w.app().home.open);
    assert_eq!(names(&mut w).len(), 2);
    assert_eq!(
        names(&mut w)[1],
        ("Silla de montar con curvas de nivel".into(), true, false)
    );
    // Otro ejemplo ocupa el lugar del que no se ha tocado.
    w.exec(Cmd::Example("helice"));
    assert_eq!(names(&mut w).len(), 2);
    // El reciente ya está abierto: se pasa a su pestaña.
    w.exec(Cmd::Home);
    w.0.get_all_by_label("Mis curvas").last().unwrap().click();
    w.settle();
    assert_eq!(w.app().path().as_deref(), Some(file.as_path()));
    assert_eq!(names(&mut w).len(), 2);
    // Una acción sobre el proyecto sale del inicio.
    w.exec(Cmd::Home);
    w.exec(Cmd::NewRow);
    assert!(!w.app().home.open);
}

#[test]
fn every_project_keeps_its_own_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open([1280.0, 720.0]);
    common::start(&mut w, &["y = x", "y = 2x"]);
    let second = w.app().doc.expressions[1].id.clone();
    w.exec(Cmd::Go(second.clone()));
    let chosen = Some(second);
    assert_eq!(w.app().selected, chosen);
    w.key(Modifiers::COMMAND, Key::N);
    assert_eq!(names(&mut w).len(), 2);
    w.write("z = x y");
    w.settle();
    w.exec(Cmd::Example("toro-parametrico"));
    assert_eq!(names(&mut w).len(), 3);
    w.shot("pestanas");
    // Ctrl+Tab da la vuelta y cada proyecto recupera su selección.
    w.key(Modifiers::COMMAND, Key::Tab);
    assert_eq!(w.app().doc.expressions.len(), 2);
    assert_eq!(w.app().selected, chosen);
    w.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab);
    assert_eq!(w.app().doc.title, "Toro paramétrico");
    // El que no tiene cambios se cierra sin preguntar.
    w.key(Modifiers::COMMAND, Key::W);
    assert!(w.app().dialog.is_none());
    assert_eq!(names(&mut w).len(), 2);
    assert_eq!(w.app().doc.expressions[0].input, "z = x y");
    // Deshacer solo afecta al que está a la vista.
    w.exec(Cmd::Undo);
    w.exec(Cmd::NextTab);
    assert_eq!(w.app().doc.expressions.len(), 2);

    // Al salir se pregunta por cada uno con cambios.
    w.exec(Cmd::NextTab);
    w.exec(Cmd::Redo);
    w.app().leave();
    w.settle();
    assert_eq!(w.app().doc.expressions.len(), 2);
    assert!(matches!(w.app().dialog, Some(Dialog::Unsaved(..))));
    let file = dir.path().join("uno.mathaxis");
    w.app().chosen = Some(file.clone());
    w.0.get_by_label("Guardar").click();
    for _ in 0..200 {
        w.0.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
        if w.app().doc.expressions.len() == 1 {
            break;
        }
    }
    w.settle();
    assert_eq!(project::load(&file).unwrap().expressions.len(), 2);
    // El segundo se descarta; hasta el final no se pierde nada.
    assert_eq!(w.app().doc.expressions[0].input, "z = x y");
    assert!(matches!(w.app().dialog, Some(Dialog::Unsaved(..))));
    assert_eq!(names(&mut w).len(), 2);
    w.0.get_by_label("Descartar").click();
    w.0.step();
    assert!(w.app().dialog.is_none());
}

#[test]
fn views_are_saved_and_presented_without_touching_the_project() {
    let mut w = Window::open([1280.0, 720.0]);
    common::start(&mut w, &["y = sin(x)", "z = x^2 - y^2"]);
    w.app().view(|v| v.mode = ViewMode::D2);
    w.settle();
    w.exec(Cmd::SaveView);
    let second = w.app().doc.expressions[0].id.clone();
    w.app().run(
        mathaxis_core::Command::SetVisible {
            ids: vec![second.clone()],
            visible: false,
        },
        mathaxis_core::S::ChangeView,
    );
    w.app().view(|v| {
        v.mode = ViewMode::D3;
        v.camera.yaw = 10.0;
    });
    w.settle();
    w.exec(Cmd::SaveView);
    assert_eq!(w.app().doc.views.len(), 2);
    w.app().ribbon = RibbonTab::Graph;
    w.settle();
    w.shot("vistas-guardadas");
    // Ir a una vista repone la cámara y las filas ocultas, en un solo paso.
    w.exec(Cmd::View(0));
    assert_eq!(w.app().doc.view.mode, ViewMode::D2);
    assert!(w.app().doc.expressions[0].visible);
    w.exec(Cmd::Undo);
    assert_eq!(w.app().doc.view.mode, ViewMode::D3);
    assert!(!w.app().doc.expressions[0].visible);

    let before = w.app().hub.session.lock().doc().clone();
    w.key(Modifiers::NONE, Key::F5);
    assert_eq!(w.app().show.as_ref().unwrap().at, 0);
    assert_eq!(w.app().doc.view.mode, ViewMode::D2);
    w.shot("presentacion-1");
    w.key(Modifiers::NONE, Key::ArrowRight);
    std::thread::sleep(std::time::Duration::from_millis(1200));
    w.settle();
    assert_eq!(w.app().show.as_ref().unwrap().at, 1);
    assert_eq!(w.app().doc.view.mode, ViewMode::D3);
    assert!(!w.app().doc.expressions[0].visible);
    assert!((w.app().doc.view.camera.yaw - 10.0).abs() < 1e-9);
    w.shot("presentacion-2");
    // Girar durante la presentación no cambia el proyecto.
    w.app().navigate(|v| v.camera.yaw = 80.0);
    w.settle();
    assert_eq!(w.app().doc.view.camera.yaw, 80.0);
    w.key(Modifiers::NONE, Key::ArrowRight);
    assert_eq!(w.app().show.as_ref().unwrap().at, 1);
    w.key(Modifiers::NONE, Key::PageUp);
    assert_eq!(w.app().show.as_ref().unwrap().at, 0);
    w.key(Modifiers::NONE, Key::Escape);
    assert!(w.app().show.is_none());
    assert!(std::sync::Arc::ptr_eq(
        &before,
        w.app().hub.session.lock().doc()
    ));
}

#[test]
fn preferences_change_what_is_shown() {
    let mut w = Window::open([1280.0, 800.0]);
    common::start(
        &mut w,
        &["1/8 + 1/4", "integral(exp(-x^2), x, 0, 1)", "1/3"],
    );
    let text = |w: &mut Window, k: usize| {
        let id = w.app().doc.expressions[k].id.clone();
        w.app().shown[&id].text.clone()
    };
    assert!(text(&mut w, 0).contains("3/8"));
    w.app().settings.decimals = true;
    w.app().settings.digits = 4;
    w.app().apply_look();
    w.settle();
    assert!(text(&mut w, 0).contains("0.375"), "{}", text(&mut w, 0));
    // Un tercio no tiene escritura decimal exacta.
    assert!(text(&mut w, 2).contains("1/3"), "{}", text(&mut w, 2));
    w.app().settings.contrast = true;
    w.app().settings.accessible = true;
    w.app().settings.detail = Detail::High;
    w.app().apply_look();
    w.settle();
    w.exec(Cmd::Settings);
    w.shot("preferencias-contraste");
    w.app().dialog = None;
    w.app().settings.dark = false;
    w.app().apply_look();
    common::start(&mut w, &["z = sin(x) cos(y)", "x^2 + y^2 + z^2 = 4"]);
    w.shot("contraste-claro");
}

#[test]
fn dropped_files_are_opened_or_imported() {
    let dir = tempfile::tempdir().unwrap();
    let write = |n: &str, t: &str| -> PathBuf {
        let p = dir.path().join(n);
        std::fs::write(&p, t).unwrap();
        p
    };
    let table = write("datos.CSV", "x;y\n1;2\n2;4,5\n");
    let other = write("foto.bmp", "BM");
    let a = dir.path().join("a.mathaxis");
    let b = dir.path().join("b.mathaxis");
    let one = |t: &str| {
        let mut s = mathaxis_core::Session::default();
        s.execute(mathaxis_core::Command::add(t), "").unwrap();
        (**s.doc()).clone()
    };
    project::save(&a, &one("y = x")).unwrap();
    project::save(&b, &one("y = 2x")).unwrap();
    let mut w = Window::open([1280.0, 720.0]);
    let drop = |w: &mut Window, list: &[&PathBuf]| {
        let files = list
            .iter()
            .map(|p| std::sync::Arc::new(Dropped((*p).clone())) as egui::DroppedFileHandle);
        w.0.input_mut().dropped_files = files.collect();
        w.0.step();
        w.0.input_mut().dropped_files.clear();
        for _ in 0..60 {
            w.0.step();
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        w.settle();
    };
    drop(&mut w, &[&a, &b]);
    assert_eq!(names(&mut w).len(), 2);
    drop(&mut w, &[&table]);
    assert!(w.app().doc.expressions.iter().any(|r| r.data.is_some()));
    drop(&mut w, &[&other]);
    let n = w.app().notices.last().unwrap();
    assert!(n.error && n.text.contains("foto.bmp"), "{}", n.text);
}

#[test]
fn two_fingers_zoom_pan_and_turn() {
    let mut w = Window::open([1280.0, 720.0]);
    common::start(&mut w, &["z = x y"]);
    w.app().view(|v| v.mode = ViewMode::D3);
    w.settle();
    let touch = |w: &mut Window, phase, a: Pos2, b: Pos2| {
        // El sistema mueve además el puntero con el primer dedo.
        w.0.event(egui::Event::PointerMoved(a));
        if phase != egui::TouchPhase::Move {
            w.0.event(egui::Event::PointerButton {
                pos: a,
                button: egui::PointerButton::Primary,
                pressed: phase == egui::TouchPhase::Start,
                modifiers: Modifiers::NONE,
            });
        }
        for (id, pos) in [(1, a), (2, b)] {
            w.0.event(egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(id),
                phase,
                pos,
                force: None,
            });
        }
        w.0.step();
    };
    let c = w.app().viewer.center;
    let pinch = |w: &mut Window| {
        let at = |dx: f32, dy: f32| pos2(c.x + dx, c.y + dy);
        touch(w, egui::TouchPhase::Start, at(-50.0, 0.0), at(50.0, 0.0));
        for k in 1..=5 {
            let d = 50.0 + 10.0 * k as f32;
            touch(w, egui::TouchPhase::Move, at(-d, 0.0), at(d, 0.0));
        }
        touch(w, egui::TouchPhase::End, at(-100.0, 0.0), at(100.0, 0.0));
        w.settle();
    };
    let far = w.app().doc.view.camera;
    pinch(&mut w);
    let near = w.app().doc.view.camera;
    assert!((far.distance / near.distance - 2.0).abs() < 0.2, "{near:?}");
    let turn = (near.yaw - far.yaw + 180.0).rem_euclid(360.0) - 180.0;
    assert!(turn.abs() < 1.0, "{near:?}");
    w.app().view(|v| v.mode = ViewMode::D2);
    w.settle();
    let old = w.app().doc.view.plane;
    pinch(&mut w);
    let new = w.app().doc.view.plane;
    assert!((old.width / new.width - 2.0).abs() < 0.2, "{new:?}");
    assert!((old.center[0] - new.center[0]).abs() < 0.05 * old.width);
}

#[test]
fn everything_on_the_home_screen_is_reached_with_the_keyboard() {
    let mut w = Window::open([1280.0, 720.0]);
    w.exec(Cmd::Home);
    let mut first = None;
    for k in 0..60 {
        w.0.key_press(Key::Tab);
        w.0.step();
        let has = |w: &Window, l: &str| w.0.get_all_by_label(l).any(|n| n.is_focused());
        if has(&w, "Atractor de Lorenz") {
            first = Some(k);
            break;
        }
    }
    assert!(first.is_some());
    w.0.key_press(Key::Enter);
    w.settle();
    assert!(!w.app().home.open);
    assert!(w.app().doc.expressions.len() > 2);
}
