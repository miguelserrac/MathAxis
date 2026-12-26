//! Visor: navegación, trazado, puntos fijados y controles sobre el dibujo.

use crate::{
    actions::{Cmd, Side},
    app::App,
    capture::Shot,
    dynamics::Source,
    engine::{eye_of, section::Slice, Hit, Play},
    geometry::{Draft, Hold, Sight},
    icons::Icon,
    pieces::Window,
    plane::{self, Map},
    stage,
    theme::{self, Tokens},
    widgets::{self, Btn},
};
use egui::{
    pos2, vec2, Color32, CornerRadius, Frame, Id, Margin, PointerButton, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, TextureId, Ui,
};
use mathaxis_core::{
    document::{Document, Mechanism, Pin, SimView, SpaceMode, View, ViewMode, MAX_STARTS},
    S,
};
use mathaxis_numeric::answer::Mark;
use mathaxis_render::{camera::OPEN_DISTANCE, Eye, Fields, Quality};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Viewer {
    /// Encuadrar en cuanto terminen los cálculos.
    pub fit: bool,
    /// Encuadrar solo el plano.
    pub flat: bool,
    /// La sección que se arrastra: distancia del cursor a su posición.
    pub slide: Option<f64>,
    waiting: Option<Instant>,
    /// Orientación a la que gira la cámara.
    pub turn: Option<(f64, f64)>,
    /// Fila que debe quedar a la vista en la lista.
    pub reveal: Option<String>,
    /// Transformación animada y su avance.
    pub morph: Option<(String, f32)>,
    texture: Option<TextureId>,
    last: Option<u64>,
    /// Hasta cuándo se dibuja con menos detalle.
    moving: Option<Instant>,
    /// Tamaño del visor en puntos.
    pub size: [f32; 2],
    pub center: Pos2,
    /// Ventana de cálculo del plano, para los paneles que la necesitan.
    pub window: Option<Window>,
    /// Fila que se encuadra; todo si no hay ninguna.
    pub only: Option<String>,
    /// Punto del espacio bajo el cursor: el zoom va hacia él.
    under: Option<[f64; 3]>,
    /// Contenido de cada fila la última vez que se movió la vista.
    known: Option<HashMap<String, u64>>,
    /// Aviso que el usuario ha cerrado.
    quiet: u64,
    /// Punto bajo el cursor.
    pub readout: String,
    /// Punto que se arrastra.
    pub hold: Option<Hold>,
    /// Construcción en curso.
    pub draft: Option<Draft>,
}

const SETTLE: Duration = Duration::from_millis(160);

impl Viewer {
    pub fn forget(&mut self) {
        self.slide = None;
        self.flat = false;
        self.morph = None;
        self.turn = None;
        self.fit = false;
        self.only = None;
        self.known = None;
        self.last = None;
        self.hold = None;
        self.draft = None;
    }

    pub fn shot(&self, scale: f32, dark: bool, transparent: bool, fit: bool) -> Shot {
        Shot {
            size: self.size.map(|x| x.round().max(64.0) as u32),
            scale,
            dark,
            transparent,
            fit,
        }
    }

    pub fn touch(&mut self) {
        self.moving = Some(Instant::now() + SETTLE);
    }
}

impl App {
    pub fn viewer(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        self.viewer.size = [full.width(), full.height()];
        self.viewer.center = full.center();
        ui.painter().rect_filled(full, 0, t.border);
        let (flat, solid) = stage::split(full, self.doc.view.mode);
        self.viewer.readout.clear();
        self.draft_keys(ui);
        let dt = f64::from(ui.input(|i| i.stable_dt).min(0.1));
        self.turn_camera(dt);
        let flows = {
            let w = self.viewer.window.filter(|_| flat.is_some());
            self.engine.advance_flows(&self.doc, dt, w.as_ref())
        };
        if flows {
            self.viewer.touch();
            ui.ctx().request_repaint();
        }
        if let Some(r) = flat {
            self.plane_view(ui, r, &t);
        } else {
            self.viewer.window = None;
        }
        if let Some(r) = solid {
            self.space_view(ui, r, &t);
        } else {
            self.release_texture();
        }
        self.apply_fit(ui);
        self.overlays(ui, full, flat, solid, &t);
    }

    /// Al ocultar la vista 3D se devuelve su memoria de vídeo.
    fn release_texture(&mut self) {
        if let Some(id) = self.viewer.texture.take() {
            self.gpu.renderer.write().free_texture(&id);
            self.renderer.release();
            self.viewer.last = None;
        }
    }

    fn turn_camera(&mut self, dt: f64) {
        let Some((yaw, pitch)) = self.viewer.turn else {
            return;
        };
        let k = 1.0 - (-dt * 16.0).exp();
        let mut done = false;
        self.navigate(|v| {
            let c = &mut v.camera;
            let d = (yaw - c.yaw + 180.0).rem_euclid(360.0) - 180.0;
            c.yaw += d * k;
            c.pitch += (pitch - c.pitch) * k;
            if d.abs() < 0.3 && (pitch - c.pitch).abs() < 0.3 {
                (c.yaw, c.pitch) = (yaw, pitch);
                done = true;
            }
        });
        self.viewer.touch();
        if done {
            self.viewer.turn = None;
        }
        self.ctx.request_repaint();
    }

    // --- Plano -------------------------------------------------------------

    fn plane_view(&mut self, ui: &mut Ui, rect: Rect, t: &Tokens) {
        let r = ui.interact(rect, Id::unique("plane"), Sense::click_and_drag());
        self.focus_viewer(&r);
        let m = Map::new(rect, &self.doc.view.plane);
        let w = m.window(f64::from(ui.pixels_per_point()));
        // En una sección, el plano no es el suelo donde están los puntos.
        let slice = self.doc.view.section.map(|s| Slice::of(&s));
        let held = slice.is_none() && self.drag_point(ui, &r, Sight::Flat(&m, &w));
        self.plane_input(ui, &r, &m, held);
        let doc = self.doc.clone();
        let bar = stage::CONTROLS;
        let m = stage::paint_plane(ui.painter(), rect, &doc, &mut self.engine, t, true, bar);
        let w = m.window(f64::from(ui.pixels_per_point()));
        self.viewer.window = Some(w);
        let p = ui.painter().with_clip_rect(rect);
        if let Some(s) = slice {
            self.slice_view(ui, &r, &m, &s, &w, t);
            return;
        }

        // Puntos notables de la curva seleccionada.
        let marks = match self.index() {
            Some(i) => {
                let v = m.range();
                let mut n = self.engine.notable(&doc, i, &w);
                n.retain(|k| k.at[0] >= v[0][0] && k.at[0] <= v[0][1]);
                n
            }
            None => Vec::new(),
        };
        let cursor = r.hover_pos().filter(|_| !r.dragged());
        if self.viewer.draft.is_some() {
            self.paint_sketch(ui, &m, &w, cursor, t);
            if let Some(c) = cursor {
                let at = m.to_world(c);
                self.viewer.readout = stage::pair(at[0], at[1]);
                if r.clicked() {
                    self.draft_click(ui, Sight::Flat(&m, &w), c);
                }
            }
            return;
        }
        if held {
            self.show_held(ui, rect, Sight::Flat(&m, &w), t);
        }
        let mut near: Option<(f32, &Mark)> = None;
        for k in &marks {
            let at = m.to_screen([k.at[0], k.at[1]]);
            p.circle(at, 3.5, t.canvas, Stroke::new(1.5, t.text2));
            let d = cursor.map_or(f32::MAX, |c| c.distance(at));
            if d < 11.0 && near.is_none_or(|n| d < n.0) {
                near = Some((d, k));
            }
        }
        let Some(c) = cursor else { return };
        let world = m.to_world(c);
        self.viewer.readout = stage::pair(world[0], world[1]);
        if let Some(i) = self.engine.picture_row(&doc, self.index()) {
            if let Some(r) = self.engine.read_picture(&doc, i, world) {
                self.viewer.readout = stage::reading(world, &r, self.lang());
            }
        }
        let spot = if let Some((_, k)) = near {
            let at = [k.at[0], k.at[1]];
            Some((at, self.t(k.kind.name()).to_owned(), t.text))
        } else {
            self.engine
                .trace_plane(&doc, &m, &w, c, 12.0, &|_| false)
                .map(|h| {
                    let color = crate::engine::row_color(&doc.expressions[h.row], t.is_dark());
                    ([h.at[0], h.at[1]], String::new(), color)
                })
        };
        if let Some((at, name, color)) = &spot {
            let s = m.to_screen(*at);
            plane::dot(&p, s, 5.0, *color, t.canvas);
            let mut text = self.flat_text(*at);
            if !name.is_empty() {
                text = format!("{name}  {text}");
            }
            bubble(&p, rect, s, &text, t);
        }
        let sight = Sight::Flat(&m, &w);
        self.show_handle(ui, sight, c, t);
        let hit = self
            .engine
            .trace_plane(&doc, &m, &w, c, 12.0, &|_| false)
            .filter(|_| near.is_none());
        if r.clicked() && !self.select_figure(sight, c, hit) {
            self.click_plane(&m, c, spot.as_ref().map(|s| s.0));
        }
        if r.double_clicked() && spot.is_none() && !self.is_phase() {
            self.viewer.fit = true;
        }
        let r2 = r;
        egui::Popup::context_menu(&r2).show(|ui| self.viewer_menu(ui));
    }

    /// Coordenadas del plano en el sistema elegido.
    fn flat_text(&self, p: [f64; 2]) -> String {
        if self.doc.view.coords == mathaxis_core::document::Coords::Polar {
            let a = p[1].atan2(p[0]).to_degrees();
            return format!(
                "r {}  θ {}°",
                stage::short(p[0].hypot(p[1])),
                stage::short(a)
            );
        }
        stage::pair(p[0], p[1])
    }

    /// Coordenadas del punto que se arrastra, junto a él.
    fn show_held(&mut self, ui: &Ui, rect: Rect, v: Sight, t: &Tokens) {
        let Some((at, s)) = self.held_at(v) else {
            return;
        };
        let text = if v.solid() {
            stage::coords_text(at, self.doc.view.coords)
        } else {
            self.flat_text([at[0], at[1]])
        };
        let p = ui.painter().with_clip_rect(rect);
        p.circle_stroke(s, 10.0, Stroke::new(1.5, t.accent));
        bubble(&p, rect, s, &text, t);
        self.viewer.readout = text;
    }

    fn plane_input(&mut self, ui: &Ui, r: &egui::Response, m: &Map, held: bool) {
        let u = m.unit;
        if let Some(g) = gesture(ui, r) {
            let at = m.to_world(g.center_pos);
            let k = f64::from(g.zoom_delta);
            self.navigate(|v| {
                let q = &mut v.plane;
                q.width /= k;
                let d = [
                    -f64::from(g.translation_delta.x) * u[0],
                    f64::from(g.translation_delta.y) * u[1],
                ];
                for j in 0..2 {
                    q.center[j] = at[j] + (q.center[j] - at[j]) / k + d[j];
                }
            });
            self.refresh();
            self.viewer.touch();
            return;
        }
        let d = r.drag_delta();
        if !held && r.dragged() && d != egui::Vec2::ZERO {
            self.navigate(|v| {
                v.plane.center[0] -= f64::from(d.x) * u[0];
                v.plane.center[1] += f64::from(d.y) * u[1];
            });
            self.refresh();
            self.viewer.touch();
        }
        let Some(c) = r.hover_pos() else { return };
        let (scroll, pinch, shift) =
            ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta(), i.modifiers.shift));
        let k = f64::from(pinch) * (f64::from(scroll) / 220.0).exp();
        if k != 1.0 && k.is_finite() {
            let at = m.to_world(c);
            self.navigate(|v| {
                let q = &mut v.plane;
                // Con Mayús solo cambia la escala vertical.
                if shift {
                    q.stretch /= k;
                } else {
                    q.width /= k;
                    q.center[0] = at[0] + (q.center[0] - at[0]) / k;
                }
                q.center[1] = at[1] + (q.center[1] - at[1]) / k;
            });
            self.refresh();
            self.viewer.touch();
        }
    }

    /// Hay un retrato de fases donde cada clic añade una trayectoria.
    fn is_phase(&self) -> bool {
        self.engine.leaders(&self.doc).first().is_some_and(|i| {
            self.engine.source(*i).is_some_and(|s| {
                matches!(&s, Source::Ode(o) if o.states.len() == 2)
                    && self.doc.simulation(&s.key()).view == SimView::Phase
            })
        })
    }

    fn click_plane(&mut self, m: &Map, c: Pos2, spot: Option<[f64; 2]>) {
        // Un clic sobre un punto fijado lo quita.
        let hit = self
            .doc
            .view
            .pins
            .iter()
            .position(|p| p.flat && m.to_screen([p.at[0], p.at[1]]).distance(c) < 9.0);
        if let Some(k) = hit {
            self.view(|v| {
                v.pins.remove(k);
            });
            return;
        }
        if self.is_phase() {
            let leader = self.engine.leaders(&self.doc).first().copied();
            if let Some(s) = leader.and_then(|i| self.engine.source(i)) {
                let at = m.to_world(c);
                let key = s.key();
                if self.doc.simulation(&key).starts.len() + 1 >= MAX_STARTS {
                    let t = self.tf(S::TooManyStarts, &[&MAX_STARTS.to_string()]);
                    self.error(t);
                    return;
                }
                let round = |x: f64, u: f64| {
                    let s = 10f64.powf(u.log10().floor());
                    (x / s).round() * s
                };
                let at = [round(at[0], m.unit[0]), round(at[1], m.unit[1])];
                self.simulate(&key, |s| {
                    // El resto de los ejes elegidos no cambia el orden de estados.
                    let ax = crate::dynamics::axes(s, 2, 2);
                    let mut y = vec![0.0; 2];
                    y[ax[0]] = at[0];
                    y[ax[1]] = at[1];
                    s.starts.push(y);
                });
                return;
            }
        }
        if let Some(at) = spot {
            self.view(|v| {
                v.pins.push(Pin {
                    at: [at[0], at[1], 0.0],
                    flat: true,
                });
            });
        }
    }

    // --- Espacio -----------------------------------------------------------

    fn space_view(&mut self, ui: &mut Ui, rect: Rect, t: &Tokens) {
        let r = ui.interact(rect, Id::unique("space"), Sense::click_and_drag());
        self.focus_viewer(&r);
        let k = f64::from(ui.pixels_per_point());
        let pixels = [f64::from(rect.width()) * k, f64::from(rect.height()) * k];
        let eye = eye_of(&self.doc.view, pixels);
        let sight = Sight::Solid(&eye, rect, k);
        let slid = self.drag_slice(ui, &r, sight);
        let held = slid || self.drag_point(ui, &r, sight);
        self.space_input(ui, &r, rect, held);
        let aim = r.hover_pos().filter(|_| !r.dragged());
        self.engine.sketch = if self.viewer.draft.is_some() {
            self.sketch(ui, sight, aim)
        } else {
            self.drag_guide()
        };
        let moving = self.viewer.moving.is_some_and(|m| m > Instant::now())
            || self.engine.play.values().any(|p| p.playing)
            || !self.hub.animated.lock().is_empty();
        let q = if moving {
            ui.ctx().request_repaint_after(SETTLE);
            Quality::MOVING
        } else {
            Quality::STILL
        };
        let q = self.settings.detail.apply(q);
        let doc = self.doc.clone();
        let (gpu, texture) = (&self.gpu, &mut self.viewer.texture);
        let mut register = |s: &mathaxis_render::Renderer, fresh: bool| {
            let Some(v) = s.view() else {
                return texture.unwrap_or_default();
            };
            let f = wgpu::FilterMode::Linear;
            let mut g = gpu.renderer.write();
            match *texture {
                Some(id) => {
                    if fresh {
                        g.update_egui_texture_from_wgpu_texture(&gpu.device, v, f, id);
                    }
                    id
                }
                None => {
                    let id = g.register_native_texture(&gpu.device, v, f);
                    *texture = Some(id);
                    id
                }
            }
        };
        let eye = stage::paint_space(
            ui.painter(),
            rect,
            &doc,
            &mut self.engine,
            &mut self.renderer,
            q,
            t,
            true,
            &mut self.viewer.last,
            // El reproductor llega hasta aquí en un visor estrecho.
            if rect.width() < 640.0 { 44.0 } else { 0.0 },
            &mut register,
        );
        let sight = Sight::Solid(&eye, rect, k);
        self.show_slice(ui, sight, r.hover_pos(), t);
        if slid {
            return;
        }
        if self.viewer.draft.is_some() {
            if let Some(c) = aim.filter(|_| r.clicked()) {
                self.draft_click(ui, sight, c);
            }
            return;
        }
        if held {
            self.show_held(ui, rect, sight, t);
            return;
        }
        self.notice(ui, rect, &doc, &eye, t);
        let Some(c) = r.hover_pos().filter(|_| !r.dragged()) else {
            return;
        };
        let at = |c: Pos2| {
            [
                f64::from(c.x - rect.left()) * k,
                f64::from(c.y - rect.top()) * k,
            ]
        };
        let hit = self.engine.trace_space(&doc, &eye, at(c), 11.0 * k);
        // Sin nada debajo, el punto que está a la distancia de lo que se mira.
        self.viewer.under = Some(hit.map_or_else(
            || {
                let r = eye.ray(at(c));
                let depth = |p| {
                    let q = eye.to_norm(p);
                    (0..3).map(|k| q[k] * eye.forward[k]).sum::<f64>()
                };
                let (a, b) = (depth(r.at(0.0)), depth(r.at(1.0)));
                r.at(a / (a - b))
            },
            |h| h.at,
        ));
        if let Some(h) = &hit {
            self.show_hit(ui, rect, &eye, h, k, t);
        }
        self.show_handle(ui, sight, c, t);
        if r.clicked() && !self.select_figure(sight, c, hit) {
            let near = |p: &Pin| {
                !p.flat
                    && eye.project(p.at).is_some_and(|q| {
                        let q = rect.min + vec2((q[0] / k) as f32, (q[1] / k) as f32);
                        q.distance(c) < 9.0
                    })
            };
            if let Some(i) = doc.view.pins.iter().position(near) {
                self.view(|v| {
                    v.pins.remove(i);
                });
            } else if let Some(h) = hit {
                self.view(|v| {
                    v.pins.push(Pin {
                        at: h.at,
                        flat: false,
                    });
                });
            }
        }
        if r.double_clicked() && hit.is_none() {
            self.viewer.fit = true;
        }
        // El botón derecho desplaza; solo un clic sin arrastre abre el menú.
        egui::Popup::context_menu(&r).show(|ui| self.viewer_menu(ui));
    }

    fn show_hit(&mut self, ui: &Ui, rect: Rect, eye: &Eye, h: &Hit, k: f64, t: &Tokens) {
        let Some(q) = eye.project(h.at) else { return };
        let s = rect.min + vec2((q[0] / k) as f32, (q[1] / k) as f32);
        let p = ui.painter().with_clip_rect(rect);
        let color = crate::engine::row_color(&self.doc.expressions[h.row], t.is_dark());
        plane::dot(&p, s, 4.5, color, t.canvas);
        let text = stage::coords_text(h.at, self.doc.view.coords);
        bubble(&p, rect, s, &text, t);
        self.viewer.readout = text;
    }

    fn space_input(&mut self, ui: &Ui, r: &egui::Response, rect: Rect, held: bool) {
        let size = [f64::from(rect.width()), f64::from(rect.height())];
        if let Some(g) = gesture(ui, r) {
            self.viewer.turn = None;
            self.navigate(|v| {
                pan_space(v, size, g.translation_delta);
                let turn = f64::from(g.rotation_delta.to_degrees());
                v.camera.yaw = (v.camera.yaw + turn).rem_euclid(360.0);
                zoom(v, f64::from(g.zoom_delta), None);
            });
            self.refresh();
            self.viewer.touch();
            return;
        }
        let d = r.drag_delta();
        if !held && r.dragged() && d != egui::Vec2::ZERO {
            let shift = ui.input(|i| i.modifiers.shift);
            let pan = shift
                || r.dragged_by(PointerButton::Secondary)
                || r.dragged_by(PointerButton::Middle);
            self.viewer.turn = None;
            self.navigate(|v| {
                if pan {
                    pan_space(v, size, d);
                } else {
                    v.camera.yaw = (v.camera.yaw - f64::from(d.x) * 0.45).rem_euclid(360.0);
                    v.camera.pitch = (v.camera.pitch + f64::from(d.y) * 0.45).clamp(-90.0, 90.0);
                }
            });
            self.refresh();
            self.viewer.touch();
        }
        if r.hover_pos().is_none() {
            return;
        }
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
        let k = f64::from(pinch) * (f64::from(scroll) / 260.0).exp();
        if k != 1.0 && k.is_finite() {
            let under = self.viewer.under;
            self.navigate(|v| zoom(v, k, under));
            self.refresh();
            self.viewer.touch();
        }
    }

    /// Pulsar en el visor le da el foco: los atajos de una tecla van a él.
    fn focus_viewer(&self, r: &egui::Response) {
        if r.is_pointer_button_down_on() {
            self.drop_focus();
        }
    }

    fn viewer_menu(&mut self, ui: &mut Ui) {
        ui.set_width(220.0);
        for c in [Cmd::Fit, Cmd::FitRow, Cmd::CopyImage, Cmd::Image] {
            self.menu_item(ui, c);
        }
        if !self.doc.view.pins.is_empty()
            && crate::list::item(ui, Icon::Pin, self.t(S::ClearPins), "").clicked()
        {
            self.view(|v| v.pins.clear());
            ui.close();
        }
        if let Some((_, s)) = self.system() {
            let key = s.key();
            if !self.doc.simulation(&key).starts.is_empty()
                && crate::list::item(ui, Icon::Trash, self.t(S::ClearStarts), "").clicked()
            {
                self.simulate(&key, |s| s.starts.clear());
                ui.close();
            }
        }
    }

    // --- Encuadre ----------------------------------------------------------

    /// Ofrece encuadrar lo que queda fuera, sin mover la vista por su cuenta.
    fn notice(&mut self, ui: &mut Ui, rect: Rect, doc: &Document, eye: &Eye, t: &Tokens) {
        let deep = crate::engine::is_deep(eye);
        if self.viewer.fit || self.show.is_some() {
            return;
        }
        // Se pregunta en todos los fotogramas: lo que se deja de pedir se cancela.
        let over = self.engine.overflow(doc);
        if self.engine.busy() > 0 {
            return;
        }
        let keys: HashMap<String, u64> = (0..doc.expressions.len())
            .map(|i| (doc.expressions[i].id.clone(), self.engine.content(i)))
            .collect();
        let moving = self.viewer.moving.is_some_and(|m| m > Instant::now());
        let known = self.viewer.known.get_or_insert_with(|| keys.clone());
        if moving {
            // Quien mueve la vista decide lo que quiere ver.
            known.clone_from(&keys);
        }
        let known = known.clone();
        let (text, button, cmd, about) = if eye.open {
            let list = self.engine.hidden(doc, eye);
            let lost: Vec<usize> = list
                .into_iter()
                .filter(|(i, all)| {
                    let id = &doc.expressions[*i].id;
                    *all || known.get(id) != keys.get(id)
                })
                .map(|x| x.0)
                .collect();
            if lost.is_empty() {
                if deep {
                    chip(ui, rect, self.t(S::DeepZoom), None, t);
                }
                return;
            }
            let about = crate::worker::key(|k| {
                k.debug(&lost);
            });
            (S::OutOfView, S::Fit, Cmd::Fit, about)
        } else {
            let Some(b) = over else {
                return;
            };
            let about = crate::worker::key(|k| {
                k.debug(&b);
            });
            (S::OutOfBox, S::Enlarge, Cmd::Enlarge, about)
        };
        if self.viewer.quiet == about {
            return;
        }
        match chip(ui, rect, self.t(text), Some(self.t(button)), t) {
            Some(true) => self.exec(cmd),
            Some(false) => self.viewer.quiet = about,
            None => {}
        }
    }

    fn apply_fit(&mut self, ui: &Ui) {
        if !self.viewer.fit {
            self.viewer.waiting = None;
            return;
        }
        // La orden que pide encuadrar cambia el documento, y este fotograma se ha
        // dibujado todavía con el anterior; tras el primer objeto, además, la
        // vista puede pasar del espacio al plano.
        let stale = !Arc::ptr_eq(&self.base, self.hub.session.lock().doc());
        if stale || !self.has_followed() {
            ui.ctx().request_repaint();
            return;
        }
        // Se espera a los cálculos en curso, pero no para siempre.
        let since = *self.viewer.waiting.get_or_insert_with(Instant::now);
        if self.engine.busy() > 0 && since.elapsed() < Duration::from_secs(3) {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            return;
        }
        self.viewer.fit = false;
        self.viewer.waiting = None;
        let doc = self.doc.clone();
        let (flat, solid) = stage::split(ui.max_rect(), doc.view.mode);
        let size = |r: Rect| [f64::from(r.width()), f64::from(r.height())];
        let solid = solid.filter(|_| !std::mem::take(&mut self.viewer.flat));
        let plane = flat.zip(self.viewer.window).map(|(r, w)| (size(r), w));
        let old = doc.view.bounds;
        let only = self.viewer.only.take().and_then(|id| doc.index(&id).ok());
        let rows = only.map(|i| self.engine.companions(i));
        self.viewer.known = None;
        if let Some(v) = self
            .engine
            .fit(&doc, plane, solid.map(size), rows.as_deref())
        {
            if v.bounds == old {
                self.navigate(|x| *x = v);
            } else {
                // Los límites de la caja sí forman parte del documento.
                self.view(|x| *x = v);
                self.seal();
            }
        }
        self.viewer.touch();
        ui.ctx().request_repaint();
    }

    // --- Controles sobre el dibujo -----------------------------------------

    fn overlays(
        &mut self,
        ui: &mut Ui,
        full: Rect,
        flat: Option<Rect>,
        solid: Option<Rect>,
        t: &Tokens,
    ) {
        if self.show.is_none() {
            self.mode_bar(ui, full);
            if let Some(r) = solid {
                self.side_bar(ui, r, full);
            }
        }
        let bar = self.transport(ui, full, t);
        let bar = self.clock_bar(ui, full, bar).or(bar);
        self.engine.player = bar;
        if !self.viewer.readout.is_empty() {
            let g = ui.painter().layout_no_wrap(
                self.viewer.readout.clone(),
                theme::mono(11.0),
                t.text2,
            );
            let mut r = Rect::from_min_size(
                pos2(full.left() + 10.0, full.bottom() - 30.0),
                g.size() + vec2(14.0, 6.0),
            );
            // En un visor estrecho sube para no quedar bajo el reproductor.
            if let Some(b) = bar.filter(|b| b.intersects(r)) {
                r = r.translate(vec2(0.0, b.top() - 6.0 - r.bottom()));
            }
            ui.painter()
                .rect_filled(r, theme::RADIUS, t.panel.gamma_multiply(0.85));
            ui.painter().galley(r.min + vec2(7.0, 3.0), g, t.text2);
        }
        self.show_controls(ui, full);
        self.busy_note(ui, full, t);
        if let Some(text) = self.draft_hint() {
            let v = match (flat, solid) {
                (Some(a), Some(b)) if a.top() != b.top() => a.union(b),
                (Some(a), Some(_)) => a,
                _ => full,
            };
            chip(ui, v, &text, None, t);
            return;
        }
        let nothing = self
            .doc
            .expressions
            .iter()
            .all(|r| r.data.is_none() && (!r.is_expression() || r.input.trim().is_empty()));
        if nothing && self.show.is_none() {
            let r = flat.or(solid).unwrap_or(full);
            let g = ui.painter().layout_no_wrap(
                self.t(S::ViewerHint).into(),
                egui::FontId::proportional(13.0),
                t.text2,
            );
            let at = pos2(r.center().x, r.bottom() - 34.0);
            let b = Rect::from_center_size(at, g.size() + vec2(24.0, 14.0));
            let line = Stroke::new(1.0, t.border);
            ui.painter()
                .rect(b, theme::RADIUS, t.panel, line, StrokeKind::Inside);
            ui.painter().galley(at - g.size() / 2.0, g, t.text2);
        }
    }

    fn mode_bar(&mut self, ui: &mut Ui, full: Rect) {
        let r = Rect::from_min_size(
            pos2(full.right() - 206.0, full.top() + 10.0),
            vec2(196.0, 26.0),
        );
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("mode").max_rect(r));
        let mut m = self.doc.view.mode;
        let items = [
            (ViewMode::D2, "2D"),
            (ViewMode::D3, "3D"),
            (ViewMode::Split, self.t(S::ModeSplit)),
        ];
        if widgets::segmented(&mut c, &mut m, &items) {
            self.exec(Cmd::Mode(m));
        }
        // La unidad de los ángulos cambia lo que significa `sin(30)`: siempre a
        // la vista.
        let radians = self.doc.angles.is_radians();
        let r = Rect::from_min_size(r.min - vec2(50.0, 0.0), vec2(46.0, 26.0));
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("angles").max_rect(r));
        let (text, hint) = if radians {
            ("RAD", S::AnglesRadians)
        } else {
            ("DEG", S::AnglesDegrees)
        };
        if Btn::new(text)
            .active(!radians)
            .height(26.0)
            .full()
            .hint(self.t(hint))
            .show(&mut c)
            .clicked()
        {
            self.exec(Cmd::Angles);
        }
    }

    /// Tiempo global `t`: reproducir, volver al principio y velocidad.
    fn clock_bar(&mut self, ui: &mut Ui, full: Rect, under: Option<Rect>) -> Option<Rect> {
        let p = self.clock()?.clone();
        let t = Tokens::of(ui);
        let y = under.map_or(full.bottom() - 30.0, |r| r.top() - 24.0);
        let area = Rect::from_center_size(pos2(full.center().x, y), vec2(212.0, 34.0));
        ui.painter().rect(
            area,
            CornerRadius::same(7),
            t.panel,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
        let mut c = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("clock")
                .max_rect(area.shrink2(vec2(6.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        c.spacing_mut().item_spacing.x = 4.0;
        let on = self.hub.animated.lock().contains_key("t");
        let icon = if on { Icon::Pause } else { Icon::Play };
        for (icon, active, hint, cmd) in [
            (Icon::Restart, false, S::RewindClock, Cmd::Rewind),
            (icon, on, S::ClockTime, Cmd::Clock),
        ] {
            let b = Btn::icon(icon).active(active).height(24.0);
            if b.hint(self.t(hint)).show(&mut c).clicked() {
                self.exec(cmd);
            }
        }
        let (rect, _) = c.allocate_exact_size(vec2(76.0, 24.0), Sense::hover());
        c.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("t = {:.2}", p.value),
            theme::mono(11.5),
            t.text,
        );
        let mut speed = p.speed;
        let r = c.add_sized(
            vec2(56.0, 20.0),
            egui::DragValue::new(&mut speed)
                .range(0.01..=100.0)
                .speed(0.02)
                .max_decimals(2)
                .suffix("×"),
        );
        if r.on_hover_text(self.t(S::Speed)).changed() {
            self.set_param(
                "t",
                mathaxis_core::document::ParamPatch {
                    speed: Some(speed),
                    ..Default::default()
                },
            );
        }
        Some(under.map_or(area, |r| r.union(area)))
    }

    /// Orientaciones, proyección y encuadre de la vista 3D.
    fn side_bar(&mut self, ui: &mut Ui, r: Rect, full: Rect) {
        // En la vista única queda bajo el selector; en la dividida, en su lado.
        let top = if r.right() == full.right() {
            42.0
        } else {
            10.0
        };
        let area = Rect::from_min_size(pos2(r.right() - 206.0, r.top() + top), vec2(196.0, 24.0));
        let mut c = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("side")
                .max_rect(area)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        c.spacing_mut().item_spacing.x = 3.0;
        let ortho = self.doc.view.camera.orthographic;
        let hint = self.t(if ortho {
            S::Orthographic
        } else {
            S::Perspective
        });
        if Btn::icon(Icon::Cube)
            .active(ortho)
            .height(22.0)
            .hint(hint)
            .show(&mut c)
            .clicked()
        {
            self.navigate(|v| v.camera.orthographic ^= true);
        }
        for (s, text) in [
            (Side::Yz, "YZ"),
            (Side::Xz, "XZ"),
            (Side::Xy, "XY"),
            (Side::Iso, "Iso"),
        ] {
            let hint = self.t(Cmd::Side(s).label());
            if Btn::new(text)
                .kind(widgets::Kind::Ghost)
                .height(22.0)
                .hint(hint)
                .show(&mut c)
                .clicked()
            {
                self.exec(Cmd::Side(s));
            }
        }
    }

    /// Reproducción del sistema dinámico activo.
    fn transport(&mut self, ui: &mut Ui, full: Rect, t: &Tokens) -> Option<Rect> {
        let i = *self.engine.leaders(&self.doc).first()?;
        let i = self.system().map_or(i, |s| s.0);
        let src = self.engine.source(i)?;
        let key = src.key();
        let sim = self.doc.simulation(&key);
        if !sim.view.moves() && !src.is_pde() {
            return None;
        }
        let (from, to) = self.engine.span(&key)?;
        let w = (full.width() - 40.0).min(460.0);
        let area =
            Rect::from_center_size(pos2(full.center().x, full.bottom() - 30.0), vec2(w, 36.0));
        let p = ui.painter();
        p.rect(
            area,
            CornerRadius::same(7),
            t.panel,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
        let mut c = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("transport")
                .max_rect(area.shrink2(vec2(8.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        c.spacing_mut().item_spacing.x = 6.0;
        let now = self.engine.play.get(&key).copied();
        let playing = now.is_some_and(|p| p.playing);
        if Btn::icon(Icon::Restart)
            .height(24.0)
            .hint(self.t(S::Restart))
            .show(&mut c)
            .clicked()
        {
            self.exec(Cmd::Restart);
        }
        let (icon, hint) = if playing {
            (Icon::Pause, S::Pause)
        } else {
            (Icon::Play, S::Play)
        };
        if Btn::icon(icon)
            .active(playing)
            .height(24.0)
            .hint(self.t(hint))
            .show(&mut c)
            .clicked()
        {
            self.exec(Cmd::Play);
        }
        // Sin reproducir se ve la solución entera, salvo la de un mecanismo.
        let still = if sim.mechanism != Mechanism::None && sim.view == SimView::Trajectory {
            from
        } else {
            to
        };
        let time = now.map_or(still, |p| p.time);
        let label = if src.is_map() {
            let n = src.first();
            format!("n = {} / {}", n + time as i64, n + to as i64)
        } else {
            format!("t = {time:.2} / {}", mathaxis_core::num::fmt_sig(to, 4))
        };
        let g = c
            .painter()
            .layout_no_wrap(label, theme::mono(11.0), t.text2);
        let bar = (c.available_width() - 120.0 - 58.0 - 14.0).max(40.0);
        let (rect, r) = c.allocate_exact_size(vec2(bar, 24.0), Sense::click_and_drag());
        let u = ((time - from) / (to - from)).clamp(0.0, 1.0) as f32;
        let (a, b, y) = (rect.left() + 5.0, rect.right() - 5.0, rect.center().y);
        let x = egui::lerp(a..=b, u);
        let q = c.painter();
        let rail = |a: f32, b: f32| Rect::from_min_max(pos2(a, y - 1.5), pos2(b, y + 1.5));
        q.rect_filled(rail(a, b), 2, t.border);
        q.rect_filled(rail(a, x), 2, t.accent);
        q.circle(
            pos2(x, y),
            5.5,
            if r.hovered() || r.dragged() {
                t.accent
            } else {
                t.panel
            },
            Stroke::new(1.5, t.accent),
        );
        if let Some(c) = r.interact_pointer_pos() {
            let u = f64::from(((c.x - a) / (b - a)).clamp(0.0, 1.0));
            self.engine.play.insert(
                key.clone(),
                Play {
                    time: from + u * (to - from),
                    playing: false,
                },
            );
            ui.ctx().request_repaint();
        }
        let (rect, _) = c.allocate_exact_size(vec2(120.0, 24.0), Sense::hover());
        c.painter().galley(
            pos2(rect.left(), rect.center().y - g.size().y / 2.0),
            g,
            t.text2,
        );
        let mut speed = sim.speed;
        let r = c.add_sized(
            vec2(56.0, 20.0),
            egui::DragValue::new(&mut speed)
                .range(0.01..=1000.0)
                .speed(0.05)
                .max_decimals(2)
                .suffix("×"),
        );
        if r.on_hover_text(self.t(S::Speed)).changed() {
            self.simulate(&key, |s| s.speed = speed);
        }
        Some(area)
    }

    /// Cálculos largos del sistema activo, con su progreso y cancelación.
    fn busy_note(&mut self, ui: &mut Ui, full: Rect, t: &Tokens) {
        let running: Vec<(String, f32)> = self
            .engine
            .leaders(&self.doc)
            .into_iter()
            .filter_map(|i| {
                let k = self.engine.source(i)?.key();
                let p = self.engine.run_progress(&k)?;
                Some((k, p))
            })
            .collect();
        let compiling = self.renderer.pending();
        let drawing = self.is_blank();
        if running.is_empty() && !compiling && !drawing {
            return;
        }
        let area = Rect::from_min_size(full.min + vec2(10.0, 10.0), vec2(230.0, 30.0));
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("busy").max_rect(area));
        Frame::new()
            .fill(t.panel.gamma_multiply(0.92))
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(theme::RADIUS)
            .inner_margin(Margin::symmetric(9, 5))
            .show(&mut c, |ui| {
                for (k, p) in running {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(self.t(S::Computing))
                                .size(11.0)
                                .color(t.text2),
                        );
                        ui.allocate_ui(vec2(80.0, 4.0), |ui| widgets::progress(ui, p));
                        if Btn::icon(Icon::Close)
                            .height(18.0)
                            .hint(self.t(S::Cancel))
                            .show(ui)
                            .clicked()
                        {
                            self.engine.cancel_run(&k);
                        }
                    });
                }
                for (on, s) in [(compiling, S::Compiling), (drawing, S::Computing)] {
                    if on {
                        ui.label(RichText::new(self.t(s)).size(11.0).color(t.text2));
                    }
                }
            });
    }

    /// Una imagen del plano se está calculando y no hay otra que enseñar.
    fn is_blank(&self) -> bool {
        let rows = self.doc.expressions.iter();
        let mut rows = rows.filter(|r| self.engine.is_drawing(&r.id)).peekable();
        if rows.peek().is_none() {
            return false;
        }
        let g = self.gpu.renderer.read();
        let f = g.callback_resources.get::<Fields>();
        f.is_some_and(|f| rows.any(|r| !f.shows(&r.id)))
    }
}

/// Gesto con dos o más dedos sobre el visor.
fn gesture(ui: &Ui, r: &egui::Response) -> Option<egui::MultiTouchInfo> {
    let g = ui.input(egui::InputState::multi_touch)?;
    let ok = r.rect.contains(g.center_pos) && g.zoom_delta.is_finite() && g.zoom_delta > 0.0;
    ok.then_some(g)
}

/// Desplaza lo que se mira `d` puntos de la ventana.
fn pan_space(v: &mut View, size: [f64; 2], d: egui::Vec2) {
    let eye = eye_of(v, size);
    // Sin caja, las unidades siguen al zoom.
    let px = if eye.open {
        eye.pixel_at([0.0; 3]) * v.camera.distance / OPEN_DISTANCE
    } else {
        eye.pixel_at(v.camera.target)
    };
    for k in 0..3 {
        v.camera.target[k] += px * (f64::from(d.y) * eye.up[k] - f64::from(d.x) * eye.right[k]);
    }
}

/// Acerca o aleja la vista. Sin caja, lo que hay bajo el cursor no se mueve.
fn zoom(v: &mut View, k: f64, under: Option<[f64; 3]>) {
    if v.space == SpaceMode::Box {
        v.camera.distance = (v.camera.distance / k).clamp(0.4, 60.0);
        return;
    }
    let eye = eye_of(v, [1.0, 1.0]);
    // Más allá, ni los números de doble precisión distinguen dos puntos.
    let fine = (0..3).any(|j| eye.unit[j] < 1e-11 * eye.center[j].abs());
    let next = v.camera.distance / k;
    if !(1e-9..=1e9).contains(&next) || (k > 1.0 && fine) {
        return;
    }
    if let Some(p) = under {
        for j in 0..3 {
            // Unidades del usuario por unidad del punto al que se mira.
            let base = eye.unit[j] * OPEN_DISTANCE / v.camera.distance;
            v.camera.target[j] += (p[j] - eye.center[j]) / base * (1.0 - 1.0 / k);
        }
    }
    v.camera.distance = next;
}

/// Aviso sobre el dibujo con un botón. Devuelve `true` si se pulsa y `false` si
/// se cierra.
fn chip(ui: &mut Ui, view: Rect, text: &str, button: Option<&str>, t: &Tokens) -> Option<bool> {
    let font = egui::FontId::proportional(12.0);
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), t.text);
    let b = button.map(|b| {
        ui.painter()
            .layout_no_wrap(b.to_owned(), font, t.text)
            .size()
            .x
            + 22.0
    });
    let w = g.size().x + 20.0 + b.map_or(0.0, |b| b + 34.0);
    // Bajo los controles si el visor es estrecho.
    let y = if view.width() > w + 540.0 { 24.0 } else { 88.0 };
    let r = Rect::from_center_size(pos2(view.center().x, view.top() + y), vec2(w, 30.0));
    ui.painter().rect(
        r,
        CornerRadius::same(7),
        t.panel,
        Stroke::new(1.0, t.border),
        StrokeKind::Inside,
    );
    let at = pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0);
    ui.painter().galley(at, g, t.text);
    let button = button?;
    let mut c = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("chip")
            .max_rect(r.shrink2(vec2(5.0, 0.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    c.spacing_mut().item_spacing.x = 3.0;
    let close = Btn::icon(Icon::Close).height(20.0).show(&mut c).clicked();
    let go = Btn::new(button)
        .kind(widgets::Kind::Primary)
        .height(22.0)
        .show(&mut c)
        .clicked();
    (go || close).then_some(go)
}

/// Etiqueta junto a un punto, siempre dentro de la vista.
pub fn bubble(p: &egui::Painter, view: Rect, at: Pos2, text: &str, t: &Tokens) {
    let g = p.layout_no_wrap(text.to_owned(), theme::mono(11.0), Color32::PLACEHOLDER);
    let size = g.size() + vec2(12.0, 7.0);
    let mut r = Rect::from_min_size(at + vec2(12.0, -12.0 - size.y), size);
    if r.right() > view.right() - 4.0 {
        r = r.translate(vec2(-size.x - 24.0, 0.0));
    }
    if r.top() < view.top() + 4.0 {
        r = r.translate(vec2(0.0, size.y + 24.0));
    }
    p.rect(
        r,
        theme::RADIUS,
        t.panel,
        Stroke::new(1.0, t.border),
        StrokeKind::Inside,
    );
    p.galley(r.min + vec2(6.0, 3.5), g, t.text);
}
