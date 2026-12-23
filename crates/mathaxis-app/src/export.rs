//! Exportación de mallas para impresión 3D y otros programas.

use crate::{
    actions::MeshFormat,
    app::{App, Event, Pick},
    engine::mesh_of,
};
use mathaxis_core::{document::Document, model::Kind, Msg, S};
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
}

pub struct Prepared {
    pub mesh: Mesh,
    pub summary: Summary,
    /// La superficie original no encierra un volumen.
    pub open: bool,
}

/// Exportación en curso.
pub struct MeshDraft {
    pub row: String,
    pub format: MeshFormat,
    pub options: MeshOptions,
    /// Opciones a las que corresponde lo calculado o lo que se calcula.
    asked: Option<MeshOptions>,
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
    doc: &Document,
    v: &crate::pieces::Values,
    o: &MeshOptions,
    ctl: &Control,
) -> Result<Prepared, Msg> {
    let b = doc.view.bounds;
    // Los sólidos implícitos se cierran con las caras de la caja.
    let mut m = mesh_of(kind, &b, v, o.cells, true, ctl)?;
    let size = b.axes().map(|r| r[1] - r[0]);
    let tol = 1e-7 * size.iter().fold(0.0f64, |a, x| a.max(*x));
    m = m.weld(tol);
    if matches!(kind, Kind::Surface(s) if s.form == mathaxis_core::model::SurfaceForm::Z) {
        m = m.clip_box(&b.axes());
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
        let kind = self
            .doc
            .index(&d.row)
            .ok()
            .and_then(|i| crate::engine::exportable(&self.engine.model.rows[i].kind));
        d.asked = Some(d.options.clone());
        d.job = JOB.fetch_add(1, Ordering::Relaxed);
        let Some(kind) = kind else {
            d.done = Some(Err(S::WhyMesh.into()));
            return;
        };
        d.done = None;
        let (job, o) = (d.job, d.options.clone());
        let (doc, v) = (self.doc.clone(), self.engine.values.clone());
        self.spawn(move || {
            let r = build(&kind, &doc, &v, &o, &Control::default());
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
