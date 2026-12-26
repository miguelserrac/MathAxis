//! Imágenes del plano en la ventana: paso de la GPU a la CPU y calidad ligera.

mod common;

use common::{start, Window};
use egui::pos2;
use egui_kittest::kittest::Queryable;
use mathaxis_app::{capture::Shot, plane::Map, settings::Detail};
use mathaxis_core::document::ViewMode;
use mathaxis_render::{
    field::{Raster, Source},
    Field, Fields,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Mira a otra parte del plano sin esperar a que se calcule.
fn look(w: &mut Window, center: [f64; 2], width: f64) {
    w.app().hub.session.lock().transient(|d| {
        d.view.mode = ViewMode::D2;
        d.view.plane.center = center;
        d.view.plane.width = width;
    });
}

/// La imagen de la primera fila tiene algo que enseñar.
fn shows(w: &mut Window) -> bool {
    let id = w.app().doc.expressions[0].id.clone();
    let g = w.app().gpu.renderer.clone();
    let g = g.read();
    g.callback_resources
        .get::<Fields>()
        .is_some_and(|f| f.shows(&id))
}

/// Espera a que la imagen de la primera fila esté en pantalla.
fn finish(w: &mut Window) {
    w.settle();
    let end = Instant::now() + Duration::from_secs(60);
    while !shows(w) || w.painting() {
        assert!(Instant::now() < end, "la imagen no se termina");
        std::thread::sleep(Duration::from_millis(5));
        w.0.step();
        w.0.render().unwrap();
    }
}

/// Lo que la ventana pide dibujar ahora en el plano.
fn field(w: &mut Window) -> Option<Field> {
    let doc = w.app().doc.clone();
    let rect = egui::Rect::from_min_size(pos2(0.0, 0.0), w.app().viewer.size.into());
    let m = Map::new(rect, &doc.view.plane);
    let mut all = w.app().engine.fields(&doc, &m, 1.0);
    all.pop().map(|f| f.1)
}

/// Puntos del visor con el color de la figura y no el del fondo.
fn painted(w: &mut Window) -> bool {
    let (c, size) = (w.app().viewer.center, w.app().viewer.size);
    let back = mathaxis_app::theme::Tokens::get(true).canvas;
    let i = w.0.render().unwrap();
    let n = (0..400)
        .filter(|k| {
            let q = [(k % 20) as f32, (k / 20) as f32].map(|a| a / 20.0 - 0.475);
            let (x, y) = (c.x + 0.9 * q[0] * size[0], c.y + 0.8 * q[1] * size[1]);
            let p = i.get_pixel(x as u32, y as u32).0;
            p[..3] != back.to_array()[..3]
        })
        .count();
    n > 300
}

#[test]
fn the_figure_stays_while_the_cpu_takes_over() {
    let mut w = Window::open([900.0, 640.0]);
    // Aquí se hacen casi todas las iteraciones: la CPU no acaba enseguida.
    let spot = [0.249999, 0.0];
    start(&mut w, &["complex: mandelbrot(z^2 + c, 3000)"]);
    look(&mut w, spot, 1e-2);
    finish(&mut w);
    assert!(painted(&mut w));
    assert!(matches!(
        field(&mut w).unwrap().source,
        Source::Shader { .. }
    ));
    // Se sigue ampliando en cada fotograma, ya con más cifras de las que
    // maneja la GPU, y la fila no pierde la imagen en ninguno.
    for width in [3e-5, 2e-5, 1e-5, 5e-6] {
        look(&mut w, spot, width);
        w.0.step();
        let f = field(&mut w).expect("la fila se queda sin imagen");
        assert!(!matches!(f.source, Source::Shader { .. }));
        assert!(painted(&mut w) && shows(&mut w), "{width}");
    }
    // Donde los puntos se escapan pronto, el resultado llega y se ve.
    look(&mut w, [0.4, 0.3], 1e-6);
    finish(&mut w);
    assert!(matches!(field(&mut w).unwrap().source, Source::Raster(_)));
    assert!(painted(&mut w));
}

#[test]
fn a_deep_project_says_it_is_computing() {
    let mut w = Window::open([1600.0, 1000.0]);
    // Otro proyecto cuya fila tiene el mismo identificador.
    start(&mut w, &["complex: z^2"]);
    look(&mut w, [0.0; 2], 4.0);
    finish(&mut w);
    w.app().hub.session.lock().mark_saved();
    w.app().exec(mathaxis_app::actions::Cmd::New);
    // Junto a la punta del cardioide se hacen todas las iteraciones.
    let row = "complex: mandelbrot(z^2 + c, 5000)".to_owned();
    w.app().insert(vec![row], mathaxis_core::S::Paste);
    look(&mut w, [0.249999, 0.0], 1e-9);
    w.0.step();
    // Una fila nueva se encuadra sola a los pocos segundos; un proyecto que se
    // abre, no.
    w.app().viewer.fit = false;
    for _ in 0..3 {
        w.0.render().unwrap();
        assert!(!shows(&mut w), "se ve la imagen de otro proyecto");
        w.0.step();
    }
    // El aviso espera un poco, para no parpadear con lo que es rápido.
    std::thread::sleep(Duration::from_millis(300));
    w.0.step();
    let notes = w.0.query_all_by_label("Calculando…").count();
    assert!(notes >= 2, "falta el aviso del visor");
    start(&mut w, &["1 + 1"]);
}

#[test]
fn light_quality_computes_fewer_pixels() {
    let mut w = Window::open([900.0, 640.0]);
    start(&mut w, &["complex: mandelbrot(z^2 + c, 60)"]);
    look(&mut w, [-0.6, 0.0], 3.0);
    w.settle();
    let deep = [-0.743643887037151, 0.131825904205330];
    let shot = Shot {
        size: [300, 200],
        scale: 1.0,
        dark: true,
        transparent: false,
        fit: false,
    };
    let mut seen = Vec::new();
    for detail in [Detail::Low, Detail::Medium, Detail::High] {
        w.app().settings.detail = detail;
        w.app().apply_look();
        look(&mut w, [-0.6, 0.0], 3.0);
        w.settle();
        let f = field(&mut w).unwrap();
        let image = w.app().image_job(shot)().unwrap();
        look(&mut w, deep, 1e-5);
        w.settle();
        let Source::Raster(r) = field(&mut w).unwrap().source else {
            panic!("no la calcula la CPU")
        };
        seen.push((f, r, image.rgba));
    }
    let [low, medium, high]: [(Field, Arc<Raster>, Vec<u8>); 3] = seen.try_into().unwrap();
    let full = w.app().viewer.size.map(|x| x.round() as u32);
    assert_eq!((medium.0.size, high.0.size), (full, full));
    assert_eq!(medium.0.unit, high.0.unit);
    assert_eq!(medium.1.size, high.1.size);
    for k in 0..2 {
        let q = |a: u32, b: u32| f64::from(a) / f64::from(b);
        assert!((q(low.0.size[k], full[k]) - 0.7).abs() < 0.01);
        assert!((q(low.1.size[k], medium.1.size[k]) - 0.7).abs() < 0.01);
        // Cubre lo mismo con menos píxeles.
        let wide = |f: &Field| f.unit[k] * f64::from(f.size[k]);
        assert!((wide(&low.0) / wide(&medium.0) - 1.0).abs() < 1e-12);
    }
    assert!(
        low.2 == medium.2 && medium.2 == high.2,
        "cambia la exportación"
    );
}
