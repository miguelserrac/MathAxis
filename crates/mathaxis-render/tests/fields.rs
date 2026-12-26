//! Imágenes del plano fotograma a fotograma, como en la ventana.

use mathaxis_core::{expr::Expr, parser::parse_expr};
use mathaxis_render::{
    capture::{headless, read, Image},
    field::{FieldShader, Look, Raster, Source},
    gpu::FORMAT,
    Field, Fields,
};
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

const SIZE: [u32; 2] = [240, 180];

type Gpu = (wgpu::Device, wgpu::Queue);

fn gpu() -> &'static Gpu {
    static G: OnceLock<Gpu> = OnceLock::new();
    G.get_or_init(|| {
        let (_, d, q) = headless().expect("hace falta un adaptador, aunque sea por software");
        (d, q)
    })
}

fn function(s: &str) -> Expr {
    parse_expr(s, &Default::default()).unwrap()
}

/// Una imagen que, según su coste, necesita `frames` fotogramas.
fn costly(frames: f64) -> Source {
    let mut s = FieldShader::domain(&function("(z^2 + 1/z)^6")).unwrap();
    s.ops = frames * 6e9 / f64::from(SIZE[0] * SIZE[1]);
    Source::Shader {
        shader: Arc::new(s),
        params: Vec::new(),
        look: grid(true),
    }
}

/// Con la rejilla hay saltos que la vista previa no puede reproducir.
fn grid(on: bool) -> Look {
    let mut l = Look::default();
    l.look[0][0] = f32::from(u8::from(on));
    l
}

fn field(source: &Source, center: [f64; 2], width: f64) -> Field {
    Field {
        id: "e1".into(),
        source: source.clone(),
        opacity: 1.0,
        center,
        unit: [width / f64::from(SIZE[0]); 2],
        size: SIZE,
    }
}

struct Screen {
    fields: Fields,
    frame: u64,
}

impl Screen {
    fn new(sync: bool) -> Screen {
        let fields = Fields::new(&gpu().0, FORMAT, Default::default(), sync, || {});
        Screen { fields, frame: 0 }
    }

    /// Un fotograma, tal como queda en la pantalla.
    fn draw(&mut self, f: &Field) -> Image {
        let (device, queue) = gpu();
        self.frame += 1;
        self.fields.prepare(queue, f, self.frame);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let mut e = device.create_command_encoder(&Default::default());
        let pass = e.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        self.fields.paint(&mut pass.forget_lifetime(), &f.id);
        queue.submit([e.finish()]);
        let rgba = read(device, queue, &target).unwrap();
        Image::from_premultiplied(SIZE[0], SIZE[1], rgba)
    }

    /// Espera al sombreador y a que la imagen esté terminada.
    fn settle(&mut self, f: &Field) -> Image {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let i = self.draw(f);
            if !self.fields.pending() {
                return i;
            }
            assert!(Instant::now() < end, "la imagen no se termina");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// La imagen terminada, calculada de una vez como en una captura.
fn exact(f: &Field) -> Image {
    Screen::new(true).draw(f)
}

/// Filas que coinciden con la imagen terminada en las columnas `x`.
fn sharp(a: &Image, b: &Image, x: std::ops::Range<usize>) -> Vec<bool> {
    let w = 4 * a.width as usize;
    let part = 4 * x.start..4 * x.end;
    a.rgba
        .chunks(w)
        .zip(b.rgba.chunks(w))
        .map(|(a, b)| {
            let pairs = a[part.clone()].iter().zip(&b[part.clone()]);
            // En los saltos, el redondeo puede cambiar algún píxel de lado.
            let far = pairs.filter(|(a, b)| a.abs_diff(**b) > 2).count();
            far * 50 < part.len()
        })
        .collect()
}

fn is_opaque(i: &Image) -> bool {
    i.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

#[test]
fn an_unfinished_image_is_never_shown() {
    let source = costly(5.0);
    let a = field(&source, [0.0, 0.0], 4.0);
    let mut s = Screen::new(false);
    assert!(s.settle(&a).rgba == exact(&a).rgba);
    // Un desplazamiento de píxeles enteros y ampliaciones de dos tamaños.
    let shift = 24.0 * a.unit[0];
    for (center, width) in [
        ([shift, 0.0], 4.0),
        ([0.1, 0.05], 2.9),
        ([0.3, 0.2], 0.2),
        ([0.0, 0.0], 9.0),
    ] {
        let b = field(&source, center, width);
        let whole = exact(&b);
        let first = s.draw(&b);
        assert!(is_opaque(&first));
        let done = sharp(&first, &whole, 0..SIZE[0] as usize);
        let n = done.iter().filter(|x| **x).count();
        assert!(n < SIZE[1] as usize / 10, "{n} filas ya terminadas");
        if width == 4.0 {
            // Lo que ya se veía sigue igual de nítido, arriba y abajo.
            let old = sharp(&first, &whole, 0..SIZE[0] as usize - 25);
            assert!(old.iter().all(|x| *x));
        }
        // Hasta que está entera no cambia nada; después, no falta nada.
        let mut frames = 1;
        loop {
            let i = s.draw(&b);
            frames += 1;
            if i.rgba == whole.rgba {
                break;
            }
            assert!(i.rgba == first.rgba, "una imagen a medias en {frames}");
            assert!(frames < 20);
        }
        assert!(!s.fields.pending() && frames >= 5);
    }
}

/// Sin parar de moverse también se completan imágenes, y ninguna deja huecos.
#[test]
fn a_moving_image_keeps_up() {
    let source = costly(4.0);
    let mut s = Screen::new(false);
    s.settle(&field(&source, [0.0, 0.0], 4.0));
    // Nueve píxeles por fotograma, hasta salir de la primera imagen.
    let at = |k: u32| field(&source, [0.15 * f64::from(k), 0.0], 4.0);
    for k in 1..40 {
        assert!(is_opaque(&s.draw(&at(k))));
    }
    let f = at(40);
    let done = sharp(&s.draw(&f), &exact(&f), 0..140);
    assert!(done.iter().all(|x| *x));
    assert!(s.settle(&f).rgba == exact(&f).rgba);
}

/// Si cambia lo que se dibuja, lo anterior no se queda debajo.
#[test]
fn another_picture_starts_from_its_preview() {
    let mut s = Screen::new(false);
    let a = field(&costly(5.0), [0.0, 0.0], 4.0);
    s.settle(&a);
    let Source::Shader { shader, .. } = &a.source else {
        unreachable!()
    };
    let b = Field {
        source: Source::Shader {
            shader: shader.clone(),
            params: Vec::new(),
            look: grid(false),
        },
        ..a.clone()
    };
    let mut fresh = Screen::new(false);
    fresh.settle(&field(&a.source, [9.0, 9.0], 0.1));
    fresh.fields.clear();
    assert!(s.draw(&b).rgba == fresh.draw(&b).rgba);
    assert!(s.settle(&b).rgba == exact(&b).rgba);
}

#[test]
fn the_last_image_stays_until_the_cpu_answers() {
    let source = costly(0.1);
    let mut s = Screen::new(false);
    let a = field(&source, [0.0, 0.0], 4.0);
    s.settle(&a);
    // Sin nada anterior no hay nada que enseñar.
    let other = Field {
        id: "e2".into(),
        ..field(&Source::Waiting, [0.0, 0.0], 4.0)
    };
    s.draw(&other);
    assert!(!s.fields.shows("e2") && s.fields.shows("e1"));
    // Se sigue ampliando mientras tanto.
    for width in [3.0, 1.0, 0.3] {
        let i = s.draw(&field(&Source::Waiting, [0.4, 0.1], width));
        assert!(s.fields.shows("e1") && is_opaque(&i), "{width}");
    }
    // Lejos de ella ya no se ve nada.
    s.draw(&field(&Source::Waiting, [9.0, 0.0], 0.3));
    assert!(!s.fields.shows("e1"));
    let raster = Source::Raster(Arc::new(Raster {
        size: [1, 1],
        rgba: vec![10, 20, 30, 255],
        range: [[0.0, 1.0], [-0.5, 0.5]],
    }));
    let i = s.draw(&field(&raster, [0.4, 0.1], 0.3));
    assert_eq!(i.rgba[..4], [10, 20, 30, 255]);
    // Al volver a la GPU, la suya sustituye a la de la CPU.
    assert!(s.settle(&a).rgba == exact(&a).rgba);
}
