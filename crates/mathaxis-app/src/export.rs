//! Exportación de mallas para impresión 3D y otros programas.

use crate::{
    actions::MeshFormat,
    app::{App, Event, Pick},
    engine::{around, mesh_of, solid_body, Own, Range3},
};
use mathaxis_core::{
    document::{Document, SpaceMode},
    model::Kind,
    Msg, S,
};
use mathaxis_geometry::{
    mesh::{Mesh, Summary},
    write,
};
use mathaxis_numeric::Control;
use std::sync::{atomic::AtomicU64, atomic::Ordering, Arc};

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

pub struct Prepared {
    pub mesh: Mesh,
    pub summary: Summary,
    /// La superficie original no encierra un volumen.
    pub open: bool,
    /// Región a la que se ha limitado, si la superficie no se acaba sola.
    pub region: Option<Range3>,
}

/// Exportación en curso.
pub struct MeshDraft {
    pub row: String,
    pub format: MeshFormat,
    pub options: MeshOptions,
    /// Opciones a las que corresponde lo calculado o lo que se calcula.
    pub asked: Option<MeshOptions>,
    job: u64,
    pub done: Option<Result<Arc<Prepared>, Msg>>,
}

static JOB: AtomicU64 = AtomicU64::new(1);

impl MeshDraft {
    pub fn new(row: String, format: MeshFormat) -> MeshDraft {
        MeshDraft {
            row,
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

/// Calcula la malla de una superficie con las opciones dadas.
pub fn build(
    kind: &Kind,
    own: &Own,
    doc: &Document,
    all: &[crate::pieces::Values],
    o: &MeshOptions,
    ctl: &Control,
) -> Result<Prepared, Msg> {
    if all.len() > crate::pieces::SOLIDS {
        let n = crate::pieces::SOLIDS.to_string();
        return Err(Msg::with(S::FamilyTooBig, [n]));
    }
    // Sin caja, lo finito se exporta entero y lo infinito, en la región elegida.
    let whole = match doc.view.space {
        SpaceMode::Box => None,
        SpaceMode::Open => {
            let mut hull: Option<Range3> = None;
            let mut open = false;
            for v in all {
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
    for v in all {
        m.append(&mesh_of(kind, &b, own, v, o.cells, true, ctl)?);
    }
    let size = b.map(|r| r[1] - r[0]);
    let tol = 1e-7 * size.iter().fold(0.0f64, |a, x| a.max(*x));
    m = m.weld(tol);
    if region.is_some()
        && matches!(kind, Kind::Surface(s) if s.form != mathaxis_core::model::SurfaceForm::Param)
    {
        m = m.clip_box(&b);
    }
    for c in doc.view.clip_planes.iter().filter(|c| c.enabled) {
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
    let summary = m.summary();
    Ok(Prepared {
        mesh: m,
        summary,
        open,
        region: region.filter(|_| doc.view.space == SpaceMode::Open),
    })
}

pub fn encode(m: &Mesh, f: MeshFormat) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    match f {
        MeshFormat::StlBinary => write::stl_binary(m, &mut out)?,
        MeshFormat::StlAscii => write::stl_ascii(m, &mut out)?,
        MeshFormat::Obj => write::obj(m, &mut out)?,
    }
    Ok(out)
}

impl App {
    /// Lanza el cálculo si han cambiado las opciones.
    pub fn prepare_mesh(&self, d: &mut MeshDraft) {
        if d.asked.as_ref() == Some(&d.options) {
            return;
        }
        let row = self.doc.index(&d.row).ok();
        let kind = row.and_then(|i| crate::engine::exportable(&self.engine.model.rows[i].kind));
        let own = row
            .map(|i| self.doc.expressions[i].style.domain.clone())
            .unwrap_or_default();
        d.asked = Some(d.options.clone());
        d.job = JOB.fetch_add(1, Ordering::Relaxed);
        let Some(kind) = kind else {
            d.done = Some(Err(S::WhyMesh.into()));
            return;
        };
        d.done = None;
        let (job, o) = (d.job, d.options.clone());
        let doc = self.doc.clone();
        let v = row.map_or(Vec::new(), |i| {
            crate::pieces::members(&self.engine.model.rows[i].kind, &self.engine.values)
        });
        self.spawn(move || {
            let r = build(&kind, &own, &doc, &v, &o, &Control::default());
            Some(Event::Mesh(job, Box::new(r)))
        });
    }

    /// Escribe la malla ya calculada donde elija el usuario.
    pub fn write_mesh(&mut self, p: &Prepared, f: MeshFormat) {
        match encode(&p.mesh, f) {
            Ok(b) => {
                let (ext, name) = match f {
                    MeshFormat::Obj => ("obj", S::ObjFile),
                    _ => ("stl", S::StlFile),
                };
                self.pick(Pick::Write(Arc::new(b), ext, name));
            }
            Err(e) => self.error(e.to_string()),
        }
    }
}
