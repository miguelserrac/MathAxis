//! Visor: dibuja el plano y el espacio en un `Painter` de egui. Lo comparten
//! la ventana, la exportación de imágenes y las capturas sin ventana.

use crate::{
    engine::Engine,
    plane::{self, Map},
    theme::{self, Tokens},
};
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Stroke, StrokeKind, TextureId};
use mathaxis_core::document::{Document, ViewMode};
use mathaxis_render::{Eye, Quality, Renderer};

/// Rectángulos del plano y del espacio según el modo de vista.
pub fn split(rect: Rect, mode: ViewMode) -> (Option<Rect>, Option<Rect>) {
    match mode {
        ViewMode::D2 => (Some(rect), None),
        ViewMode::D3 => (None, Some(rect)),
        ViewMode::Split if rect.width() >= rect.height() => {
            let x = rect.center().x.round();
            (
                Some(Rect::from_min_max(pos2(x + 1.0, rect.top()), rect.max)),
                Some(Rect::from_min_max(rect.min, pos2(x, rect.bottom()))),
            )
        }
        ViewMode::Split => {
            let y = rect.center().y.round();
            (
                Some(Rect::from_min_max(pos2(rect.left(), y + 1.0), rect.max)),
                Some(Rect::from_min_max(rect.min, pos2(rect.right(), y))),
            )
        }
    }
}

/// Dibuja el plano completo.
/// Leyenda de las series, en la esquina superior izquierda.
fn legend(p: &Painter, rect: Rect, doc: &Document, e: &Engine, t: &Tokens) {
    let items: Vec<_> = e
        .legend(doc)
        .into_iter()
        .map(|(i, name, tone)| {
            let own = plane::hex(&doc.expressions[i].color);
            let g = p.layout_no_wrap(name, FontId::new(13.0, theme::math()), t.text);
            (g, plane::tone_color(tone, own, t.is_dark()))
        })
        .collect();
    let Some(w) = items.iter().map(|x| x.0.size().x).reduce(f32::max) else {
        return;
    };
    let size = vec2(w + 42.0, 18.0 * items.len() as f32 + 10.0);
    let b = Rect::from_min_size(rect.min + vec2(12.0, 12.0), size);
    p.rect(
        b,
        theme::RADIUS,
        t.panel,
        Stroke::new(1.0, t.border),
        StrokeKind::Inside,
    );
    for (k, (g, color)) in items.into_iter().enumerate() {
        let y = b.top() + 14.0 + 18.0 * k as f32;
        let x = b.left() + 10.0;
        p.hline(x..=x + 16.0, y, Stroke::new(2.0, color));
        p.galley(pos2(x + 23.0, y - g.size().y / 2.0), g, t.text);
    }
}

pub fn paint_plane(
    p: &Painter,
    rect: Rect,
    doc: &Document,
    e: &mut Engine,
    t: &Tokens,
    background: bool,
) -> Map {
    let m = Map::new(rect, &doc.view.plane);
    let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
    if background {
        p.rect_filled(rect, 0, t.canvas);
    }
    let names = e.plane_axes(doc);
    plane::grid(
        &p,
        &m,
        doc.view.coords,
        doc.view.grid,
        doc.view.axes,
        t,
        [&names[0], &names[1]],
    );
    let w = m.window(f64::from(p.pixels_per_point()));
    for (i, list) in e.plane(doc, &w) {
        let r = &doc.expressions[i];
        plane::pieces(&p, &m, &list, plane::hex(&r.color), &r.style, t);
    }
    for (i, list) in e.plane_flows(doc) {
        let r = &doc.expressions[i];
        plane::pieces(&p, &m, &list, plane::hex(&r.color), &r.style, t);
    }
    legend(&p, rect, doc, e, t);
    for q in doc.view.pins.iter().filter(|q| q.flat) {
        pin(
            &p,
            m.to_screen([q.at[0], q.at[1]]),
            &pair(q.at[0], q.at[1]),
            t,
        );
    }
    m
}

/// Par de coordenadas con pocas cifras.
pub fn pair(x: f64, y: f64) -> String {
    format!("({}, {})", short(x), short(y))
}

pub fn short(x: f64) -> String {
    mathaxis_core::num::fmt_sig(x, 5)
}

/// Punto fijado con su etiqueta.
pub fn pin(p: &Painter, at: egui::Pos2, s: &str, t: &Tokens) {
    plane::dot(p, at, 4.0, t.text, t.canvas);
    let g = p.layout_no_wrap(s.to_owned(), theme::mono(11.0), t.text);
    let r =
        Rect::from_min_size(at + vec2(8.0, -8.0 - g.size().y), g.size()).expand2(vec2(5.0, 3.0));
    p.rect(
        r,
        theme::RADIUS,
        t.panel,
        egui::Stroke::new(1.0, t.border),
        egui::StrokeKind::Inside,
    );
    p.galley(r.min + vec2(5.0, 3.0), g, t.text);
}

/// Prepara la imagen del espacio y dibuja encima los textos.
///
/// `register` entrega la textura del renderizador a egui. `last` identifica la
/// imagen anterior: si no cambia nada, no se vuelve a dibujar.
pub fn paint_space(
    p: &Painter,
    rect: Rect,
    doc: &Document,
    e: &mut Engine,
    r: &mut Renderer,
    q: Quality,
    t: &Tokens,
    background: bool,
    last: &mut Option<u64>,
    register: &mut dyn FnMut(&Renderer, bool) -> TextureId,
) -> Eye {
    let k = f64::from(p.pixels_per_point());
    let size = [
        (f64::from(rect.width()) * k).round().max(1.0),
        (f64::from(rect.height()) * k).round().max(1.0),
    ];
    let mut s = e.space(doc, size, t, &|key| r.failed(key));
    if e.is_sync() {
        r.finish(&s.scene);
        // Lo que no se pudo compilar se rehace con su malla.
        s = e.space(doc, size, t, &|key| r.failed(key));
    }
    let now = crate::worker::key(|h| {
        h.add(s.scene.key()).debug(&(size, k, q));
    });
    let fresh = if *last != Some(now) || r.pending() || r.view().is_none() {
        *last = Some(now);
        r.draw(&s.scene, size.map(|x| x as u32), k, q)
    } else {
        false
    };
    let id = register(r, fresh);
    let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
    if background {
        p.rect_filled(rect, 0, t.canvas);
    }
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.image(id, rect, uv, Color32::WHITE);
    let at = |w: [f64; 3]| {
        s.eye
            .project(w)
            .map(|q| rect.min + vec2((q[0] / k) as f32, (q[1] / k) as f32))
    };
    for g in &s.tags {
        let Some(a) = at(g.at) else { continue };
        let a = a + vec2(g.shift[0], g.shift[1]);
        let f = if g.axis {
            egui::FontId::new(17.0, theme::math())
        } else {
            theme::mono(10.5)
        };
        let gal = p.layout_no_wrap(g.text.clone(), f, g.color);
        let r = Align2::CENTER_CENTER.anchor_size(a, gal.size());
        if !g.axis {
            p.rect_filled(r.expand2(vec2(2.0, 0.0)), 2, t.canvas.gamma_multiply(0.6));
        }
        p.galley(r.min, gal, g.color);
    }
    legend(&p, rect, doc, e, t);
    for q in doc.view.pins.iter().filter(|q| !q.flat) {
        if let Some(a) = at(q.at) {
            pin(&p, a, &coords_text(q.at, doc.view.coords), t);
        }
    }
    s.eye
}

/// Punto en el sistema de coordenadas elegido.
pub fn coords_text(p: [f64; 3], c: mathaxis_core::document::Coords) -> String {
    use mathaxis_core::document::Coords::*;
    let [x, y, z] = p;
    let deg = |a: f64| format!("{}°", mathaxis_core::num::fmt_sig(a.to_degrees(), 4));
    match c {
        Cartesian => format!("({}, {}, {})", short(x), short(y), short(z)),
        Polar | Cylindrical => {
            format!(
                "r {}  θ {}  z {}",
                short(x.hypot(y)),
                deg(y.atan2(x)),
                short(z)
            )
        }
        Spherical => {
            let r = x.hypot(y).hypot(z);
            let phi = if r == 0.0 { 0.0 } else { (z / r).acos() };
            format!("ρ {}  θ {}  φ {}", short(r), deg(y.atan2(x)), deg(phi))
        }
    }
}
