//! Imágenes sin ventana: exportación a PNG, `--captura` y servidor MCP.

use crate::{
    engine::Engine,
    plane::Map,
    stage,
    theme::{self, Tokens},
};
use egui::{pos2, vec2, Rect, TextureId, ViewportId};
use egui_wgpu::{Renderer as Painter, RendererOptions, ScreenDescriptor};
use mathaxis_core::Document;
use mathaxis_render::{
    capture::{read, Image},
    gpu::FORMAT,
    Fields, Quality, Renderer,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub struct Shot {
    /// Tamaño en puntos.
    pub size: [u32; 2],
    /// Píxeles por punto.
    pub scale: f32,
    pub dark: bool,
    pub transparent: bool,
    /// Encuadra todo lo visible antes de dibujar.
    pub fit: bool,
}

pub const MAX_SIDE: u32 = 8192;

/// Dibuja el visor de un documento en una imagen.
pub fn shoot(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    play: &std::collections::HashMap<String, crate::engine::Play>,
    shot: &Shot,
) -> Result<Image, String> {
    shoot_with(device, queue, doc, play, &Default::default(), shot)
}

/// Lo mismo, con los rastros que hay en la ventana.
pub fn shoot_with(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    play: &std::collections::HashMap<String, crate::engine::Play>,
    trails: &crate::engine::Trails,
    shot: &Shot,
) -> Result<Image, String> {
    let k = shot.scale.clamp(0.5, 4.0);
    let [w, h] = shot.size.map(|x| (x as f32 * k).round() as u32);
    let limit = device.limits().max_texture_dimension_2d.min(MAX_SIDE);
    if w == 0 || h == 0 || w > limit || h > limit {
        return Err(format!("{w}×{h} px > {limit} px"));
    }
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.set_theme(if shot.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    let mut painter = Painter::new(device, FORMAT, RendererOptions::default());
    let mut scene = Renderer::new(device, queue, || {});
    let mut engine = Engine::new(Arc::new(|| {}), true);
    let fields = Fields::new(device, FORMAT, engine.broken.clone(), true, || {});
    painter.callback_resources.insert(fields);
    engine.play.clone_from(play);
    engine.trails.clone_from(trails);
    let rect = Rect::from_min_size(
        pos2(0.0, 0.0),
        vec2(shot.size[0] as f32, shot.size[1] as f32),
    );
    let t = Tokens::get(shot.dark);
    let framed;
    let doc = if shot.fit {
        framed = fitted(&mut engine, doc, rect);
        &framed
    } else {
        doc
    };
    let mut image: Option<TextureId> = None;
    let mut out = None;
    // El primer pase carga las fuentes; el segundo ya mide bien los textos.
    for pass in 0..2 {
        let mut input = egui::RawInput {
            screen_rect: Some(rect),
            time: Some(f64::from(pass)),
            max_texture_side: Some(limit as usize),
            ..Default::default()
        };
        input
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(k);
        let mut full = ctx.run_ui(input, |ui| {
            engine.begin_frame();
            engine.update(doc);
            let p = ui.ctx().layer_painter(egui::LayerId::background());
            let (flat, solid) = stage::split(rect, doc.view.mode);
            let bg = !shot.transparent;
            if bg {
                p.rect_filled(rect, 0, t.border);
            }
            if let Some(r) = flat {
                stage::paint_plane(&p, r, doc, &mut engine, &t, bg, egui::Vec2::ZERO);
            }
            if let Some(r) = solid {
                let mut register = |s: &Renderer, _: bool| {
                    let Some(v) = s.view() else {
                        return TextureId::default();
                    };
                    let f = wgpu::FilterMode::Linear;
                    match image {
                        Some(id) => {
                            painter.update_egui_texture_from_wgpu_texture(device, v, f, id);
                            id
                        }
                        None => {
                            let id = painter.register_native_texture(device, v, f);
                            image = Some(id);
                            id
                        }
                    }
                };
                stage::paint_space(
                    &p,
                    r,
                    doc,
                    &mut engine,
                    &mut scene,
                    Quality::STILL,
                    &t,
                    bg,
                    &mut None,
                    0.0,
                    &mut register,
                );
            }
        });
        for (id, list) in full.textures_delta.set.drain() {
            for d in &list {
                painter.update_texture(device, queue, id, d);
            }
        }
        full.textures_delta.clear();
        out = Some(full);
    }
    let full = out.ok_or("egui")?;
    let jobs = ctx.tessellate(full.shapes, full.pixels_per_point);
    let screen = ScreenDescriptor {
        size_in_pixels: [w, h],
        pixels_per_point: k,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mathaxis capture"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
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
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut first = painter.update_buffers(device, queue, &mut encoder, &jobs, &screen);
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("mathaxis capture"),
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
        painter.render(&mut pass.forget_lifetime(), &jobs, &screen);
    }
    first.push(encoder.finish());
    queue.submit(first);
    let rgba = read(device, queue, &target)?;
    Ok(Image::from_premultiplied(w, h, rgba))
}

/// El documento con la vista encuadrada para una imagen.
fn fitted(e: &mut Engine, doc: &Document, rect: Rect) -> Document {
    e.update(doc);
    let (flat, solid) = stage::split(rect, doc.view.mode);
    let size = |r: Rect| [f64::from(r.width()), f64::from(r.height())];
    let plane = flat.map(|r| (size(r), Map::new(r, &doc.view.plane).window(1.0)));
    let mut out = doc.clone();
    if let Some(v) = e.fit(doc, plane, solid.map(size), None) {
        out.view = v;
    }
    out
}

/// `--captura proyecto.mathaxis salida.png`.
pub fn command(project: &std::path::Path, png: &std::path::Path) -> Result<(), String> {
    let doc = mathaxis_core::project::load(project).map_err(|e| e.to_string())?;
    let (_, device, queue) = mathaxis_render::capture::headless()?;
    let shot = Shot {
        size: [1280, 800],
        scale: 1.0,
        dark: true,
        transparent: false,
        fit: false,
    };
    let img = shoot(&device, &queue, &doc, &Default::default(), &shot)?;
    mathaxis_core::project::write_atomic(png, &img.png()?).map_err(|e| e.to_string())
}
