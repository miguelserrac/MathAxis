//! Exportación de mallas para impresión 3D y otros programas.

use crate::{
    actions::MeshFormat,
    app::{App, Event, Pick},
    engine::{around, mesh_of, painted_mesh, shade_of, solid_body, spread_scale, Own, Range3},
    pieces::Values,
};
use mathaxis_core::{
    colormap::Colormap,
    document::{Document, Fill, SpaceMode},
    model::Kind,
    Expr, Model, Msg, S,
};
use mathaxis_geometry::{
    mesh::{Mesh, Summary},
    scene::{glb, threemf, Part},
    write,
};
use mathaxis_numeric::Control;
use std::{
    io::Write,
    sync::{atomic::AtomicU64, atomic::Ordering, Arc},
};

/// Cómo se cierra una superficie abierta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Solid {
    #[default]
    Open,
    /// Grosor en milímetros.
    Thick,
    /// Paredes y base plana bajo la superficie.
    Base,
}

/// Opciones de una malla.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshOptions {
    /// Milímetros por unidad.
    pub scale: f64,
    /// Celdas por lado.
    pub cells: usize,
    pub solid: Solid,
    /// Grosor de la lámina o de la base, en milímetros.
    pub thickness: f64,
    /// Parte que se exporta de una superficie infinita.
    pub region: Option<Range3>,
}

/// Un objeto con su color.
pub struct Body {
    pub mesh: Mesh,
    pub name: String,
    /// Uno para todo el objeto o uno por punto.
    pub colors: Vec<[u8; 4]>,
}

pub struct Prepared {
    pub bodies: Vec<Body>,
    pub summary: Summary,
    /// Alguna de las superficies originales no encierra un volumen.
    pub open: bool,
    /// Región a la que se ha limitado, si la superficie no se acaba sola.
    pub region: Option<Range3>,
}

/// Lo que hace falta de una fila para exportarla.
#[derive(Clone)]
pub struct Item {
    name: String,
    kind: Kind,
    own: Own,
    /// Valores de cada miembro de una familia.
    all: Vec<Values>,
    color: [u8; 3],
    opacity: f32,
    paint: Option<Paint>,
}

/// Color según una expresión.
#[derive(Clone)]
struct Paint {
    by: Expr,
    map: Colormap,
    range: Option<[f64; 2]>,
}

impl Item {
    pub fn of(doc: &Document, m: &Model, i: usize, v: &Values) -> Option<Item> {
        let kind = crate::engine::exportable(&m.rows.get(i)?.kind)?;
        let row = &doc.expressions[i];
        let s = &row.style;
        let by = s.paint().and_then(|t| m.tint(&kind, t).ok());
        let c = crate::plane::ink(&row.color);
        Some(Item {
            name: row.input.clone(),
            all: crate::pieces::members(&m.rows[i].kind, v),
            own: s.domain.clone(),
            color: [c.r(), c.g(), c.b()],
            opacity: if s.fill == Fill::Solid {
                1.0
            } else {
                s.opacity
            },
            paint: by.map(|by| Paint {
                by,
                map: s.colormap,
                range: s.tint_range,
            }),
            kind,
        })
    }
}

/// Filas visibles que se pueden exportar.
pub fn visible(doc: &Document, m: &Model) -> Vec<usize> {
    (0..m.rows.len())
        .filter(|i| {
            let row = &doc.expressions[*i];
            row.visible && crate::engine::exportable(&m.rows[*i].kind).is_some()
        })
        .collect()
}

/// Exportación en curso.
pub struct MeshDraft {
    /// Objeto elegido y todos los visibles que se pueden exportar.
    pub row: String,
    pub all: Vec<String>,
    /// Se exportan todos juntos.
    pub every: bool,
    pub format: MeshFormat,
    pub options: MeshOptions,
    /// Opciones a las que corresponde lo calculado o lo que se calcula.
    pub asked: Option<(MeshOptions, bool)>,
    job: u64,
    pub done: Option<Result<Arc<Prepared>, Msg>>,
}

static JOB: AtomicU64 = AtomicU64::new(1);

impl MeshDraft {
    pub fn new(row: String, all: Vec<String>, format: MeshFormat) -> MeshDraft {
        MeshDraft {
            row,
            all,
            every: false,
            format,
            options: MeshOptions {
                scale: 10.0,
                cells: 128,
                solid: Solid::Open,
                thickness: 2.0,
                region: None,
            },
            asked: None,
            job: 0,
            done: None,
        }
    }

    pub fn receive(&mut self, job: u64, r: Result<Prepared, Msg>) {
        if job == self.job {
            self.done = Some(r.map(Arc::new));
        }
    }
}

/// Calcula las mallas de unos objetos con las opciones dadas.
pub fn build(
    items: &[Item],
    doc: &Document,
    o: &MeshOptions,
    ctl: &Control,
) -> Result<Prepared, Msg> {
    let mut out = Prepared {
        bodies: Vec::new(),
        summary: Mesh::default().summary(),
        open: false,
        region: None,
    };
    let mut joined = Mesh::default();
    for (k, item) in items.iter().enumerate() {
        let (body, open, region) = match one(item, doc, o, ctl) {
            // Entre varios, uno que no llega a la región elegida no molesta.
            Err(e) if items.len() > 1 && e == Msg::from(S::EmptyMesh) => continue,
            r => r?,
        };
        joined.append(&Mesh {
            paint: Vec::new(),
            ..body.mesh.clone()
        });
        out.bodies.push(body);
        out.open |= open;
        out.region = out.region.or(region);
        ctl.set_progress((k + 1) as f64 / items.len() as f64);
    }
    if out.bodies.is_empty() {
        return Err(S::EmptyMesh.into());
    }
    out.summary = joined.summary();
    Ok(out)
}

/// Malla de un objeto, si estaba abierto y la región que lo limita.
fn one(
    item: &Item,
    doc: &Document,
    o: &MeshOptions,
    ctl: &Control,
) -> Result<(Body, bool, Option<Range3>), Msg> {
    let (kind, own) = (&item.kind, &item.own);
    if item.all.len() > crate::pieces::SOLIDS {
        let n = crate::pieces::SOLIDS.to_string();
        return Err(Msg::with(S::FamilyTooBig, [n]));
    }
    // Sin caja, lo finito se exporta entero y lo infinito, en la región elegida.
    let whole = match doc.view.space {
        SpaceMode::Box => None,
        SpaceMode::Open => {
            let mut hull: Option<Range3> = None;
            let mut open = false;
            for v in &item.all {
                match solid_body(kind, own, v, ctl)? {
                    None => open = true,
                    Some(r) => {
                        hull = Some(hull.map_or(r, |h| {
                            std::array::from_fn(|k| [h[k][0].min(r[k][0]), h[k][1].max(r[k][1])])
                        }));
                    }
                }
            }
            hull.filter(|_| !open)
        }
    };
    let region = whole
        .is_none()
        .then(|| o.region.unwrap_or_else(|| around(&doc.view, 1.0)));
    let b = whole.or(region).unwrap_or(doc.view.bounds.axes());
    // Los sólidos implícitos se cierran con las caras de la región.
    let mut m = Mesh::default();
    for v in &item.all {
        let part = match &item.paint {
            Some(p) => painted_mesh(kind, &p.by, &b, own, v, o.cells, true, ctl)?,
            None => mesh_of(kind, &b, own, v, o.cells, true, ctl)?,
        };
        m.append(&part);
    }
    let size = b.map(|r| r[1] - r[0]);
    let tol = 1e-7 * size.iter().fold(0.0f64, |a, x| a.max(*x));
    m = m.weld(tol);
    if region.is_some()
        && matches!(kind, Kind::Surface(s) if s.form != mathaxis_core::model::SurfaceForm::Param)
    {
        m = m.clip_box(&b);
    }
    for c in doc.view.cuts() {
        m = m.clip(c.normal, c.offset);
    }
    m = m.weld(tol).scaled(o.scale);
    if m.triangles.is_empty() {
        return Err(S::EmptyMesh.into());
    }
    let open = !m.is_watertight();
    if open {
        m = match o.solid {
            Solid::Open => m,
            Solid::Thick => m.thicken(o.thickness),
            Solid::Base => {
                let low = m.extent()[2][0];
                m.close_with_base(low - o.thickness)
            }
        };
    }
    m.orient();
    let a = (item.opacity * 255.0).round() as u8;
    let full = |[r, g, b]: [u8; 3]| [r, g, b, a];
    let colors = match &item.paint {
        Some(p) if m.paint.len() == m.points.len() => {
            let r = p.range.unwrap_or_else(|| spread_scale(&m.paint, p.map));
            m.paint
                .iter()
                .map(|v| full(shade_of(*v, p.map, r)))
                .collect()
        }
        _ => vec![full(item.color)],
    };
    let body = Body {
        mesh: m,
        name: item.name.clone(),
        colors,
    };
    let region = region.filter(|_| doc.view.space == SpaceMode::Open);
    Ok((body, open, region))
}

pub fn encode(p: &Prepared, f: MeshFormat, out: &mut dyn Write) -> std::io::Result<()> {
    let joined = || {
        let mut m = Mesh::default();
        for b in &p.bodies {
            m.append(&b.mesh);
        }
        m
    };
    let parts = || -> Vec<Part> {
        p.bodies
            .iter()
            .map(|b| Part {
                mesh: &b.mesh,
                name: &b.name,
                colors: &b.colors,
            })
            .collect()
    };
    match f {
        MeshFormat::StlBinary => write::stl_binary(&joined(), out),
        MeshFormat::StlAscii => write::stl_ascii(&joined(), out),
        MeshFormat::Obj => {
            let all: Vec<_> = p.bodies.iter().map(|b| (&b.mesh, &*b.name)).collect();
            write::objs(&all, out)
        }
        MeshFormat::ThreeMf => threemf(&parts(), out),
        MeshFormat::Glb => glb(&parts(), out),
    }
}

impl App {
    /// Lanza el cálculo si han cambiado las opciones.
    pub fn prepare_mesh(&self, d: &mut MeshDraft) {
        let ask = (d.options.clone(), d.every);
        if d.asked.as_ref() == Some(&ask) {
            return;
        }
        d.asked = Some(ask);
        d.job = JOB.fetch_add(1, Ordering::Relaxed);
        let one = std::slice::from_ref(&d.row);
        let ids = if d.every { &d.all[..] } else { one };
        let items: Vec<Item> = ids
            .iter()
            .filter_map(|id| self.doc.index(id).ok())
            .filter_map(|i| Item::of(&self.doc, &self.engine.model, i, &self.engine.values))
            .collect();
        if items.is_empty() {
            d.done = Some(Err(S::WhyMesh.into()));
            return;
        }
        d.done = None;
        let (job, o, doc) = (d.job, d.options.clone(), self.doc.clone());
        self.spawn(move || {
            let r = build(&items, &doc, &o, &Control::default());
            Some(Event::Mesh(job, Box::new(r)))
        });
    }

    /// Escribe la malla ya calculada donde elija el usuario.
    pub fn write_mesh(&mut self, p: &Prepared, f: MeshFormat) {
        let mut out = Vec::new();
        match encode(p, f, &mut out) {
            Ok(()) => {
                let (ext, name) = f.file();
                self.pick(Pick::Write(Arc::new(out), ext, name));
            }
            Err(e) => self.error(e.to_string()),
        }
    }
}
