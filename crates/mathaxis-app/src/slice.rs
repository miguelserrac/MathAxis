//! Sección interactiva: el plano que se arrastra en el espacio y su corte en la
//! vista del plano.

use crate::{
    app::App,
    engine::{eye_of, section::Slice},
    geometry::{gap, Sight},
    icons::Icon,
    pieces::{Prim, Window},
    plane::{self, Map},
    stage,
    theme::Tokens,
    viewer::bubble,
    widgets::Btn,
};
use egui::{pos2, vec2, CursorIcon, PointerButton, Pos2, Response, Shape, Stroke, Ui};
use mathaxis_core::{
    document::{Pin, Section, ViewMode},
    S,
};
use mathaxis_geometry::mesh::dot;

/// Distancia, en puntos, a la que se agarra el plano.
const GRAB: f32 = 13.0;

impl App {
    /// Pone una sección vertical de cara a la cámara, o la quita.
    pub fn toggle_slice(&mut self) {
        self.seal();
        if self.doc.view.section.is_some() {
            self.view(|v| v.section = None);
        } else {
            self.view(|v| {
                let eye = eye_of(v, [900.0, 700.0]);
                let f = eye.forward;
                let k = usize::from(f[1].abs() > f[0].abs());
                let mut normal = [0.0; 3];
                normal[k] = if f[k] > 0.0 { -1.0 } else { 1.0 };
                v.section = Some(Section {
                    normal,
                    offset: snapped(dot(normal, eye.center), eye.unit[k]),
                    cut: true,
                });
                v.mode = ViewMode::Split;
            });
        }
        self.viewer.fit = true;
        self.viewer.flat = true;
    }

    /// Dónde se agarra el plano: el punto suyo más cercano a lo que se mira.
    fn slice_grip(&self, v: Sight) -> Option<(Slice, [f64; 3], Pos2)> {
        let Sight::Solid(eye, rect, _) = v else {
            return None;
        };
        let s = Slice::of(&self.doc.view.section?);
        let p = s.foot(eye.center);
        let at = v.screen(p)?;
        rect.shrink(8.0).contains(at).then_some((s, p, at))
    }

    /// Arrastra el plano a lo largo de su normal.
    pub fn drag_slice(&mut self, ui: &Ui, r: &Response, v: Sight) -> bool {
        let Sight::Solid(eye, ..) = v else {
            return false;
        };
        let Some((s, p, at)) = self.slice_grip(v) else {
            self.viewer.slide = None;
            return false;
        };
        let along = |c: Pos2| {
            // De frente, la normal no tiene dirección en la pantalla.
            if dot(eye.forward, s.n).abs() > 0.97 {
                return Some(f64::from(at.y - c.y) * v.unit(p));
            }
            let ray = eye.ray(v.pixel(c));
            gap(ray.from, ray.dir, p, s.n).map(|x| x.1)
        };
        if r.drag_started_by(PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin());
            let from = from.filter(|c| c.distance(at) < GRAB);
            if let Some(x) = from.and_then(along) {
                self.seal();
                self.viewer.slide = Some(x);
            }
        }
        let Some(start) = self.viewer.slide else {
            return false;
        };
        if !r.dragged_by(PointerButton::Primary) {
            self.viewer.slide = None;
            self.seal();
            return false;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if let Some(x) = r.interact_pointer_pos().and_then(along) {
            let mut d = s.d + x - start;
            if !ui.input(|i| i.modifiers.alt) {
                let u = (0..3).map(|k| eye.unit[k] * s.n[k].abs()).sum();
                d = snapped(d, u);
            }
            if d.is_finite() && d != s.d {
                self.view(|v| {
                    if let Some(old) = &mut v.section {
                        // La normal del documento puede no ser unitaria.
                        old.offset = d * dot(old.normal, s.n);
                    }
                });
                self.refresh();
                self.viewer.touch();
            }
        }
        true
    }

    /// Tirador del plano, con las dos direcciones en las que se mueve.
    pub fn show_slice(&mut self, ui: &Ui, v: Sight, cursor: Option<Pos2>, t: &Tokens) {
        let Some((s, p, at)) = self.slice_grip(v) else {
            return;
        };
        let Sight::Solid(_, rect, _) = v else { return };
        let q = ui.painter().with_clip_rect(rect);
        let hot = self.viewer.slide.is_some() || cursor.is_some_and(|c| c.distance(at) < GRAB);
        let u = v.unit(p) * 10.0;
        let tip = v.screen(std::array::from_fn(|k| p[k] + u * s.n[k]));
        let dir = tip.map_or(vec2(0.0, -1.0), |t| t - at);
        // De frente, la normal se ve como un punto: se señala hacia arriba.
        let dir = if dir.length() < 2.0 {
            vec2(0.0, -1.0)
        } else {
            dir.normalized()
        };
        let side = vec2(-dir.y, dir.x);
        for k in [1.0, -1.0] {
            let a = at + dir * k * 21.0;
            let b = at + dir * k * 14.0;
            q.add(Shape::convex_polygon(
                vec![a, b + side * 4.0, b - side * 4.0],
                t.accent,
                Stroke::NONE,
            ));
        }
        plane::dot(&q, at, if hot { 8.0 } else { 6.5 }, t.accent, t.canvas);
        if hot {
            let icon = if self.viewer.slide.is_some() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            };
            ui.ctx().set_cursor_icon(icon);
            bubble(&q, rect, at + vec2(10.0, -10.0), &s.equation(), t);
        }
    }

    /// Lo propio del corte en la vista del plano: su rótulo y su trazado.
    pub fn slice_view(
        &mut self,
        ui: &mut Ui,
        r: &Response,
        m: &Map,
        s: &Slice,
        w: &Window,
        t: &Tokens,
    ) {
        let tag = stage::slice_tag(ui.painter(), m.rect, s, t);
        let close = egui::Rect::from_min_size(pos2(tag.right() + 4.0, tag.top()), vec2(24.0, 24.0));
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("slice").max_rect(close));
        let b = Btn::icon(Icon::Close).height(24.0);
        if b.hint(self.t(S::SliceClose)).show(&mut c).clicked() {
            self.toggle_slice();
            return;
        }
        let Some(c) = r.hover_pos().filter(|_| !r.dragged()) else {
            return;
        };
        let doc = self.doc.clone();
        let mut best: Option<(f32, usize, [f64; 2])> = None;
        for (i, list) in self.engine.slice(&doc, s, Some(w)) {
            let Ok(list) = &*list else { continue };
            for p in list {
                let near = match &p.prim {
                    Prim::Line(l) => l
                        .windows(2)
                        .map(|q| nearest(m, c, [q[0][0], q[0][1]], [q[1][0], q[1][1]]))
                        .min_by(|a, b| a.0.total_cmp(&b.0)),
                    Prim::Point(q) => Some(nearest(m, c, [q[0], q[1]], [q[0], q[1]])),
                    _ => None,
                };
                if let Some((d, q)) = near.filter(|n| n.0 < 12.0) {
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, i, q));
                    }
                }
            }
        }
        let coords = self.doc.view.coords;
        let here = stage::coords_text(s.lift(m.to_world(c)), coords);
        self.viewer.readout = here;
        if let Some((_, i, q)) = best {
            let p = ui.painter().with_clip_rect(m.rect);
            let at = m.to_screen(q);
            let color = crate::engine::row_color(&doc.expressions[i], t.is_dark());
            plane::dot(&p, at, 5.0, color, t.canvas);
            let text = stage::coords_text(s.lift(q), coords);
            bubble(&p, m.rect, at, &text, t);
            self.viewer.readout = text;
            if r.clicked() {
                self.view(|v| {
                    v.pins.push(Pin {
                        at: s.lift(q),
                        flat: false,
                    });
                });
            }
        } else if r.double_clicked() {
            self.viewer.fit = true;
            self.viewer.flat = true;
        }
    }
}

/// Redondea una posición a una centésima, más o menos, de lo que se ve.
fn snapped(x: f64, unit: f64) -> f64 {
    let step = 10f64.powf((unit.abs().max(1e-300) / 5.0).log10().round()) / 10.0;
    let y = (x / step).round() * step;
    // Sin las cifras que deja la multiplicación: 0.30000000000000004.
    format!("{y:.12e}").parse().unwrap_or(y)
}

/// Punto del tramo `a b` más próximo al cursor y a cuántos puntos está.
fn nearest(m: &Map, c: Pos2, a: [f64; 2], b: [f64; 2]) -> (f32, [f64; 2]) {
    let (p, q) = (m.to_screen(a), m.to_screen(b));
    let d = q - p;
    let t = if d.length_sq() > 0.0 {
        ((c - p).dot(d) / d.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let at = [0, 1].map(|k| a[k] + f64::from(t) * (b[k] - a[k]));
    ((p + d * t).distance(c), at)
}
