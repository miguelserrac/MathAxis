//! Visor: dibuja el plano y el espacio en un `Painter` de egui. Lo comparten
//! la ventana, la exportación de imágenes y las capturas sin ventana.

use crate::{
    engine::Engine,
    plane::{self, Map},
    theme::{self, Tokens},
};
use egui::{
    pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, TextureId, Vec2,
};
use mathaxis_core::document::{Document, ViewMode};
use mathaxis_render::{
    field::{domain_color, encode},
    Eye, Field, Fields, Quality, Renderer,
};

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

/// Zona de la esquina superior derecha que ocupan los controles del visor.
pub const CONTROLS: Vec2 = vec2(262.0, 40.0);

/// Leyenda de las series, en la esquina con menos dibujo debajo.
fn legend(
    p: &Painter,
    rect: Rect,
    doc: &Document,
    e: &Engine,
    t: &Tokens,
    reserve: Vec2,
    drawn: &[Pos2],
) {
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
    let r = rect.shrink(12.0);
    let low = r.bottom() - size.y - if reserve == Vec2::ZERO { 0.0 } else { 44.0 };
    let right = r.right() - size.x;
    let corners = [
        r.min,
        pos2(right, r.top() + reserve.y),
        pos2(r.left(), low),
        pos2(right, low),
    ];
    let b = corners
        .map(|c| Rect::from_min_size(c, size))
        .into_iter()
        .min_by_key(|b| {
            let b = b.expand(4.0);
            drawn.iter().filter(|q| b.contains(**q)).count()
        })
        .unwrap_or(rect);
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

/// Imagen del plano dentro del dibujo de egui.
struct Show {
    field: Field,
    frame: u64,
}

impl egui_wgpu::CallbackTrait for Show {
    fn prepare(
        &self,
        _: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &egui_wgpu::ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        all: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(f) = all.get_mut::<Fields>() {
            f.prepare(queue, &self.field, self.frame);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        all: &egui_wgpu::CallbackResources,
    ) {
        if let Some(f) = all.get::<Fields>() {
            f.paint(pass, &self.field.id);
        }
    }
}

pub fn paint_plane(
    p: &Painter,
    rect: Rect,
    doc: &Document,
    e: &mut Engine,
    t: &Tokens,
    background: bool,
    reserve: Vec2,
) -> Map {
    let m = Map::new(rect, &doc.view.plane);
    let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
    if background {
        p.rect_filled(rect, 0, t.canvas);
    }
    let ctx = p.ctx().clone();
    let images = e.fields(doc, &m, f64::from(p.pixels_per_point()));
    let colored = !images.is_empty();
    for f in images {
        let show = Show {
            field: f,
            frame: ctx.cumulative_pass_nr(),
        };
        p.add(egui_wgpu::Callback::new_paint_callback(rect, show));
    }
    // Sobre una imagen, la rejilla solo se insinúa.
    let faint = Tokens {
        border: t.border.gamma_multiply(0.35),
        ..*t
    };
    let names = e.plane_axes(doc);
    plane::grid(
        &p,
        &m,
        doc.view.coords,
        doc.view.grid,
        doc.view.axes,
        if colored { &faint } else { t },
        [&names[0], &names[1]],
        reserve,
    );
    let mut drawn: Vec<Pos2> = Vec::new();
    let w = m.window(f64::from(p.pixels_per_point()));
    let series = !e.legend(doc).is_empty();
    for (i, list) in e.plane(doc, &w) {
        let r = &doc.expressions[i];
        for k in list.iter().filter(|_| series) {
            if let crate::pieces::Prim::Line(l) = &k.prim {
                let step = (l.len() / 2000).max(1);
                drawn.extend(l.iter().step_by(step).map(|q| m.to_screen([q[0], q[1]])));
            }
        }
        plane::pieces(&p, &m, &list, plane::hex(&r.color), &r.style, t);
    }
    for (i, list) in e.plane_flows(doc) {
        let r = &doc.expressions[i];
        plane::pieces(&p, &m, &list, plane::hex(&r.color), &r.style, t);
    }
    if colored {
        let raise = if reserve == Vec2::ZERO { 0.0 } else { 36.0 };
        wheel(&p, rect, raise, t);
    }
    legend(&p, rect, doc, e, t, reserve, &drawn);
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

/// Número complejo `a + b i` con pocas cifras.
pub fn complex(z: [f64; 2]) -> String {
    let sign = if z[1] < 0.0 { '−' } else { '+' };
    format!("{} {sign} {}i", short(z[0]), short(z[1].abs()))
}

/// Punto del plano complejo y valor de la función en él.
pub fn complex_text(z: [f64; 2], w: [f64; 2]) -> String {
    let z = complex(z);
    if !(w[0].is_finite() && w[1].is_finite()) {
        return format!("z = {z}   w = —");
    }
    format!(
        "z = {z}   w = {}   |w| = {}   arg w = {}",
        complex(w),
        short(w[0].hypot(w[1])),
        short(w[1].atan2(w[0]))
    )
}

/// Rueda de color: qué argumento tiene cada tono.
fn wheel(p: &Painter, rect: Rect, raise: f32, t: &Tokens) {
    if rect.width() < 260.0 || rect.height() < 220.0 {
        return;
    }
    let c = rect.left_bottom() + vec2(46.0, -46.0 - raise);
    let (r, n) = (22.0, 48);
    p.circle(c, 38.0, t.panel, Stroke::new(1.0, t.border));
    let mut m = egui::Mesh::default();
    for k in 0..=n {
        let a = k as f32 / n as f32 * std::f32::consts::TAU;
        let d = vec2(a.cos(), -a.sin());
        for q in [0.35, 1.0] {
            // Dentro, módulos menores que 1; fuera, mayores.
            let z = [f64::from(d.x), f64::from(-d.y)].map(|x| x * f64::from(q * 1.6));
            let [r8, g, b] = domain_color(z, false).map_or([0; 3], encode);
            m.colored_vertex(c + d * r * q, Color32::from_rgb(r8, g, b));
        }
        if k > 0 {
            let i = 2 * k as u32;
            m.add_triangle(i - 2, i - 1, i);
            m.add_triangle(i - 1, i, i + 1);
        }
    }
    p.add(egui::Shape::mesh(m));
    for (d, s) in [
        (vec2(1.0, 0.0), "1"),
        (vec2(0.0, -1.0), "𝑖"),
        (vec2(-1.0, 0.0), "−1"),
        (vec2(0.0, 1.0), "−𝑖"),
    ] {
        let font = FontId::new(10.5, theme::math());
        p.text(c + d * 30.0, Align2::CENTER_CENTER, s, font, t.text2);
    }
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
/// `raise` levanta el indicador de orientación sobre los controles.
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
    raise: f32,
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
    if s.more {
        p.ctx().request_repaint();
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
    let mut taken: Vec<Rect> = Vec::new();
    // Los nombres de los ejes tienen prioridad sobre sus marcas.
    let (first, rest): (Vec<_>, Vec<_>) = s.tags.iter().partition(|g| g.axis);
    for g in first.into_iter().chain(rest) {
        let Some(a) = at(g.at) else { continue };
        let a = a + vec2(g.shift[0], g.shift[1]);
        let f = if g.axis {
            egui::FontId::new(17.0, theme::math())
        } else {
            theme::mono(10.5)
        };
        let gal = p.layout_no_wrap(g.text.clone(), f, g.color);
        let r = Align2::CENTER_CENTER.anchor_size(a, gal.size());
        // Sin caja, las marcas de dos ejes pueden caer en el mismo sitio.
        if s.eye.open {
            if taken.iter().any(|q| q.expand(2.0).intersects(r)) {
                continue;
            }
            taken.push(r);
        }
        if !g.axis {
            p.rect_filled(r.expand2(vec2(2.0, 0.0)), 2, t.canvas.gamma_multiply(0.6));
        }
        p.galley(r.min, gal, g.color);
    }
    if s.eye.open && doc.view.axes {
        compass(&p, rect, &s.eye, raise, t);
    }
    legend(&p, rect, doc, e, t, Vec2::ZERO, &[]);
    for q in doc.view.pins.iter().filter(|q| !q.flat) {
        if let Some(a) = at(q.at) {
            pin(&p, a, &coords_text(q.at, doc.view.coords), t);
        }
    }
    s.eye
}

/// Orientación de los ejes, en la esquina inferior derecha.
fn compass(p: &Painter, rect: Rect, eye: &Eye, raise: f32, t: &Tokens) {
    if rect.width() < 160.0 || rect.height() < 160.0 {
        return;
    }
    let c = rect.right_bottom() - vec2(40.0, 40.0 + raise);
    p.circle_filled(c, 33.0, t.panel.gamma_multiply(0.55));
    // De atrás hacia delante: `(profundidad, eje, sentido)`.
    let mut ends: Vec<(f64, usize, f64)> = (0..3)
        .flat_map(|k| [1.0, -1.0].map(|s| (s * eye.forward[k], k, s)))
        .collect();
    ends.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (depth, k, s) in ends {
        let d = vec2((s * eye.right[k]) as f32, (-s * eye.up[k]) as f32);
        let a = c + d * 23.0;
        let dim = if depth > 0.0 { 0.55 } else { 1.0 };
        if s < 0.0 {
            p.circle_filled(a, 2.5, t.muted.gamma_multiply(dim));
            continue;
        }
        let color = t.text2.gamma_multiply(dim);
        p.line_segment([c, a], Stroke::new(1.5, color));
        p.circle_filled(a, 7.5, t.panel);
        p.circle_stroke(a, 7.5, Stroke::new(1.0, color));
        p.text(
            a + vec2(0.0, -0.5),
            Align2::CENTER_CENTER,
            ["𝑥", "𝑦", "𝑧"][k],
            FontId::new(11.0, theme::math()),
            t.text.gamma_multiply(dim),
        );
    }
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
