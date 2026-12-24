//! Cada ejemplo se dibuja sin ventana, en los dos temas, y no sale vacío.

use mathaxis_app::capture::{shoot, write_png, Shot, Studio};
use mathaxis_core::{
    document::{SimView, ViewMode},
    examples, Command, Lang, Session,
};
use mathaxis_render::capture::Image;
use std::collections::HashSet;

#[test]
fn every_example_draws_something() {
    let (_, device, queue) = mathaxis_render::capture::headless().unwrap();
    for e in examples::ALL {
        for dark in [true, false] {
            let shot = Shot {
                size: [320, 220],
                scale: 1.0,
                dark,
                transparent: false,
                fit: false,
            };
            let doc = e.document(Lang::Es);
            let img = shoot(&device, &queue, &doc, &Default::default(), &shot).unwrap();
            assert_eq!((img.width, img.height), (320, 220));
            if let Some(dir) = std::env::var_os("MATHAXIS_CAPTURAS") {
                let big = Shot {
                    size: [640, 440],
                    ..shot
                };
                let i = shoot(&device, &queue, &doc, &Default::default(), &big).unwrap();
                let p = std::path::Path::new(&dir).join(format!("ej-{}-{dark}.png", e.id));
                std::fs::write(p, i.png().unwrap()).unwrap();
            }
            let colors: HashSet<[u8; 4]> = img.rgba.as_chunks::<4>().0.iter().copied().collect();
            // Con solo la rejilla no se pasa de unas decenas de colores vivos.
            let vivid = img
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0].abs_diff(p[2]) > 60)
                .count();
            assert!(colors.len() > 40 && vivid > 60, "{} {dark}: {vivid}", e.id);
        }
    }
}

#[test]
fn transparent_and_oversized_shots() {
    let (_, device, queue) = mathaxis_render::capture::headless().unwrap();
    let doc = examples::find("toro-parametrico")
        .unwrap()
        .document(Lang::Es);
    let mut shot = Shot {
        size: [200, 150],
        scale: 2.0,
        dark: false,
        transparent: true,
        fit: false,
    };
    let img = shoot(&device, &queue, &doc, &Default::default(), &shot).unwrap();
    assert_eq!((img.width, img.height), (400, 300));
    // En la esquina solo puede llegar el rastro de la rejilla.
    assert!(img.rgba[3] < 8, "{}", img.rgba[3]);
    assert!(img.png().unwrap().starts_with(b"\x89PNG"));
    shot.size = [100_000, 10];
    assert!(shoot(&device, &queue, &doc, &Default::default(), &shot).is_err());
}

/// Con la vista lejos del origen y mucho zoom, la precisión simple no distingue
/// los píxeles: se calcula con doble precisión y el dibujo debe ser el mismo.
#[test]
fn domain_colouring_matches_in_both_precisions() {
    let near = plane(&["complex: w = (z^2-1)/(z^2+1) + sin(z)/3"], 0.0, "");
    let far = plane(
        &["complex: w = ((z-65536)^2-1)/((z-65536)^2+1) + sin(z-65536)/3"],
        65536.0,
        "",
    );
    // Solo cambian los bordes de las bandas, que la GPU suaviza.
    alike(&near, &far, 40, 12);
}

/// Lo mismo con los fractales y las cuencas, que repiten miles de operaciones.
#[test]
fn fractals_and_basins_match_in_both_precisions() {
    let a = plane(&["complex: mandelbrot(z^2 + c)"], 0.0, "");
    let b = plane(&["complex: mandelbrot(z^2 + c - 65536)"], 65536.0, "");
    alike(&a, &b, 30, 12);
    let a = plane(&["x' = y", "y' = x - x^3 - 0.3 y"], 0.0, "x");
    let b = plane(
        &[
            "x' = y",
            "y' = x - 65536 - (x - 65536)^3 - 0.3 y",
            "x(0) = 65537",
        ],
        65536.0,
        "x",
    );
    alike(&a, &b, 6, 12);
}

/// Los dos dibujos difieren como mucho en uno de cada `part` píxeles.
fn alike(a: &Image, b: &Image, colors: usize, part: usize) {
    assert_eq!((a.width, a.height), (300, 200));
    let mut hues = std::collections::HashSet::new();
    let mut wrong = 0;
    for (a, b) in a.rgba.chunks(4).zip(b.rgba.chunks(4)) {
        hues.insert([a[0] / 32, a[1] / 32, a[2] / 32]);
        wrong += usize::from((0..3).any(|k| a[k].abs_diff(b[k]) > 12));
    }
    assert!(hues.len() > colors, "{}", hues.len());
    assert!(wrong < 300 * 200 / part, "{wrong}");
}

/// Plano sin ejes alrededor de `(x, 0)`; las cuencas de `system`, si lo hay.
fn plane(rows: &[&str], x: f64, system: &str) -> Image {
    let (_, device, queue) = mathaxis_render::capture::headless().unwrap();
    let draw = || {
        let mut s = Session::default();
        for r in rows {
            s.execute(Command::add(*r), "").unwrap();
        }
        if !system.is_empty() {
            let m = mathaxis_core::Model::build(s.doc());
            let mut sim = s.doc().simulation(&m.systems[0].key());
            sim.view = SimView::Basins;
            s.execute(Command::SetSimulation(Box::new(sim)), "")
                .unwrap();
        }
        let mut doc = s.doc().as_ref().clone();
        doc.view.mode = ViewMode::D2;
        doc.view.plane.center = [x, 0.0];
        doc.view.plane.width = 6.0;
        doc.view.axes = false;
        doc.view.grid = false;
        let shot = Shot {
            size: [300, 200],
            scale: 1.0,
            dark: true,
            transparent: false,
            fit: false,
        };
        shoot(&device, &queue, &doc, &Default::default(), &shot).unwrap()
    };
    draw()
}

/// Una imagen grande se dibuja por partes: no debe notarse en ningún sitio.
#[test]
fn tiles_join_without_seams() {
    let (_, device, queue) = mathaxis_render::capture::headless().unwrap();
    let mut s = Session::default();
    for r in [
        "complex: (z^2 - 1)/(z^2 + 1)",
        "y = sin(3x)",
        "z = sin(x) cos(y)",
        "x^2 + y^2 + z^2 = 2",
    ] {
        s.execute(Command::add(r), "").unwrap();
    }
    let mut doc = s.doc().as_ref().clone();
    doc.view.mode = ViewMode::Split;
    doc.view.occlusion = true;
    doc.expressions[3].style.opacity = 0.6;
    let shot = Shot {
        size: [300, 200],
        scale: 2.0,
        dark: true,
        transparent: false,
        fit: false,
    };
    let draw = |side: u32| {
        let mut s = Studio::new(&device, &queue, &shot).unwrap();
        s.side = side;
        s.image(&doc, &Default::default()).unwrap()
    };
    let (whole, parts) = (draw(1024), draw(152));
    if let Some(dir) = std::env::var_os("MATHAXIS_CAPTURAS") {
        for (n, i) in [("entera", &whole), ("mosaico", &parts)] {
            let p = std::path::Path::new(&dir).join(format!("{n}.png"));
            std::fs::write(p, i.png().unwrap()).unwrap();
        }
    }
    let far = whole
        .rgba
        .iter()
        .zip(&parts.rgba)
        .filter(|(a, b)| a.abs_diff(**b) > 12)
        .count();
    let share = far as f64 / whole.rgba.len() as f64;
    assert!(share < 1e-3, "{share}");
}

/// El PNG escrito por bandas es el mismo que el que se guarda de una vez.
#[test]
fn streamed_images_match_and_reach_8k() {
    let (_, device, queue) = mathaxis_render::capture::headless().unwrap();
    let doc = {
        let mut s = Session::default();
        s.execute(Command::add("y = x^2"), "").unwrap();
        s.doc().as_ref().clone()
    };
    let mut shot = Shot {
        size: [160, 100],
        scale: 2.0,
        dark: false,
        transparent: false,
        fit: false,
    };
    let write = |shot: &Shot| {
        let mut out = Vec::new();
        let (play, trails) = Default::default();
        let ctl = Default::default();
        let n = write_png(&device, &queue, &doc, &play, &trails, shot, &mut out, &ctl).unwrap();
        (n, out)
    };
    let decode = |b: &[u8]| {
        let mut r = png::Decoder::new(std::io::Cursor::new(b))
            .read_info()
            .unwrap();
        let mut v = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut v).unwrap();
        v
    };
    let (n, out) = write(&shot);
    let img = shoot(&device, &queue, &doc, &Default::default(), &shot).unwrap();
    assert_eq!(n, [320, 200]);
    assert_eq!(decode(&out), img.rgba);
    shot.size = [1024, 128];
    shot.scale = 8.0;
    let (n, out) = write(&shot);
    assert_eq!(n, [8192, 1024]);
    if let Some(dir) = std::env::var_os("MATHAXIS_CAPTURAS") {
        std::fs::write(std::path::Path::new(&dir).join("8k.png"), &out).unwrap();
    }
    let px = decode(&out);
    assert_eq!(px.len(), 4 * 8192 * 1024);
    // La curva cruza la imagen: no hay bandas vacías.
    let row = |y: usize| &px[4 * 8192 * y..4 * 8192 * (y + 1)];
    let vivid = |y| {
        row(y)
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p: &[u8; 4]| p[0].abs_diff(p[2]) > 60)
    };
    assert!(vivid(300) && vivid(480));
}
