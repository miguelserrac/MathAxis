//! Dibujo de una [`Scene`] en texturas propias con profundidad y MSAA 4×.

use crate::{
    camera::Eye,
    scene::{Cone, Item, Look, Scene, Seg, Shader, Shape, Vertex},
};
use bytemuck::{Pod, Zeroable};
use mathaxis_core::document::Fill;
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex,
    },
};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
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
}

impl Quality {
    pub const STILL: Quality = Quality {
        scale: 1.0,
        budget: 2.4e10,
        cells: 224,
        fine: true,
    };
    pub const MOVING: Quality = Quality {
        scale: 1.0,
        budget: 4e9,
        cells: 128,
        fine: false,
    };
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    vp: [[f32; 4]; 4],
    eye: [f32; 4],
    forward: [f32; 4],
    lo: [f32; 4],
    hi: [f32; 4],
    size: [f32; 4],
    viewport: [f32; 4],
    clip: [[f32; 4]; 3],
    counts: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Block {
    color: [f32; 4],
    dom: [f32; 4],
    grid: [f32; 4],
    levels: [f32; 4],
    flags: [f32; 4],
    params: [[f32; 4]; 16],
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
}

struct Cached {
    buffer: wgpu::Buffer,
    index: Option<wgpu::Buffer>,
    count: u32,
    used: bool,
    /// Mantiene vivos los datos: su dirección es la clave.
    _keep: Box<dyn std::any::Any + Send + Sync>,
}

type Job = (Arc<Shader>, wgpu::PipelineLayout);

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::PipelineLayout,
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
    grids: HashMap<[u32; 2], (wgpu::Buffer, u32)>,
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
                blend: Some(blend()),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn compile(device: &wgpu::Device, layout: &wgpu::PipelineLayout, s: &Shader) -> Option<Pipes> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = |src: String| {
        device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mathaxis expression"),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        })
    };
    let entry = ["vs", "fs"];
    let list = wgpu::PrimitiveTopology::TriangleList;
    let pair = |m: &wgpu::ShaderModule, cull| {
        [true, false].map(|w| pipeline(device, layout, m, entry, &[], list, cull, w))
    };
    let p = if s.implicit {
        let fine = module(s.source.replace("SAMPLING", "sample"));
        let fast = module(s.source.replace("SAMPLING", "center"));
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

fn uniform_layout(device: &wgpu::Device, size: usize, dynamic: bool) -> wgpu::BindGroupLayout {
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

fn uniform(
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
        let basic_layout = layout(&[Some(&globals_layout)]);
        let main = layout(&[Some(&globals_layout), Some(&item_layout)]);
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
                    include_str!("shaders/basic.wgsl")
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
            |size: usize, mode, attributes: &[wgpu::VertexAttribute], e, topology, write| {
                pipeline(
                    device,
                    &basic_layout,
                    &module,
                    e,
                    &[Some(wgpu::VertexBufferLayout {
                        array_stride: size as u64,
                        step_mode: mode,
                        attributes,
                    })],
                    topology,
                    None,
                    write,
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
            true,
        );
        let mesh = attr(&[Float32x3, Uint32, Float32x3, Unorm8x4]);
        let meshes = [true, false].map(|w| {
            buffer(
                size_of::<Vertex>(),
                vert,
                &mesh,
                ["vs_mesh", "fs_mesh"],
                list,
                w,
            )
        });
        let cone = attr(&[Float32x3, Float32, Float32x3, Unorm8x4]);
        let cones = buffer(
            size_of::<Cone>(),
            inst,
            &cone,
            ["vs_cone", "fs_mesh"],
            list,
            true,
        );

        let (jobs, rx) = channel::<Job>();
        let (tx, done) = channel();
        let wanted: Arc<Mutex<HashSet<u64>>> = Default::default();
        let (dev, want) = (device.clone(), wanted.clone());
        // Los compiladores de sombreadores usan mucha pila con expresiones largas.
        let worker = std::thread::Builder::new()
            .name("shaders".into())
            .stack_size(32 << 20)
            .spawn(move || {
                while let Ok((s, layout)) = rx.recv() {
                    let live = want.lock().is_ok_and(|w| w.contains(&s.key));
                    if !live {
                        continue;
                    }
                    let run = std::panic::AssertUnwindSafe(|| compile(&dev, &layout, &s));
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
            layout: main,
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
                    .send((shader.clone(), self.layout.clone()))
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
            depth: make(DEPTH, SAMPLES, rt).create_view(&Default::default()),
            view: out.create_view(&Default::default()),
            out,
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

    fn grid(&mut self, n: [u32; 2]) {
        if self.grids.contains_key(&n) {
            return;
        }
        if self.grids.len() > 8 {
            self.grids.clear();
        }
        let mut idx: Vec<u32> = Vec::with_capacity((n[0] * n[1] * 6) as usize);
        for j in 0..n[1] {
            for i in 0..n[0] {
                let a = j * (n[0] + 1) + i;
                let b = a + n[0] + 1;
                idx.extend([a, a + 1, b + 1, a, b + 1, b]);
            }
        }
        let b = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mathaxis grid"),
            size: idx.len() as u64 * 4,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&b, 0, bytemuck::cast_slice(&idx));
        self.grids.insert(n, (b, idx.len() as u32));
    }

    /// Dibuja la escena en la textura propia. `pixels` es la escala de la
    /// pantalla: los grosores se dan en puntos. Devuelve `true` si la textura
    /// es nueva y hay que volver a registrarla.
    pub fn draw(&mut self, scene: &Scene, size: [u32; 2], pixels: f64, q: Quality) -> bool {
        self.clock += 1;
        self.request(scene);
        let limit = self.device.limits().max_texture_dimension_2d;
        let size = size.map(|x| ((x as f64 * q.scale).round() as u32).clamp(1, limit));
        let fresh = self.resize(size);
        let eye = Eye::new(
            &scene.camera,
            &scene.bounds,
            scene.equal,
            size.map(f64::from),
        );
        let v3 = |p: [f64; 3], w: f64| [p[0] as f32, p[1] as f32, p[2] as f32, w as f32];
        let mut clip = [[0.0; 4]; 3];
        let on = scene.clips.iter().filter(|c| c.enabled).take(3);
        let mut clips = 0;
        for c in on {
            clip[clips] = v3(c.normal, c.offset);
            clips += 1;
        }
        let globals = Globals {
            vp: eye.matrix(),
            eye: v3(eye.from, eye.orthographic as u8 as f64),
            forward: v3(eye.forward, 0.0),
            lo: v3(eye.lo, 0.0),
            hi: v3(eye.hi, 0.0),
            size: v3(eye.half, scene.lighting as u8 as f64),
            viewport: [
                size[0] as f32,
                size[1] as f32,
                (pixels * q.scale) as f32,
                scene.dark as u8 as f32,
            ],
            clip,
            counts: [clips as f32, eye.scale_y() as f32, 0.0, 0.0],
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
        // Los rayos cubren cerca de la mitad de la imagen y se detienen al tocar.
        let afford =
            |samples: f64| q.budget / (0.5 * pixels_total * samples * implicit_ops.max(1.0));
        let fine = q.fine && afford(f64::from(SAMPLES)) >= 140.0;
        let steps = afford(if fine { f64::from(SAMPLES) } else { 1.0 }).clamp(24.0, 420.0);

        struct Draw {
            pipes: Arc<Pipes>,
            offset: u32,
            grid: Option<[u32; 2]>,
            translucent: bool,
        }
        let mut draws: Vec<Draw> = Vec::new();
        let mut blocks: Vec<u8> = Vec::new();
        for i in &items {
            let (shader, params, look, dom) = match &i.shape {
                Shape::Surface {
                    shader,
                    params,
                    dom,
                    look,
                } => (shader, params, look, Some(dom)),
                Shape::Implicit {
                    shader,
                    params,
                    look,
                } => (shader, params, look, None),
                _ => continue,
            };
            let clock = self.clock;
            let Some(Slot::Ready(p, used)) = self.pipes.get_mut(&shader.key) else {
                continue;
            };
            *used = clock;
            let pipes = p.clone();
            // El coste de los vértices también está acotado.
            let cells = (q.budget / 40.0 / shader.ops.max(1) as f64)
                .sqrt()
                .min(f64::from(q.cells))
                .max(24.0) as u32;
            let grid = dom.map(|_| [cells, cells]);
            let offset = blocks.len() as u32;
            let b = block(look, params, dom, cells, steps, &eye);
            blocks.extend_from_slice(bytemuck::bytes_of(&b));
            blocks.resize((offset + self.stride) as usize, 0);
            draws.push(Draw {
                pipes,
                offset,
                grid,
                translucent: look.fill != Fill::Solid,
            });
        }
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
        for d in &draws {
            if let Some(n) = d.grid {
                self.grid(n);
            }
        }
        self.data.values_mut().for_each(|c| c.used = false);
        let mut basic: Vec<(usize, u8)> = Vec::new();
        for i in &items {
            let (dev, data) = (&self.device, &mut self.data);
            match &i.shape {
                Shape::Lines(v) if !v.is_empty() => {
                    basic.push((Self::vertex_data(dev, data, v, None), 0));
                }
                Shape::Cones(v) if !v.is_empty() => {
                    basic.push((Self::vertex_data(dev, data, v, None), 1));
                }
                Shape::Mesh {
                    vertices,
                    indices,
                    translucent,
                } if !indices.is_empty() => {
                    let k = Self::vertex_data(dev, data, vertices, Some(indices));
                    basic.push((k, 2 + *translucent as u8));
                }
                _ => {}
            }
        }
        self.data.retain(|_, c| c.used);

        let Some(t) = &self.targets else {
            return fresh;
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("mathaxis 3d"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.color,
                resolve_target: Some(&t.view),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Discard,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.globals_bind, &[]);
        let special = |pass: &mut wgpu::RenderPass, translucent: bool| {
            for d in draws.iter().filter(|d| d.translucent == translucent) {
                let p = match (&d.pipes.fast, fine) {
                    (Some(f), false) => &f[translucent as usize],
                    _ if translucent => &d.pipes.translucent,
                    _ => &d.pipes.solid,
                };
                pass.set_pipeline(p);
                pass.set_bind_group(1, &self.blocks_bind, &[d.offset]);
                match d.grid.and_then(|n| self.grids.get(&n)) {
                    Some((b, n)) => {
                        pass.set_index_buffer(b.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..*n, 0, 0..1);
                    }
                    None => pass.draw(0..36, 0..1),
                }
            }
        };
        let simple = |pass: &mut wgpu::RenderPass, want: u8| {
            for (k, _) in basic.iter().filter(|b| b.1 == want) {
                let Some(c) = self.data.get(k) else { continue };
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
        special(&mut pass, false);
        simple(&mut pass, 2);
        simple(&mut pass, 1);
        simple(&mut pass, 0);
        special(&mut pass, true);
        simple(&mut pass, 3);
        drop(pass);
        self.queue.submit([encoder.finish()]);
        fresh
    }
}

fn block(
    look: &Look,
    params: &[f32],
    dom: Option<&[[f64; 2]; 2]>,
    cells: u32,
    steps: f64,
    eye: &Eye,
) -> Block {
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
        levels: [
            look.levels[0],
            look.levels[1],
            eye.lo[2] as f32,
            eye.hi[2] as f32,
        ],
        flags: [
            look.fill as u8 as f32,
            look.by_height as u8 as f32,
            steps as f32,
            look.mesh[0],
        ],
        params: p,
    }
}
