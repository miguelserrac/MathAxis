//! Métricas de STIX Two Math, leídas una vez de la propia fuente.

use std::sync::OnceLock;
use ttf_parser::{Face, GlyphId};

/// Constantes de maquetación en fracciones del cuerpo.
#[derive(Clone, Copy, Debug)]
pub struct Constants {
    /// Altura del eje: ahí va la barra de las fracciones.
    pub axis: f32,
    pub rule: f32,
    pub sup_up: f32,
    pub sub_down: f32,
    pub num_gap: f32,
    pub radical_gap: f32,
    pub radical_rule: f32,
}

struct Font {
    face: Face<'static>,
    em: f32,
    constants: Constants,
}

/// Avance y caja de un signo, en fracciones del cuerpo; `y` crece hacia arriba.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glyph {
    pub advance: f32,
    pub top: f32,
    pub bottom: f32,
    pub right: f32,
}

fn font() -> &'static Font {
    static F: OnceLock<Font> = OnceLock::new();
    F.get_or_init(|| {
        // La fuente va dentro del ejecutable: si no se leyera, no habría aplicación.
        let face = Face::parse(crate::theme::MATH_FONT, 0).expect("fuente matemática incrustada");
        let em = f32::from(face.units_per_em());
        let c = face.tables().math.and_then(|m| m.constants);
        let get = |v: Option<i16>, d: f32| v.map_or(d, |v| f32::from(v) / em);
        let constants = Constants {
            axis: get(c.map(|c| c.axis_height().value), 0.25),
            rule: get(c.map(|c| c.fraction_rule_thickness().value), 0.06),
            sup_up: get(c.map(|c| c.superscript_shift_up().value), 0.36),
            sub_down: get(c.map(|c| c.subscript_shift_down().value), 0.2),
            num_gap: get(c.map(|c| c.fraction_numerator_gap_min().value), 0.07),
            radical_gap: get(c.map(|c| c.radical_vertical_gap().value), 0.08),
            radical_rule: get(c.map(|c| c.radical_rule_thickness().value), 0.06),
        };
        Font {
            face,
            em,
            constants,
        }
    })
}

pub fn constants() -> Constants {
    font().constants
}

pub fn glyph(c: char) -> Glyph {
    let f = font();
    let id = f.face.glyph_index(c).unwrap_or(GlyphId(0));
    let k = |x: i16| f32::from(x) / f.em;
    let advance = f
        .face
        .glyph_hor_advance(id)
        .map_or(0.5, |a| f32::from(a) / f.em);
    let b = f.face.glyph_bounding_box(id);
    Glyph {
        advance,
        top: b.map_or(0.0, |b| k(b.y_max)),
        bottom: b.map_or(0.0, |b| k(b.y_min)),
        right: b.map_or(advance, |b| k(b.x_max)),
    }
}

/// Letra en cursiva matemática; las cifras y los signos quedan igual.
pub fn italic(c: char) -> char {
    let at = |base: u32, off: u32| char::from_u32(base + off).unwrap_or(c);
    match c {
        // La `h` cursiva es la constante de Planck.
        'h' => 'ℎ',
        'a'..='z' => at(0x1D44E, c as u32 - 'a' as u32),
        'A'..='Z' => at(0x1D434, c as u32 - 'A' as u32),
        'α'..='ω' => at(0x1D6FC, c as u32 - 'α' as u32),
        c => c,
    }
}
