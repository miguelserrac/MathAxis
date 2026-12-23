//! Espacio abierto: nada se corta por algo que el usuario no haya pedido.

use mathaxis_app::{
    capture::{shoot, Shot},
    engine::{eye_of, seen, Engine},
};
use mathaxis_core::{document::SpaceMode, presets, Command, Document, Session};
use mathaxis_render::capture::Image;
use std::sync::{Arc, OnceLock};

type Gpu = (wgpu::Device, wgpu::Queue);

fn gpu() -> &'static Gpu {
    static G: OnceLock<Gpu> = OnceLock::new();
    G.get_or_init(|| {
        let (_, d, q) = mathaxis_render::capture::headless().unwrap();
        (d, q)
    })
}

/// Documento con unas filas y nada más dibujado que sus objetos.
fn bare(rows: &[&str]) -> Document {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    let mut d = (**s.doc()).clone();
    d.view.mode = mathaxis_core::document::ViewMode::D3;
    (d.view.axes, d.view.grid) = (false, false);
    d
}

fn shot(size: [u32; 2], fit: bool) -> Shot {
    Shot {
        size,
        scale: 1.0,
        dark: true,
        transparent: true,
        fit,
    }
}

fn draw(name: &str, d: &Document, s: &Shot) -> Image {
    let (device, queue) = gpu();
    let i = shoot(device, queue, d, &Default::default(), s).unwrap();
    if let Some(dir) = std::env::var_os("MATHAXIS_CAPTURAS") {
        let p = std::path::Path::new(&dir).join(format!("{name}.png"));
        std::fs::write(p, i.png().unwrap()).unwrap();
    }
    i
}

/// Píxeles del borde de la imagen con algo dibujado y fracción cubierta.
fn border(i: &Image) -> (usize, f64) {
    let (w, h) = (i.width as usize, i.height as usize);
    let on = |x: usize, y: usize| i.rgba[(y * w + x) * 4 + 3] > 0;
    let mut edge = 0;
    let mut all = 0;
    for y in 0..h {
        for x in 0..w {
            if on(x, y) {
                all += 1;
                edge += usize::from(x == 0 || y == 0 || x + 1 == w || y + 1 == h);
            }
        }
    }
    (edge, all as f64 / (w * h) as f64)
}

#[test]
fn finite_objects_are_whole_once_framed() {
    let mut list: Vec<(&str, Document)> = [
        ("esfera", "x^2 + y^2 + z^2 = 400"),
        ("toro", "(sqrt(x^2 + y^2) - 50)^2 + z^2 = 100"),
        ("elipsoide", "x^2/10000 + y^2/4 + z^2 = 1"),
        ("cupula", "z = sqrt(400 - x^2 - y^2)"),
        ("helice", "(30 cos(t), 30 sin(t), 4 t), t = 0..40"),
        (
            "parametrica",
            "(20 cos(u) sin(v), 20 sin(u) sin(v), 90 cos(v)), u = 0..2π, v = 0..π",
        ),
        ("lejos", "(x - 3000)^2 + (y + 500)^2 + z^2 = 4"),
    ]
    .map(|(n, r)| (n, bare(&[r])))
    .into();
    let mut s = Session::default();
    let p = presets::ALL.iter().find(|p| p.id == "lorenz").unwrap();
    let c = p.commands(s.doc());
    s.execute(c, "").unwrap();
    let mut lorenz = (**s.doc()).clone();
    assert_eq!(lorenz.view.space, SpaceMode::Open);
    (lorenz.view.axes, lorenz.view.grid) = (false, false);
    list.push(("lorenz", lorenz));
    for (n, d) in &list {
        for (k, size) in [[640, 400], [360, 560]].into_iter().enumerate() {
            for ortho in [false, true] {
                let mut d = d.clone();
                d.view.camera.orthographic = ortho;
                let i = draw(&format!("abierto-{n}-{k}-{ortho}"), &d, &shot(size, true));
                let (edge, part) = border(&i);
                assert_eq!(edge, 0, "{n} {size:?} {ortho}");
                assert!(part > 0.003, "{n} {size:?} {ortho}: {part}");
            }
        }
    }
}

#[test]
fn extents_are_the_true_ones() {
    for (row, want) in [
        ("x^2 + y^2 + z^2 = 400", [20.0, 20.0, 20.0]),
        ("(sqrt(x^2 + y^2) - 50)^2 + z^2 = 100", [60.0, 60.0, 10.0]),
    ] {
        let d = bare(&[row]);
        let mut e = Engine::new(Arc::new(|| {}), true);
        e.update(&d);
        let b = e.body(&d, 0).unwrap();
        let r = b.as_ref().as_ref().unwrap().range.unwrap();
        for k in 0..3 {
            assert!((r[k][0] + want[k]).abs() < 0.01 * want[k], "{row}: {r:?}");
            assert!((r[k][1] - want[k]).abs() < 0.01 * want[k], "{row}: {r:?}");
        }
    }
}

#[test]
fn endless_objects_follow_the_view() {
    let mut d = bare(&["z = sin(x) cos(y)"]);
    let size = [600.0, 400.0];
    let mut wide = Vec::new();
    for zoom in [1.0, 10.0] {
        d.view.camera.distance = 6.4 * zoom;
        let eye = eye_of(&d.view, size);
        let mut e = Engine::new(Arc::new(|| {}), true);
        e.update(&d);
        let z = e.zone(&d, 0, &eye, 4);
        assert!(z.fade);
        wide.push(z.range[0][1] - z.range[0][0]);
        // Un punto a media zona se ve cubierto a cualquier escala.
        let x = 0.4 * (seen(&eye, 4, false)[0][1]);
        let i = draw(
            &format!("abierto-ondas-{zoom}"),
            &d,
            &shot([600, 400], false),
        );
        let q = eye.project([x, 0.0, x.sin()]).unwrap();
        let k = (q[1] as usize * 600 + q[0] as usize) * 4 + 3;
        assert!(i.rgba[k] > 200, "{zoom}");
        assert!(border(&i).1 > 0.35);
    }
    assert!(wide[1] > 8.0 * wide[0], "{wide:?}");
}

#[test]
fn only_the_user_cuts() {
    // El dominio propio deja un borde nítido y hace finito lo infinito.
    let mut d = bare(&["z = 0.05 (x^2 - y^2)"]);
    let s = &mut d.expressions[0].style;
    s.domain.insert("x".into(), [-3.0, 3.0]);
    s.domain.insert("y".into(), [-2.0, 2.0]);
    let i = draw("abierto-dominio", &d, &shot([600, 400], true));
    let (edge, part) = border(&i);
    assert_eq!(edge, 0);
    assert!(part > 0.1);
    // Sin nada a medio desvanecer salvo el suavizado del contorno.
    let soft = i.rgba.as_chunks::<4>().0;
    let soft = soft.iter().filter(|p| p[3] > 0 && p[3] < 255).count();
    assert!((soft as f64) < 0.02 * (600.0 * 400.0), "{soft}");
    // Con caja, la misma esfera se corta y se avisa de cuánto haría falta.
    let mut d = bare(&["x^2 + y^2 + z^2 = 49"]);
    d.view.space = SpaceMode::Box;
    let mut e = Engine::new(Arc::new(|| {}), true);
    e.update(&d);
    let b = e.overflow(&d).unwrap();
    assert!(b.x[0] <= -7.0 && b.z[1] >= 7.0 && b.z[1] < 9.0, "{b:?}");
    d.view.bounds = b;
    assert!(e.overflow(&d).is_none());
}

#[test]
fn what_is_out_of_view_is_known() {
    let d = bare(&[
        "x^2 + y^2 + z^2 = 1",
        "(x-200)^2 + y^2 + z^2 = 1",
        "z = x + y",
    ]);
    let eye = eye_of(&d.view, [600.0, 400.0]);
    let mut e = Engine::new(Arc::new(|| {}), true);
    e.update(&d);
    assert_eq!(e.hidden(&d, &eye), [(1, true)]);
    let v = e.fit(&d, None, Some([600.0, 400.0]), Some(&[1])).unwrap();
    let eye = eye_of(&v, [600.0, 400.0]);
    assert!((eye.center[0] - 200.0).abs() < 0.1, "{:?}", eye.center);
    assert!(eye.unit[0] < 2.0);
}

#[test]
fn deep_zoom_stays_sharp() {
    // La misma parábola lejos del origen y a una escala de una millonésima.
    let mut d = bare(&["z = 5 + 1000000 ((x - 1234.5)^2 + (y - 777.25)^2)"]);
    let c = &mut d.view.camera;
    c.target = [1234.5 / 5.0, 777.25 / 5.0, 5.0 / 5.0];
    c.distance = 6.4e-7;
    let i = draw("abierto-zoom", &d, &shot([600, 400], false));
    let (_, part) = border(&i);
    assert!(part > 0.2, "{part}");
}
