//! Imágenes del plano calculadas píxel a píxel: coloreado de dominio y
//! fractales. Cada una guarda su textura y solo se rehace cuando cambia algo.

use crate::{gpu::FORMAT, wgsl};
use bytemuck::{Pod, Zeroable};
use mathaxis_core::{
    colormap::Colormap,
    expr::{Expr, Sym},
    program::Program,
    strings::{Msg, S},
};
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    num::NonZeroU64,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex, Weak,
    },
};

/// Instrucciones por píxel que admite un sombreador.
pub const MAX_OPS: usize = 1500;
/// Instrucciones por fotograma: por encima, la imagen se completa por franjas.
const BUDGET: f64 = 6e9;
/// Lado de la primera versión de una imagen costosa, respecto al definitivo.
const COARSE: u32 = 6;

/// Sombreador de una imagen del plano.
#[derive(Clone, Debug)]
pub struct FieldShader {
    pub source: String,
    pub key: u64,
    /// Instrucciones de un píxel.
    pub ops: f64,
    pub params: Vec<Sym>,
}

impl FieldShader {
    /// Coloreado de dominio de una función compleja.
    pub fn domain(f: &Expr) -> Result<FieldShader, Msg> {
        let p = Program::complex(f)?;
        if p.ops.len() > MAX_OPS {
            return Err(S::TooComplex.into());
        }
        let mut src = String::from(include_str!("shaders/field.wgsl"));
        src += "var<private> o: array<f32, 2>;\n";
        src += wgsl::HELPERS;
        src += &wgsl::function(&p, "value", 2)?;
        src += include_str!("shaders/domain.wgsl");
        Ok(FieldShader::finish(src, p.ops.len() as f64 + 60.0, &p))
    }

    /// Fractal que repite `p`, de [`Program::iteration`], hasta `count` veces.
    pub fn escape(p: &Program, count: u32) -> Result<FieldShader, Msg> {
        FieldShader::repeated(
            p,
            2,
            f64::from(count),
            8.0,
            include_str!("shaders/escape.wgsl"),
        )
    }

    /// Cuencas de atracción de un sistema con sus cuatro coordenadas, que se
    /// integra con `steps` pasos de Runge-Kutta.
    pub fn basins(p: &Program, steps: u32) -> Result<FieldShader, Msg> {
        // Casi todos los puntos llegan mucho antes del último paso.
        let n = 2.0 * f64::from(steps);
        FieldShader::repeated(p, 4, n, 12.0, include_str!("shaders/basins.wgsl"))
    }

    fn repeated(
        p: &Program,
        outs: usize,
        times: f64,
        extra: f64,
        paint: &str,
    ) -> Result<FieldShader, Msg> {
        if p.ops.len() > MAX_OPS / 4 {
            return Err(S::TooComplex.into());
        }
        let mut src = String::from(include_str!("shaders/field.wgsl"));
        src += &format!("var<private> o: array<f32, {outs}>;\n");
        src += &Colormap::wgsl();
        src += wgsl::HELPERS;
        src += &wgsl::function(p, "value", outs)?;
        src += paint;
        let each = p.ops.len() as f64 + extra;
        Ok(FieldShader::finish(src, times * each + 40.0, p))
    }

    fn finish(source: String, ops: f64, p: &Program) -> FieldShader {
        let mut h = DefaultHasher::new();
        source.hash(&mut h);
        FieldShader {
            key: h.finish(),
            source,
            ops,
            params: p.params.clone(),
        }
    }
}

/// Imagen ya calculada en la CPU, con doble precisión.
#[derive(Debug)]
pub struct Raster {
    pub size: [u32; 2],
    /// RGBA con el alfa ya multiplicado.
    pub rgba: Vec<u8>,
    /// Zona del plano que cubre.
    pub range: [[f64; 2]; 2],
}

/// Ajustes de un dibujo, con el significado que les da su sombreador.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub look: [[f32; 4]; 4],
    /// Raíces o atractores, con su número.
    pub points: Vec<([f32; 4], f32)>,
}

/// Puntos que caben en [`Look`].
pub const MAX_POINTS: usize = 64;

#[derive(Clone, Debug)]
pub enum Source {
    Shader {
        shader: Arc<FieldShader>,
        params: Vec<f32>,
        look: Look,
    },
    Raster(Arc<Raster>),
    /// La CPU aún la calcula: se sigue viendo la última imagen.
    Waiting,
}

/// Lo que hay que dibujar en un recuadro del plano.
#[derive(Clone, Debug)]
pub struct Field {
    pub id: String,
    pub source: Source,
    pub opacity: f32,
    /// Centro de la vista, unidades por píxel y tamaño en píxeles.
    pub center: [f64; 2],
    pub unit: [f64; 2],
    pub size: [u32; 2],
}

impl Field {
    /// La precisión simple basta para distinguir los píxeles de esta vista.
    pub fn suits(center: [f64; 2], unit: [f64; 2], size: [u32; 2]) -> bool {
        (0..2).all(|k| {
            let far = center[k].abs() + unit[k] * f64::from(size[k]);
            unit[k] > 6.0 * f64::from(f32::EPSILON) * far
        })
    }

    /// La parte `[x, y, ancho, alto]` de la misma imagen, en píxeles.
    pub fn part(&self, [x, y, w, h]: [u32; 4]) -> Field {
        let mid = |k: usize, at: u32, n: u32| {
            f64::from(at) + f64::from(n) / 2.0 - f64::from(self.size[k]) / 2.0
        };
        Field {
            center: [
                self.center[0] + mid(0, x, w) * self.unit[0],
                self.center[1] - mid(1, y, h) * self.unit[1],
            ],
            size: [w, h],
            ..self.clone()
        }
    }

    fn view(&self) -> View {
        View {
            center: self.center,
            unit: self.unit,
            size: self.size,
        }
    }
}

/// Parte del plano que ocupa una imagen, con su tamaño en píxeles.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    center: [f64; 2],
    unit: [f64; 2],
    size: [u32; 2],
}

impl View {
    fn range(&self) -> [[f64; 2]; 2] {
        [0, 1].map(|k| {
            let h = self.unit[k] * f64::from(self.size[k]) / 2.0;
            [self.center[k] - h, self.center[k] + h]
        })
    }

    /// Esquina y tamaño de la vista dentro de una imagen que cubre `range`.
    fn inside(&self, range: &[[f64; 2]; 2]) -> [[f64; 2]; 2] {
        let (mut from, mut size) = ([0.0; 2], [0.0; 2]);
        for k in 0..2 {
            let w = range[k][1] - range[k][0];
            let h = self.unit[k] * f64::from(self.size[k]);
            size[k] = h / w;
            let a = if k == 0 {
                self.center[0] - h / 2.0 - range[0][0]
            } else {
                range[1][1] - self.center[1] - h / 2.0
            };
            from[k] = a / w;
        }
        [from, size]
    }

    /// Una imagen de la vista `old` sigue siendo útil en esta.
    fn near(&self, old: &View) -> bool {
        let [from, size] = self.inside(&old.range());
        self.size == old.size
            && (0..2).all(|k| {
                (0.5..=2.0).contains(&size[k]) && (from[k] + size[k] / 2.0 - 0.5).abs() < 0.5
            })
    }
}

/// Lo que dibuja un sombreador, sin la vista.
fn content(shader: &FieldShader, params: &[f32], look: &Look, opacity: f32) -> u64 {
    let mut h = DefaultHasher::new();
    opacity.to_bits().hash(&mut h);
    shader.key.hash(&mut h);
    let points = look.points.iter().flat_map(|(p, t)| p.iter().chain([t]));
    params
        .iter()
        .chain(look.look.iter().flatten())
        .chain(points)
        .for_each(|x| x.to_bits().hash(&mut h));
    h.finish()
}

/// Sombreadores que el controlador no ha podido compilar.
pub type Broken = Arc<Mutex<HashSet<u64>>>;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Block {
    view: [f32; 4],
    size: [f32; 4],
    look: [[f32; 4]; 4],
    params: [[f32; 4]; 16],
    points: [[f32; 4]; MAX_POINTS],
    tags: [[f32; 4]; MAX_POINTS / 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Blit {
    from: [f32; 2],
    size: [f32; 2],
    linear: f32,
    pad: [f32; 3],
}

struct Layer {
    texture: wgpu::Texture,
    size: [u32; 2],
    bind: wgpu::BindGroup,
    blit: wgpu::Buffer,
    /// Filas ya calculadas.
    rows: u32,
    /// Vista para la que se calculó; `None` si viene de la CPU o ya no vale.
    view: Option<View>,
    /// Zona del plano que cubre.
    range: [[f64; 2]; 2],
}

impl Layer {
    /// Empieza de nuevo para otra vista.
    fn aim(&mut self, v: View) {
        self.rows = 0;
        self.view = Some(v);
        self.range = v.range();
    }

    fn is_whole(&self) -> bool {
        self.rows == self.size[1]
    }

    /// Lado de un píxel suyo en el plano.
    fn texel(&self) -> f64 {
        (self.range[0][1] - self.range[0][0]) / f64::from(self.size[0])
    }
}

#[derive(Default)]
struct Image {
    /// Contenido de las capas de la GPU; `None` si lo que se ve es de la CPU.
    content: Option<u64>,
    /// Imagen de la CPU que se ve. Una referencia débil impide que otra ocupe
    /// su dirección y se confunda con ella.
    raster: Weak<Raster>,
    /// Vista previa reducida.
    small: Option<Layer>,
    /// Última imagen completa.
    whole: Option<Layer>,
    /// La que se está calculando. No se ve hasta que está entera.
    next: Option<Layer>,
    /// Hay algo dibujado en la vista actual.
    seen: bool,
    frame: u64,
}

enum Slot {
    Pending,
    Ready(Arc<wgpu::RenderPipeline>, u64),
    Failed,
}

type Built = (u64, Option<wgpu::RenderPipeline>);

pub struct Fields {
    device: wgpu::Device,
    layout: wgpu::PipelineLayout,
    block: wgpu::Buffer,
    bind: wgpu::BindGroup,
    blit: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    linear: bool,
    pipes: HashMap<u64, Slot>,
    jobs: Sender<Arc<FieldShader>>,
    done: Mutex<Receiver<Built>>,
    broken: Broken,
    images: HashMap<String, Image>,
    frame: u64,
    /// Instrucciones que quedan por gastar en este fotograma.
    left: f64,
    /// Queda algo por completar en el siguiente fotograma.
    more: bool,
    /// Se espera a terminar: capturas y exportación.
    sync: bool,
    notify: Arc<dyn Fn() + Send + Sync>,
}

fn build(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    s: &FieldShader,
) -> Option<wgpu::RenderPipeline> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("mathaxis field"),
        source: wgpu::ShaderSource::Wgsl(s.source.as_str().into()),
    });
    let p = flat(device, layout, &module, FORMAT, None);
    match pollster::block_on(scope.pop()) {
        None => Some(p),
        Some(e) => {
            debug_assert!(false, "{e}");
            None
        }
    }
}

/// Un triángulo que cubre todo el destino.
fn flat(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mathaxis field"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn uniform_entry(size: usize) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: NonZeroU64::new(size as u64),
        },
        count: None,
    }
}

impl Fields {
    /// `target` es el formato en el que dibuja egui.
    pub fn new(
        device: &wgpu::Device,
        target: wgpu::TextureFormat,
        broken: Broken,
        sync: bool,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Fields {
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(notify);
        let group = |entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("mathaxis field"),
                entries,
            })
        };
        let own = group(&[uniform_entry(size_of::<Block>())]);
        let blit_layout = group(&[
            uniform_entry(size_of::<Blit>()),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ]);
        let pipe = |g: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mathaxis field"),
                bind_group_layouts: &[Some(g)],
                immediate_size: 0,
            })
        };
        let layout = pipe(&own);
        let block = buffer(device, size_of::<Block>());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mathaxis field"),
            layout: &own,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: block.as_entire_binding(),
            }],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mathaxis blit"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/blit.wgsl").into()),
        });
        let blit = flat(
            device,
            &pipe(&blit_layout),
            &module,
            target,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mathaxis field"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let (jobs, rx) = channel::<Arc<FieldShader>>();
        let (tx, done) = channel();
        if !sync {
            let (dev, lay, call) = (device.clone(), layout.clone(), notify.clone());
            let worker = std::thread::Builder::new()
                .name("fields".into())
                .stack_size(32 << 20)
                .spawn(move || {
                    while let Ok(s) = rx.recv() {
                        let run = std::panic::AssertUnwindSafe(|| build(&dev, &lay, &s));
                        let p = std::panic::catch_unwind(run).ok().flatten();
                        if tx.send((s.key, p)).is_err() {
                            break;
                        }
                        call();
                    }
                });
            drop(worker);
        }
        Fields {
            device: device.clone(),
            layout,
            block,
            bind,
            blit,
            blit_layout,
            sampler,
            linear: target.is_srgb(),
            pipes: HashMap::new(),
            jobs,
            done: Mutex::new(done),
            broken,
            images: HashMap::new(),
            frame: 0,
            left: BUDGET,
            more: false,
            sync,
            notify,
        }
    }

    /// Falta compilar algo o completar alguna imagen.
    pub fn pending(&self) -> bool {
        self.more || self.pipes.values().any(|p| matches!(p, Slot::Pending))
    }

    fn receive(&mut self, (key, p): Built) {
        let slot = match p {
            Some(p) => Slot::Ready(Arc::new(p), self.frame),
            None => {
                if let Ok(mut b) = self.broken.lock() {
                    b.insert(key);
                }
                Slot::Failed
            }
        };
        self.pipes.insert(key, slot);
    }

    fn pipeline(&mut self, s: &Arc<FieldShader>) -> Option<Arc<wgpu::RenderPipeline>> {
        let ready: Vec<Built> = self
            .done
            .lock()
            .map_or(Vec::new(), |d| d.try_iter().collect());
        for r in ready {
            self.receive(r);
        }
        if !self.pipes.contains_key(&s.key) {
            if self.sync {
                let p = build(&self.device, &self.layout, s);
                self.receive((s.key, p));
            } else {
                let sent = self.jobs.send(s.clone()).is_ok();
                let slot = if sent { Slot::Pending } else { Slot::Failed };
                self.pipes.insert(s.key, slot);
            }
        }
        if self.pipes.len() > 24 {
            let old = self.frame.saturating_sub(600);
            self.pipes
                .retain(|_, p| !matches!(p, Slot::Ready(_, t) if *t < old));
        }
        match self.pipes.get_mut(&s.key) {
            Some(Slot::Ready(p, t)) => {
                *t = self.frame;
                Some(p.clone())
            }
            _ => None,
        }
    }

    fn layer(&self, size: [u32; 2]) -> Layer {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mathaxis field"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let blit = buffer(&self.device, size_of::<Blit>());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mathaxis blit"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: blit.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Layer {
            texture,
            size,
            bind,
            blit,
            rows: 0,
            view: None,
            range: [[0.0; 2]; 2],
        }
    }

    /// Prepara la imagen para el fotograma `frame`.
    pub fn prepare(&mut self, queue: &wgpu::Queue, f: &Field, frame: u64) {
        if frame != self.frame {
            self.frame = frame;
            // Lo gastado de más en un fotograma se descuenta del siguiente.
            self.left = (BUDGET + self.left.min(0.0)).max(BUDGET / 2.0);
            self.more = false;
            self.images.retain(|_, i| i.frame + 2 >= frame);
        }
        if f.size.contains(&0) {
            return;
        }
        let mut image = self.images.remove(&f.id).unwrap_or_default();
        image.frame = frame;
        match &f.source {
            Source::Waiting => image.next = None,
            Source::Raster(r) => self.upload(queue, &mut image, r),
            Source::Shader {
                shader,
                params,
                look,
            } => {
                // Mientras se compila se sigue viendo la imagen anterior.
                if let Some(pipe) = self.pipeline(shader) {
                    self.refine(queue, &pipe, &mut image, f, shader, params, look);
                }
            }
        }
        image.seen = false;
        for l in [&image.small, &image.whole].into_iter().flatten() {
            image.seen |= self.place(queue, l, f.view());
        }
        self.images.insert(f.id.clone(), image);
        if self.more {
            (self.notify)();
        }
    }

    fn upload(&self, queue: &wgpu::Queue, image: &mut Image, r: &Arc<Raster>) {
        if image.content.is_none() && std::ptr::eq(image.raster.as_ptr(), Arc::as_ptr(r)) {
            return;
        }
        let mut l = self.layer(r.size);
        queue.write_texture(
            l.texture.as_image_copy(),
            &r.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * r.size[0]),
                rows_per_image: None,
            },
            extent(r.size),
        );
        l.rows = r.size[1];
        l.range = r.range;
        *image = Image {
            raster: Arc::downgrade(r),
            whole: Some(l),
            frame: image.frame,
            ..Default::default()
        };
    }

    /// Avanza en la imagen de la vista actual lo que permite el fotograma.
    #[allow(clippy::too_many_arguments)]
    fn refine(
        &mut self,
        queue: &wgpu::Queue,
        pipe: &wgpu::RenderPipeline,
        image: &mut Image,
        f: &Field,
        shader: &FieldShader,
        params: &[f32],
        look: &Look,
    ) {
        let view = f.view();
        let now = content(shader, params, look, f.opacity);
        if image.content.is_some_and(|c| c != now) {
            // Es otra imagen: de la anterior solo se aprovecha la textura.
            let old = image.whole.take();
            image.next = image.next.take().or(old);
            for l in [&mut image.next, &mut image.small].into_iter().flatten() {
                l.view = None;
            }
        }
        image.content = Some(now);
        let done = |l: &Option<Layer>| l.as_ref().is_some_and(|l| l.view == Some(view));
        if done(&image.whole) {
            (image.small, image.next) = (None, None);
            return;
        }
        let whole = f64::from(f.size[0]) * f64::from(f.size[1]) * shader.ops;
        // Con margen de sobra se suavizan los bordes.
        let samples = if whole * 4.0 < BUDGET { 2.0 } else { 1.0 };
        let cost = whole * f64::from(samples * samples);
        let draw = |me: &mut Fields, l: &mut Layer, samples: f32, all: bool| {
            let row = f64::from(l.size[0]) * shader.ops * f64::from(samples * samples);
            while !l.is_whole() {
                // Al menos una franja por fotograma, para acabar siempre.
                let can = if all { BUDGET } else { me.left };
                let can = (can / row).max(f64::from(l.size[1]) / 256.0);
                let rows = (can as u32).clamp(1, l.size[1] - l.rows);
                me.strip(queue, pipe, l, f.opacity, params, look, samples, rows);
                l.rows += rows;
                me.left -= row * f64::from(rows);
                if !all && me.left <= 0.0 {
                    break;
                }
            }
        };
        if self.sync || cost <= self.left {
            // Cabe en este fotograma: no hace falta otra textura.
            let old = image.whole.take().or(image.next.take());
            let mut l = old
                .filter(|l| l.size == f.size)
                .unwrap_or_else(|| self.layer(f.size));
            l.aim(view);
            draw(self, &mut l, samples, true);
            if self.sync {
                self.left = BUDGET;
            }
            image.whole = Some(l);
            (image.small, image.next) = (None, None);
            return;
        }
        if !done(&image.small) {
            // Siempre entera, aunque para eso tenga que ser más pequeña.
            let k = (whole / BUDGET).sqrt().ceil().max(f64::from(COARSE)) as u32;
            let size = f.size.map(|x| x.div_ceil(k));
            let mut l = (image.small.take())
                .filter(|l| l.size == size)
                .unwrap_or_else(|| self.layer(size));
            l.aim(view);
            draw(self, &mut l, 1.0, true);
            image.small = Some(l);
        }
        // Al moverse se acaba la imagen empezada mientras siga siendo útil: si
        // se empezara otra en cada fotograma no se completaría ninguna.
        let mut l = (image.next.take())
            .filter(|l| l.size == f.size)
            .unwrap_or_else(|| self.layer(f.size));
        if !l.view.is_some_and(|v| view.near(&v)) {
            l.aim(view);
        }
        draw(self, &mut l, samples, false);
        if l.is_whole() {
            // La textura de la anterior sirve para la siguiente.
            image.next = image.whole.replace(l);
            if let Some(l) = &mut image.next {
                l.view = None;
            }
        } else {
            image.next = Some(l);
        }
        if done(&image.whole) {
            (image.small, image.next) = (None, None);
        } else {
            self.more = true;
        }
    }

    /// Dibuja una franja de filas. Va en un envío propio: así ninguna orden
    /// ocupa la GPU demasiado tiempo seguido.
    #[allow(clippy::too_many_arguments)]
    fn strip(
        &self,
        queue: &wgpu::Queue,
        pipe: &wgpu::RenderPipeline,
        l: &Layer,
        opacity: f32,
        params: &[f32],
        look: &Look,
        samples: f32,
        rows: u32,
    ) {
        let Some(v) = l.view else { return };
        let k = f64::from(v.size[0]) / f64::from(l.size[0]);
        let j = f64::from(v.size[1]) / f64::from(l.size[1]);
        let mut b = Block {
            view: [
                v.center[0] as f32,
                v.center[1] as f32,
                (v.unit[0] * k) as f32,
                (v.unit[1] * j) as f32,
            ],
            size: [l.size[0] as f32, l.size[1] as f32, samples, opacity],
            look: look.look,
            params: [[0.0; 4]; 16],
            points: [[0.0; 4]; MAX_POINTS],
            tags: [[0.0; 4]; MAX_POINTS / 4],
        };
        for (i, (p, t)) in look.points.iter().take(MAX_POINTS).enumerate() {
            b.points[i] = *p;
            b.tags[i / 4][i % 4] = *t;
        }
        for (i, x) in params.iter().take(64).enumerate() {
            b.params[i / 4][i % 4] = *x;
        }
        queue.write_buffer(&self.block, 0, bytemuck::bytes_of(&b));
        let mut e = self.device.create_command_encoder(&Default::default());
        {
            let first = l.rows == 0;
            let mut pass = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mathaxis field"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &l.texture.create_view(&Default::default()),
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if first {
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_scissor_rect(0, l.rows, l.size[0], rows);
            pass.draw(0..3, 0..1);
        }
        queue.submit([e.finish()]);
    }

    /// Sitúa la capa en la vista actual y dice si se ve algo de ella.
    fn place(&self, queue: &wgpu::Queue, l: &Layer, v: View) -> bool {
        let [from, size] = if l.view == Some(v) {
            [[0.0; 2], [1.0; 2]]
        } else {
            v.inside(&l.range)
        };
        let b = Blit {
            from: from.map(|x| x as f32),
            size: size.map(|x| x as f32),
            linear: f32::from(u8::from(self.linear)),
            pad: [0.0; 3],
        };
        queue.write_buffer(&l.blit, 0, bytemuck::bytes_of(&b));
        (0..2).all(|k| from[k] < 1.0 && from[k] + size[k] > 0.0)
    }

    /// Olvida todas las imágenes.
    pub fn clear(&mut self) {
        self.images.clear();
    }

    /// Hay algo de la imagen que enseñar en la vista actual.
    pub fn shows(&self, id: &str) -> bool {
        self.images.get(id).is_some_and(|i| i.seen)
    }

    /// Pega la imagen en el recuadro actual.
    pub fn paint(&self, pass: &mut wgpu::RenderPass<'static>, id: &str) {
        let Some(i) = self.images.get(id) else { return };
        let mut layers = [&i.small, &i.whole].map(Option::as_ref);
        // Encima, la que tiene más detalle en la vista actual.
        if let [Some(a), Some(b)] = layers {
            if a.texel() < b.texel() {
                layers.reverse();
            }
        }
        pass.set_pipeline(&self.blit);
        for l in layers.into_iter().flatten() {
            pass.set_bind_group(0, &l.bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn extent(size: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size[0],
        height: size[1],
        depth_or_array_layers: 1,
    }
}

fn buffer(device: &wgpu::Device, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mathaxis field"),
        size: size as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Color de `oklch` en luz lineal, igual que en el sombreador.
pub fn oklch(l: f64, c: f64, h: f64) -> [f64; 3] {
    let (a, b) = (c * h.cos(), c * h.sin());
    let q = [
        l + 0.396_337_777_4 * a + 0.215_803_757_3 * b,
        l - 0.105_561_345_8 * a - 0.063_854_172_8 * b,
        l - 0.089_484_177_5 * a - 1.291_485_548 * b,
    ]
    .map(|x| x * x * x);
    [
        4.076_741_662_1 * q[0] - 3.307_711_591_3 * q[1] + 0.230_969_929_2 * q[2],
        -1.268_438_004_6 * q[0] + 2.609_757_401_1 * q[1] - 0.341_319_396_5 * q[2],
        -0.004_196_086_3 * q[0] - 0.703_418_614_7 * q[1] + 1.707_614_701 * q[2],
    ]
    .map(|x| x.clamp(0.0, 1.0))
}

/// Color de un número complejo: el tono es su argumento y la luz, su módulo.
/// `None` si no está definido.
pub fn domain_color(w: [f64; 2], grid: bool) -> Option<[f64; 3]> {
    if !w.iter().all(|x| x.is_finite()) {
        return None;
    }
    let s = w[0].abs().max(w[1].abs());
    if s == 0.0 {
        return Some(oklch(0.32, 0.0, 0.0));
    }
    let m = s.ln() + 0.5 * ((w[0] / s).powi(2) + (w[1] / s).powi(2)).ln();
    let h = w[1].atan2(w[0]);
    let t = (0.5 * m).atan() * std::f64::consts::FRAC_2_PI;
    let mut l = 0.64 + 0.32 * t;
    if grid {
        let p = m / std::f64::consts::LN_2;
        let q = h * 6.0 / std::f64::consts::PI;
        l *= 0.86 + 0.09 * (p - p.floor()) + 0.09 * (q - q.floor());
    }
    Some(oklch(l, 0.13 * (1.0 - t.powi(4)), h + 0.95))
}

const HUES: [f64; 12] = [
    0.95, 4.45, 2.6, 5.4, 1.65, 0.35, 3.5, 4.95, 1.3, 5.95, 2.1, 4.0,
];

/// Color de la raíz o del atractor `k` con la claridad `l`.
pub fn category(k: usize, l: f64) -> [f64; 3] {
    oklch(l, 0.13, HUES[k % HUES.len()])
}

/// Color de un punto cuya órbita se escapa tras `k` iteraciones.
pub fn escape_color(k: f64, m: Colormap) -> [u8; 3] {
    let t = 0.5 - 0.5 * (std::f64::consts::FRAC_PI_2 * (k.max(3.0) / 3.0).log2()).cos();
    m.rgb(t)
}

/// Color de un punto que llega a la raíz `at` tras `k` iteraciones.
pub fn root_color(at: Option<usize>, k: f64) -> [f64; 3] {
    let l = 0.34 + 0.44 * (-0.11 * k).exp();
    at.map_or_else(|| oklch(l, 0.0, 0.0), |i| category(i, l))
}

/// Color de un punto que llega al atractor `at` en `t` escalas de tiempo.
pub fn arrival_color(at: usize, t: f64) -> [f64; 3] {
    category(at, 0.42 + 0.34 * (-t).exp())
}

/// Codificación sRGB de una luz lineal.
pub fn encode(c: [f64; 3]) -> [u8; 3] {
    c.map(|x| {
        let y = if x <= 0.003_130_8 {
            12.92 * x
        } else {
            1.055 * x.powf(1.0 / 2.4) - 0.055
        };
        (y * 255.0).round().clamp(0.0, 255.0) as u8
    })
}
