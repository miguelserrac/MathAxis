//! Color de las superficies según una expresión, y redes adaptadas a su forma.

use super::{pde::scale, *};
use mathaxis_core::{model::tint, num::fmt_sig, program::Program};
use mathaxis_geometry::net::Net;
use mathaxis_render::scene::Grid;

/// Celdas por lado de la red de partida, divisiones y tope de celdas.
const BASE: u32 = 64;
const LEVELS: u8 = 3;
const MOST: usize = 24_000;
/// Separación admitida entre la malla y la superficie: un tercio de píxel.
const TOL: f64 = 1e-3;

impl Engine {
    /// Expresiones que dan el color de las filas que no lo tienen uniforme.
    pub(super) fn read_tints(&mut self, doc: &Document) {
        let rows = doc.expressions.iter().zip(&self.model.rows);
        self.tints = rows
            .map(|(row, m)| {
                let text = row.style.paint()?;
                let kind = Self::solid_kind(&m.kind)?;
                Some(self.model.tint(&kind, text))
            })
            .collect();
    }

    /// Color de la fila `i` en las variables de su superficie.
    pub fn tint(&self, i: usize) -> Option<&Expr> {
        self.tints.get(i)?.as_ref()?.as_ref().ok()
    }

    /// Por qué no se puede usar el color que pide una fila.
    pub fn tint_error(&self, i: usize) -> Option<&Msg> {
        self.tints.get(i)?.as_ref()?.as_ref().err()
    }

    /// Valores de los extremos de la escala de color de una fila.
    pub(super) fn tint_scale(&mut self, doc: &Document, i: usize, eye: &Eye) -> [f64; 2] {
        let style = &doc.expressions[i].style;
        if let Some(r) = style.tint_range {
            return r;
        }
        let map = style.colormap;
        if style.paint() == Some(tint::HEIGHT) {
            return scale(self.heights(doc, i, eye), map);
        }
        let Some(e) = self.tint(i).cloned() else {
            return [0.0, 1.0];
        };
        let Some(kind) = Self::solid_kind(&self.model.rows[i].kind) else {
            return [0.0, 1.0];
        };
        let zone = match self.body(doc, i).as_deref() {
            Some(Ok(b)) if b.range.is_some() => b.range.unwrap_or_default(),
            _ if doc.view.space == SpaceMode::Box => doc.view.bounds.axes(),
            _ => zone::steady(eye),
        };
        let own = style.domain.clone();
        let k = key(|k| {
            k.add(self.row_key(i)).debug(&(&zone, &own));
        });
        let v = self.values_of(doc, i);
        let slot = format!("{}|t", self.slot(&doc.expressions[i]));
        let r = self.heights.get(&slot, k, &mut self.patience, move |ctl| {
            spread(
                painted_mesh(&kind, &e, &zone, &own, &v, 48, false, ctl)
                    .ok()?
                    .paint,
            )
        });
        scale(r.and_then(|r| *r).unwrap_or([0.0, 1.0]), map)
    }

    /// Última escala con la que se ha visto una fila.
    pub fn tint_shown(&self, doc: &Document, i: usize) -> [f64; 2] {
        let slot = self.slot(&doc.expressions[i]);
        let map = doc.expressions[i].style.colormap;
        let seen = [format!("{slot}|t"), slot]
            .iter()
            .find_map(|s| *self.heights.peek(s)?.as_ref());
        let [a, b] = scale(seen.unwrap_or([-1.0, 1.0]), map);
        let round = |x: f64| fmt_sig(x, 4).replace('−', "-").parse().unwrap_or(x);
        [round(a), round(b)]
    }

    /// Red de una superficie, más fina donde se curva.
    pub(super) fn net(
        &mut self,
        doc: &Document,
        i: usize,
        p: &SurfaceProgram,
        dom: [[f64; 2]; 2],
        eye: &Eye,
    ) -> Option<Grid> {
        let unit = eye.unit.map(|u| 2f64.powf(u.log2().round()));
        let k = key(|k| {
            k.add(self.row_key(i)).debug(&(dom, unit));
        });
        let (prog, v) = (p.prog.clone(), self.values_of(doc, i));
        let slot = self.slot(&doc.expressions[i]);
        let g = self.nets.get(&slot, k, &mut self.patience, move |_| {
            Grid::from(Net::adapt(
                &prog.bind(&value(&v)),
                dom,
                unit,
                BASE,
                LEVELS,
                TOL,
                MOST,
            ))
        })?;
        Some((*g).clone())
    }

    /// Escalas de color de las superficies que se ven.
    pub(super) fn tint_scales(&mut self, doc: &Document, eye: &Eye) -> Vec<pde::Scale> {
        let mut out: Vec<pde::Scale> = Vec::new();
        for i in 0..self.model.rows.len() {
            if self.tint(i).is_none() || !self.drawable(doc, i) {
                continue;
            }
            let style = &doc.expressions[i].style;
            let (map, name) = (style.colormap, label(style.paint().unwrap_or_default()));
            let range = self.tint_scale(doc, i, eye);
            let s = pde::Scale { name, map, range };
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    }
}

/// Nombre de un color en su escala.
fn label(text: &str) -> String {
    match text {
        tint::HEIGHT => "𝑧".into(),
        tint::CURVATURE => "𝐾".into(),
        tint::MEAN_CURVATURE => "𝐻".into(),
        t => {
            let t = italic(t);
            if t.chars().count() > 18 {
                t.chars().take(17).chain(['…']).collect()
            } else {
                t
            }
        }
    }
}

/// Malla de una superficie con el valor que colorea cada punto.
pub fn painted_mesh(
    kind: &Kind,
    tint: &Expr,
    b: &Range3,
    own: &Own,
    v: &Values,
    n: usize,
    cap: bool,
    ctl: &Control,
) -> Res<Mesh> {
    let val = value(v);
    if let Kind::Surface(s) = kind {
        let p = SurfaceProgram::painted(s, Some(tint))?;
        let d = p.domain(b, own, &val)?;
        let m = mesh::over(&p.prog.bind(&val), d, &Net::uniform(n, n), p.tint);
        return Ok(cut(m, own));
    }
    let mut m = mesh_of(kind, b, own, v, n, cap, ctl)?;
    let p = Program::one(tint, &["x", "y", "z"])?;
    let bound = p.bind(&val);
    let mut ev = bound.evaluator();
    m.paint = m.points.iter().map(|q| ev.at(q)).collect();
    Ok(m)
}

/// Color de cada punto de una malla coloreada; gris donde no está definido.
pub fn shade_of(v: f64, map: mathaxis_core::colormap::Colormap, r: [f64; 2]) -> [u8; 3] {
    if v.is_finite() {
        map.rgb((v - r[0]) / (r[1] - r[0]))
    } else {
        [128; 3]
    }
}

/// Escala de color de unos valores.
pub fn spread_scale(v: &[f64], map: mathaxis_core::colormap::Colormap) -> [f64; 2] {
    scale(spread(v.to_vec()).unwrap_or([0.0, 1.0]), map)
}

/// Valores entre los que se reparten los colores: unos pocos muy extremos, como
/// los de un polo, no los agotan.
fn spread(mut v: Vec<f64>) -> Option<[f64; 2]> {
    v.retain(|x| x.is_finite());
    v.sort_by(f64::total_cmp);
    let q = |t: f64| v.get((v.len().max(1) as f64 * t) as usize).copied();
    let (a, b) = (*v.first()?, *v.last()?);
    let (c, d) = (q(0.02)?, q(0.98)?);
    Some(if b - a <= 2.0 * (d - c) {
        [a, b]
    } else {
        [c, d]
    })
}
