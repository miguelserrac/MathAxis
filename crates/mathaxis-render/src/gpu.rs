//! Dibujo de una [`Scene`] en texturas propias con profundidad y MSAA 4×.

use crate::{
    camera::Eye,
    post::{Glass, Post, Shades},
    scene::{Cone, Floor, Grid, Item, Look, Scene, Seg, Shader, Shape, Vertex},
};
use bytemuck::{Pod, Zeroable};
use mathaxis_core::document::{Fill, MAX_CLIPS};
use mathaxis_geometry::net::Net;
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex,
    },
};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub(crate) const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(crate) const SAMPLES: u32 = 4;
/// Sombreadores compilados que se conservan.
const MAX_PIPELINES: usize = 48;

/// Esfuerzo por fotograma. Las cotas evitan que una expresión bloquee la GPU
/// el tiempo suficiente para que Windows reinicie el controlador.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// Escala de las texturas respecto al tamaño pedido.
    pub scale: f64,
    /// Instrucciones de sombreador admitidas en todo el fotograma.
    pub budget: f64,
    /// Celdas por lado en las superficies.
    pub cells: u32,
    /// Muestreo completo del contorno de las implícitas.
    pub fine: bool,
    /// Superficies transparentes, una detrás de otra, que se distinguen.
    pub layers: u32,
}

impl Quality {
    pub const STILL: Quality = Quality {
        scale: 1.0,
        budget: 2.4e10,
        cells: 224,
        fine: true,
        layers: 8,
    };
    pub const MOVING: Quality = Quality {
        scale: 1.0,
        budget: 4e9,
        cells: 128,
        fine: false,
        layers: 4,
    };
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    vp: [[f32; 4]; 4],
    eye: [f32; 4],
    forward: [f32; 4],
    center: [f32; 4],
    unit: [f32; 4],
    size: [f32; 4],
    viewport: [f32; 4],
    clip: [[f32; 4]; MAX_CLIPS + 1],
    counts: [f32; 4],
    tile: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Block {
    color: [f32; 4],
    dom: [f32; 4],
    grid: [f32; 4],
    levels: [f32; 4],
    flags: [f32; 4],
    vol_lo: [f32; 4],
    vol_hi: [f32; 4],
    params: [[f32; 4]; 16],
}

/// Bloque de las líneas, mallas y flechas.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PlaceBlock {
    offset: [f32; 4],
    scale: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FloorBlock {
    color: [f32; 4],
    plane: [f32; 4],
    step: [f32; 4],
    phase: [f32; 4],
}

struct Pipes {
    solid: wgpu::RenderPipeline,
    translucent: wgpu::RenderPipeline,
    /// Una muestra por píxel, para el movimiento. Solo en las implícitas.
    fast: Option<[wgpu::RenderPipeline; 2]>,
}

enum Slot {
    Pending,
    Ready(Arc<Pipes>, u64),
    Failed,
}

struct Targets {
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    out: wgpu::Texture,
    view: wgpu::TextureView,
    /// Solo existen mientras hacen falta.
    shades: Option<Shades>,
    glass: Option<Glass>,
}

struct Cached {
    buffer: wgpu::Buffer,
    index: Option<wgpu::Buffer>,
    count: u32,
    used: bool,
    /// Mantiene vivos los datos: su dirección es la clave.
    _keep: Box<dyn std::any::Any + Send + Sync>,
}

/// Sombreador y diseños de los pases opaco y transparente.
type Job = (Arc<Shader>, [wgpu::PipelineLayout; 2]);

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layouts: [wgpu::PipelineLayout; 2],
    post: Post,
    globals: wgpu::Buffer,
    globals_bind: wgpu::BindGroup,
    item_layout: wgpu::BindGroupLayout,
    blocks: wgpu::Buffer,
    blocks_bind: wgpu::BindGroup,
    stride: u32,
    capacity: u32,
    lines: wgpu::RenderPipeline,
    meshes: [wgpu::RenderPipeline; 2],
    cones: wgpu::RenderPipeline,
    floor: wgpu::RenderPipeline,
    /// Redes de celdas iguales, por su número en cada lado.
    grids: HashMap<u32, Grid>,
    pipes: HashMap<u64, Slot>,
    wanted: Arc<Mutex<HashSet<u64>>>,
    jobs: Sender<Job>,
    done: Receiver<(u64, Option<Pipes>)>,
    /// Última versión dibujable de cada objeto con sombreador propio.
    shown: HashMap<String, Item>,
    data: HashMap<usize, Cached>,
    targets: Option<Targets>,
    clock: u64,
}

fn blend() -> wgpu::BlendState {
    wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: [&str; 2],
    buffers: &[Option<wgpu::VertexBufferLayout>],
    topology: wgpu::PrimitiveTopology,
    cull: Option<wgpu::Face>,
    write: bool,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mathaxis 3d"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(entry[0]),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology,
            cull_mode: cull,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(write),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry[1]),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: FORMAT,
                // En una capa transparente solo cuenta lo más cercano.
                blend: (!entry[1].ends_with("peel")).then(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Vértices de la red del dominio de una superficie.
const NET: wgpu::VertexBufferLayout = wgpu::VertexBufferLayout {
    array_stride: 12,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &[wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    }],
};

fn compile(
    device: &wgpu::Device,
    layouts: &[wgpu::PipelineLayout; 2],
    s: &Shader,
) -> Option<Pipes> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = |src: String| {
        device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mathaxis expression"),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        })
    };
    let list = wgpu::PrimitiveTopology::TriangleList;
    let net: &[_] = if s.implicit { &[] } else { &[Some(NET)] };
    let pair = |m: &wgpu::ShaderModule, cull| {
        [(0, "fs"), (1, "fs_peel")]
            .map(|(k, fs)| pipeline(device, &layouts[k], m, ["vs", fs], net, list, cull, true))
    };
    let p = if s.implicit {
        let make = |sampling, input, index, spread| {
            let s = s.source.replace("SAMPLING", sampling);
            module(
                s.replace("SAMPLE_INPUT", input)
                    .replace("SAMPLE_INDEX", index)
                    .replace("SPREAD", spread),
            )
        };
        let fine = make(
            "sample",
            ", @builtin(sample_index) one: u32",
            "one",
            "false",
        );
        let fast = make("center", "", "0u", "true");
        // Solo las caras traseras: también se ve con la cámara dentro.
        let cull = Some(wgpu::Face::Front);
        let [solid, translucent] = pair(&fine, cull);
        Pipes {
            solid,
            translucent,
            fast: Some(pair(&fast, cull)),
        }
    } else {
        let [solid, translucent] = pair(&module(s.source.clone()), None);
        Pipes {
            solid,
            translucent,
            fast: None,
        }
    };
    match pollster::block_on(scope.pop()) {
        None => Some(p),
        Some(e) => {
            debug_assert!(false, "{e}");
            None
        }
    }
}

pub(crate) fn uniform_layout(
    device: &wgpu::Device,
    size: usize,
    dynamic: bool,
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mathaxis 3d"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: dynamic,
                min_binding_size: NonZeroU64::new(size as u64),
            },
            count: None,
        }],
    })
}

pub(crate) fn uniform(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    total: u64,
    size: usize,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mathaxis uniforms"),
        size: total,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mathaxis uniforms"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &buffer,
                offset: 0,
                size: NonZeroU64::new(size as u64),
            }),
        }],
    });
    (buffer, bind)
}

impl Renderer {
    /// `notify` se llama desde otro hilo cuando termina una compilación.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        notify: impl Fn() + Send + 'static,
    ) -> Renderer {
        let globals_layout = uniform_layout(device, size_of::<Globals>(), false);
        let item_layout = uniform_layout(device, size_of::<Block>(), true);
        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mathaxis 3d"),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let main = layout(&[Some(&globals_layout), Some(&item_layout)]);
        let post = Post::new(device);
        let groups = [&globals_layout, &item_layout, &post.depths].map(Some);
        let peel = layout(&groups);
        let align = device.limits().min_uniform_buffer_offset_alignment;
        let stride = (size_of::<Block>() as u32).next_multiple_of(align);
        let capacity = 16;
        let (globals, globals_bind) = uniform(
            device,
            &globals_layout,
            size_of::<Globals>() as u64,
            size_of::<Globals>(),
        );
        let (blocks, blocks_bind) = uniform(
            device,
            &item_layout,
            u64::from(stride * capacity),
            size_of::<Block>(),
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mathaxis basic"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/common.wgsl"),
                    include_str!("shaders/peel.wgsl"),
                    include_str!("shaders/basic.wgsl"),
                )
                .into(),
            ),
        });
        use wgpu::VertexFormat::{Float32, Float32x3, Uint32, Unorm8x4};
        let attr = |f: &[wgpu::VertexFormat]| -> Vec<wgpu::VertexAttribute> {
            let mut offset = 0;
            f.iter()
                .enumerate()
                .map(|(i, f)| {
                    let a = wgpu::VertexAttribute {
                        format: *f,
                        offset,
                        shader_location: i as u32,
                    };
                    offset += f.size();
                    a
                })
                .collect()
        };
        let buffer =
            |size: usize, mode, attributes: &[wgpu::VertexAttribute], e, topology, glass: bool| {
                pipeline(
                    device,
                    if glass { &peel } else { &main },
                    &module,
                    e,
                    &[Some(wgpu::VertexBufferLayout {
                        array_stride: size as u64,
                        step_mode: mode,
                        attributes,
                    })],
                    topology,
                    None,
                    true,
                )
            };
        let (inst, vert) = (wgpu::VertexStepMode::Instance, wgpu::VertexStepMode::Vertex);
        let (list, strip) = (
            wgpu::PrimitiveTopology::TriangleList,
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let seg = attr(&[Float32x3, Float32, Float32x3, Float32, Unorm8x4, Uint32]);
        let lines = buffer(
            size_of::<Seg>(),
            inst,
            &seg,
            ["vs_line", "fs_line"],
            strip,
            false,
        );
        let mesh = attr(&[Float32x3, Uint32, Float32x3, Unorm8x4]);
        let meshes = [false, true].map(|glass| {
            buffer(
                size_of::<Vertex>(),
                vert,
                &mesh,
                ["vs_mesh", if glass { "fs_mesh_peel" } else { "fs_mesh" }],
                list,
                glass,
            )
        });
        let cone = attr(&[Float32x3, Float32, Float32x3, Unorm8x4]);
        let cones = buffer(
            size_of::<Cone>(),
            inst,
            &cone,
            ["vs_cone", "fs_mesh"],
            list,
            false,
        );

        let source = concat!(
            include_str!("shaders/common.wgsl"),
            include_str!("shaders/floor.wgsl"),
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mathaxis floor"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let entry = ["vs_floor", "fs_floor"];
        let floor = pipeline(device, &main, &module, entry, &[], strip, None, false);

        let (jobs, rx) = channel::<Job>();
        let (tx, done) = channel();
        let wanted: Arc<Mutex<HashSet<u64>>> = Default::default();
        let (dev, want) = (device.clone(), wanted.clone());
        // Los compiladores de sombreadores usan mucha pila con expresiones largas.
        let worker = std::thread::Builder::new()
            .name("shaders".into())
            .stack_size(32 << 20)
            .spawn(move || {
                while let Ok((s, layouts)) = rx.recv() {
                    let live = want.lock().is_ok_and(|w| w.contains(&s.key));
                    if !live {
                        continue;
                    }
                    let run = std::panic::AssertUnwindSafe(|| compile(&dev, &layouts, &s));
                    let p = std::panic::catch_unwind(run).ok().flatten();
                    if tx.send((s.key, p)).is_err() {
                        break;
                    }
                    notify();
                }
            });
        // Sin el hilo, `send` falla y los objetos quedan como no compilados.
        drop(worker);
        Renderer {
            device: device.clone(),
            queue: queue.clone(),
            layouts: [main, peel],
            post,
            globals,
            globals_bind,
            item_layout,
            blocks,
            blocks_bind,
            stride,
            capacity,
            lines,
            meshes,
            cones,
            floor,
            grids: HashMap::new(),
            pipes: HashMap::new(),
            wanted,
            jobs,
            done,
            shown: HashMap::new(),
            data: HashMap::new(),
            targets: None,
            clock: 0,
        }
    }

    fn receive(&mut self, r: (u64, Option<Pipes>)) {
        let slot = match r.1 {
            Some(p) => Slot::Ready(Arc::new(p), self.clock),
            None => Slot::Failed,
        };
        if let Ok(mut w) = self.wanted.lock() {
            w.remove(&r.0);
        }
        self.pipes.insert(r.0, slot);
    }

    fn poll(&mut self) {
        while let Ok(r) = self.done.try_recv() {
            self.receive(r);
        }
    }

    /// Pide los sombreadores que falten. Devuelve cuántos están en curso.
    fn request(&mut self, scene: &Scene) -> usize {
        self.poll();
        let mut live = HashSet::new();
        for i in &scene.items {
            let (Shape::Surface { shader, .. } | Shape::Implicit { shader, .. }) = &i.shape else {
                continue;
            };
            if !self.pipes.contains_key(&shader.key) {
                if let Ok(mut w) = self.wanted.lock() {
                    w.insert(shader.key);
                }
                let ok = self
                    .jobs
                    .send((shader.clone(), self.layouts.clone()))
                    .is_ok();
                self.pipes
                    .insert(shader.key, if ok { Slot::Pending } else { Slot::Failed });
            }
            live.insert(shader.key);
        }
        // Lo que ya no hace falta se olvida antes de compilarlo.
        self.pipes
            .retain(|k, s| live.contains(k) || !matches!(s, Slot::Pending));
        if let Ok(mut w) = self.wanted.lock() {
            w.retain(|k| live.contains(k));
        }
        if self.pipes.len() > MAX_PIPELINES {
            let mut old: Vec<(u64, u64)> = self
                .pipes
                .iter()
                .filter(|(k, _)| !live.contains(k))
                .map(|(k, s)| match s {
                    Slot::Ready(_, t) => (*t, *k),
                    _ => (0, *k),
                })
                .collect();
            old.sort_unstable();
            for (_, k) in old.iter().take(self.pipes.len() - MAX_PIPELINES) {
                self.pipes.remove(k);
            }
        }
        live.iter()
            .filter(|k| matches!(self.pipes.get(k), Some(Slot::Pending)))
            .count()
    }

    /// Espera a que todos los sombreadores de la escena estén compilados.
    pub fn finish(&mut self, scene: &Scene) {
        while self.request(scene) > 0 {
            match self.done.recv() {
                Ok(r) => self.receive(r),
                Err(_) => break,
            }
        }
    }

    /// El sombreador no se pudo compilar y hay que recurrir a una malla.
    pub fn failed(&self, key: u64) -> bool {
        matches!(self.pipes.get(&key), Some(Slot::Failed))
    }

    pub fn pending(&self) -> bool {
        self.pipes.values().any(|s| matches!(s, Slot::Pending))
    }

    pub fn view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.view)
    }

    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.out)
    }

    /// Libera las texturas cuando la vista 3D no se ve.
    pub fn release(&mut self) {
        self.targets = None;
        self.data.clear();
    }

    fn resize(&mut self, size: [u32; 2]) -> bool {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let make = |format, samples, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("mathaxis 3d"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let rt = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let out = make(
            FORMAT,
            1,
            rt | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        self.targets = Some(Targets {
            size,
            color: make(FORMAT, SAMPLES, rt).create_view(&Default::default()),
            depth: make(DEPTH, SAMPLES, rt | wgpu::TextureUsages::TEXTURE_BINDING)
                .create_view(&Default::default()),
            view: out.create_view(&Default::default()),
            out,
            shades: None,
            glass: None,
        });
        true
    }

    fn vertex_data<T: Pod + Send + Sync>(
        device: &wgpu::Device,
        data: &mut HashMap<usize, Cached>,
        v: &Arc<Vec<T>>,
        index: Option<&Arc<Vec<u32>>>,
    ) -> usize {
        let key = Arc::as_ptr(v) as usize;
        if let Some(c) = data.get_mut(&key) {
            c.used = true;
            return key;
        }
        let buffer = |bytes: &[u8], usage| {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mathaxis geometry"),
                size: (bytes.len() as u64).next_multiple_of(4).max(4),
                usage,
                mapped_at_creation: true,
            });
            if let Ok(mut m) = b.slice(..).get_mapped_range_mut() {
                m.slice(..bytes.len()).copy_from_slice(bytes);
            }
            b.unmap();
            b
        };
        let c = Cached {
            buffer: buffer(bytemuck::cast_slice(v), wgpu::BufferUsages::VERTEX),
            index: index.map(|i| buffer(bytemuck::cast_slice(i), wgpu::BufferUsages::INDEX)),
            count: index.map_or(v.len(), |i| i.len()) as u32,
            used: true,
            _keep: Box::new((v.clone(), index.cloned())),
        };
        data.insert(key, c);
        key
    }

    /// Red de `n × n` celdas iguales.
    fn grid(&mut self, n: u32) -> Grid {
        if self.grids.len() > 8 {
            self.grids.clear();
        }
        let make = || Net::uniform(n as usize, n as usize).into();
        self.grids.entry(n).or_insert_with(make).clone()
    }

    /// Dibuja la escena en la textura propia. `pixels` es la escala de la
    /// pantalla: los grosores se dan en puntos. Devuelve `true` si la textura
    /// es nueva y hay que volver a registrarla.
    pub fn draw(&mut self, scene: &Scene, size: [u32; 2], pixels: f64, q: Quality) -> bool {
        let limit = self.device.limits().max_texture_dimension_2d;
        let size = size.map(|x| ((x as f64 * q.scale).round() as u32).clamp(1, limit));
        let part = [0, 0, size[0], size[1]];
        self.draw_part(scene, size, part, pixels * q.scale, q)
    }

    /// Dibuja en la textura solo la parte `[x, y, ancho, alto]` de una imagen de
    /// `size` píxeles. La esquina debe ser múltiplo de 4 para que las tramas de
    /// dos partes contiguas encajen.
    pub fn draw_part(
        &mut self,
        scene: &Scene,
        size: [u32; 2],
        part: [u32; 4],
        pixels: f64,
        q: Quality,
    ) -> bool {
        self.clock += 1;
        self.request(scene);
        let shown = [part[2], part[3]];
        let fresh = self.resize(shown);
        let eye = Eye::new(
            &scene.camera,
            &scene.bounds,
            scene.equal,
            scene.open,
            size.map(f64::from),
        );
        let v3 = |p: [f64; 3], w: f64| [p[0] as f32, p[1] as f32, p[2] as f32, w as f32];
        let mut clip = [[0.0; 4]; MAX_CLIPS + 1];
        let on = scene.clips.iter().filter(|c| c.enabled).take(clip.len());
        let mut clips = 0;
        for c in on {
            clip[clips] = v3(c.normal, c.offset);
            clips += 1;
        }
        let [w, h] = size.map(|x| x as f32);
        let [x, y, tw, th] = part.map(|x| x as f32);
        let tile = [
            w / tw,
            h / th,
            (w - 2.0 * x) / tw - 1.0,
            1.0 - (h - 2.0 * y) / th,
        ];
        let globals = Globals {
            vp: eye.matrix(),
            eye: v3(eye.from, eye.orthographic as u8 as f64),
            forward: v3(eye.forward, eye.depth_slope()),
            center: v3(eye.center, 0.0),
            unit: v3(eye.unit, 0.0),
            size: v3(eye.half, scene.lighting as u8 as f64),
            viewport: [
                size[0] as f32,
                size[1] as f32,
                pixels as f32,
                scene.dark as u8 as f32,
            ],
            clip,
            counts: [
                clips as f32,
                eye.scale_y() as f32,
                scene.open as u8 as f32,
                eye.zone() as f32,
            ],
            tile,
        };
        self.queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        // Objetos con sombreador: la versión nueva si está lista o la anterior.
        let mut items: Vec<Item> = Vec::new();
        let mut names = HashSet::new();
        for i in &scene.items {
            let key = match &i.shape {
                Shape::Surface { shader, .. } | Shape::Implicit { shader, .. } => shader.key,
                _ => {
                    items.push(i.clone());
                    continue;
                }
            };
            names.insert(i.id.clone());
            match self.pipes.get(&key) {
                Some(Slot::Ready(..)) => {
                    self.shown.insert(i.id.clone(), i.clone());
                    items.push(i.clone());
                }
                Some(Slot::Pending) => items.extend(self.shown.get(&i.id).cloned()),
                _ => {}
            }
        }
        self.shown.retain(|k, _| names.contains(k));

        // Reparto del esfuerzo entre las implícitas.
        let pixels_total = f64::from(size[0]) * f64::from(size[1]);
        let implicit_ops: f64 = items
            .iter()
            .map(|i| match &i.shape {
                Shape::Implicit { shader, .. } => shader.ops as f64 + 12.0,
                _ => 0.0,
            })
            .sum();
        // Los rayos cubren cerca de la mitad de la imagen y se detienen al tocar;
        // las capas transparentes siguen donde se quedó la anterior.
        let afford =
            |samples: f64| q.budget / (0.5 * pixels_total * samples * implicit_ops.max(1.0));
        let fine = q.fine && afford(f64::from(SAMPLES)) >= 140.0;
        let steps = afford(if fine { f64::from(SAMPLES) } else { 1.0 }).clamp(24.0, 420.0);

        struct Draw {
            pipes: Arc<Pipes>,
            offset: u32,
            /// Red de la superficie; sin ella, las caras de un volumen.
            net: Option<usize>,
            translucent: bool,
        }
        self.data.values_mut().for_each(|c| c.used = false);
        let mut draws: Vec<Draw> = Vec::new();
        let mut blocks: Vec<u8> = Vec::new();
        for i in &items {
            let (shader, params, look, dom, volume, net) = match &i.shape {
                Shape::Surface {
                    shader,
                    params,
                    dom,
                    volume,
                    look,
                    net,
                } => (shader, params, look, Some(dom), volume, net.as_ref()),
                Shape::Implicit {
                    shader,
                    params,
                    volume,
                    look,
                } => (shader, params, look, None, volume, None),
                _ => continue,
            };
            let clock = self.clock;
            let Some(Slot::Ready(p, used)) = self.pipes.get_mut(&shader.key) else {
                continue;
            };
            *used = clock;
            let pipes = p.clone();
            // El coste de los vértices también está acotado.
            // La zona de un objeto infinito es mayor que una caja.
            let most = f64::from(q.cells) * if i.fade { 1.5 } else { 1.0 };
            let cells = (q.budget / 40.0 / shader.ops.max(1) as f64)
                .sqrt()
                .min(most)
                .max(32.0) as u32;
            // Múltiplo de 32: los vértices no se deslizan al desplazar la vista.
            let cells = cells & !31;
            let cost = |n: &&Grid| (n.at.len() * shader.ops) as f64 <= q.budget / 40.0;
            let net = dom.is_some().then(|| {
                let g = net.filter(cost).cloned();
                let g = g.unwrap_or_else(|| self.grid(cells));
                Self::vertex_data(&self.device, &mut self.data, &g.at, Some(&g.index))
            });
            let offset = blocks.len() as u32;
            let b = block(look, params, dom, volume, cells, steps, &eye, i.fade);
            blocks.extend_from_slice(bytemuck::bytes_of(&b));
            blocks.resize((offset + self.stride) as usize, 0);
            draws.push(Draw {
                pipes,
                offset,
                net,
                translucent: look.fill != Fill::Solid,
            });
        }
        // Situación de cada objeto sin sombreador propio.
        let mut basic: Vec<(usize, u8, u32)> = Vec::new();
        let mut floors: Vec<u32> = Vec::new();
        for i in &items {
            let (dev, data) = (&self.device, &mut self.data);
            let drawn = match &i.shape {
                Shape::Lines(v) if !v.is_empty() => (Self::vertex_data(dev, data, v, None), 0),
                Shape::Cones(v) if !v.is_empty() => (Self::vertex_data(dev, data, v, None), 1),
                Shape::Mesh {
                    vertices,
                    indices,
                    translucent,
                } if !indices.is_empty() => {
                    let k = Self::vertex_data(dev, data, vertices, Some(indices));
                    (k, 2 + *translucent as u8)
                }
                Shape::Floor(f) => {
                    floors.push(blocks.len() as u32);
                    blocks.extend_from_slice(bytemuck::bytes_of(&floor_block(f)));
                    blocks.resize(blocks.len().next_multiple_of(self.stride as usize), 0);
                    continue;
                }
                _ => continue,
            };
            basic.push((drawn.0, drawn.1, blocks.len() as u32));
            let p = &i.place;
            let place = PlaceBlock {
                offset: v3(eye.to_norm(p.origin), i.fade as u8 as f64),
                scale: v3(std::array::from_fn(|k| p.unit[k] / eye.unit[k]), 0.0),
            };
            blocks.extend_from_slice(bytemuck::bytes_of(&place));
            blocks.resize(blocks.len().next_multiple_of(self.stride as usize), 0);
        }
        self.data.retain(|_, c| c.used);
        if blocks.len() as u32 > self.capacity * self.stride {
            self.capacity = (blocks.len() as u32 / self.stride).next_power_of_two();
            (self.blocks, self.blocks_bind) = uniform(
                &self.device,
                &self.item_layout,
                u64::from(self.capacity * self.stride),
                size_of::<Block>(),
            );
        }
        if !blocks.is_empty() {
            self.queue.write_buffer(&self.blocks, 0, &blocks);
        }
        let glass = draws.iter().any(|d| d.translucent) || basic.iter().any(|b| b.1 == 3);
        let solid = draws.iter().any(|d| !d.translucent) || basic.iter().any(|b| b.1 == 2);
        let shaded = scene.occlusion && solid;
        let Some(t) = &mut self.targets else {
            return fresh;
        };
        // Las texturas auxiliares solo ocupan memoria mientras se usan.
        if shaded != t.shades.is_some() {
            t.shades = shaded.then(|| self.post.shades(&self.device, shown));
        }
        if glass != t.glass.is_some() {
            t.glass = glass.then(|| self.post.glass(&self.device, shown, &t.depth));
        }
        let t = &*t;
        if shaded || glass {
            self.post.update(&self.queue, &eye, tile, shown);
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let special = |pass: &mut wgpu::RenderPass, translucent: bool| {
            for d in draws.iter().filter(|d| d.translucent == translucent) {
                let p = match (&d.pipes.fast, fine) {
                    (Some(f), false) => &f[translucent as usize],
                    _ if translucent => &d.pipes.translucent,
                    _ => &d.pipes.solid,
                };
                pass.set_pipeline(p);
                pass.set_bind_group(1, &self.blocks_bind, &[d.offset]);
                let Some(c) = d.net.and_then(|k| self.data.get(&k)) else {
                    pass.draw(0..36, 0..1);
                    continue;
                };
                if let Some(i) = &c.index {
                    pass.set_vertex_buffer(0, c.buffer.slice(..));
                    pass.set_index_buffer(i.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..c.count, 0, 0..1);
                }
            }
        };
        let simple = |pass: &mut wgpu::RenderPass, want: u8| {
            for (k, _, offset) in basic.iter().filter(|b| b.1 == want) {
                let Some(c) = self.data.get(k) else { continue };
                pass.set_bind_group(1, &self.blocks_bind, &[*offset]);
                pass.set_vertex_buffer(0, c.buffer.slice(..));
                match (want, &c.index) {
                    (0, _) => {
                        pass.set_pipeline(&self.lines);
                        pass.draw(0..4, 0..c.count);
                    }
                    (1, _) => {
                        pass.set_pipeline(&self.cones);
                        pass.draw(0..14 * 6, 0..c.count);
                    }
                    (m, Some(i)) => {
                        pass.set_pipeline(&self.meshes[(m == 3) as usize]);
                        pass.set_index_buffer(i.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..c.count, 0, 0..1);
                    }
                    _ => {}
                }
            }
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        let mut pass = target(
            &mut encoder,
            Some((&t.color, (!shaded).then_some(&t.view), clear)),
            (&t.depth, wgpu::LoadOp::Clear(1.0), shaded || glass),
        );
        pass.set_bind_group(0, &self.globals_bind, &[]);
        special(&mut pass, false);
        simple(&mut pass, 2);
        if let Some(s) = &t.shades {
            drop(pass);
            self.post.shade(&self.device, &mut encoder, &t.depth, s);
            pass = target(
                &mut encoder,
                Some((&t.color, Some(&t.view), wgpu::LoadOp::Load)),
                (&t.depth, wgpu::LoadOp::Load, glass),
            );
            self.post.multiply(&self.device, &mut pass, s);
            pass.set_bind_group(0, &self.globals_bind, &[]);
        }
        simple(&mut pass, 1);
        simple(&mut pass, 0);
        for offset in &floors {
            pass.set_pipeline(&self.floor);
            pass.set_bind_group(1, &self.blocks_bind, &[*offset]);
            pass.draw(0..4, 0..1);
        }
        drop(pass);
        if let Some(g) = &t.glass {
            // La primera capa no tiene ninguna delante.
            drop(target(
                &mut encoder,
                None,
                (&g.depth[1], wgpu::LoadOp::Clear(0.0), true),
            ));
            for k in 0..q.layers.max(1) as usize {
                let mut pass = target(
                    &mut encoder,
                    Some((&t.color, Some(&g.layer), clear)),
                    (&g.depth[k % 2], wgpu::LoadOp::Clear(1.0), true),
                );
                pass.set_bind_group(0, &self.globals_bind, &[]);
                pass.set_bind_group(2, g.bind(k), &[]);
                special(&mut pass, true);
                simple(&mut pass, 3);
                drop(pass);
                self.post.under(&self.device, &mut encoder, g, k == 0);
            }
            self.post.over(&self.device, &mut encoder, g, &t.view);
        }
        self.queue.submit([encoder.finish()]);
        fresh
    }
}

/// Imagen con varias muestras, donde se resuelve y cómo empieza.
type Onto<'a> = (
    &'a wgpu::TextureView,
    Option<&'a wgpu::TextureView>,
    wgpu::LoadOp<wgpu::Color>,
);

/// Pase con profundidad, que solo se conserva si se va a leer.
fn target<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    color: Option<Onto>,
    depth: (&wgpu::TextureView, wgpu::LoadOp<f32>, bool),
) -> wgpu::RenderPass<'a> {
    let keep = |yes| {
        if yes {
            wgpu::StoreOp::Store
        } else {
            wgpu::StoreOp::Discard
        }
    };
    let color = color.map(|(view, out, load)| wgpu::RenderPassColorAttachment {
        view,
        resolve_target: out,
        ops: wgpu::Operations {
            load,
            store: keep(out.is_none()),
        },
        depth_slice: None,
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("mathaxis 3d"),
        color_attachments: if color.is_some() {
            std::slice::from_ref(&color)
        } else {
            &[]
        },
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth.0,
            depth_ops: Some(wgpu::Operations {
                load: depth.1,
                store: keep(depth.2),
            }),
            stencil_ops: None,
        }),
        occlusion_query_set: None,
        timestamp_writes: None,
        multiview_mask: None,
    })
}

fn floor_block(f: &Floor) -> FloorBlock {
    let c = f.color.map(|x| f32::from(x) / 255.0);
    FloorBlock {
        color: [c[0], c[1], c[2], 1.0],
        plane: [f.axis as f32, f.at, f.radius, f.polar as u8 as f32],
        step: [f.step[0], f.step[1], f.ratio, 0.0],
        phase: [f.phase[0], f.phase[1], f.origin[0], f.origin[1]],
    }
}

#[allow(clippy::too_many_arguments)]
fn block(
    look: &Look,
    params: &[f32],
    dom: Option<&[[f64; 2]; 2]>,
    volume: &[[f64; 2]; 3],
    cells: u32,
    steps: f64,
    eye: &Eye,
    fade: bool,
) -> Block {
    let side = |s: usize, w: f64| {
        let q = eye.to_norm(std::array::from_fn(|k| volume[k][s]));
        let q = q.map(|x| x.clamp(-1e30, 1e30) as f32);
        [q[0], q[1], q[2], w as f32]
    };
    let c = look.color.map(|x| f32::from(x) / 255.0);
    let mut p = [[0.0; 4]; 16];
    for (i, v) in params.iter().enumerate().take(64) {
        p[i / 4][i % 4] = *v;
    }
    let d = dom.copied().unwrap_or_default();
    Block {
        color: [
            c[0],
            c[1],
            c[2],
            if look.fill == Fill::Translucent {
                look.opacity
            } else {
                1.0
            },
        ],
        dom: [
            d[0][0] as f32,
            d[0][1] as f32,
            d[1][0] as f32,
            d[1][1] as f32,
        ],
        grid: [cells as f32, cells as f32, look.mesh[0], look.mesh[1]],
        levels: [look.levels[0], look.levels[1], look.scale[0], look.scale[1]],
        flags: [
            look.fill as u8 as f32,
            look.map.map_or(0, |m| m.index() + 1) as f32,
            steps as f32,
            look.mesh[0],
        ],
        vol_lo: side(0, fade as u8 as f64),
        vol_hi: side(1, 0.0),
        params: p,
    }
}
