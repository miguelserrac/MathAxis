//! Archivos que salen de la aplicación: animaciones, SVG, mallas con color e
//! informe.

use mathaxis_app::{
    actions::MeshFormat,
    animate::{self, Film, Motion, Movie},
    capture::{shoot, shoot_with, Shot},
    report, svg,
};
use mathaxis_core::{document::ViewMode, Command, Document, Lang, Model, Msg, Session, S};
use std::path::PathBuf;

fn gpu() -> (wgpu::Device, wgpu::Queue) {
    let (_, d, q) = mathaxis_render::capture::headless().unwrap();
    (d, q)
}

fn doc(rows: &[&str], mode: ViewMode) -> Document {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    s.define_missing(None);
    let mut d = s.doc().as_ref().clone();
    d.view.mode = mode;
    d
}

/// Guarda una copia para verla, si se ha pedido.
fn keep(name: &str, bytes: &[u8]) {
    if let Some(dir) = std::env::var_os("MATHAXIS_CAPTURAS") {
        std::fs::write(std::path::Path::new(&dir).join(name), bytes).unwrap();
    }
}

/// El texto sin las imágenes incrustadas.
fn bare(s: &str) -> String {
    let mut parts = s.split("base64,");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |a, p| a + &p[p.find('"').unwrap()..])
}

const SHOT: Shot = Shot {
    size: [640, 400],
    scale: 1.0,
    dark: false,
    transparent: false,
    fit: false,
};

#[test]
fn the_plane_becomes_vectors() {
    let (d, q) = gpu();
    let mut one = doc(
        &[
            "y = sin(x) + x/3",
            "x^2 + y^2 < 9",
            "P = (2, 1)",
            "vector((0,0), (-3, 2))",
            "integral(x^2/4, x, 0, 3)",
        ],
        ViewMode::D2,
    );
    one.expressions[0].style.caption = "onda $\\frac{x}{3}$ & <más>".into();
    let mut two = doc(
        &["complex: (z^2 - 1)/(z^2 + 1)", "y = 2 cos(x)"],
        ViewMode::D2,
    );
    two.expressions[1].style.dash = mathaxis_core::document::Dash::Dashed;
    for (name, doc) in [("plano", &one), ("campo", &two)] {
        let (play, trails) = Default::default();
        let s = svg::plane(&d, &q, doc, &play, &trails, &SHOT).unwrap();
        keep(&format!("{name}.svg"), s.as_bytes());
        let img = shoot(&d, &q, doc, &play, &SHOT).unwrap();
        keep(&format!("{name}-ref.png"), &img.png().unwrap());
        assert!(s.starts_with("<svg ") && s.ends_with("</svg>"));
        // Ni guiones ni nada que haya que pedir fuera. El plano complejo y su
        // leyenda son las únicas imágenes.
        assert!(!s.contains("<script") && !s.contains("href=\"http"));
        let numbers = bare(&s);
        assert!(!numbers.contains("NaN") && !numbers.contains("inf"));
        assert_eq!(
            s.matches("<image").count(),
            if name == "campo" { 2 } else { 0 }
        );
        assert_eq!(s.matches("<g").count(), s.matches("</g>").count());
        assert!(s.contains("<use "), "sin textos");
    }
}

fn movie(motion: Motion, film: Film) -> Movie {
    Movie {
        motion,
        seconds: 0.5,
        fps: 10,
        film,
    }
}

fn film(d: &Document, m: &Movie, name: &str) -> Result<animate::Made, Msg> {
    let (dev, q) = gpu();
    let dir = std::env::var_os("MATHAXIS_CAPTURAS").map(PathBuf::from);
    let tmp = tempfile::tempdir().unwrap();
    let path = dir.unwrap_or_else(|| tmp.path().to_owned()).join(name);
    let (play, trails, ctl) = Default::default();
    let shot = Shot {
        size: [320, 200],
        ..SHOT
    };
    let r = animate::write(&dev, &q, d, &play, &trails, &shot, m, &path, &ctl)?;
    // El archivo solo existe mientras dura la carpeta: se mide aquí.
    assert_eq!(
        std::fs::metadata(&r.path).unwrap().len() > 100,
        r.bytes > 100
    );
    Ok(r)
}

/// Fotogramas de un APNG, ya compuestos.
fn frames(path: &std::path::Path) -> Vec<Vec<u8>> {
    let f = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut d = png::Decoder::new(f).read_info().unwrap();
    let n = d.info().animation_control().unwrap().num_frames;
    let w = d.info().width as usize;
    let mut all = Vec::new();
    let mut now = vec![0; 4 * w * d.info().height as usize];
    for _ in 0..n {
        let mut b = vec![0; d.output_buffer_size().unwrap()];
        d.next_frame(&mut b).unwrap();
        let c = *d.info().frame_control().unwrap();
        for y in 0..c.height as usize {
            let len = 4 * c.width as usize;
            let at = 4 * ((y + c.y_offset as usize) * w + c.x_offset as usize);
            now[at..at + len].copy_from_slice(&b[y * len..][..len]);
        }
        all.push(now.clone());
    }
    all
}

#[test]
fn every_motion_makes_a_film() {
    let dir = tempfile::tempdir().unwrap();
    let (dev, q) = gpu();
    let (play, trails, ctl) = Default::default();
    let write = |d: &Document, m: &Movie| {
        let p = dir.path().join("a.png");
        let made = animate::write(&dev, &q, d, &play, &trails, &SHOT, m, &p, &ctl).unwrap();
        assert_eq!((made.frames, made.pixels), (5, [640, 400]));
        frames(&p)
    };
    let distinct = |f: &[Vec<u8>]| f.windows(2).all(|w| w[0] != w[1]);

    // Un barrido de ida acaba en el valor pedido.
    let mut wave = doc(&["y = a sin(x)"], ViewMode::D2);
    let sweep = Motion::Sweep {
        name: "a".into(),
        from: 1.0,
        to: 3.0,
        back: false,
    };
    let f = write(&wave, &movie(sweep, Film::Apng));
    assert!(distinct(&f));
    wave.parameters[0].value = 3.0;
    let last = shoot(&dev, &q, &wave, &play, &SHOT).unwrap();
    assert_eq!(f[4], last.rgba);

    // La cámara vuelve donde empezó sin repetir el fotograma.
    let ball = doc(&["z = x^2 - y^2"], ViewMode::D3);
    let f = write(&ball, &movie(Motion::Turn(360.0), Film::Apng));
    assert!(distinct(&f) && f[0] != f[4]);
    let first = shoot_with(&dev, &q, &ball, &play, &trails, &SHOT).unwrap();
    assert_eq!(f[0], first.rgba);

    // Una simulación y una EDP avanzan.
    let run = || Motion::Run {
        system: None,
        span: [None, None],
    };
    let ode = doc(&["x' = y", "y' = -x", "x(0) = 1", "y(0) = 0"], ViewMode::D2);
    assert!(distinct(&write(&ode, &movie(run(), Film::Apng))));
    let heat = doc(
        &[
            "pde: u_t = u_xx",
            "u(x, 0) = sin(pi x)",
            "u(0, t) = 0",
            "u(1, t) = 0",
        ],
        ViewMode::D2,
    );
    assert!(distinct(&write(&heat, &movie(run(), Film::Apng))));

    // Lo que no puede moverse se dice.
    let bad = |d: &Document, m: Motion| {
        let p = dir.path().join("b.gif");
        let m = movie(m, Film::Gif);
        let e = animate::write(&dev, &q, d, &play, &trails, &SHOT, &m, &p, &ctl).unwrap_err();
        assert!(!p.exists());
        e.id
    };
    assert_eq!(bad(&wave, Motion::Turn(90.0)), S::TurnIsSpatial);
    assert_eq!(bad(&ball, run()), S::NothingMoves);
    let none = Motion::Sweep {
        name: "q".into(),
        from: 0.0,
        to: 1.0,
        back: false,
    };
    assert_eq!(bad(&wave, none), S::NoSuchParam);
}

#[test]
fn gifs_and_sequences() {
    let ball = doc(&["x^2 + y^2 + z^2 = 4", "z = sin(x) cos(y)"], ViewMode::D3);
    let mut m = movie(Motion::Turn(360.0), Film::Gif);
    m.fps = 12;
    m.seconds = 1.0;
    let r = film(&ball, &m, "giro.gif").unwrap();
    assert_eq!(r.frames, 12);
    m.film = Film::Frames;
    m.seconds = 0.25;
    let r = film(&ball, &m, "giro.png").unwrap();
    assert!(r.path.ends_with("giro-0001.png"));

    // Al cancelar no queda ningún archivo.
    let (dev, q) = gpu();
    let dir = tempfile::tempdir().unwrap();
    let (play, trails, ctl): (_, _, mathaxis_numeric::Control) = Default::default();
    ctl.cancel();
    for f in [Film::Gif, Film::Frames] {
        m.film = f;
        let p = dir.path().join("x.png");
        assert!(animate::write(&dev, &q, &ball, &play, &trails, &SHOT, &m, &p, &ctl).is_err());
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_report_tells_the_whole_project() {
    let (dev, q) = gpu();
    let mut d = doc(
        &[
            "f(x) = x^2/2 + a",
            "integral(x sin(x), x, 0, pi)",
            "z = x^2 - y^2",
            "x' = -x",
            "x(0) = 1",
            "y = 1/(",
        ],
        ViewMode::Split,
    );
    d.expressions[2].visible = false;
    let look = report::Look {
        lang: Lang::Es,
        name: "Prueba <1>".into(),
        size: [900, 420],
    };
    let (play, trails, ctl) = Default::default();
    let h = report::html(&dev, &q, &d, &play, &trails, &look, &ctl).unwrap();
    keep("informe.html", h.as_bytes());
    assert!(h.contains("<title>Prueba &lt;1&gt;</title>") && h.contains("lang=\"es\""));
    assert!(!h.contains("<script") && !h.contains("src=\"http") && !bare(&h).contains("NaN"));
    assert_eq!(h.matches("<figure>").count(), 2);
    assert!(h.contains("aria-label") && h.contains("(oculto)") && h.contains("line bad"));
    assert!(h.contains("<h2>Parámetros</h2>"));
    // Los nombres internos de cada SVG son distintos.
    let mut ids: Vec<&str> = h
        .split(" id=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n);
}

#[test]
fn meshes_carry_their_colours() {
    use mathaxis_app::export::{build, encode, visible, Item, MeshOptions, Solid};
    let mut d = doc(
        &["z = x^2 - y^2", "x^2 + y^2 + (z-3)^2 = 1", "y = x"],
        ViewMode::D3,
    );
    d.expressions[0].style.tint = "z".into();
    d.expressions[1].style.fill = mathaxis_core::document::Fill::Translucent;
    d.expressions[1].style.opacity = 0.5;
    let m = Model::build(&d);
    let rows = visible(&d, &m);
    assert_eq!(rows, [0, 1]);
    let items: Vec<Item> = rows
        .iter()
        .filter_map(|i| Item::of(&d, &m, *i, &Default::default()))
        .collect();
    let o = MeshOptions {
        scale: 10.0,
        cells: 48,
        solid: Solid::Open,
        thickness: 1.0,
        region: Some([[-2.0, 2.0], [-2.0, 2.0], [-4.0, 4.0]]),
    };
    let p = build(&items, &d, &o, &Default::default()).unwrap();
    assert_eq!(p.bodies.len(), 2);
    assert_eq!(p.bodies[0].colors.len(), p.bodies[0].mesh.points.len());
    assert_eq!(p.bodies[1].colors.len(), 1);
    assert_eq!(p.bodies[1].colors[0][3], 128);
    assert!(p.open && !p.summary.watertight);
    for (f, name) in [
        (MeshFormat::ThreeMf, "dos.3mf"),
        (MeshFormat::Glb, "dos.glb"),
        (MeshFormat::Obj, "dos.obj"),
    ] {
        let mut out = Vec::new();
        encode(&p, f, &mut out).unwrap();
        keep(name, &out);
        assert!(out.len() > 10_000, "{name}");
    }
}
