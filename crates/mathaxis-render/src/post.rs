//! Pases de pantalla completa: sombras suaves y capas transparentes.

use crate::{
    camera::Eye,
    gpu::{uniform, uniform_layout, DEPTH, FORMAT, SAMPLES},
};
use bytemuck::{Pod, Zeroable};

/// Alcance de las sombras en unidades normalizadas y en parte de la altura.
const REACH: f32 = 0.35;
const REACH_PX: f64 = 0.06;

/// Píxeles alrededor de una tesela que influyen en sus sombras.
pub fn margin(height: u32) -> u32 {
    ((f64::from(height) * REACH_PX).ceil() as u32 + 4).next_multiple_of(4)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Block {
    back: [[f32; 4]; 4],
    vp: [[f32; 4]; 4],
    tile: [f32; 4],
    size: [f32; 4],
    scale: [f32; 4],
}

pub(crate) struct Post {
    block: wgpu::Buffer,
    block_bind: wgpu::BindGroup,
    images: wgpu::BindGroupLayout,
    pub depths: wgpu::BindGroupLayout,
    occlusion: wgpu::RenderPipeline,
    soften: wgpu::RenderPipeline,
    multiply: wgpu::RenderPipeline,
    under: wgpu::RenderPipeline,
    over: wgpu::RenderPipeline,
    /// Profundidad vacía para los pases que solo leen una imagen.
    none: wgpu::TextureView,
}

pub(crate) struct Shades {
    raw: wgpu::TextureView,
    pub soft: wgpu::TextureView,
}

pub(crate) struct Glass {
    /// Profundidad de esta capa y de la anterior, por turnos.
    pub depth: [wgpu::TextureView; 2],
    pub layer: wgpu::TextureView,
    pub sum: wgpu::TextureView,
    binds: [wgpu::BindGroup; 2],
}

fn invert(m: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut a: [[f64; 8]; 4] = std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            if c < 4 {
                f64::from(m[c][r])
            } else {
                (c - 4 == r) as u8 as f64
            }
        })
    });
    for k in 0..4 {
        let p = (k..4)
            .max_by(|i, j| a[*i][k].abs().total_cmp(&a[*j][k].abs()))
            .unwrap_or(k);
        a.swap(k, p);
        let d = a[k][k];
        a[k].iter_mut().for_each(|x| *x /= d);
        let row = a[k];
        for (r, line) in a.iter_mut().enumerate() {
            let f = line[k];
            if r != k {
                line.iter_mut().zip(row).for_each(|(x, y)| *x -= f * y);
            }
        }
    }
    std::array::from_fn(|c| std::array::from_fn(|r| a[r][c + 4] as f32))
}

fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
) -> wgpu::TextureView {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mathaxis post"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    t.create_view(&Default::default())
}

fn layout(device: &wgpu::Device, kinds: [wgpu::TextureSampleType; 2]) -> wgpu::BindGroupLayout {
    let entry = |binding: u32| {
        let sample_type = kinds[binding as usize];
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: sample_type == wgpu::TextureSampleType::Depth,
            },
            count: None,
        }
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mathaxis post"),
        entries: &[entry(0), entry(1)],
    })
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    views: [&wgpu::TextureView; 2],
) -> wgpu::BindGroup {
    let entry = |k: usize| wgpu::BindGroupEntry {
        binding: k as u32,
        resource: wgpu::BindingResource::TextureView(views[k]),
    };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mathaxis post"),
        layout,
        entries: &[entry(0), entry(1)],
    })
}

/// Un pase con un solo destino de color.
pub(crate) fn onto<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    clear: Option<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("mathaxis post"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })],
        depth_stencil_attachment: None,
        occlusion_query_set: None,
        timestamp_writes: None,
        multiview_mask: None,
    })
}

impl Post {
    pub fn new(device: &wgpu::Device) -> Post {
        use wgpu::{BlendFactor as F, TextureSampleType as T};
        let block_layout = uniform_layout(device, size_of::<Block>(), false);
        let size = size_of::<Block>();
        let (block, block_bind) = uniform(device, &block_layout, size as u64, size);
        let flat = T::Float { filterable: false };
        let images = layout(device, [T::Depth, flat]);
        let depths = layout(device, [T::Depth, T::Depth]);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mathaxis post"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let main = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mathaxis post"),
            bind_group_layouts: &[Some(&block_layout), Some(&images)],
            immediate_size: 0,
        });
        let pipe = |entry: &str, blend: Option<[F; 2]>, solid: bool| {
            let blend = blend.map(|[src_factor, dst_factor]| {
                let c = wgpu::BlendComponent {
                    src_factor,
                    dst_factor,
                    operation: wgpu::BlendOperation::Add,
                };
                wgpu::BlendState { color: c, alpha: c }
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mathaxis post"),
                layout: Some(&main),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: solid.then(|| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: if solid { SAMPLES } else { 1 },
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend,
                        write_mask: if solid {
                            wgpu::ColorWrites::COLOR
                        } else {
                            wgpu::ColorWrites::ALL
                        },
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Post {
            occlusion: pipe("occlusion", None, false),
            soften: pipe("soften", None, false),
            multiply: pipe("copy", Some([F::Dst, F::Zero]), true),
            under: pipe("copy", Some([F::OneMinusDstAlpha, F::One]), false),
            over: pipe("copy", Some([F::One, F::OneMinusSrcAlpha]), false),
            none: texture(device, [1, 1], DEPTH, SAMPLES),
            block,
            block_bind,
            images,
            depths,
        }
    }

    pub fn update(&self, queue: &wgpu::Queue, eye: &Eye, tile: [f32; 4], size: [u32; 2]) {
        let vp = eye.matrix();
        let block = Block {
            back: invert(vp),
            vp,
            tile,
            size: [
                size[0] as f32,
                size[1] as f32,
                REACH,
                (eye.size[1] * REACH_PX) as f32,
            ],
            scale: [
                (0.5 * eye.size[1] * eye.scale_y()) as f32,
                0.0,
                0.0,
                eye.orthographic as u8 as f32,
            ],
        };
        queue.write_buffer(&self.block, 0, bytemuck::bytes_of(&block));
    }

    pub fn shades(&self, device: &wgpu::Device, size: [u32; 2]) -> Shades {
        Shades {
            raw: texture(device, size, FORMAT, 1),
            soft: texture(device, size, FORMAT, 1),
        }
    }

    pub fn glass(&self, device: &wgpu::Device, size: [u32; 2], solid: &wgpu::TextureView) -> Glass {
        let depth = [0; 2].map(|_| texture(device, size, DEPTH, SAMPLES));
        Glass {
            binds: [0, 1].map(|k| bind(device, &self.depths, [&depth[1 - k], solid])),
            depth,
            layer: texture(device, size, FORMAT, 1),
            sum: texture(device, size, FORMAT, 1),
        }
    }

    fn run(
        &self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass,
        pipe: &wgpu::RenderPipeline,
        depth: Option<&wgpu::TextureView>,
        image: &wgpu::TextureView,
    ) {
        let views = [depth.unwrap_or(&self.none), image];
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &self.block_bind, &[]);
        pass.set_bind_group(1, &bind(device, &self.images, views), &[]);
        pass.draw(0..3, 0..1);
    }

    /// Calcula las sombras a partir de la profundidad de lo opaco.
    pub fn shade(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        s: &Shades,
    ) {
        let white = Some(wgpu::Color::WHITE);
        let mut pass = onto(encoder, &s.raw, white);
        self.run(device, &mut pass, &self.occlusion, Some(depth), &s.soft);
        drop(pass);
        let mut pass = onto(encoder, &s.soft, white);
        self.run(device, &mut pass, &self.soften, Some(depth), &s.raw);
    }

    /// Oscurece con las sombras lo que ya se ha dibujado.
    pub fn multiply(&self, device: &wgpu::Device, pass: &mut wgpu::RenderPass, s: &Shades) {
        self.run(device, pass, &self.multiply, None, &s.soft);
    }

    /// Pone una capa por detrás de las anteriores.
    pub fn under(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        g: &Glass,
        first: bool,
    ) {
        let clear = first.then_some(wgpu::Color::TRANSPARENT);
        let mut pass = onto(encoder, &g.sum, clear);
        self.run(device, &mut pass, &self.under, None, &g.layer);
    }

    /// Pone todas las capas delante de lo opaco.
    pub fn over(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        g: &Glass,
        out: &wgpu::TextureView,
    ) {
        let mut pass = onto(encoder, out, None);
        self.run(device, &mut pass, &self.over, None, &g.sum);
    }
}

impl Glass {
    /// Profundidades que lee la capa `k`.
    pub fn bind(&self, k: usize) -> &wgpu::BindGroup {
        &self.binds[k % 2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mathaxis_core::document::{Bounds, Camera};

    #[test]
    fn matrices_are_inverted() {
        let eye = Eye::new(
            &Camera::default(),
            &Bounds::default(),
            false,
            true,
            [800.0, 500.0],
        );
        let (a, b) = (eye.matrix(), invert(eye.matrix()));
        for r in 0..4 {
            for c in 0..4 {
                let x: f64 = (0..4)
                    .map(|k| f64::from(a[k][r]) * f64::from(b[c][k]))
                    .sum();
                assert!((x - (r == c) as u8 as f64).abs() < 1e-3, "{r} {c}: {x}");
            }
        }
    }
}
