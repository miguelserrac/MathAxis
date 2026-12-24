//! Imágenes del plano: cada píxel tiene su valor. Las dibuja la GPU salvo
//! cuando el zoom pide más cifras de las que maneja.

use super::*;
use mathaxis_core::{program::Program, strings::S};
use mathaxis_render::field::{domain_color, encode, Field, FieldShader, Raster, Source as Paint};
use rayon::prelude::*;

/// Píxeles por lado de una imagen calculada en la CPU.
const MAX_RASTER: f64 = 2600.0;

/// Sombreador de la última versión de una fila.
pub(super) type Shaded = (Kind, Res<Arc<FieldShader>>);

impl Engine {
    /// Imágenes de las filas visibles para la vista `m`.
    pub fn fields(&mut self, doc: &Document, m: &Map, pixels: f64) -> Vec<Field> {
        let size = [m.rect.width(), m.rect.height()]
            .map(|x| (f64::from(x) * pixels).round().clamp(1.0, 16384.0) as u32);
        let unit = m.unit.map(|u| u / pixels);
        let mut out = Vec::new();
        for i in 0..self.model.rows.len() {
            if !matches!(self.model.rows[i].kind, Kind::Complex(_)) || !self.drawable(doc, i) {
                continue;
            }
            let row = &doc.expressions[i];
            let shader = Field::suits(m.center, unit, size)
                .then(|| self.field_shader(i, &row.id))
                .flatten();
            let source = match shader {
                Some(s) => {
                    let value = |n: &Sym| self.values.get(&**n).map_or(f32::NAN, |x| *x as f32);
                    Paint::Shader {
                        params: s.params.iter().map(value).collect(),
                        look: [f32::from(u8::from(row.style.grid)), 0.0, 0.0, 0.0],
                        shader: s,
                    }
                }
                None => match self.raster(i, &row.id, row.style.grid, m, pixels) {
                    Some(r) => Paint::Raster(r),
                    None => continue,
                },
            };
            out.push(Field {
                id: row.id.clone(),
                source,
                opacity: 1.0,
                center: m.center,
                unit,
                size,
            });
        }
        out
    }

    fn field_shader(&mut self, i: usize, id: &str) -> Option<Arc<FieldShader>> {
        let kind = &self.model.rows[i].kind;
        if !self.shaders.get(id).is_some_and(|s| s.0 == *kind) {
            let Kind::Complex(f) = kind else { return None };
            let s = FieldShader::domain(f).map(Arc::new);
            self.shaders.insert(id.to_owned(), (kind.clone(), s));
        }
        let s = self.shaders.get(id)?.1.as_ref().ok()?;
        let bad = self.broken.lock().is_ok_and(|b| b.contains(&s.key));
        (!bad).then(|| s.clone())
    }

    /// La misma imagen con doble precisión.
    fn raster(
        &mut self,
        i: usize,
        id: &str,
        grid: bool,
        m: &Map,
        pixels: f64,
    ) -> Option<Arc<Raster>> {
        let w = m.window(pixels);
        let row = self.row_key(i);
        let k = key(|k| {
            k.add(row).add(grid);
            for r in &w.range[..2] {
                k.num(r[0]).num(r[1]);
            }
        });
        let (kind, v) = (self.model.rows[i].kind.clone(), self.values.clone());
        self.rasters
            .get(id, k, &mut self.patience, move |ctl| {
                let Kind::Complex(f) = &kind else {
                    return Err(S::NothingDrawn.into());
                };
                raster(f, grid, &v, &w, ctl)
            })
            .and_then(|r| r.as_ref().as_ref().ok().cloned())
    }

    /// Valor de una función compleja en un punto del plano.
    pub fn complex_at(&self, i: usize, at: [f64; 2]) -> Option<[f64; 2]> {
        let Kind::Complex(f) = &self.model.rows.get(i)?.kind else {
            return None;
        };
        let p = Program::complex(f).ok()?;
        let mut out = [0.0; 2];
        p.bind(&value(&self.values)).evaluator().eval(&at, &mut out);
        Some(out)
    }

    /// Fila visible con una función compleja: la elegida o la última, que es la
    /// que se ve.
    pub fn complex_row(&self, doc: &Document, chosen: Option<usize>) -> Option<usize> {
        let ok = |i: &usize| {
            matches!(self.model.rows[*i].kind, Kind::Complex(_)) && self.drawable(doc, *i)
        };
        chosen
            .filter(|i| *i < self.model.rows.len())
            .filter(ok)
            .or_else(|| (0..self.model.rows.len()).rev().find(ok))
    }
}

fn raster(f: &Expr, grid: bool, v: &Values, w: &Window, ctl: &Control) -> Res<Arc<Raster>> {
    let p = Program::complex(f)?;
    let b = p.bind(&value(v));
    let range = [w.range[0], w.range[1]];
    let size: [u32; 2] = std::array::from_fn(|k| {
        let n = (range[k][1] - range[k][0]) / w.px[k];
        n.round().clamp(1.0, MAX_RASTER) as u32
    });
    let step: [f64; 2] = std::array::from_fn(|k| (range[k][1] - range[k][0]) / f64::from(size[k]));
    let xs: Vec<f64> = (0..size[0])
        .map(|i| range[0][0] + (f64::from(i) + 0.5) * step[0])
        .collect();
    let mut rgba = vec![0u8; 4 * size[0] as usize * size[1] as usize];
    rgba.par_chunks_mut(4 * size[0] as usize)
        .enumerate()
        .for_each_init(
            || (b.evaluator(), vec![Vec::new(), Vec::new()]),
            |(ev, out), (j, line)| {
                if ctl.is_cancelled() {
                    return;
                }
                let ys = vec![range[1][1] - (j as f64 + 0.5) * step[1]; xs.len()];
                ev.batch(&[&xs, &ys], out);
                for (i, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    if let Some(c) = domain_color([out[0][i], out[1][i]], grid) {
                        let [r, g, b] = encode(c);
                        px.copy_from_slice(&[r, g, b, 255]);
                    }
                }
            },
        );
    Ok(Arc::new(Raster { size, rgba, range }))
}
