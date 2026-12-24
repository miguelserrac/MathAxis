//! Cada ejemplo se dibuja sin ventana, en los dos temas, y no sale vacío.

use mathaxis_app::capture::{shoot, Shot};
use mathaxis_core::examples;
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
            let doc = e.document();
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
    let doc = examples::find("toro-parametrico").unwrap().document();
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
    use mathaxis_core::{Command, Session};
    let (_, device, queue) = mathaxis_render::capture::headless().unwrap();
    let draw = |text: &str, x: f64| {
        let mut s = Session::default();
        s.execute(Command::add(text), "").unwrap();
        let mut doc = s.doc().as_ref().clone();
        doc.view.mode = mathaxis_core::document::ViewMode::D2;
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
    let near = draw("complex: w = (z^2-1)/(z^2+1) + sin(z)/3", 0.0);
    let far = draw(
        "complex: w = ((z-65536)^2-1)/((z-65536)^2+1) + sin(z-65536)/3",
        65536.0,
    );
    assert_eq!((near.width, near.height), (300, 200));
    let mut hues = std::collections::HashSet::new();
    let mut wrong = 0;
    for (a, b) in near.rgba.chunks(4).zip(far.rgba.chunks(4)) {
        hues.insert([a[0] / 32, a[1] / 32, a[2] / 32]);
        wrong += usize::from((0..3).any(|k| a[k].abs_diff(b[k]) > 12));
    }
    assert!(hues.len() > 40, "{}", hues.len());
    // Solo cambian los bordes de las bandas, que la GPU suaviza.
    assert!(wrong < 300 * 200 / 12, "{wrong}");
}
