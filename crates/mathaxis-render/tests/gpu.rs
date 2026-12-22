//! El sombreador generado coincide con la CPU y la escena se dibuja bien.
//! Funciona con el adaptador por software.

use mathaxis_core::{
    document::{Bounds, Camera, ClipPlane, Fill},
    expr::Expr,
    model::{Kind, Model},
    parser::parse_expr,
    program::Program,
    Command, Session,
};
use mathaxis_geometry::surface::SurfaceProgram;
use mathaxis_render::{
    capture::{headless, read, Image},
    scene::{self, kind, Look},
    wgsl, Eye, Item, Quality, Renderer, Scene, Shader, Shape,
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
        by_height: false,
        mesh: [1.0, 1.0],
        levels: [0.0, 0.0],
    }
}

fn item(s: &str, look: Look) -> Item {
    let value = |_: &str| Some(1.5);
    let shape = match row(s) {
        Kind::Surface(f) => {
            let p = SurfaceProgram::new(&f).unwrap();
            let shader = Shader::surface(&p).unwrap();
            Shape::Surface {
                params: vec![1.5; shader.params.len()],
                shader: Arc::new(shader),
                dom: p.domain(&Bounds::default(), &value).unwrap(),
                look,
            }
        }
        Kind::Implicit { f, only, .. } => {
            let shader = Shader::implicit(&f, &only).unwrap();
            Shape::Implicit {
                params: vec![1.5; shader.params.len()],
                shader: Arc::new(shader),
                look,
            }
        }
        k => panic!("{k:?}"),
    };
    Item {
        id: s.into(),
        shape,
    }
}

fn scene(items: Vec<Item>) -> Scene {
    Scene {
        camera: Camera::default(),
        bounds: Bounds::default(),
        equal: false,
        lighting: true,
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
    let eye = Eye::new(&s.camera, &s.bounds, false, [N as f64; 2]);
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
    let eye = Eye::new(&s.camera, &s.bounds, false, [N as f64; 2]);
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
    let eye = Eye::new(&s.camera, &s.bounds, false, [N as f64; 2]);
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
            "altura",
            Look {
                by_height: true,
                ..look()
            },
        ),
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
        },
        Item {
            id: "l".into(),
            shape: Shape::Lines(Arc::new(l)),
        },
        Item {
            id: "c".into(),
            shape: Shape::Cones(Arc::new(vec![scene::Cone {
                base: [0.3, 0.0, 0.2],
                radius: 0.08,
                tip: [0.3, 0.0, 0.5],
                color: [123, 198, 126, 255],
            }])),
        },
    ];
    let i = draw("basicos", &scene(items));
    let eye = Eye::new(&Camera::default(), &Bounds::default(), false, [N as f64; 2]);
    let p = pixel(&i, eye.project_norm([0.0, 0.0, 0.6]).unwrap());
    assert!(p[3] == 255 && p[2] > p[0], "{p:?}");
    let p = pixel(&i, eye.project_norm([0.3, 0.0, 0.3]).unwrap());
    assert!(p[1] > p[0] && p[3] == 255, "{p:?}");
}

#[test]
fn rays_and_projection_are_inverse() {
    for (orthographic, equal) in [(false, false), (true, false), (false, true), (true, true)] {
        let c = Camera {
            orthographic,
            ..Default::default()
        };
        let b = Bounds {
            x: [0.0, 4.0],
            y: [-1.0, 1.0],
            z: [10.0, 50.0],
        };
        let e = Eye::new(&c, &b, equal, [640.0, 360.0]);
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
    assert!(Shader::implicit(&e, &[]).is_err());
}
