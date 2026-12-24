//! Miniaturas de la galería: cada ejemplo tiene la suya, dibujada por el propio
//! programa. Con `MATHAXIS_MINIATURAS=1` se vuelven a dibujar todas.

use mathaxis_app::{
    capture::{shoot_with, Shot},
    engine::Engine,
    home::thumb,
};
use mathaxis_core::{examples, Lang};
use std::sync::Arc;

const SIZE: [u32; 2] = [400, 250];

/// PNG con paleta, que ocupa la cuarta parte, salvo que se noten los colores que
/// faltan.
fn encode(rgba: &[u8]) -> Vec<u8> {
    let f = gif::Frame::from_rgba_speed(SIZE[0] as u16, SIZE[1] as u16, &mut rgba.to_vec(), 3);
    let palette = f.palette.unwrap();
    let off: u64 = rgba
        .chunks(4)
        .zip(f.buffer.iter())
        .map(|(p, i)| {
            let q = &palette[3 * usize::from(*i)..][..3];
            (0..3).map(|k| u64::from(p[k].abs_diff(q[k]))).sum::<u64>()
        })
        .sum();
    let few = off < 9 * u64::from(SIZE[0] * SIZE[1]);
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, SIZE[0], SIZE[1]);
    e.set_compression(png::Compression::High);
    if few {
        e.set_color(png::ColorType::Indexed);
        e.set_palette(palette);
    } else {
        e.set_color(png::ColorType::Rgb);
    }
    let rgb: Vec<u8>;
    let data: &[u8] = if few {
        &f.buffer
    } else {
        rgb = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        &rgb
    };
    e.write_header().unwrap().write_image_data(data).unwrap();
    out
}

#[test]
fn every_example_has_its_picture() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/thumbs");
    if std::env::var_os("MATHAXIS_MINIATURAS").is_some() {
        std::fs::create_dir_all(dir).unwrap();
        let (_, d, q) = mathaxis_render::capture::headless().unwrap();
        for e in examples::ALL {
            let doc = e.document(Lang::Es);
            let mut engine = Engine::new(Arc::new(|| {}), true);
            engine.update(&doc);
            // Los sistemas, ya en marcha.
            let mut play = std::collections::HashMap::new();
            for i in engine.leaders(&doc) {
                if let Some(s) = engine.source(i) {
                    let k = s.key();
                    let share = if s.is_pde() { 0.3 } else { 1.0 };
                    if let Some((a, b)) = engine.span(&k) {
                        let time = a + share * (b - a);
                        let p = mathaxis_app::engine::Play {
                            time,
                            ..Default::default()
                        };
                        play.insert(k, p);
                    }
                }
            }
            for dark in [true, false] {
                let shot = Shot {
                    size: SIZE,
                    scale: 1.0,
                    dark,
                    transparent: false,
                    fit: false,
                };
                let i = shoot_with(&d, &q, &doc, &play, &Default::default(), &shot).unwrap();
                let name = format!("{dir}/{}-{}.png", e.id, if dark { "dark" } else { "light" });
                std::fs::write(name, encode(&i.rgba)).unwrap();
            }
        }
    }
    for e in examples::ALL {
        for dark in [true, false] {
            let i = mathaxis_app::load_png(thumb(e.id, dark).expect(e.id)).expect(e.id);
            assert_eq!([i.width, i.height], SIZE);
        }
    }
}
