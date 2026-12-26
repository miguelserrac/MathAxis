//! Imágenes del plano: cada píxel tiene su valor. Las dibuja la GPU salvo
//! cuando el zoom pide más cifras de las que maneja.

use super::*;
use mathaxis_core::{colormap::Colormap, model::FractalSet, program::Program, strings::S};
use mathaxis_numeric::{
    basins::{Basins, Fate, Shape as Attracts},
    fractal::{End, Orbits},
};
use mathaxis_render::field::{
    arrival_color, domain_color, encode, escape_color, root_color, Field, FieldShader, Look,
    Raster, Source as Paint,
};
use rayon::prelude::*;

/// Píxeles por lado de una imagen calculada en la CPU.
const MAX_RASTER: f64 = 2600.0;
/// Evaluaciones de una imagen de cuencas calculada en la CPU: con más, se
/// dibuja con menos detalle.
const MAX_WORK: f64 = 1.5e9;

/// Sombreador de la última versión de una imagen, con lo que la identifica.
pub(super) type Shaded = (u64, Res<Arc<FieldShader>>);

/// Lo que se dibuja en cada píxel.
#[derive(Clone)]
enum Picture {
    /// Función compleja, con la rejilla de módulos y argumentos o sin ella.
    Domain(Expr, bool),
    Fractal(Arc<Orbits>, Colormap),
    Basins(Arc<Res<Basins>>),
    Sheet(super::pde::Sheet),
}

/// Punto bajo el cursor en una imagen.
pub enum Reading {
    Complex([f64; 2]),
    Orbit(FractalSet, End, Option<[f64; 2]>, u32),
    Fate(Fate, Option<(Attracts, usize)>),
    /// Incógnitas de una EDP con su valor, y el instante.
    Values(Vec<(String, f64)>, Option<f64>),
}

impl Picture {
    fn shader(&self) -> Res<FieldShader> {
        match self {
            Picture::Domain(f, _) => FieldShader::domain(f),
            Picture::Fractal(o, _) => FieldShader::escape(&o.prog, o.count),
            // Los datos de la malla los colorea siempre la CPU.
            Picture::Sheet(_) => Err(Msg::from(S::PdeOwn)),
            Picture::Basins(b) => {
                let b = b.as_ref().as_ref().map_err(Clone::clone)?;
                FieldShader::basins(&b.prog, b.steps as u32)
            }
        }
    }

    fn look(&self) -> Look {
        let mut l = Look::default();
        let f = |x: f64| x as f32;
        match self {
            Picture::Sheet(_) => {}
            Picture::Domain(_, grid) => l.look[0][0] = f32::from(u8::from(*grid)),
            Picture::Fractal(o, map) => {
                let set = match o.set {
                    FractalSet::Mandelbrot => 0.0,
                    FractalSet::Julia => 1.0,
                    FractalSet::Newton => 2.0,
                };
                l.look[0] = [set, o.count as f32, f(o.degree), map.index() as f32];
                l.look[1][0] = o.roots.len() as f32;
                let root = |r: &[f64; 2]| ([f(r[0]), f(r[1]), 0.0, 0.0], 0.0);
                l.points = o.roots.iter().map(root).collect();
            }
            Picture::Basins(b) => {
                let Ok(b) = &**b else { return l };
                for a in &b.attractors {
                    let fixed = if a.shape == Attracts::Point { 100 } else { 0 };
                    let tag = (a.tag + fixed) as f32;
                    l.points.extend(a.points.iter().map(|p| (p.map(f), tag)));
                }
                l.points.truncate(mathaxis_render::field::MAX_POINTS);
                let count = l.points.len() as f32;
                l.look = [
                    [b.steps as f32, f(b.step), count, f(b.scale)],
                    [b.axes[0] as f32, b.axes[1] as f32, b.n as f32, f(b.escape)],
                    b.base.map(f),
                    [f(b.near), f(b.reach), 0.0, 0.0],
                ];
            }
        }
        l
    }
}

impl Engine {
    /// Imágenes de las filas visibles para la vista `m`, con su fila.
    pub fn fields(&mut self, doc: &Document, m: &Map, pixels: f64) -> Vec<(usize, Field)> {
        let size = [m.rect.width(), m.rect.height()]
            .map(|x| (f64::from(x) * pixels).round().clamp(1.0, 16384.0));
        // Con calidad ligera se calculan menos píxeles y se amplían.
        let less = size.map(|n| (n * self.scale).round().max(1.0));
        let unit = [0, 1].map(|k| m.unit[k] / pixels * (size[k] / less[k]));
        let size = less.map(|n| n as u32);
        let pixels = pixels * self.scale;
        let mut out = Vec::new();
        for (i, pic) in self.pictures(doc, &m.window(pixels)) {
            let id = &doc.expressions[i].id;
            let own = !matches!(pic, Picture::Sheet(_));
            let shader = (own && Field::suits(m.center, unit, size))
                .then(|| self.field_shader(i, id, &pic))
                .flatten();
            let source = match shader {
                Some(s) => {
                    // Las cuencas llevan los parámetros con los que se calcularon.
                    let fixed = match &pic {
                        Picture::Basins(b) => b.as_ref().as_ref().ok(),
                        _ => None,
                    };
                    let value = |(k, n): (usize, &Sym)| {
                        let x = match fixed {
                            Some(b) => b.values.get(k),
                            None => self.values.get(&**n),
                        };
                        x.map_or(f32::NAN, |x| *x as f32)
                    };
                    Paint::Shader {
                        params: s.params.iter().enumerate().map(value).collect(),
                        look: pic.look(),
                        shader: s,
                    }
                }
                None => match self.raster(i, id, pic, m, pixels) {
                    Some(Ok(r)) => Paint::Raster(r),
                    Some(Err(_)) => continue,
                    None => Paint::Waiting,
                },
            };
            out.push((
                i,
                Field {
                    id: id.clone(),
                    source,
                    opacity: 1.0,
                    center: m.center,
                    unit,
                    size,
                },
            ));
        }
        out
    }

    fn pictures(&mut self, doc: &Document, w: &Window) -> Vec<(usize, Picture)> {
        let mut out = Vec::new();
        for i in self.leaders(doc) {
            if let Some(b) = self.basins(doc, i, w).filter(|b| b.is_ok()) {
                out.push((i, Picture::Basins(b)));
            }
            if let Some(s) = self.sheet(doc, i) {
                out.push((i, Picture::Sheet(s)));
            }
        }
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) {
                continue;
            }
            let style = &doc.expressions[i].style;
            if let Kind::Complex(f) = &self.model.rows[i].kind {
                out.push((i, Picture::Domain((**f).clone(), style.grid)));
            } else if let Some(o) = self.orbits_of(doc, i) {
                out.push((i, Picture::Fractal(o, style.colormap)));
            }
        }
        out
    }

    /// Datos del fractal de una fila.
    pub fn orbits_of(&mut self, doc: &Document, i: usize) -> Option<Arc<Orbits>> {
        let Kind::Fractal(f) = &self.model.rows.get(i)?.kind else {
            return None;
        };
        let (f, v) = (f.clone(), self.values.clone());
        let k = self.row_key(i);
        let id = &doc.expressions[i].id;
        self.fractals
            .get(id, k, &mut self.patience, move |_| {
                Orbits::new(&f, &value(&v)).map(Arc::new)
            })
            .and_then(|r| r.as_ref().as_ref().ok().cloned())
    }

    /// Cuencas de atracción de un sistema en la vista `w`, si es lo que muestra.
    pub fn basins(&mut self, doc: &Document, i: usize, w: &Window) -> Option<Arc<Res<Basins>>> {
        let Some(Source::Ode(s)) = self.source(i) else {
            return None;
        };
        let sim = doc.simulation(&s.key());
        if sim.view != SimView::Basins {
            return None;
        }
        let ax = dynamics::axes(&sim, s.states.len(), 2);
        let axes = [*ax.first()?, *ax.get(1)?];
        // La zona cambia a saltos: desplazarse un poco no obliga a recalcular.
        let region = [0, 1].map(|k| {
            let [a, b] = w.range[k];
            let q = 2f64.powi((b - a).log2().ceil() as i32 - 2);
            [(a / q).floor() * q, (b / q).ceil() * q]
        });
        let k = key(|k| {
            k.add(self.row_key(i)).debug(&(axes, region));
            k.debug(&(sim.method, sim.step));
        });
        let id = s.key();
        let old = self.basins.peek(&id).cloned();
        let v = self.values.clone();
        self.basins.get(&id, k, &mut self.patience, move |ctl| {
            let mut b = Basins::find(&s, &value(&v), &sim, axes, region, ctl)?;
            if let Some(Ok(o)) = old.as_deref() {
                b.adopt(o);
            }
            Ok(b)
        })
    }

    /// Últimas cuencas calculadas de un sistema.
    pub fn last_basins(&self, system: &str) -> Option<&Arc<Res<Basins>>> {
        self.basins.peek(system)
    }

    fn field_shader(&mut self, i: usize, id: &str, pic: &Picture) -> Option<Arc<FieldShader>> {
        let k = key(|k| {
            k.debug(&self.model.rows[i].kind);
            if let Picture::Basins(b) = pic {
                if let Ok(b) = &**b {
                    k.debug(&b.prog).add(b.steps);
                }
            }
        });
        if !self.shaders.get(id).is_some_and(|s| s.0 == k) {
            let s = pic.shader().map(Arc::new);
            self.shaders.insert(id.to_owned(), (k, s));
        }
        let s = self.shaders.get(id)?.1.as_ref().ok()?;
        let bad = self.broken.lock().is_ok_and(|b| b.contains(&s.key));
        (!bad).then(|| s.clone())
    }

    /// La misma imagen con doble precisión; `None` si aún no hay ninguna.
    fn raster(
        &mut self,
        i: usize,
        id: &str,
        pic: Picture,
        m: &Map,
        pixels: f64,
    ) -> Option<Res<Arc<Raster>>> {
        let w = m.window(pixels);
        let row = self.row_key(i);
        let k = key(|k| {
            k.add(row).num(pixels);
            match &pic {
                Picture::Domain(_, grid) => k.add(*grid),
                Picture::Fractal(_, map) => k.add(map.index()),
                Picture::Basins(b) => k.add(Arc::as_ptr(b) as usize),
                Picture::Sheet(s) => {
                    k.add(Arc::as_ptr(&s.data) as usize);
                    k.debug(&(s.var, s.time, s.map))
                }
            };
            for r in &w.range[..2] {
                k.num(r[0]).num(r[1]);
            }
        });
        let v = self.values.clone();
        self.rasters
            .get(id, k, &mut self.patience, move |ctl| {
                raster(&pic, &v, &w, ctl)
            })
            .map(|r| r.as_ref().clone())
    }

    /// La CPU lleva un rato calculando la imagen de una fila.
    pub fn is_drawing(&self, id: &str) -> bool {
        self.rasters.progress(id).is_some()
    }

    /// Fila cuya imagen se lee: la elegida o la última visible, que es la que
    /// queda encima.
    pub fn picture_row(&self, doc: &Document, chosen: Option<usize>) -> Option<usize> {
        let ok = |i: &usize| match &self.model.rows[*i].kind {
            Kind::Complex(_) | Kind::Fractal(_) => self.drawable(doc, *i),
            Kind::Pde(k) => {
                let s = &self.model.pdes[*k];
                let look = doc.simulation(&s.key()).pde.look;
                let image = s.dims == 2 || look == PdeLook::Map && !s.is_steady();
                image && self.leaders(doc).contains(i)
            }
            Kind::Ode(_) => {
                self.leaders(doc).contains(i)
                    && self
                        .source(*i)
                        .is_some_and(|s| doc.simulation(&s.key()).view == SimView::Basins)
            }
            _ => false,
        };
        chosen
            .filter(|i| *i < self.model.rows.len())
            .filter(ok)
            .or_else(|| (0..self.model.rows.len()).rev().find(ok))
    }

    /// Valor de la imagen de una fila en un punto del plano.
    pub fn read_picture(&mut self, doc: &Document, i: usize, at: [f64; 2]) -> Option<Reading> {
        let values = self.values.clone();
        let val = value(&values);
        match &self.model.rows.get(i)?.kind {
            Kind::Complex(f) => {
                let p = Program::complex(f).ok()?;
                let mut out = [0.0; 2];
                p.bind(&val).evaluator().eval(&at, &mut out);
                Some(Reading::Complex(out))
            }
            Kind::Fractal(_) => {
                let o = self.orbits_of(doc, i)?;
                let end = o.follow(&mut o.bind(&val).evaluator(), at);
                let root = match end {
                    End::Root(Some(k), _) => o.roots.get(k).copied(),
                    _ => None,
                };
                Some(Reading::Orbit(o.set, end, root, o.count))
            }
            Kind::Pde(_) => {
                let key = self.source(i)?.key();
                let s = self.last_pde(&key)?.clone();
                let s = s.as_ref().as_ref().ok()?;
                let (at, t) = if s.dims == 1 {
                    let (a, b) = self.span(&key)?;
                    ((a..=b).contains(&at[1])).then_some(([at[0], 0.0], at[1]))?
                } else {
                    (at, self.pde_time(&key))
                };
                let list = s.vars.iter().enumerate();
                let list: Option<Vec<(String, f64)>> = list
                    .map(|(v, n)| Some((italic(n), s.value(v, at, t)?)))
                    .collect();
                Some(Reading::Values(
                    list?,
                    (!s.steady() && s.dims == 2).then_some(t),
                ))
            }
            Kind::Ode(_) => {
                let b = self.last_basins(&self.source(i)?.key())?.clone();
                let b = b.as_ref().as_ref().ok()?;
                let f = b.fate(&mut b.bind(&val).evaluator(), b.start(at));
                let who = match f {
                    Fate::Reaches(k, _) => b.attractors.get(k).map(|a| (a.shape, k)),
                    _ => None,
                };
                Some(Reading::Fate(f, who))
            }
            _ => None,
        }
    }
}

/// Colores de una malla de valores, interpolados con curvas suaves.
fn sheet(s: &super::pde::Sheet, range: [[f64; 2]; 2], w: &Window) -> Res<Arc<Raster>> {
    let missing = || Msg::from(S::PdeOwn);
    let (data, n) = s.grid().ok_or_else(missing)?;
    let area = s.area().ok_or_else(missing)?;
    let own = s.solution().and_then(|x| x.range.get(s.var));
    let [lo, hi] = super::pde::scale(*own.ok_or_else(missing)?, s.map);
    // Más píxeles que los que se ven, o muchos más que datos, no aportan nada.
    let size = [0, 1].map(|k| {
        let seen = (range[k][1] - range[k][0]) / w.px[k];
        let part = (range[k][1] - range[k][0]) / (area[k][1] - area[k][0]);
        let data = 8.0 * part * n[k] as f64;
        seen.min(data.max(64.0)).round().clamp(1.0, 1600.0) as usize
    });
    // Nodo anterior y pesos de Catmull–Rom de cada píxel en un eje.
    let line = |k: usize, flip: bool| -> Vec<([usize; 4], [f32; 4])> {
        (0..size[k])
            .map(|i| {
                let q = (i as f64 + 0.5) / size[k] as f64;
                let q = if flip { 1.0 - q } else { q };
                let x = range[k][0] + q * (range[k][1] - range[k][0]);
                let u = (x - area[k][0]) / (area[k][1] - area[k][0]) * (n[k] - 1) as f64;
                let i = (u.floor().max(0.0) as usize).min(n[k] - 2);
                let f = (u - i as f64) as f32;
                let at = [i.saturating_sub(1), i, i + 1, (i + 2).min(n[k] - 1)];
                let (f2, f3) = (f * f, f * f * f);
                let w = [
                    -0.5 * f + f2 - 0.5 * f3,
                    1.0 - 2.5 * f2 + 1.5 * f3,
                    0.5 * f + 2.0 * f2 - 1.5 * f3,
                    -0.5 * f2 + 0.5 * f3,
                ];
                (at, w)
            })
            .collect()
    };
    let (xs, ys) = (line(0, false), line(1, true));
    let table: Vec<[u8; 3]> = (0..1024)
        .map(|i| s.map.rgb(f64::from(i) / 1023.0))
        .collect();
    let scale = 1023.0 / (hi - lo) as f32;
    let mut rgba = vec![0u8; 4 * size[0] * size[1]];
    rgba.par_chunks_mut(4 * size[0])
        .zip(&ys)
        .for_each(|(out, (js, wy))| {
            // Primero las cuatro filas, que comparten toda la línea.
            let mut row = vec![0.0f32; n[0]];
            for (j, w) in js.iter().zip(wy) {
                for (r, x) in row.iter_mut().zip(&data[j * n[0]..]) {
                    *r += w * x;
                }
            }
            for ((is, wx), px) in xs.iter().zip(out.as_chunks_mut::<4>().0) {
                let u: f32 = is.iter().zip(wx).map(|(i, w)| w * row[*i]).sum();
                if u.is_finite() {
                    let k = ((u - lo as f32) * scale).round().clamp(0.0, 1023.0);
                    let [r, g, b] = table[k as usize];
                    *px = [r, g, b, 255];
                }
            }
        });
    let size = size.map(|x| x as u32);
    Ok(Arc::new(Raster { size, rgba, range }))
}

fn raster(pic: &Picture, v: &Values, w: &Window, ctl: &Control) -> Res<Arc<Raster>> {
    let mut range = [w.range[0], w.range[1]];
    if let Picture::Sheet(s) = pic {
        // Fuera del dominio no hay solución.
        let area = s.area().ok_or(S::PdeOwn)?;
        range = [0, 1].map(|k| [range[k][0].max(area[k][0]), range[k][1].min(area[k][1])]);
        if range.iter().any(|r| r[0] >= r[1]) {
            let (size, rgba) = ([1, 1], vec![0; 4]);
            return Ok(Arc::new(Raster {
                size,
                rgba,
                range: area,
            }));
        }
        return sheet(s, range, w);
    }
    let mut size = [0, 1].map(|k| {
        let n = (range[k][1] - range[k][0]) / w.px[k];
        n.round().clamp(1.0, MAX_RASTER)
    });
    if let Picture::Basins(b) = pic {
        let each = 4.0 * b.as_ref().as_ref().map_or(1.0, |b| b.steps as f64);
        let k = (size[0] * size[1] * each / MAX_WORK).sqrt().max(1.0);
        size = size.map(|n| (n / k).round().max(1.0));
    }
    let size = size.map(|n| n as u32);
    let step = [0, 1].map(|k| (range[k][1] - range[k][0]) / f64::from(size[k]));
    let xs: Vec<f64> = (0..size[0])
        .map(|i| range[0][0] + (f64::from(i) + 0.5) * step[0])
        .collect();
    let ys = |j: usize| range[1][1] - (j as f64 + 0.5) * step[1];
    let mut rgba = vec![0u8; 4 * size[0] as usize * size[1] as usize];
    let lines = rgba.par_chunks_mut(4 * size[0] as usize).enumerate();
    let val = value(v);
    // Cada punto por separado, con una función que da su color.
    macro_rules! paint {
        ($b:expr, $color:expr) => {
            lines.for_each_init(
                || $b.evaluator(),
                |ev, (j, line)| {
                    for (x, px) in xs.iter().zip(line.as_chunks_mut::<4>().0) {
                        if ctl.is_cancelled() {
                            return;
                        }
                        let [r, g, b]: [u8; 3] = $color(ev, [*x, ys(j)]);
                        *px = [r, g, b, 255];
                    }
                },
            )
        };
    }
    let gray = |l: f64| encode(mathaxis_render::field::oklch(l, 0.0, 0.0));
    match pic {
        Picture::Sheet(_) => {}
        Picture::Domain(f, grid) => {
            let p = Program::complex(f)?;
            let b = p.bind(&val);
            lines.for_each_init(
                || (b.evaluator(), vec![Vec::new(), Vec::new()]),
                |(ev, out), (j, line)| {
                    if ctl.is_cancelled() {
                        return;
                    }
                    ev.batch(&[&xs, &vec![ys(j); xs.len()]], out);
                    for (i, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        if let Some(c) = domain_color([out[0][i], out[1][i]], *grid) {
                            let [r, g, b] = encode(c);
                            *px = [r, g, b, 255];
                        }
                    }
                },
            );
        }
        Picture::Fractal(o, map) => {
            let b = o.bind(&val);
            paint!(b, |ev: &mut _, p| match o.follow(ev, p) {
                End::Inside => gray(0.13),
                End::Escaped(k) => escape_color(k, *map),
                End::Root(at, k) => encode(root_color(at, k)),
                End::Undefined => gray(0.2),
            });
        }
        Picture::Basins(b) => {
            let b = b.as_ref().as_ref().map_err(Clone::clone)?;
            let own = |n: &str| {
                let k = b.prog.params.iter().position(|p| &**p == n)?;
                b.values.get(k).copied()
            };
            let f = b.bind(&own);
            paint!(f, |ev: &mut _, p| match b.fate(ev, b.start(p)) {
                Fate::Reaches(k, t) => encode(arrival_color(b.attractors[k].tag, t / b.scale)),
                Fate::Escapes => gray(0.16),
                Fate::Unsettled(_) => gray(0.5),
            });
        }
    }
    Ok(Arc::new(Raster { size, rgba, range }))
}
