//! Dibujo de la vista 2D en SVG. Las formas de egui se traducen una a una, los
//! textos se escriben como contornos (no dependen de las fuentes de quien lo
//! abra) y las imágenes calculadas píxel a píxel se incrustan en PNG.

use crate::{
    capture::{Plays, Shot, Studio},
    engine::Trails,
    theme,
};
use base64::Engine as _;
use egui::{
    epaint::{ClippedShape, ColorMode, PathShape, RectShape, TextShape},
    pos2, vec2, Color32, FontDefinitions, FontFamily, FontId, Mesh, Pos2, Rect, Shape, Stroke,
    StrokeKind, TextureId,
};
use mathaxis_core::{
    document::{Document, ViewMode},
    Msg, S,
};
use mathaxis_render::capture::Image;
use std::{collections::HashMap, fmt::Write, sync::OnceLock};
use ttf_parser::{Face, OutlineBuilder};

/// Píxeles por punto de lo que solo puede ir como imagen.
pub const DETAIL: f32 = 2.0;

/// La vista 2D de un documento, de `size` puntos.
pub fn plane(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    play: &Plays,
    trails: &Trails,
    shot: &Shot,
) -> Result<String, Msg> {
    let wrong = |e: String| Msg::with(S::DrawFailed, [e]);
    let shot = Shot {
        scale: DETAIL,
        ..*shot
    };
    let mut s = Studio::new(device, queue, &shot).map_err(wrong)?;
    s.engine.trails.clone_from(trails);
    from_studio(&mut s, doc, play, "")
}

/// Lo mismo con un visor ya preparado. `mark` distingue los nombres internos de
/// varios SVG que van en la misma página.
pub fn from_studio(
    s: &mut Studio,
    doc: &Document,
    play: &Plays,
    mark: &str,
) -> Result<String, Msg> {
    let wrong = |e: String| Msg::with(S::DrawFailed, [e]);
    let mut doc = doc.clone();
    doc.view.mode = ViewMode::D2;
    let doc = s.framed(&doc);
    let (full, _) = s.shapes(&doc, play).map_err(wrong)?;
    let [w, h] = s.pixels.map(|x| x as f32 / DETAIL);
    let page = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
    let mut d = Drawing::new(page, mark, |shape, r| s.raster(shape, r).ok());
    for c in &full.shapes {
        d.add(c);
    }
    Ok(d.finish("MathAxis"))
}

type Raster<'a> = dyn FnMut(&ClippedShape, Rect) -> Option<Image> + 'a;

/// Un SVG que se va escribiendo.
pub struct Drawing<'a> {
    page: Rect,
    /// Principio de los nombres internos.
    mark: String,
    raster: Box<Raster<'a>>,
    defs: String,
    body: String,
    /// Recorte abierto y los ya definidos.
    clip: Option<Rect>,
    clips: Vec<Rect>,
    /// Contornos ya definidos, por fuente y signo.
    glyphs: HashMap<(usize, u16), usize>,
    /// Trazo que se está escribiendo: las líneas seguidas del mismo estilo van
    /// juntas.
    line: Option<(String, String)>,
}

impl<'a> Drawing<'a> {
    pub fn new(
        page: Rect,
        mark: &str,
        raster: impl FnMut(&ClippedShape, Rect) -> Option<Image> + 'a,
    ) -> Drawing<'a> {
        Drawing {
            page,
            mark: mark.to_owned(),
            raster: Box::new(raster),
            defs: String::new(),
            body: String::new(),
            clip: None,
            clips: Vec::new(),
            glyphs: HashMap::new(),
            line: None,
        }
    }

    pub fn add(&mut self, c: &ClippedShape) {
        let clip = c.clip_rect.intersect(self.page);
        if !clip.is_positive() {
            return;
        }
        let clip = (clip != self.page).then_some(clip);
        if clip != self.clip {
            self.close();
            if let Some(r) = clip {
                let k = self.clips.iter().position(|x| *x == r).unwrap_or_else(|| {
                    self.clips.push(r);
                    let k = self.clips.len() - 1;
                    let _ = write!(
                        self.defs,
                        "<clipPath id=\"{}c{k}\">{}</clipPath>",
                        self.mark,
                        rect(r, "")
                    );
                    k
                });
                let _ = write!(self.body, "<g clip-path=\"url(#{}c{k})\">", self.mark);
            }
            self.clip = clip;
        }
        self.shape(&c.shape);
    }

    fn close(&mut self) {
        self.flush();
        if self.clip.take().is_some() {
            self.body.push_str("</g>");
        }
    }

    fn flush(&mut self) {
        if let Some((style, d)) = self.line.take() {
            let _ = write!(self.body, "<path d=\"{d}\" fill=\"none\" {style}/>");
        }
    }

    /// Añade tramos a un trazo sin relleno.
    fn stroke(&mut self, style: String, d: &str) {
        match &mut self.line {
            Some((s, all)) if *s == style && all.len() < 1 << 16 => all.push_str(d),
            _ => {
                self.flush();
                self.line = Some((style, d.to_owned()));
            }
        }
    }

    fn put(&mut self, s: &str) {
        self.flush();
        self.body.push_str(s);
    }

    fn shape(&mut self, s: &Shape) {
        match s {
            Shape::Noop => {}
            Shape::Vec(v) => v.iter().for_each(|s| self.shape(s)),
            Shape::LineSegment { points, stroke } => {
                if let Some(k) = stroke_style(stroke) {
                    self.stroke(k, &path(points, false));
                }
            }
            Shape::Path(p) => self.path(p, s),
            Shape::Circle(c) => {
                let (f, k) = (fill(c.fill), outline(&c.stroke));
                if f.is_some() || k.is_some() {
                    let [x, y, r] = [c.center.x, c.center.y, c.radius].map(num);
                    let look = look(f, k);
                    self.put(&format!("<circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\"{look}/>"));
                }
            }
            Shape::Ellipse(e) if e.angle == 0.0 => {
                let (f, k) = (fill(e.fill), outline(&e.stroke));
                if f.is_some() || k.is_some() {
                    let [x, y] = [e.center.x, e.center.y].map(num);
                    let [a, b] = [e.radius.x, e.radius.y].map(num);
                    let look = look(f, k);
                    self.put(&format!(
                        "<ellipse cx=\"{x}\" cy=\"{y}\" rx=\"{a}\" ry=\"{b}\"{look}/>"
                    ));
                }
            }
            Shape::Rect(r) if r.brush.is_none() && r.blur_width == 0.0 && r.angle == 0.0 => {
                self.rect(r);
            }
            Shape::Text(t) => self.text(t),
            Shape::Mesh(m) if m.texture_id == TextureId::default() && plain(m).is_some() => {
                if let Some(f) = plain(m).and_then(fill) {
                    let d = border(m);
                    self.put(&format!("<path d=\"{d}\" fill-rule=\"evenodd\"{f}/>"));
                }
            }
            Shape::Clear(_) => {}
            other => self.image(other),
        }
    }

    fn path(&mut self, p: &PathShape, whole: &Shape) {
        let ColorMode::Solid(c) = p.stroke.color else {
            return self.image(whole);
        };
        let k = outline(&Stroke::new(p.stroke.width, c));
        let f = fill(p.fill).filter(|_| p.closed);
        match (f, k) {
            (None, None) => {}
            (None, Some(k)) => self.stroke(k, &path(&p.points, p.closed)),
            (f, k) => {
                let d = path(&p.points, p.closed);
                self.put(&format!("<path d=\"{d}\"{}/>", look(f, k)));
            }
        }
    }

    fn rect(&mut self, r: &RectShape) {
        let k = outline(&r.stroke);
        let f = fill(r.fill);
        if f.is_none() && k.is_none() {
            return;
        }
        let half = if k.is_some() {
            r.stroke.width / 2.0
        } else {
            0.0
        };
        let grow = match r.stroke_kind {
            StrokeKind::Inside => -half,
            StrokeKind::Middle => 0.0,
            StrokeKind::Outside => half,
        };
        let radius = f32::from(r.corner_radius.nw);
        let mut more = look(f, k);
        if radius > 0.0 {
            let _ = write!(more, " rx=\"{}\"", num((radius + grow).max(0.0)));
        }
        self.put(&rect(r.rect.expand(grow), &more));
    }

    /// Lo que no tiene equivalente vectorial.
    fn image(&mut self, s: &Shape) {
        let clip = self.clip.unwrap_or(self.page);
        let area = match s {
            Shape::Callback(c) => c.rect,
            s => s.visual_bounding_rect(),
        };
        let area = area.intersect(clip);
        if !area.is_positive() {
            return;
        }
        let one = ClippedShape {
            clip_rect: area,
            shape: s.clone(),
            transform_after_tessellation: Default::default(),
        };
        if let Some(png) = (self.raster)(&one, area).and_then(|i| i.png().ok()) {
            self.png(area, &png);
        }
    }

    pub fn png(&mut self, r: Rect, png: &[u8]) {
        let data = base64::engine::general_purpose::STANDARD.encode(png);
        let [x, y, w, h] = [r.left(), r.top(), r.width(), r.height()].map(num);
        self.put(&format!(
            "<image x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" \
             preserveAspectRatio=\"none\" xlink:href=\"data:image/png;base64,{data}\"/>"
        ));
    }

    fn text(&mut self, t: &TextShape) {
        if t.galley.is_empty() || t.opacity_factor <= 0.0 {
            return;
        }
        let job = &t.galley.job;
        let mut at = 0;
        let mut out = String::new();
        let mut last: Option<Color32> = None;
        for row in &t.galley.rows {
            for g in &row.glyphs {
                // Un signo por carácter, en el orden del texto.
                let rest = job.text.get(at..).unwrap_or("");
                let skip = rest.find(g.chr).unwrap_or(0);
                let i = at + skip;
                at = (i + g.chr.len_utf8()).min(job.text.len());
                if g.uv_rect.is_nothing() {
                    continue;
                }
                let part = job
                    .sections
                    .iter()
                    .find(|s| s.byte_range.start.0 <= i && i < s.byte_range.end.0);
                let Some(font) = part.or(job.sections.first()).map(|s| &s.format.font_id) else {
                    continue;
                };
                let vertex = row.visuals.mesh.vertices.get(g.first_vertex as usize);
                let mut c = t
                    .override_text_color
                    .or(vertex.map(|v| v.color))
                    .unwrap_or(t.fallback_color);
                if c == Color32::PLACEHOLDER {
                    c = t.fallback_color;
                }
                let c = c.gamma_multiply(t.opacity_factor);
                let Some((id, scale, drop)) = self.glyph(g.chr, font) else {
                    continue;
                };
                if last != Some(c) {
                    if last.is_some() {
                        out.push_str("</g>");
                    }
                    let _ = write!(out, "<g{}>", fill(c).unwrap_or_default());
                    last = Some(c);
                }
                let p = row.pos + g.pos.to_vec2();
                let _ = write!(
                    out,
                    "<use xlink:href=\"#{}g{id}\" transform=\"translate({} {}) scale({})\"/>",
                    self.mark,
                    num(p.x),
                    num(p.y + drop),
                    fine(scale)
                );
            }
        }
        if last.is_none() {
            return;
        }
        let turn = if t.angle == 0.0 {
            String::new()
        } else {
            format!(" rotate({})", num(t.angle.to_degrees()))
        };
        let (x, y) = (num(t.pos.x), num(t.pos.y));
        let label = escape(&job.text);
        self.put(&format!(
            "<g role=\"img\" aria-label=\"{label}\" transform=\"translate({x} {y}){turn}\">{out}</g></g>"
        ));
    }

    /// Contorno de un signo: su número, su escala y lo que baja.
    fn glyph(&mut self, c: char, font: &FontId) -> Option<(usize, f32, f32)> {
        let faces = faces();
        let (k, id) = faces.families.get(&font.family)?.iter().find_map(|k| {
            let id = faces.list[*k].face.glyph_index(c)?;
            Some((*k, id))
        })?;
        let f = &faces.list[k];
        let n = match self.glyphs.get(&(k, id.0)) {
            Some(n) => *n,
            None => {
                let mut o = Outline(String::new());
                f.face.outline_glyph(id, &mut o)?;
                let n = self.glyphs.len();
                let _ = write!(self.defs, "<path id=\"{}g{n}\" d=\"{}\"/>", self.mark, o.0);
                self.glyphs.insert((k, id.0), n);
                n
            }
        };
        let size = font.size * f.scale;
        Some((n, size / f.em, f.drop[0] * size + f.drop[1]))
    }

    /// `more` son atributos de la etiqueta `svg`.
    pub fn finish_with(self, title: &str, more: &str) -> String {
        self.finish(title)
            .replacen("<svg ", &format!("<svg {more} "), 1)
    }

    pub fn finish(mut self, title: &str) -> String {
        self.close();
        let [w, h] = [self.page.width(), self.page.height()].map(num);
        let [x, y] = [self.page.left(), self.page.top()].map(num);
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" \
             xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{w}\" height=\"{h}\" \
             viewBox=\"{x} {y} {w} {h}\"><title>{}</title><defs>{}</defs>{}</svg>",
            escape(title),
            self.defs,
            self.body
        )
    }
}

struct Font {
    face: Face<'static>,
    em: f32,
    scale: f32,
    /// Bajada en fracciones del cuerpo y en puntos.
    drop: [f32; 2],
}

struct Faces {
    list: Vec<Font>,
    families: HashMap<FontFamily, Vec<usize>>,
}

/// Las fuentes de la aplicación, en el orden en que egui las busca.
fn faces() -> &'static Faces {
    static F: OnceLock<Faces> = OnceLock::new();
    F.get_or_init(|| {
        let FontDefinitions {
            font_data,
            families,
            ..
        } = theme::fonts();
        let mut list = Vec::new();
        let mut index = HashMap::new();
        for (name, d) in font_data {
            // Se leen una vez y duran lo que el programa.
            let bytes: &'static [u8] = Vec::leak(d.font.as_ref().as_ref().to_vec());
            if let Ok(face) = Face::parse(bytes, d.index) {
                index.insert(name, list.len());
                list.push(Font {
                    em: f32::from(face.units_per_em()),
                    face,
                    scale: d.tweak.scale,
                    drop: [d.tweak.y_offset_factor, d.tweak.y_offset],
                });
            }
        }
        let find = |v: Vec<String>| v.iter().filter_map(|n| index.get(n).copied()).collect();
        Faces {
            families: families.into_iter().map(|(k, v)| (k, find(v))).collect(),
            list,
        }
    })
}

struct Outline(String);

impl Outline {
    fn add(&mut self, c: char, v: &[f32]) {
        self.0.push(c);
        for (i, x) in v.iter().enumerate() {
            // El eje vertical de las fuentes crece hacia arriba.
            let x = if i % 2 == 1 { -x } else { *x };
            if i > 0 && x >= 0.0 {
                self.0.push(' ');
            }
            self.0.push_str(&num(x));
        }
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add('M', &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add('L', &[x, y]);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.add('Q', &[a, b, x, y]);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.add('C', &[a, b, c, d, x, y]);
    }
    fn close(&mut self) {
        self.0.push('Z');
    }
}

/// Número con dos decimales como mucho.
fn num(x: f32) -> String {
    short(x, 2)
}

fn fine(x: f32) -> String {
    short(x, 6)
}

fn short(x: f32, digits: usize) -> String {
    let s = format!("{x:.digits$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0" } else { s }.to_owned()
}

/// Texto que puede ir en XML, también dentro de un atributo.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            // El resto de los controles no se admite en XML.
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

fn color(name: &str, c: Color32) -> Option<String> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 0 {
        return None;
    }
    let mut s = format!(" {name}=\"#{r:02x}{g:02x}{b:02x}\"");
    if a < 255 {
        let _ = write!(s, " {name}-opacity=\"{}\"", short(f32::from(a) / 255.0, 3));
    }
    Some(s)
}

fn fill(c: Color32) -> Option<String> {
    color("fill", c)
}

fn outline(s: &Stroke) -> Option<String> {
    stroke_style(s)
}

fn stroke_style(s: &Stroke) -> Option<String> {
    let c = color("stroke", s.color).filter(|_| s.width > 0.0)?;
    let w = num(s.width);
    Some(format!(
        "{} stroke-width=\"{w}\" stroke-linejoin=\"round\"",
        c.trim_start()
    ))
}

fn look(f: Option<String>, k: Option<String>) -> String {
    let mut s = f.unwrap_or_else(|| " fill=\"none\"".into());
    if let Some(k) = k {
        s.push(' ');
        s.push_str(&k);
    }
    s
}

fn rect(r: Rect, more: &str) -> String {
    let [x, y, w, h] = [r.left(), r.top(), r.width(), r.height()].map(num);
    format!("<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"{more}/>")
}

fn path(points: &[Pos2], closed: bool) -> String {
    let mut d = String::new();
    for (i, p) in points.iter().enumerate() {
        let _ = write!(
            d,
            "{}{} {}",
            if i == 0 { 'M' } else { 'L' },
            num(p.x),
            num(p.y)
        );
    }
    if closed {
        d.push('Z');
    }
    d
}

/// Color de una malla que solo tiene uno.
fn plain(m: &Mesh) -> Option<Color32> {
    let c = m.vertices.first()?.color;
    m.vertices.iter().all(|v| v.color == c).then_some(c)
}

/// Borde de una malla de un solo color: los lados que comparten dos triángulos
/// se anulan, y así no quedan costuras entre ellos.
fn border(m: &Mesh) -> String {
    let at = |i: u32| m.vertices[i as usize].pos;
    let key = |p: Pos2| [p.x.to_bits(), p.y.to_bits()];
    let mut next: HashMap<[u32; 2], Vec<Pos2>> = HashMap::new();
    let mut order = Vec::new();
    for t in m.indices.as_chunks::<3>().0 {
        let mut p = t.map(at);
        // Todos en el mismo sentido.
        if (p[1] - p[0]).rot90().dot(p[2] - p[0]) < 0.0 {
            p.swap(1, 2);
        }
        for k in 0..3 {
            let (a, b) = (p[k], p[(k + 1) % 3]);
            let back = next.get_mut(&key(b));
            if let Some(v) = back {
                if let Some(i) = v.iter().position(|q| *q == a) {
                    v.swap_remove(i);
                    continue;
                }
            }
            next.entry(key(a)).or_default().push(b);
            order.push(a);
        }
    }
    let mut d = String::new();
    for start in order {
        while let Some(mut p) = next.get_mut(&key(start)).and_then(Vec::pop) {
            let mut ring = vec![start];
            while p != start {
                ring.push(p);
                match next.get_mut(&key(p)).and_then(Vec::pop) {
                    Some(q) => p = q,
                    None => break,
                }
            }
            d.push_str(&path(&ring, true));
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_of_two_triangles_is_one_outline() {
        let mut m = Mesh::default();
        m.add_colored_rect(
            Rect::from_min_max(pos2(0.0, 0.0), pos2(4.0, 2.5)),
            Color32::RED,
        );
        let d = border(&m);
        assert_eq!(d.matches('M').count(), 1, "{d}");
        assert_eq!(d.matches('L').count(), 3, "{d}");
        assert!(d.contains("4 2.5"));
    }

    #[test]
    fn text_is_escaped_and_numbers_are_short() {
        assert_eq!(escape("a < b & \"c\"\u{1}"), "a &lt; b &amp; &quot;c&quot;");
        assert_eq!(num(1.0), "1");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(2.504), "2.5");
    }
}
