//! Qué parte del espacio ocupa cada objeto. Sin caja, lo finito se calcula
//! entero y lo infinito en una zona que sigue a la vista.

use super::*;
use mathaxis_core::{document::SpaceMode, expr::CmpOp, interval::Interval, model::calc_view};
use mathaxis_geometry::{
    extent::{extent, tighten, Extent},
    surface::focus,
};
use std::collections::BTreeMap;

pub type Range3 = [[f64; 2]; 3];
pub type Own = BTreeMap<String, [f64; 2]>;

/// Zona donde se calcula un objeto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub range: Range3,
    /// Es infinito: se desvanece hacia el borde.
    pub fade: bool,
}

/// Lo que ocupa un objeto por sí mismo.
#[derive(Clone, Debug, Default)]
pub struct Body {
    /// `None` si no se acaba.
    pub range: Option<Range3>,
    /// Puntos repartidos por el objeto, para encuadrarlo.
    pub cloud: Vec<[f64; 3]>,
}

/// Coordenadas mayores que esta, medidas en unidades de la vista, no caben en
/// la precisión de la GPU.
const DEEP: f64 = 2000.0;
const CLOUD: usize = 1500;
/// Radio de los campos en el espacio, en unidades normalizadas.
pub const FIELD: f64 = 1.7;

pub fn thin(p: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let k = p.len().div_ceil(CLOUD).max(1);
    let mut v: Vec<[f64; 3]> = p.iter().step_by(k).copied().collect();
    // Los extremos nunca faltan.
    for a in 0..3 {
        let c = |x: &&[f64; 3], y: &&[f64; 3]| x[a].total_cmp(&y[a]);
        v.extend(p.iter().min_by(c));
        v.extend(p.iter().max_by(c));
    }
    v.retain(|p| p.iter().all(|x| x.is_finite()));
    v
}

fn hull(p: &[[f64; 3]]) -> Option<Range3> {
    let mut b = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
    for p in p {
        for k in 0..3 {
            b[k] = [b[k][0].min(p[k]), b[k][1].max(p[k])];
        }
    }
    (b[0][0] <= b[0][1]).then_some(b)
}

/// Un poco más de sitio, para que el borde no roce el objeto.
fn room(r: Range3) -> Range3 {
    let w = r.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
    r.map(|r| {
        let e = (0.02 * (r[1] - r[0])).max(1e-4 * w).max(1e-12);
        [r[0] - e, r[1] + e]
    })
}

/// Cuerpo de una superficie, una curva implícita o una región.
fn body(kind: &Kind, own: &Own, v: &Values, ctl: &Control) -> Res<Body> {
    let val = value(v);
    let limit = |n: &str| own.get(n).copied();
    let bounded = |e: Extent| match e {
        Extent::Bounded(r) => Some(r),
        Extent::Empty => Some(Vec::new()),
        Extent::Open => None,
    };
    let none = Body {
        range: Some([[0.0; 2]; 3]),
        cloud: Vec::new(),
    };
    match kind {
        Kind::Implicit { dim, f, only } => {
            let names = &["x", "y", "z"][..*dim];
            let fixed: Vec<_> = names.iter().map(|n| limit(n)).collect();
            let whole = mathaxis_render::scene::restricted(f, only);
            let p = mathaxis_core::Program::one(&whole, names)?;
            let b = p.bind(&val);
            // Las condiciones también acotan: `z^2 = x^2 + y^2 {z > 0, z < 3}`.
            let test = |r: &[Interval]| {
                !ctl.is_cancelled() && {
                    let i = b.interval(r)[0];
                    !i.is_empty() && i.has_zero()
                }
            };
            let Some(r) = bounded(extent(&test, &fixed)) else {
                return Ok(Body::default());
            };
            if r.is_empty() {
                return Ok(none);
            }
            if *dim == 3 {
                let r = tighten(&b, &std::array::from_fn(|k| r[k]));
                let m = mesh::implicit(&b, &room(r), 32, false);
                return Ok(Body {
                    range: Some(r),
                    cloud: thin(&m.points),
                });
            }
            let lattice = mathaxis_geometry::implicit2::Lattice::new(
                room([r[0], r[1], [0.0; 2]])[0],
                room([r[0], r[1], [0.0; 2]])[1],
                600.0,
                6.0,
            );
            let l = mathaxis_geometry::implicit2::contours(&b, &lattice, &[0.0]);
            let pts: Vec<[f64; 3]> = l
                .into_iter()
                .flatten()
                .flatten()
                .map(|p| [p[0], p[1], 0.0])
                .collect();
            Ok(Body {
                range: Some(hull(&pts).unwrap_or([r[0], r[1], [0.0; 2]])),
                cloud: thin(&pts),
            })
        }
        Kind::Region(conds) => {
            let g: Vec<Expr> = conds
                .iter()
                .map(|c| match c.op {
                    CmpOp::Lt | CmpOp::Le => c.rhs.clone().sub(c.lhs.clone()),
                    _ => c.lhs.clone().sub(c.rhs.clone()),
                })
                .collect();
            let e: Vec<&Expr> = g.iter().collect();
            let p = mathaxis_core::Program::new(&e, &["x", "y"])?;
            let b = p.bind(&val);
            let test = |r: &[Interval]| {
                !ctl.is_cancelled() && b.interval(r).iter().all(|i| !i.is_empty() && i.hi >= 0.0)
            };
            Ok(match bounded(extent(&test, &[limit("x"), limit("y")])) {
                None => Body::default(),
                Some(r) if r.is_empty() => none,
                Some(r) => Body {
                    range: Some([r[0], r[1], [0.0; 2]]),
                    cloud: (0..4).map(|i| [r[0][i & 1], r[1][i >> 1], 0.0]).collect(),
                },
            })
        }
        Kind::Surface(s) => {
            let p = SurfaceProgram::new(s)?;
            let b = p.prog.bind(&val);
            let far = [[f64::NEG_INFINITY, f64::INFINITY]; 3];
            let mut dom = p.domain(&far, own, &val)?;
            let known = |r: &[f64; 2]| (r[0].is_finite() && r[1].is_finite()).then_some(*r);
            if s.form != SurfaceForm::Param {
                let f = mathaxis_core::Program::one(&s.value, &[&*s.vars[0], &*s.vars[1]])?;
                let f = f.bind(&val);
                // Existe donde el valor es un número: una cúpula se acaba sola.
                let test = |r: &[Interval]| !ctl.is_cancelled() && !f.interval(r)[0].is_empty();
                let fixed = [known(&dom[0]), known(&dom[1])];
                let r = match bounded(extent(&test, &fixed)) {
                    Some(r) if r.is_empty() => return Ok(none),
                    Some(r) => r,
                    None => return Ok(Body::default()),
                };
                for k in 0..2 {
                    // El radio empieza en cero.
                    dom[k] = [r[k][0].max(dom[k][0]), r[k][1].min(dom[k][1])];
                }
            }
            if dom.iter().any(|r| known(r).is_none()) {
                return Ok(Body::default());
            }
            // Con un polo dentro, no se acaba aunque su dominio sí.
            let open = ["x", "y", "z"].map(|n| !own.contains_key(n));
            if s.form != SurfaceForm::Param {
                const N: usize = 24;
                let at =
                    |k: usize, i: usize| dom[k][0] + (dom[k][1] - dom[k][0]) * i as f64 / N as f64;
                for i in 0..N * N {
                    let (a, c) = (i % N, i / N);
                    let r = [
                        Interval::new(at(0, a), at(0, a + 1)),
                        Interval::new(at(1, c), at(1, c + 1)),
                    ];
                    let q = b.interval(&r);
                    let ends =
                        |i: &Interval| i.is_empty() || (i.lo.is_finite() && i.hi.is_finite());
                    if (0..3).any(|k| open[k] && !ends(&q[k])) {
                        return Ok(Body::default());
                    }
                }
            }
            let mut m = mesh::grid(&b, dom, 64, 64);
            let axes = ["x", "y", "z"].map(limit);
            if axes.iter().any(Option::is_some) {
                m = m.clip_box(&free(&axes));
                let used: std::collections::HashSet<u32> =
                    m.triangles.iter().flatten().copied().collect();
                m.points = used.iter().map(|i| m.points[*i as usize]).collect();
            }
            Ok(match hull(&m.points) {
                None => none,
                Some(range) => Body {
                    range: Some(range),
                    cloud: thin(&m.points),
                },
            })
        }
        Kind::Geo(g) => {
            let m = figure::body(&figure::figure(g, &val)?);
            let axes = ["x", "y", "z"].map(limit);
            let m = m.clip_box(&free(&axes));
            Ok(hull(&m.points).map_or(none, |range| Body {
                range: Some(range),
                cloud: thin(&m.points),
            }))
        }
        _ => Ok(Body::default()),
    }
}

/// Límites de una superficie finita, con holgura; `None` si es infinita.
pub fn solid_body(kind: &Kind, own: &Own, v: &Values, ctl: &Control) -> Res<Option<Range3>> {
    let b = body(kind, own, v, ctl)?;
    let axes = ["x", "y", "z"].map(|n| own.get(n).copied());
    let l = free(&axes);
    Ok(b.range.map(|r| {
        let r = room(r);
        std::array::from_fn(|k| [r[k][0].max(l[k][0]), r[k][1].min(l[k][1])])
    }))
}

fn free(r: &[Option<[f64; 2]>; 3]) -> Range3 {
    r.map(|r| r.unwrap_or([f64::NEG_INFINITY, f64::INFINITY]))
}

/// Potencia de √2 no menor que `u`: el zoom no obliga a rehacer cada fotograma.
fn snap(u: f64) -> f64 {
    2f64.powf((u.log2() * 2.0 - 1e-6).ceil() / 2.0)
}

/// Zona que rodea lo que se mira. Con `steady` cambia a saltos; el centro va
/// siempre sobre una rejilla de `cells` celdas, para que nada se deslice.
pub fn seen(eye: &Eye, cells: usize, steady: bool) -> Range3 {
    near(eye, cells, steady, eye.zone())
}

/// Como [`seen`], hasta `r` unidades normalizadas.
fn near(eye: &Eye, cells: usize, steady: bool, r: f64) -> Range3 {
    let n = cells.max(2) as f64;
    std::array::from_fn(|k| {
        let u = if steady {
            snap(eye.unit[k])
        } else {
            eye.unit[k]
        };
        let half = u * r * n / (n - 1.0);
        let step = 2.0 * half / n;
        let c = (eye.center[k] / step).round() * step;
        [c - half, c + half]
    })
}

/// La vista está tan ampliada que los números de la GPU no bastan.
pub fn is_deep(eye: &Eye) -> bool {
    eye.open && (0..3).any(|k| (eye.center[k] / eye.unit[k]).abs() > DEEP)
}

/// Zona que se mira, a saltos de factor 2.
pub fn steady(eye: &Eye) -> Range3 {
    std::array::from_fn(|k| {
        let u = 2f64.powf(eye.unit[k].log2().ceil());
        let c = (eye.center[k] / u).round() * u;
        [c - 1.6 * u, c + 1.6 * u]
    })
}

impl Engine {
    /// Cuerpo de la fila `i` si lo tiene; se calcula en segundo plano.
    pub fn body(&mut self, doc: &Document, i: usize) -> Option<Arc<Res<Body>>> {
        let row = &doc.expressions[i];
        if self.member.is_none() && matches!(self.model.rows[i].kind, Kind::Each(..)) {
            return self.family(doc, i);
        }
        let kind = match &self.model.rows[i].kind {
            k @ (Kind::Implicit { dim: 2, .. } | Kind::Region(_)) => k.clone(),
            k => Self::solid_kind(k)?,
        };
        let k = key(|k| {
            k.add(self.row_key(i)).debug(&row.style.domain);
        });
        let (own, v) = (row.style.domain.clone(), self.values_of(doc, i));
        let slot = self.slot(row);
        self.bodies.get(&slot, k, &mut self.patience, move |ctl| {
            body(&kind, &own, &v, ctl)
        })
    }

    /// Cuerpo de toda una familia de superficies.
    fn family(&mut self, doc: &Document, i: usize) -> Option<Arc<Res<Body>>> {
        Self::solid_kind(&self.model.rows[i].kind)?;
        let mut all = Body::default();
        let (mut known, mut open, mut wait) = (Vec::new(), false, false);
        self.each_member(i, &mut |e| match e.body(doc, i).as_deref() {
            Some(Ok(b)) => {
                open |= b.range.is_none();
                known.extend(b.range.filter(|_| !b.cloud.is_empty()));
                all.cloud.extend(&b.cloud);
            }
            Some(Err(_)) => {}
            None => wait = true,
        });
        if wait {
            return None;
        }
        if !open {
            let ends: Vec<[f64; 3]> = known
                .iter()
                .flat_map(|r| [r.map(|r| r[0]), r.map(|r| r[1])])
                .collect();
            all.range = Some(hull(&ends).unwrap_or([[0.0; 2]; 3]));
        }
        all.cloud = thin(&all.cloud);
        Some(Arc::new(Ok(all)))
    }

    /// Zona donde se calcula la fila `i` para una cámara.
    pub fn zone(&mut self, doc: &Document, i: usize, eye: &Eye, cells: usize) -> Zone {
        let frame = doc.view.bounds.axes();
        if doc.view.space == SpaceMode::Box {
            return Zone {
                range: frame,
                fade: false,
            };
        }
        let row = &doc.expressions[i];
        let own = row.style.limits();
        let near = seen(eye, cells, true);
        let limited = |r: Range3| -> Range3 {
            std::array::from_fn(|k| [r[k][0].max(own[k][0]), r[k][1].min(own[k][1])])
        };
        if let Some(b) = self.body(doc, i) {
            return match b.as_ref().as_ref().ok().and_then(|b| b.range) {
                Some(r) => {
                    let mut r = room(r);
                    if self.bodies.is_running(&self.slot(row)) {
                        // Lo que se sabe es de hace un instante: se deja sitio.
                        r = r.map(|r| {
                            let e = 0.3 * (r[1] - r[0]);
                            [r[0] - e, r[1] + e]
                        });
                    }
                    // Lo que el usuario ha escrito no se amplía.
                    Zone {
                        range: limited(r),
                        fade: false,
                    }
                }
                None => Zone {
                    range: limited(near),
                    fade: true,
                },
            };
        }
        let kind = &self.model.rows[i].kind;
        if matches!(kind, Kind::Field(_)) && pieces::is_finite(kind, &row.style) {
            return Zone {
                range: limited(near),
                fade: false,
            };
        }
        if let Kind::Field(f) = kind {
            // En el espacio, las flechas ocupan una esfera menor para no
            // perderse en la distancia.
            let range = if f.len() == 3 {
                self::near(eye, cells, true, FIELD)
            } else {
                near
            };
            return Zone {
                range: limited(range),
                fade: true,
            };
        }
        if pieces::is_finite(kind, &row.style) {
            return Zone {
                range: frame,
                fade: false,
            };
        }
        Zone {
            range: near,
            fade: true,
        }
    }

    /// Alturas que colorean una superficie y reparten sus curvas de nivel.
    pub fn heights(&mut self, doc: &Document, i: usize, eye: &Eye) -> [f64; 2] {
        let frame = doc.view.bounds.axes();
        if doc.view.space == SpaceMode::Box {
            return frame[2];
        }
        let own = doc.expressions[i].style.limits()[2];
        let tidy = |r: [f64; 2]| {
            let r = [r[0].max(own[0]), r[1].min(own[1])];
            if r[1] - r[0] > 1e-9 * (r[0].abs() + r[1].abs()).max(1e-300) {
                r
            } else {
                [r[0] - 1.0, r[0] + 1.0]
            }
        };
        if let Some(Ok(b)) = self.body(doc, i).as_deref() {
            if let Some(r) = b.range {
                return tidy(r[2]);
            }
        }
        // Zona a saltos de factor 2: los colores no cambian al mínimo movimiento.
        let near = steady(eye);
        let kind =
            Self::solid_kind(&self.model.rows[i].kind).or_else(|| match &self.model.rows[i].kind {
                Kind::Calc(c) => calc_view(c),
                _ => None,
            });
        let Some(Kind::Surface(s)) = kind else {
            return tidy(near[2]);
        };
        let row = &doc.expressions[i];
        let k = key(|k| {
            k.add(self.row_key(i)).debug(&(near, &row.style.domain));
        });
        let (v, own) = (self.values_of(doc, i), row.style.domain.clone());
        let slot = self.slot(row);
        let r = self.heights.get(&slot, k, &mut self.patience, move |_| {
            height_range(&s, &near, &own, &v)
        });
        // Muy por encima de lo que se ve, un polo no debe agotar los colores.
        match r.as_deref() {
            Some(Some(r)) => {
                let (lo, hi) = (near[2][0].min(0.0), near[2][1].max(0.0));
                let wide = 12.0 * (hi - lo);
                tidy([r[0].max(lo - wide), r[1].min(hi + wide)])
            }
            _ => tidy(near[2]),
        }
    }

    /// Ventana de muestreo de las piezas de una fila.
    pub fn window(&mut self, doc: &Document, i: usize, eye: &Eye, zone: &Zone) -> Window {
        let q = 0.5 * eye.pixel_at([0.0; 3]).max(0.0015);
        let used = matches!(&self.model.rows[i].kind, Kind::Surface(s) if s.form == SurfaceForm::Z)
            && doc.expressions[i].style.projected;
        Window {
            range: zone.range,
            px: std::array::from_fn(|k| 2f64.powf((q * eye.unit[k]).log2().round())),
            solid: true,
            open: eye.open,
            heights: if used {
                self.heights(doc, i, eye)
            } else {
                [0.0; 2]
            },
        }
    }

    /// Dominio de una superficie en la GPU: continuo si es infinita, y solo la
    /// parte visible si se ha ampliado mucho.
    pub(super) fn surface_domain(
        &mut self,
        doc: &Document,
        i: usize,
        p: &SurfaceProgram,
        eye: &Eye,
        zone: &Zone,
    ) -> Option<[[f64; 2]; 2]> {
        let own = &doc.expressions[i].style.domain;
        let v = self.values_of(doc, i);
        if zone.fade {
            // El centro va sobre la malla para que los vértices no se deslicen.
            let flat = p.dom.iter().all(|d| matches!(d, Dom::Axis(_)));
            let r = seen(eye, 32, !flat);
            let mut d = p.domain(&r, own, &value(&v)).ok()?;
            for (d, k) in d.iter_mut().zip(&p.dom) {
                if let Dom::Axis(k) = k {
                    *d = [d[0].max(r[*k][0]), d[1].min(r[*k][1])];
                }
            }
            if d[0][0] >= d[0][1] || d[1][0] >= d[1][1] {
                return None;
            }
            let away = (0..3).any(|k| eye.center[k].abs() > 4.0 * eye.unit[k]);
            if flat || !away {
                return Some(d);
            }
            // Lejos del eje solo se ve un sector de la vuelta.
            return self.focus(doc, i, p, d, &r);
        }
        let d = p.domain(&zone.range, own, &value(&v)).ok()?;
        let size = (0..3)
            .map(|k| (zone.range[k][1] - zone.range[k][0]) / eye.unit[k])
            .fold(0.0, f64::max);
        if !eye.open || size < 24.0 {
            return Some(d);
        }
        // Se amplía un trozo: toda la malla se gasta en lo que se ve.
        let mut near = seen(eye, 4, true);
        near.iter_mut().for_each(|r| {
            let e = 0.5 * (r[1] - r[0]);
            *r = [r[0] - e, r[1] + e];
        });
        self.focus(doc, i, p, d, &near)
    }

    fn focus(
        &mut self,
        doc: &Document,
        i: usize,
        p: &SurfaceProgram,
        d: [[f64; 2]; 2],
        near: &Range3,
    ) -> Option<[[f64; 2]; 2]> {
        let k = key(|k| {
            k.add(self.row_key(i)).debug(&(near, d));
        });
        let (p, near, v) = (p.prog.clone(), *near, self.values_of(doc, i));
        let slot = self.slot(&doc.expressions[i]);
        self.domains
            .get(&slot, k, &mut self.patience, move |_| {
                focus(&p.bind(&value(&v)), d, &near)
            })
            .map_or(Some(d), |d| Some(*d))
    }
}
