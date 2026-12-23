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
