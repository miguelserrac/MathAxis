//! Soluciones de EDP: perfiles, mapas de color y superficies en el tiempo.

use super::*;
use mathaxis_core::{colormap::Colormap, document::PdeLook, num::fmt_sig};
use mathaxis_geometry::mesh::Mesh;
use mathaxis_numeric::pde::{self, Solution};
use mathaxis_render::scene::mesh_painted;

/// Curvas que resumen la evolución mientras no se reproduce.
const SNAPSHOTS: usize = 9;
/// Filas de la superficie `u(x, t)`.
const ROWS: usize = 200;

/// Solución que se muestra como imagen o superficie.
#[derive(Clone)]
pub(super) struct Sheet {
    pub data: Arc<Res<Solution>>,
    pub var: usize,
    /// Instante, o toda la evolución con el tiempo en vertical.
    pub time: Option<f64>,
    pub map: Colormap,
}

/// Escala de colores de una imagen.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub name: String,
    pub map: Colormap,
    pub range: [f64; 2],
}

/// Extremos de la escala; una divergente se centra en el cero si lo cruza.
pub fn scale(r: [f64; 2], map: Colormap) -> [f64; 2] {
    let [a, b] = r;
    if map == Colormap::Balance && a < 0.0 && b > 0.0 {
        let m = b.max(-a);
        return [-m, m];
    }
    if b - a > 1e-12 * a.abs().max(b.abs()) {
        [a, b]
    } else {
        [a - 0.5, b + 0.5]
    }
}

impl Sheet {
    pub fn solution(&self) -> Option<&Solution> {
        self.data.as_ref().as_ref().ok()
    }

    /// Zona del plano que ocupa.
    pub fn area(&self) -> Option<[[f64; 2]; 2]> {
        let s = self.solution()?;
        let x = [s.lo[0], s.hi[0]];
        Some(if self.time.is_none() {
            [x, [*s.times.first()?, *s.times.last()?]]
        } else {
            [x, [s.lo[1], s.hi[1]]]
        })
    }

    /// Valores que se interpolan, por filas, y su número en cada eje.
    pub fn grid(&self) -> Option<(Vec<f32>, [usize; 2])> {
        let s = self.solution()?;
        Some(match self.time {
            Some(t) => (s.at_time(self.var, t), s.nodes),
            None => {
                let n = s.times.len();
                let mut v = Vec::with_capacity(n * s.nodes[0]);
                (0..n).for_each(|k| v.extend_from_slice(s.frame(k, self.var)));
                (v, [s.nodes[0], n])
            }
        })
    }
}

impl Engine {
    /// Solución de la EDP de la fila `i` con su configuración.
    pub fn pde(&mut self, doc: &Document, i: usize) -> Option<Arc<Res<Solution>>> {
        let Some(Source::Pde(s)) = self.source(i) else {
            return None;
        };
        let sim = doc.simulation(&s.key());
        let k = key(|k| {
            k.add(self.row_key(i));
            k.debug(&(sim.pde.nodes, sim.pde.step, sim.pde.edges));
        });
        let v = self.values.clone();
        self.pdes.get(&s.key(), k, &mut self.patience, move |ctl| {
            pde::solve(&s, &sim, &[], &value(&v), ctl)
        })
    }

    /// Última solución calculada de un sistema de EDP.
    pub fn last_pde(&self, system: &str) -> Option<&Arc<Res<Solution>>> {
        self.pdes.peek(system)
    }

    /// Instante que se muestra: el final si nunca se ha reproducido.
    pub fn pde_time(&self, system: &str) -> f64 {
        let end = self.span(system).map_or(0.0, |s| s.1);
        self.time(system).unwrap_or(end)
    }

    /// Unidades de tiempo por segundo a velocidad normal: una EDP se recorre
    /// en ocho segundos dure lo que dure.
    pub fn pace(&self, system: &str) -> f64 {
        match self.last_pde(system).map(|s| &**s) {
            Some(Ok(_)) => self.span(system).map_or(1.0, |s| (s.1 - s.0) / 8.0),
            _ => 1.0,
        }
    }

    /// Imagen de la EDP de una fila en el plano, si la tiene.
    pub(super) fn sheet(&mut self, doc: &Document, i: usize) -> Option<Sheet> {
        let Some(Source::Pde(s)) = self.source(i) else {
            return None;
        };
        let id = s.key();
        let sim = doc.simulation(&id);
        let flat = s.dims == 1;
        if flat && (sim.pde.look != PdeLook::Map || s.is_steady()) {
            return None;
        }
        let data = self.pde(doc, i)?;
        data.as_ref().as_ref().ok()?;
        Some(Sheet {
            data,
            var: sim.pde.shown.min(s.vars.len() - 1),
            time: (!flat).then(|| self.pde_time(&id)),
            map: doc.expressions[i].style.colormap,
        })
    }

    /// Escalas de color de lo que se dibuja con ellas.
    pub fn scales(&mut self, doc: &Document, solid: Option<&Eye>) -> Vec<Scale> {
        let mut out = match solid {
            Some(eye) => self.tint_scales(doc, eye),
            None => Vec::new(),
        };
        for i in self.leaders(doc) {
            let Some(Source::Pde(s)) = self.source(i) else {
                continue;
            };
            let flat = if solid.is_some() {
                self.surface_sheet(doc, i)
            } else {
                self.sheet(doc, i)
            };
            let Some(sheet) = flat else { continue };
            let Some(r) = sheet.solution().and_then(|s| s.range.get(sheet.var)) else {
                continue;
            };
            out.push(Scale {
                name: italic(&s.vars[sheet.var]),
                map: sheet.map,
                range: scale(*r, sheet.map),
            });
        }
        out
    }

    /// Perfiles de una EDP de una dimensión.
    pub(super) fn pde_plane(&mut self, doc: &Document, i: usize) -> Option<Vec<Piece>> {
        let Some(Source::Pde(s)) = self.source(i) else {
            return None;
        };
        let id = s.key();
        let sim = doc.simulation(&id);
        if s.dims == 2 {
            return Some(Vec::new());
        }
        let data = self.pde(doc, i)?;
        let r = data.as_ref().as_ref().ok()?;
        let time = self.time(&id);
        let at =
            |k: usize| r.lo[0] + (r.hi[0] - r.lo[0]) * k as f64 / (r.nodes[0].max(2) - 1) as f64;
        let mut out = Vec::new();
        if sim.pde.look == PdeLook::Map && !r.steady() {
            // Sobre el mapa, el instante que se recorre.
            if let Some(t) = time {
                let line = vec![[r.lo[0], t, 0.0], [r.hi[0], t, 0.0]];
                out.push(Piece::new(Prim::Line(line)).tone(Tone::Ink).width(0.5));
            }
            return Some(out);
        }
        let curve = |v: usize, t: f64| {
            let line = r.at_time(v, t).into_iter().enumerate();
            let line = line.map(|(k, u)| [at(k), f64::from(u), 0.0]).collect();
            Piece::new(Prim::Line(line))
        };
        let (a, b) = (*r.times.first()?, *r.times.last()?);
        let vars = r.vars.len();
        match time {
            _ if r.steady() => out.extend((0..vars).map(|v| curve(v, a).tone(dynamics::tone(v)))),
            None if vars == 1 => {
                for k in 0..SNAPSHOTS {
                    let q = k as f64 / (SNAPSHOTS - 1) as f64;
                    let p = curve(0, a + q * (b - a)).tone(Tone::Ramp(q as f32));
                    out.push(p.width(0.7));
                }
            }
            t => {
                let t = t.unwrap_or(b).clamp(a, b);
                for v in 0..vars {
                    let tone = dynamics::tone(v);
                    out.push(curve(v, a).tone(tone).width(0.5).alpha(0.3));
                    out.push(curve(v, t).tone(tone));
                }
            }
        }
        Some(out)
    }

    /// Qué es cada color en los perfiles.
    pub(super) fn pde_legend(&self, doc: &Document, i: usize) -> Vec<(String, Tone)> {
        let Some(Source::Pde(s)) = self.source(i) else {
            return Vec::new();
        };
        let id = s.key();
        let sim = doc.simulation(&id);
        if s.dims == 2 || sim.pde.look == PdeLook::Map && !s.is_steady() {
            return Vec::new();
        }
        if s.vars.len() > 1 {
            let name = |(k, v): (usize, &Sym)| (italic(v), dynamics::tone(k));
            return s.vars.iter().enumerate().map(name).collect();
        }
        match (self.time(&id), self.span(&id)) {
            (None, Some((a, b))) => [0.0, 0.5, 1.0]
                .map(|q| {
                    let t = a + q * (b - a);
                    (format!("𝑡 = {}", fmt_sig(t, 3)), Tone::Ramp(q as f32))
                })
                .to_vec(),
            _ => Vec::new(),
        }
    }

    /// Lo que dibuja una EDP en el espacio: `u(x, y)` en un instante, o `u(x, t)`.
    fn surface_sheet(&mut self, doc: &Document, i: usize) -> Option<Sheet> {
        let Some(Source::Pde(s)) = self.source(i) else {
            return None;
        };
        if s.dims == 1 && s.is_steady() {
            return None;
        }
        let id = s.key();
        let data = self.pde(doc, i)?;
        data.as_ref().as_ref().ok()?;
        Some(Sheet {
            data,
            var: doc.simulation(&id).pde.shown.min(s.vars.len() - 1),
            time: (s.dims == 2).then(|| self.pde_time(&id)),
            map: doc.expressions[i].style.colormap,
        })
    }

    pub(super) fn pde_solid(
        &mut self,
        doc: &Document,
        i: usize,
        eye: &Eye,
    ) -> Option<(Shape, Place)> {
        let sheet = self.surface_sheet(doc, i)?;
        let row = &doc.expressions[i];
        let here = Place::of(eye);
        let near = |x: f64| (x * 4.0).round() as i64;
        let k = key(|k| {
            k.add(Arc::as_ptr(&sheet.data) as usize);
            k.debug(&(sheet.var, sheet.time, sheet.map));
            k.debug(&here.unit.map(|u| near(u.log2())));
            k.debug(&std::array::from_fn::<i64, 3, _>(|q| {
                near(here.origin[q] / here.unit[q] / 8.0)
            }));
            k.add(row.style.fill as u8).num(row.style.opacity.into());
        });
        let a = match row.style.fill {
            Fill::Solid => 1.0,
            _ => row.style.opacity,
        };
        let id = format!("{}|pde", row.id);
        let shape = self.meshes.get(&id, k, &mut self.patience, move |_| {
            Some((build(&sheet, &here, (a * 255.0) as u8)?, here))
        })?;
        (*shape).clone()
    }

    /// Curva del instante que se recorre sobre la superficie `u(x, t)`.
    pub(super) fn pde_front(&mut self, doc: &Document, i: usize) -> Option<Vec<Piece>> {
        let Some(Source::Pde(s)) = self.source(i) else {
            return None;
        };
        let t = self.time(&s.key()).filter(|_| s.dims == 1)?;
        let sheet = self.surface_sheet(doc, i)?;
        let r = sheet.solution()?;
        let w = (r.hi[0] - r.lo[0]) / (r.nodes[0].max(2) - 1) as f64;
        let line = r.at_time(sheet.var, t);
        let line = line.iter().enumerate();
        let line = line.map(|(k, u)| [r.lo[0] + w * k as f64, t, f64::from(*u)]);
        Some(vec![Piece::new(Prim::Line(line.collect())).tone(Tone::Ink)])
    }

    /// Zona del plano que ocupa el dibujo de una EDP.
    pub(super) fn pde_extent(&mut self, doc: &Document, i: usize) -> Option<[[f64; 2]; 2]> {
        if let Some(s) = self.sheet(doc, i) {
            return s.area();
        }
        let data = self.pde(doc, i)?;
        let s = data.as_ref().as_ref().ok()?;
        let all = s.range.iter().copied();
        let y = all.reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])?;
        Some([[s.lo[0], s.hi[0]], y])
    }

    /// Puntos de la superficie, para encuadrarla en todo el tiempo.
    pub(super) fn pde_cloud(&mut self, doc: &Document, i: usize) -> Vec<[f64; 3]> {
        let Some(sheet) = self.surface_sheet(doc, i) else {
            return Vec::new();
        };
        let (Some([x, y]), Some(r)) = (
            sheet.area(),
            sheet.solution().and_then(|s| s.range.get(sheet.var)),
        ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for a in x {
            for b in y {
                out.extend(r.map(|u| [a, b, u]));
            }
        }
        out
    }
}

fn build(s: &Sheet, here: &Place, alpha: u8) -> Option<Shape> {
    let [x, y] = s.area()?;
    let (v, n) = s.grid()?;
    let [lo, hi] = scale(*s.solution()?.range.get(s.var)?, s.map);
    // Con muchos instantes basta una parte de las filas.
    let skip = |n: usize| ((n - 1) / ROWS).max(1);
    let (sx, sy) = (skip(n[0]), skip(n[1]));
    let pick = |n: usize, s: usize| -> Vec<usize> {
        let mut v: Vec<usize> = (0..n).step_by(s).collect();
        if v.last() != Some(&(n - 1)) {
            v.push(n - 1);
        }
        v
    };
    let (is, js) = (pick(n[0], sx), pick(n[1], sy));
    let part = |r: [f64; 2], k: usize, n: usize| r[0] + (r[1] - r[0]) * k as f64 / (n - 1) as f64;
    let mut m = Mesh::default();
    let mut colors = Vec::with_capacity(is.len() * js.len());
    for j in &js {
        for i in &is {
            let u = f64::from(v[j * n[0] + i]);
            m.points.push([part(x, *i, n[0]), part(y, *j, n[1]), u]);
            let [r, g, b] = s.map.rgb((u - lo) / (hi - lo));
            colors.push([r, g, b, alpha]);
        }
    }
    let w = is.len();
    for j in 0..js.len() - 1 {
        for i in 0..w - 1 {
            let q = [
                j * w + i,
                j * w + i + 1,
                (j + 1) * w + i + 1,
                (j + 1) * w + i,
            ];
            if q.iter().all(|k| m.points[*k][2].is_finite()) {
                let q = q.map(|k| k as u32);
                m.triangles.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            }
        }
    }
    Some(mesh_painted(&m, &|p| here.local(p), &|k| colors[k], 3))
}
