//! El sombreador generado coincide con la CPU y la escena se dibuja bien.
//! Funciona con el adaptador por software.

use mathaxis_core::{
    colormap::Colormap,
    document::{Bounds, Camera, ClipPlane, Fill},
    expr::Expr,
    model::{Kind, Model},
    parser::parse_expr,
    program::Program,
    Command, Session,
};
use mathaxis_geometry::{net::Net, surface::SurfaceProgram};
use mathaxis_render::{
    capture::{headless, read, Image},
    post::margin,
    scene::{self, kind, Look},
    wgsl, Eye, Item, Place, Quality, Renderer, Scene, Shader, Shape,
};
use std::sync::{Arc, OnceLock};

type Gpu = (wgpu::Device, wgpu::Queue);

fn gpu() -> &'static Gpu {
    static G: OnceLock<Gpu> = OnceLock::new();
    G.get_or_init(|| {
        let (_, d, q) = headless().expect("hace falta un adaptador, aunque sea por software");
        (d, q)
    })
}

/// Evalúa un programa de una salida en una rejilla dibujando en una textura.
fn on_gpu(p: &Program, params: &[f32], n: u32, range: f32) -> Vec<[f32; 4]> {
    let (device, queue) = gpu();
    let mut src = String::from(
        "struct Item { params: array<vec4f, 16> }
@group(0) @binding(0) var<uniform> item: Item;
var<private> o: array<f32, 1>;\n",
    );
    src += wgsl::HELPERS;
    src += &wgsl::function(p, "value", 1).unwrap();
    src += &format!(
        "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}}
@fragment fn fs(@builtin(position) at: vec4f) -> @location(0) vec4f {{
    let c = (at.xy / {n}.0 * 2.0 - 1.0) * {range:?};
    let ok = value(vec4f(c, 0.0, 0.0));
    return vec4f(o[0], select(0.0, 1.0, ok), c);
}}"
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let format = wgpu::TextureFormat::Rgba32Float;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let mut data = [0f32; 64];
    data[..params.len()].copy_from_slice(params);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&data));
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: n,
            height: n,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let view = texture.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: Default::default(),
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        if !params.is_empty() {
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            pass.set_bind_group(0, &bind, &[]);
        }
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
    let bytes = read(device, queue, &texture).unwrap();
    bytes
        .as_chunks::<16>()
        .0
        .iter()
        .map(|c| {
            std::array::from_fn(|k| f32::from_le_bytes(c[4 * k..4 * k + 4].try_into().unwrap()))
        })
        .collect()
}

#[test]
fn shader_matches_the_cpu() {
    let mut wrong = Vec::new();
    for (s, tol) in [
        ("a sin(x) cos(y) + b", 1e-5),
        ("x^2 - y^3 + x^7/100", 1e-5),
        ("tan(x) + atan(y) + atan2(y, x)", 1e-3),
        ("asin(x/3) + acos(y/3)", 1e-3),
        ("sinh(x) - cosh(y) + tanh(x y)", 1e-4),
        ("asinh(x) + acosh(y) + atanh(x/3)", 1e-3),
        ("exp(x) ln(y) + log(x+4) + log2(y+4)", 1e-4),
        ("sqrt(x) + cbrt(y) + nthroot(5, x)", 1e-4),
        ("x^(2/3) + y^(1/3) + x^(3/2)", 1e-4),
        ("abs(x)^a + 2^y", 1e-4),
        ("x^y", 1e-4),
        ("floor(x) + ceil(y) + round(1.7x) + sign(y)", 1e-6),
        (
            "min(x, y, 0.5) + max(x, 2y) + mod(x, 0.7) + clamp(y, -1, 1)",
            1e-5,
        ),
        ("gamma(x) / 10", 2e-3),
        ("erf(x) + erf(y/2)", 1e-5),
        ("1/x + 1/(y^2)", 1e-4),
        ("{x < 0: -x, 0 < x < 1: y, x^2}", 1e-6),
        ("x^2 {x^2 + y^2 < 4}", 1e-6),
        ("{sqrt(x) < 1: 1, 2}", 1e-6),
        ("factorial(x) + x^(-3)", 2e-3),
    ] {
        let e = parse_expr(s, &Default::default()).unwrap();
        let p = Program::one(&e, &["x", "y"]).unwrap();
        let params: Vec<f32> = p
            .params
            .iter()
            .map(|n| if &**n == "a" { 1.5 } else { -0.7 })
            .collect();
        let f64s: Vec<f64> = params.iter().map(|x| *x as f64).collect();
        let mut ev = mathaxis_core::program::Evaluator::new(&p, &f64s);
        let (mut bad, mut total, mut worst) = (0, 0, 0f64);
        for [v, ok, x, y] in on_gpu(&p, &params, 48, 3.1) {
            let c = ev.at(&[x as f64, y as f64]);
            total += 1;
            let error = (v as f64 - c).abs() / (1.0 + c.abs());
            if ok == 1.0 && c.abs() <= 1e3 {
                worst = worst.max(error);
            }
            let good = if c.is_nan() {
                ok == 0.0
            } else {
                ok == 1.0 && (error <= tol || c.abs() > 1e3)
            };
            bad += !good as usize;
        }
        // Junto a un salto, f32 y f64 pueden caer en lados distintos.
        if bad * 200 > total {
            wrong.push(format!("{s}: {bad} de {total}, error máximo {worst:.1e}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn row(s: &str) -> Kind {
    let mut d = Session::default();
    d.execute(Command::add(s), "").unwrap();
    let m = Model::build(d.doc());
    assert!(m.rows[0].error.is_none(), "{s}: {:?}", m.rows[0].error);
    m.rows[0].kind.clone()
}

fn look() -> Look {
    Look {
        color: [0xF5, 0x7C, 0x24],
        fill: Fill::Solid,
        opacity: 0.5,
        map: None,
        mesh: [1.0, 1.0],
        levels: [0.0, 0.0],
        scale: [-5.0, 5.0],
    }
}

/// Coordenadas normalizadas de la caja por defecto.
const BOX: Place = Place {
    origin: [0.0; 3],
    unit: [5.0; 3],
};

fn item(s: &str, look: Look) -> Item {
    let value = |_: &str| Some(1.5);
    let shape = match row(s) {
        Kind::Surface(f) => {
            let p = SurfaceProgram::new(&f).unwrap();
            let shader = Shader::surface(&p).unwrap();
            Shape::Surface {
                params: vec![1.5; shader.params.len()],
                shader: Arc::new(shader),
                dom: p
                    .domain(&Bounds::default().axes(), &Default::default(), &value)
                    .unwrap(),
                volume: [[f64::NEG_INFINITY, f64::INFINITY]; 3],
                look,
                net: None,
            }
        }
        Kind::Implicit { f, only, .. } => {
            let shader = Shader::implicit(&f, &only, None).unwrap();
            Shape::Implicit {
                params: vec![1.5; shader.params.len()],
                shader: Arc::new(shader),
                volume: [[-5.0, 5.0]; 3],
                look,
            }
        }
        k => panic!("{k:?}"),
    };
    Item {
        id: s.into(),
        shape,
        place: BOX,
        fade: false,
    }
}

fn scene(items: Vec<Item>) -> Scene {
    Scene {
        camera: Camera::default(),
        bounds: Bounds::default(),
        equal: false,
        open: false,
        lighting: true,
        occlusion: false,
        dark: true,
        clips: vec![],
        items,
    }
}

const N: u32 = 320;

fn draw(name: &str, s: &Scene) -> Image {
    let (d, q) = gpu();
    let mut r = Renderer::new(d, q, || {});
    r.finish(s);
    for i in &s.items {
        if let Shape::Surface { shader, .. } | Shape::Implicit { shader, .. } = &i.shape {
            assert!(!r.failed(shader.key), "{}", i.id);
        }
    }
    r.draw(s, [N, N], 1.0, Quality::STILL);
    let rgba = read(d, q, r.texture().unwrap()).unwrap();
    let i = Image::from_premultiplied(N, N, rgba);
    if let Some(dir) = std::env::var_os("MATHAXIS_CAPTURES") {
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{name}.png")),
            i.png().unwrap(),
        )
        .unwrap();
    }
    i
}

fn pixel(i: &Image, p: [f64; 2]) -> [u8; 4] {
    let k = ((p[1] as u32 * i.width + p[0] as u32) * 4) as usize;
    i.rgba[k..k + 4].try_into().unwrap()
}

fn covered(i: &Image) -> f64 {
    i.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 128)
        .count() as f64
        / (N * N) as f64
}

#[test]
fn surfaces_are_drawn_where_they_are() {
    let s = scene(vec![item("z = a sin(x) cos(y)", look())]);
    let i = draw("superficie", &s);
    let eye = Eye::new(&s.camera, &s.bounds, false, false, [N as f64; 2]);
    // La superficie cubre sus propios puntos y no lo que queda encima.
    for (x, y) in [(0.0, 0.0), (1.5, 0.3), (-2.0, 3.0), (4.0, -4.0)] {
        let z = 1.5 * f64::sin(x) * f64::cos(y);
        assert!(
            pixel(&i, eye.project([x, y, z]).unwrap())[3] > 128,
            "{x} {y}"
        );
    }
    assert_eq!(pixel(&i, eye.project([-4.0, 4.0, 4.9]).unwrap())[3], 0);
    let c = covered(&i);
    assert!((0.1..0.6).contains(&c), "{c}");
}

#[test]
fn domains_poles_and_clips() {
    let whole = covered(&draw("plano", &scene(vec![item("z = 0 x", look())])));
    let half = covered(&draw(
        "restriccion",
        &scene(vec![item("z = 0 x {x < 0}", look())]),
    ));
    assert!(half < 0.75 * whole && half > 0.25 * whole);
    // Sin pared falsa en el polo ni en los saltos: a través se ve el fondo.
    let mut s = scene(vec![item("z = 1/x", look())]);
    s.camera = Camera {
        yaw: -90.0,
        pitch: 0.0,
        ..Default::default()
    };
    let i = draw("polo", &s);
    let eye = Eye::new(&s.camera, &s.bounds, false, false, [N as f64; 2]);
    assert_eq!(pixel(&i, eye.project([0.0, -3.0, 0.0]).unwrap())[3], 0);
    assert_eq!(pixel(&i, eye.project([0.0, -3.0, 4.0]).unwrap())[3], 0);
    let i = draw(
        "escalon",
        &scene(vec![item(
            "z = floor(x)",
            Look {
                mesh: [0.0; 2],
                ..look()
            },
        )]),
    );
    assert!(covered(&i) > 0.04);
    let mut s = scene(vec![item("z = floor(x)", look())]);
    s.camera.pitch = 0.0;
    s.camera.yaw = -90.0;
    // De frente, los escalones son líneas: sin paredes no se ve casi nada.
    let c = covered(&draw("escalon-frente", &s));
    assert!(c < 0.05, "{c}");
    let mut s = scene(vec![item("z = 0 x", look())]);
    s.clips.push(ClipPlane {
        enabled: true,
        normal: [1.0, 0.0, 0.0],
        offset: 0.0,
    });
    assert!((covered(&draw("corte", &s)) - half).abs() < 0.01);
}

#[test]
fn implicit_surfaces_and_occlusion() {
    let s = scene(vec![item("x^2 + y^2 + z^2 = 9", look())]);
    let i = draw("esfera", &s);
    let eye = Eye::new(&s.camera, &s.bounds, false, false, [N as f64; 2]);
    let c = eye.project([0.0; 3]).unwrap();
    assert_eq!(pixel(&i, c)[3], 255);
    // Radio aparente de una esfera en perspectiva.
    let r = 0.6
        / (Camera::default().distance.powi(2) - 0.36).sqrt()
        / mathaxis_render::camera::HALF_FOV.tan()
        * N as f64
        / 2.0;
    let want = std::f64::consts::PI * r * r / (N * N) as f64;
    assert!(
        (covered(&i) - want).abs() < 0.02 * want,
        "{} {want}",
        covered(&i)
    );
    // Una línea por el centro queda oculta dentro y se ve fuera.
    let mut s = s;
    s.items.push(Item {
        id: "l".into(),
        shape: Shape::Lines(Arc::new(vec![scene::Seg {
            a: [0.0, 0.0, -1.0],
            width: 6.0,
            b: [0.0, 0.0, 1.0],
            along: 0.0,
            color: [0, 0, 255, 255],
            kind: 0,
        }])),
        place: BOX,
        fade: false,
    });
    let i = draw("esfera-eje", &s);
    let blue = |p: [u8; 4]| p[2] > 200 && p[0] < 60;
    assert!(!blue(pixel(&i, eye.project([0.0, 0.0, 1.0]).unwrap())));
    assert!(blue(pixel(&i, eye.project([0.0, 0.0, 4.5]).unwrap())));
    let g = Look {
        fill: Fill::Translucent,
        ..look()
    };
    let i = draw(
        "giroide",
        &scene(vec![item(
            "sin(x)cos(y) + sin(y)cos(z) + sin(z)cos(x) = 0",
            g,
        )]),
    );
    assert!(covered(&i) > 0.2);
    // El polo de una implícita no se dibuja como superficie.
    assert_eq!(
        covered(&draw(
            "implicita-polo",
            &scene(vec![item("1/(x+y+z-0.3) = 0", look())])
        )),
        0.0
    );
}

#[test]
fn styles_change_the_picture() {
    let base = draw("base", &scene(vec![item("z = x^2/5 - y^2/5", look())]));
    for (n, l) in [
        (
            "niveles",
            Look {
                levels: [0.5, 0.0],
                ..look()
            },
        ),
        (
            "translucida",
            Look {
                fill: Fill::Translucent,
                ..look()
            },
        ),
        (
            "malla",
            Look {
                fill: Fill::Mesh,
                ..look()
            },
        ),
    ] {
        assert_ne!(
            draw(n, &scene(vec![item("z = x^2/5 - y^2/5", l)])),
            base,
            "{n}"
        );
        let _ = draw(
            &format!("{n}-implicita"),
            &scene(vec![item("x^2 + y^2 + z^2/4 = 4", l)]),
        );
    }
}

#[test]
fn basic_shapes() {
    let n = |p: [f64; 3]| p;
    let m = mathaxis_geometry::Mesh {
        points: vec![
            [-0.8, -0.8, 0.0],
            [0.8, -0.8, 0.0],
            [0.8, 0.8, 0.0],
            [-0.8, 0.8, 0.0],
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        ..Default::default()
    };
    let mut l = Vec::new();
    let c: Vec<[f32; 3]> = (0..200)
        .map(|i| {
            let t = i as f32 * 0.1;
            [0.7 * t.cos(), 0.7 * t.sin(), t / 10.0 - 1.0]
        })
        .collect();
    scene::polyline(&mut l, &c, 3.0, [255, 255, 255, 255], kind::DASHED);
    l.push(scene::point(
        [0.0, 0.0, 0.6],
        14.0,
        [90, 169, 230, 255],
        kind::BALL,
    ));
    let items = vec![
        Item {
            id: "m".into(),
            shape: scene::mesh_shape(&m, &n, [90, 169, 230, 120], 2),
            place: BOX,
            fade: false,
        },
        Item {
            id: "l".into(),
            shape: Shape::Lines(Arc::new(l)),
            place: BOX,
            fade: false,
        },
        Item {
            id: "c".into(),
            shape: Shape::Cones(Arc::new(vec![scene::Cone {
                from: [0.3, 0.0, -0.3],
                head: 0.3,
                tip: [0.3, 0.0, 0.5],
                color: [123, 198, 126, 255],
            }])),
            place: BOX,
            fade: false,
        },
    ];
    let i = draw("basicos", &scene(items));
    let eye = Eye::new(
        &Camera::default(),
        &Bounds::default(),
        false,
        false,
        [N as f64; 2],
    );
    let p = pixel(&i, eye.project_norm([0.0, 0.0, 0.6]).unwrap());
    assert!(p[3] == 255 && p[2] > p[0], "{p:?}");
    let p = pixel(&i, eye.project_norm([0.3, 0.0, 0.3]).unwrap());
    assert!(p[1] > p[0] && p[3] == 255, "{p:?}");
}

/// Rectángulo que ocupa lo dibujado, en píxeles.
fn span(i: &Image) -> [u32; 4] {
    let mut r = [N, N, 0, 0];
    for (k, p) in i.rgba.as_chunks::<4>().0.iter().enumerate() {
        if p[3] > 0 {
            let (x, y) = (k as u32 % N, k as u32 / N);
            r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
        }
    }
    r
}

#[test]
fn nothing_is_cut_without_a_box() {
    let place = |s: &Scene| {
        Place::of(&Eye::new(
            &s.camera,
            &s.bounds,
            false,
            s.open,
            [N as f64; 2],
        ))
    };
    for (orthographic, zoom) in [(false, 1.0), (true, 1.0), (false, 1e6), (false, 1e-6)] {
        // La misma esfera a cualquier escala da la misma imagen.
        let r2 = format!("x^2 + y^2 + z^2 = 400*{zoom}^2");
        let mut i = item(&r2, look());
        if let Shape::Implicit { volume, look, .. } = &mut i.shape {
            *volume = [[-20.4 * zoom, 20.4 * zoom]; 3];
            look.mesh = [0.0; 2];
        }
        let mut s = scene(vec![i]);
        s.open = true;
        s.camera.orthographic = orthographic;
        s.camera.distance = 6.4 * 5.0 * zoom;
        let img = draw(&format!("abierta-{orthographic}-{zoom}"), &s);
        let r = span(&img);
        assert!(
            r[0] > 4 && r[1] > 4 && r[2] < N - 5 && r[3] < N - 5,
            "{r:?}"
        );
        let wide = (r[2] - r[0]) as f64 / N as f64;
        assert!((0.38..0.5).contains(&wide), "{wide}");
        // Una línea con las mismas coordenadas propias se ve igual.
        let p = place(&s);
        let end = p.local([20.0 * zoom, 0.0, 0.0]).map(|x| x as f32);
        s.items = vec![Item {
            id: "l".into(),
            shape: Shape::Lines(Arc::new(vec![scene::Seg {
                a: end.map(|x| -x),
                width: 3.0,
                b: end,
                along: 0.0,
                color: [255; 4],
                kind: 0,
            }])),
            place: p,
            fade: false,
        }];
        assert!(covered(&draw("abierta-linea", &s)) > 0.003);
    }
    // Lo infinito llena la vista y se apaga antes de acabarse, a dos escalas.
    for zoom in [1.0, 10.0] {
        let mut s = scene(vec![]);
        s.open = true;
        s.camera.distance *= zoom;
        let eye = Eye::new(&s.camera, &s.bounds, false, true, [N as f64; 2]);
        let r = eye.zone() * 5.0 * zoom;
        let mut a = item("z = a sin(x) cos(y)", look());
        a.fade = true;
        if let Shape::Surface { dom, .. } = &mut a.shape {
            *dom = [[-r, r]; 2];
        }
        let mut b = item("x + 0 z = 0", look());
        b.fade = true;
        if let Shape::Implicit { volume, .. } = &mut b.shape {
            *volume = [[-r, r]; 3];
        }
        for (n, i) in [("superficie", a), ("plano", b)] {
            s.items = vec![i];
            let c = covered(&draw(&format!("infinita-{n}-{zoom}"), &s));
            assert!(c > 0.35, "{n} {zoom}: {c}");
        }
    }
}

#[test]
fn a_frame_leaves_a_margin() {
    let corners: Vec<[f64; 3]> = (0..8)
        .map(|i| {
            [
                [-3.0, 3.0][i & 1],
                [-0.2, 0.2][i >> 1 & 1],
                [-1.0, 1.0][i >> 2],
            ]
        })
        .collect();
    for orthographic in [false, true] {
        for (yaw, pitch) in [(0.0, 0.0), (-90.0, 0.0), (-52.0, 27.0), (30.0, 90.0)] {
            let mut c = Camera {
                yaw,
                pitch,
                orthographic,
                ..Default::default()
            };
            let b = Bounds::default();
            let size = [640.0, 400.0];
            let e = Eye::new(&c, &b, false, true, size);
            c.distance = 6.4 * e.frame(&corners) / 5.0;
            let e = Eye::new(&c, &b, false, true, size);
            let at: Vec<[f64; 2]> = corners.iter().map(|p| e.project(*p).unwrap()).collect();
            let worst = at
                .iter()
                .flat_map(|p| (0..2).map(|k| (p[k] / size[k] - 0.5).abs() * 2.0))
                .fold(0.0, f64::max);
            assert!((worst - 0.86).abs() < 1e-6, "{yaw} {pitch}: {worst}");
        }
    }
}

#[test]
fn rays_and_projection_are_inverse() {
    for i in 0..8 {
        let (orthographic, equal, open) = (i & 1 > 0, i & 2 > 0, i & 4 > 0);
        let c = Camera {
            orthographic,
            ..Default::default()
        };
        let b = Bounds {
            x: [0.0, 4.0],
            y: [-1.0, 1.0],
            z: [10.0, 50.0],
        };
        let e = Eye::new(&c, &b, equal, open, [640.0, 360.0]);
        let p = [1.0, 0.3, 22.0];
        let r = e.ray(e.project(p).unwrap());
        // Distancia normalizada del punto al rayo.
        let (a, d) = (e.to_norm(r.at(0.0)), e.to_norm(r.at(1.0)));
        let dir = mathaxis_geometry::mesh::unit(mathaxis_geometry::mesh::sub(d, a));
        let v = mathaxis_geometry::mesh::sub(e.to_norm(p), a);
        let x = mathaxis_geometry::mesh::cross(v, dir);
        assert!(mathaxis_geometry::mesh::dot(x, x).sqrt() < 1e-9);
    }
}

#[test]
fn huge_expressions_are_refused_not_crashed() {
    let long = (0..330)
        .map(|i| format!("sin({i}x+y)"))
        .collect::<Vec<_>>()
        .join("+");
    let e: Expr = parse_expr(&long, &Default::default()).unwrap();
    assert!(Shader::implicit(&e, &[], None).is_err());
}

/// Cristal de un color con la mitad de opacidad, sin luces ni malla.
fn glass(color: [u8; 3]) -> Look {
    Look {
        color,
        fill: Fill::Translucent,
        mesh: [0.0; 2],
        ..look()
    }
}

const RED: [u8; 3] = [240, 30, 30];
const BLUE: [u8; 3] = [30, 60, 240];

#[test]
fn crossing_glass_does_not_depend_on_the_order() {
    // Dos planos que se cruzan, uno por triángulos y otro por rayos.
    let make = || {
        let a = item("z = x", glass(RED));
        let b = item("z + x = 0", glass(BLUE));
        let ball = item("x^2 + y^2 + z^2 = 9", glass([20, 200, 60]));
        (a, b, ball)
    };
    let shot = |name: &str, items: Vec<Item>| {
        let mut s = scene(items);
        s.lighting = false;
        draw(name, &s)
    };
    let (a, b, c) = make();
    let one = shot("cristal-1", vec![a, b, c]);
    let (a, b, c) = make();
    let two = shot("cristal-2", vec![c, b, a]);
    let differ = one
        .rgba
        .iter()
        .zip(&two.rgba)
        .filter(|(a, b)| a.abs_diff(**b) > 1);
    assert_eq!(differ.count(), 0);

    // Se mira de frente: a cada lado del cruce domina el que queda delante.
    let front = |x: f64, items: Vec<Item>| {
        let mut s = scene(items);
        s.lighting = false;
        s.camera = Camera {
            yaw: -90.0,
            pitch: 80.0,
            ..s.camera
        };
        let i = draw("cristal-frente", &s);
        let eye = Eye::new(&s.camera, &s.bounds, false, false, [N as f64; 2]);
        // Entre los dos planos, sobre la vertical del punto.
        pixel(&i, eye.project([x, 0.0, 0.0]).unwrap())
    };
    let pair = || vec![item("z = x", glass(RED)), item("z + x = 0", glass(BLUE))];
    let right = front(3.0, pair());
    let left = front(-3.0, pair());
    assert!(right[0] > right[2] + 40, "delante el rojo: {right:?}");
    assert!(left[2] > left[0] + 40, "delante el azul: {left:?}");
    // Dos capas de opacidad 0,5: queda pasar un cuarto de la luz.
    for p in [right, left] {
        assert!((180..=230).contains(&p[3]), "{p:?}");
    }
}

#[test]
fn every_layer_of_one_surface_is_seen() {
    // Una esfera de cristal tiene dos capas; detrás, una sólida tapa la segunda.
    let ball = || item("x^2 + y^2 + z^2 = 4", glass(RED));
    let center = |items: Vec<Item>| {
        let mut s = scene(items);
        s.lighting = false;
        let i = draw("capas", &s);
        pixel(&i, [N as f64 / 2.0; 2])
    };
    let two = center(vec![ball()]);
    assert!((180..=205).contains(&two[3]), "{two:?}");
    let more = center(vec![ball(), item("x^2 + y^2 + z^2 = 9", glass(RED))]);
    assert!((235..=246).contains(&more[3]), "{more:?}");
    let core = Look {
        color: BLUE,
        mesh: [0.0; 2],
        ..look()
    };
    let solid = center(vec![ball(), item("x^2 + y^2 + z^2 = 1", core)]);
    assert_eq!(solid[3], 255);
    let half = |a: u8, b: u8| (u16::from(a) + u16::from(b)) / 2;
    assert!(
        u16::from(solid[0]).abs_diff(half(RED[0], BLUE[0])) < 14,
        "{solid:?}"
    );
    assert!(
        u16::from(solid[2]).abs_diff(half(RED[2], BLUE[2])) < 14,
        "{solid:?}"
    );
}

#[test]
fn tiles_match_the_whole_picture() {
    let (d, q) = gpu();
    let mut s = scene(vec![
        item("z = sin(x) cos(y)", look()),
        item("x^2 + y^2 + z^2 = 6", glass(BLUE)),
        item("z = -2 + x/9", look()),
    ]);
    s.open = true;
    s.occlusion = true;
    let mut r = Renderer::new(d, q, || {});
    r.finish(&s);
    let size = [N, N];
    let mut shoot = |part: [u32; 4]| {
        r.draw_part(&s, size, part, 1.0, Quality::STILL);
        read(d, q, r.texture().unwrap()).unwrap()
    };
    let whole = shoot([0, 0, N, N]);
    let m = margin(N);
    let (x, y, w, h) = (96u32, 128u32, 100u32, 90u32);
    let part = [x - m, y - m, w + 2 * m, h + 2 * m];
    let tile = shoot(part);
    let mut worst = 0;
    let mut sum = 0u64;
    for j in 0..h {
        for i in 0..w {
            let a = ((y + j) * N + x + i) as usize * 4;
            let b = ((m + j) * part[2] + m + i) as usize * 4;
            for k in 0..4 {
                let e = whole[a + k].abs_diff(tile[b + k]);
                worst = worst.max(e);
                sum += u64::from(e);
            }
        }
    }
    let mean = sum as f64 / f64::from(w * h * 4);
    assert!(mean < 0.25, "media {mean}, máxima {worst}");
}

#[test]
fn shadows_gather_where_surfaces_meet() {
    let make = |occlusion| {
        let flat = Look {
            color: [200; 3],
            mesh: [0.0; 2],
            ..look()
        };
        let mut s = scene(vec![
            item("z = 0", flat),
            item("x^2 + y^2 + (z-1)^2 = 1", flat),
        ]);
        s.lighting = false;
        s.occlusion = occlusion;
        (
            draw(if occlusion { "sombras" } else { "sin-sombras" }, &s),
            s,
        )
    };
    let (on, s) = make(true);
    let (off, _) = make(false);
    let eye = Eye::new(&s.camera, &s.bounds, false, false, [N as f64; 2]);
    let at = |i: &Image, p: [f64; 3]| i32::from(pixel(i, eye.project(p).unwrap())[0]);
    // Junto al apoyo, a los lados de la esfera, y lejos de ella.
    let near = [[0.75, -0.75, 0.0], [1.0, -0.4, 0.0], [0.4, -1.0, 0.0]];
    let drop = near.map(|p| at(&off, p) - at(&on, p));
    assert!(drop.iter().any(|d| *d > 14), "{drop:?}");
    let far = at(&off, [3.8, -3.8, 0.0]) - at(&on, [3.8, -3.8, 0.0]);
    assert!(far <= 3, "{far}");
    // El fondo sigue transparente.
    assert_eq!(
        on.rgba
            .iter()
            .skip(3)
            .step_by(4)
            .map(|a| *a as u64)
            .sum::<u64>(),
        off.rgba
            .iter()
            .skip(3)
            .step_by(4)
            .map(|a| *a as u64)
            .sum::<u64>()
    );
}

#[test]
fn colors_follow_the_expression() {
    let map = Colormap::Viridis;
    let paint = Look {
        map: Some(map),
        mesh: [0.0; 2],
        scale: [-5.0, 5.0],
        ..look()
    };
    let x = parse_expr("x", &Default::default()).unwrap();
    let Kind::Surface(f) = row("z = 0*y") else {
        panic!()
    };
    let p = SurfaceProgram::painted(&f, Some(&x)).unwrap();
    let dom = [[-5.0, 5.0]; 2];
    let net = Net::adapt(&p.prog.bind(&|_| None), dom, [5.0; 3], 32, 2, 1e-3, 5000);
    let flat = Item {
        id: "a".into(),
        shape: Shape::Surface {
            shader: Arc::new(Shader::surface(&p).unwrap()),
            params: vec![],
            dom,
            volume: [[f64::NEG_INFINITY, f64::INFINITY]; 3],
            look: paint,
            net: Some(net.into()),
        },
        place: BOX,
        fade: false,
    };
    let Kind::Implicit { f, only, .. } = row("x^2 + y^2 + z^2 = 4") else {
        panic!()
    };
    let ball = Item {
        id: "b".into(),
        shape: Shape::Implicit {
            shader: Arc::new(Shader::implicit(&f, &only, Some(&x)).unwrap()),
            params: vec![],
            volume: [[-5.0, 5.0]; 3],
            look: paint,
        },
        ..flat.clone()
    };
    for (name, i, points) in [
        (
            "color-plano",
            flat,
            [[-4.0, 0.0, 0.0], [0.3, 1.0, 0.0], [4.0, -2.0, 0.0]],
        ),
        (
            "color-esfera",
            ball,
            [[1.0, -1.0, 2f64.sqrt()], [0.0, -2.0, 0.0], [1.6, 0.0, 1.2]],
        ),
    ] {
        let mut s = scene(vec![i]);
        s.lighting = false;
        let i = draw(name, &s);
        let eye = Eye::new(&s.camera, &s.bounds, false, false, [N as f64; 2]);
        for q in points {
            let got = pixel(&i, eye.project(q).unwrap());
            let want = map.rgb((q[0] + 5.0) / 10.0);
            assert!(
                (0..3).all(|k| got[k].abs_diff(want[k]) < 8),
                "{name} {q:?}: {got:?} {want:?}"
            );
        }
    }
}
