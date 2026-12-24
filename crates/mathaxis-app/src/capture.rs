//! Imágenes sin ventana: exportación a PNG, `--captura` y servidor MCP.

use crate::{
    engine::{Engine, Play, Space, Trails},
    plane::Map,
    stage::{self, Tile},
    theme::{self, Tokens},
};
use egui::{
    epaint::{ClippedPrimitive, ClippedShape, Primitive},
    pos2, vec2, Rect, TextureId, ViewportId,
};
use egui_wgpu::{Renderer as Painter, RendererOptions, ScreenDescriptor};
use mathaxis_core::Document;
use mathaxis_numeric::Control;
use mathaxis_render::{
    capture::{read, Image},
    gpu::FORMAT,
    Fields, Quality, Renderer, Scene,
};
use std::{io::Write, sync::Arc};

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

/// Lado de una tesela, en píxeles. Las bandas miden la mitad de alto.
const TILE: u32 = 2048;

/// Dibuja el visor de un documento en una imagen.
pub fn shoot(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    play: &Plays,
    shot: &Shot,
) -> Result<Image, String> {
    let mut s = Studio::new(device, queue, shot)?;
    let doc = s.framed(doc);
    s.image(&doc, play)
}

/// Lo mismo para un archivo o el portapapeles: con los rastros que hay en la
/// ventana y sin sus controles.
pub fn shoot_with(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    play: &Plays,
    trails: &Trails,
    shot: &Shot,
) -> Result<Image, String> {
    let mut s = Studio::new(device, queue, shot)?;
    s.engine.trails.clone_from(trails);
    s.engine.bare = true;
    let doc = s.framed(doc);
    s.image(&doc, play)
}

/// Escribe la imagen en un PNG banda a banda: una muy grande no ocupa más
/// memoria que una de sus bandas.
pub fn write_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    play: &Plays,
    trails: &Trails,
    shot: &Shot,
    out: &mut dyn Write,
    ctl: &Control,
) -> Result<[u32; 2], String> {
    let mut s = Studio::new(device, queue, shot)?;
    s.engine.trails.clone_from(trails);
    s.engine.bare = true;
    let doc = s.framed(doc);
    let [w, h] = s.pixels;
    let mut e = png::Encoder::new(out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let mut e = e.write_header().map_err(|e| e.to_string())?;
    let mut e = e.stream_writer().map_err(|e| e.to_string())?;
    s.bands(&doc, play, ctl, &mut |b| {
        let i = Image::from_premultiplied(w, (b.len() / 4) as u32 / w, b);
        e.write_all(&i.rgba).map_err(|e| e.to_string())
    })?;
    e.finish().map_err(|e| e.to_string())?;
    Ok([w, h])
}

pub type Plays = std::collections::HashMap<String, Play>;

/// Visor sin ventana que dibuja imágenes de un mismo tamaño, una tras otra.
pub struct Studio {
    device: wgpu::Device,
    queue: wgpu::Queue,
    ctx: egui::Context,
    painter: Painter,
    scene: Renderer,
    pub engine: Engine,
    shot: Shot,
    /// Píxeles por punto y tamaño en píxeles.
    k: f32,
    pub pixels: [u32; 2],
    /// Textura del espacio dentro del dibujo de egui.
    image: TextureId,
    /// Lado máximo de una tesela, múltiplo de 8.
    pub side: u32,
    time: u32,
}

/// Dibujo preparado: solo falta pasarlo a píxeles.
struct Plan {
    jobs: Vec<ClippedPrimitive>,
    /// La escena del espacio, su esquina y su tamaño en píxeles.
    solid: Option<(Scene, [u32; 2], [u32; 2])>,
}

impl Studio {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, shot: &Shot) -> Result<Studio, String> {
        let k = shot.scale.clamp(0.1, 16.0);
        let pixels = shot.size.map(|x| (x as f32 * k).round() as u32);
        let [w, h] = pixels;
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
            return Err(format!("{w}×{h} px > {MAX_SIDE} px"));
        }
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.set_theme(if shot.dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        let mut painter = Painter::new(device, FORMAT, RendererOptions::default());
        let engine = Engine::new(Arc::new(|| {}), true);
        let fields = Fields::new(device, FORMAT, engine.broken.clone(), true, || {});
        painter.callback_resources.insert(fields);
        let blank = target(device, [1, 1]).create_view(&Default::default());
        let image = painter.register_native_texture(device, &blank, wgpu::FilterMode::Linear);
        Ok(Studio {
            device: device.clone(),
            queue: queue.clone(),
            ctx,
            painter,
            scene: Renderer::new(device, queue, || {}),
            engine,
            shot: *shot,
            k,
            pixels,
            image,
            side: TILE,
            time: 0,
        })
    }

    fn rect(&self) -> Rect {
        let [w, h] = self.shot.size.map(|x| x as f32);
        Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))
    }

    /// El documento, encuadrado si así se ha pedido.
    pub fn framed(&mut self, doc: &Document) -> Document {
        if self.shot.fit {
            let rect = self.rect();
            fitted(&mut self.engine, doc, rect)
        } else {
            doc.clone()
        }
    }

    /// Las formas de egui de un documento y la escena de su espacio.
    pub fn shapes(
        &mut self,
        doc: &Document,
        play: &Plays,
    ) -> Result<(egui::FullOutput, Option<Space>), String> {
        self.engine.play.clone_from(play);
        let rect = self.rect();
        let t = Tokens::get(self.shot.dark);
        let bg = !self.shot.transparent;
        let mut out = None;
        // El primer pase carga las fuentes; el segundo ya mide bien los textos.
        let passes = if self.time == 0 { 2 } else { 1 };
        for _ in 0..passes {
            let mut input = egui::RawInput {
                screen_rect: Some(rect),
                time: Some(f64::from(self.time)),
                max_texture_side: Some(self.device.limits().max_texture_dimension_2d as usize),
                ..Default::default()
            };
            self.time += 1;
            input
                .viewports
                .entry(ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(self.k);
            let (engine, scene, image) = (&mut self.engine, &mut self.scene, self.image);
            let k = f64::from(self.k);
            let mut space = None;
            let mut full = self.ctx.run_ui(input, |ui| {
                engine.begin_frame();
                engine.update(doc);
                let p = ui.ctx().layer_painter(egui::LayerId::background());
                let (flat, solid) = stage::split(rect, doc.view.mode);
                if bg {
                    p.rect_filled(rect, 0, t.border);
                }
                if let Some(r) = flat {
                    stage::paint_plane(&p, r, doc, engine, &t, bg, egui::Vec2::ZERO);
                }
                if let Some(r) = solid {
                    let (s, _) = stage::scene(r, k, doc, engine, scene, &t);
                    stage::overlay(&p, r, doc, engine, &s, image, &t, bg, 0.0);
                    space = Some(s);
                }
            });
            for (id, list) in full.textures_delta.set.drain() {
                for d in &list {
                    self.painter
                        .update_texture(&self.device, &self.queue, id, d);
                }
            }
            full.textures_delta.clear();
            out = Some((full, space));
        }
        out.ok_or_else(|| "egui".into())
    }

    /// Una sola forma sobre fondo transparente; `r`, en puntos.
    pub fn raster(&mut self, s: &ClippedShape, r: Rect) -> Result<Image, String> {
        let plan = Plan {
            jobs: self.ctx.tessellate(vec![s.clone()], self.k),
            solid: None,
        };
        let px = |x: f32| (x * self.k).round().max(0.0) as u32;
        let (a, b) = ([px(r.left()), px(r.top())], [px(r.right()), px(r.bottom())]);
        let size = [0, 1].map(|k| (b[k] - a[k]).max(1));
        let rgba = self.tile(&plan, [a[0], a[1], size[0], size[1]])?;
        Ok(Image::from_premultiplied(size[0], size[1], rgba))
    }

    fn plan(&mut self, doc: &Document, play: &Plays) -> Result<Plan, String> {
        let (full, space) = self.shapes(doc, play)?;
        let (_, solid) = stage::split(self.rect(), doc.view.mode);
        let k = self.k;
        let solid = space.zip(solid).map(|(s, r)| {
            let px = |x: f32| (x * k).round().max(0.0) as u32;
            let size = [px(r.width()).max(1), px(r.height()).max(1)];
            (s.scene, [px(r.left()), px(r.top())], size)
        });
        Ok(Plan {
            jobs: self.ctx.tessellate(full.shapes, full.pixels_per_point),
            solid,
        })
    }

    /// Imagen completa.
    pub fn image(&mut self, doc: &Document, play: &Plays) -> Result<Image, String> {
        let [w, h] = self.pixels;
        let mut all = Vec::with_capacity(4 * w as usize * h as usize);
        self.bands(doc, play, &Control::default(), &mut |mut b| {
            all.append(&mut b);
            Ok(())
        })?;
        Ok(Image::from_premultiplied(w, h, all))
    }

    /// Entrega la imagen de arriba abajo en bandas con alfa premultiplicado.
    pub fn bands(
        &mut self,
        doc: &Document,
        play: &Plays,
        ctl: &Control,
        out: &mut dyn FnMut(Vec<u8>) -> Result<(), String>,
    ) -> Result<(), String> {
        let plan = self.plan(doc, play)?;
        let [w, h] = self.pixels;
        // Lo que cabe en una tesela se dibuja de una vez.
        let side = self.side;
        let whole = w <= side && h <= side;
        let high = if whole { h } else { side / 2 };
        let mut y = 0;
        while y < h {
            let rows = high.min(h - y);
            let mut band = vec![0; 4 * w as usize * rows as usize];
            let mut x = 0;
            while x < w {
                if ctl.is_cancelled() {
                    return Err(mathaxis_core::S::Cancelled
                        .text(mathaxis_core::Lang::En)
                        .into());
                }
                let cols = side.min(w - x);
                let px = self.tile(&plan, [x, y, cols, rows])?;
                let (stride, len) = (4 * w as usize, 4 * cols as usize);
                for (r, row) in px.chunks(len).enumerate() {
                    let at = r * stride + 4 * x as usize;
                    band[at..at + len].copy_from_slice(row);
                }
                x += cols;
            }
            out(band)?;
            y += rows;
            ctl.set_progress(f64::from(y) / f64::from(h));
        }
        Ok(())
    }

    /// Una tesela del dibujo.
    fn tile(&mut self, plan: &Plan, t: [u32; 4]) -> Result<Vec<u8>, String> {
        let tile = Tile(t);
        let k = self.k;
        let from = vec2(t[0] as f32, t[1] as f32) / k;
        // La parte del espacio que se ve, con lo que influye en sus sombras.
        let mut quad = None;
        if let Some((scene, at, size)) = &plan.solid {
            if let Some([x, y, w, h]) = tile.of(*at, *size) {
                let edge = if scene.occlusion {
                    mathaxis_render::post::margin(size[1])
                } else {
                    0
                };
                let lo = [x, y].map(|a| a.saturating_sub(edge) / 4 * 4);
                let hi = [(x + w + edge).min(size[0]), (y + h + edge).min(size[1])];
                let part = [lo[0], lo[1], hi[0] - lo[0], hi[1] - lo[1]];
                self.scene
                    .draw_part(scene, *size, part, f64::from(k), Quality::STILL);
                if let Some(v) = self.scene.view() {
                    let f = wgpu::FilterMode::Linear;
                    self.painter.update_egui_texture_from_wgpu_texture(
                        &self.device,
                        v,
                        f,
                        self.image,
                    );
                }
                let px = |k: usize| (at[k] + lo[k]) as f32 - t[k] as f32;
                quad = Some(Rect::from_min_size(
                    pos2(px(0), px(1)) / k,
                    vec2(part[2] as f32, part[3] as f32) / k,
                ));
            }
        }
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(t[2] as f32, t[3] as f32) / k);
        let jobs: Vec<ClippedPrimitive> = plan
            .jobs
            .iter()
            .filter_map(|j| {
                let clip = j.clip_rect.translate(-from).intersect(area);
                if !clip.is_positive() {
                    return None;
                }
                let primitive = match &j.primitive {
                    Primitive::Mesh(m) if m.texture_id == self.image => {
                        let mut m = egui::Mesh::with_texture(self.image);
                        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        m.add_rect_with_uv(quad?, uv, egui::Color32::WHITE);
                        Primitive::Mesh(m)
                    }
                    Primitive::Mesh(m) => {
                        let mut m = m.clone();
                        m.translate(-from);
                        Primitive::Mesh(m)
                    }
                    Primitive::Clear(c) => Primitive::Clear(*c),
                    Primitive::Callback(c) => Primitive::Callback(egui::PaintCallback {
                        rect: c.rect.translate(-from),
                        callback: c.callback.clone(),
                    }),
                };
                Some(ClippedPrimitive {
                    clip_rect: clip,
                    primitive,
                })
            })
            .collect();
        self.painter.callback_resources.insert(tile);
        self.paint(&jobs, [t[2], t[3]])
    }

    fn paint(&mut self, jobs: &[ClippedPrimitive], size: [u32; 2]) -> Result<Vec<u8>, String> {
        let screen = ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: self.k,
        };
        let target = target(&self.device, size);
        let view = target.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut first =
            self.painter
                .update_buffers(&self.device, &self.queue, &mut encoder, jobs, &screen);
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
            self.painter
                .render(&mut pass.forget_lifetime(), jobs, &screen);
        }
        first.push(encoder.finish());
        self.queue.submit(first);
        read(&self.device, &self.queue, &target)
    }
}

fn target(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mathaxis capture"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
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
