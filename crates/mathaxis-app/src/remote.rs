//! Lo que el servidor MCP pide a la aplicación: imágenes, encuadre, mallas y
//! tablas. Trabaja en los hilos del servidor, sobre una copia del documento.

use crate::{
    actions::MeshFormat,
    animate::{self, Film, Motion, Movie},
    app::App,
    bottom::{row_table, TableForm},
    capture::{self, shoot},
    engine::{Engine, Play},
    export::{build, encode, visible, Item, MeshOptions, Solid},
    pieces::{value, Values},
    plane::Map,
    report, stage, svg,
};
use egui::{pos2, vec2, Rect};
use mathaxis_core::{document::View, project, table::Table, Document, Lang, Model, Msg, S};
use mathaxis_mcp::{
    host::{self, ExportFile, ExportRequest, MeshFile, MeshRequest, MeshSolid, Shot, TableRequest},
    Host, McpServer, Request, ServerState,
};
use mathaxis_numeric::{system, Control};
use parking_lot::Mutex;
use std::{collections::HashMap, path::Path, sync::Arc};

/// Estado de la ventana que ven los hilos del servidor.
pub struct Look {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub play: HashMap<String, Play>,
    pub dark: bool,
    /// Tamaño del visor en puntos.
    pub size: [f32; 2],
}

pub struct Remote(pub Arc<Mutex<Look>>);

fn en(m: Msg) -> String {
    m.text(Lang::En)
}

fn values(doc: &Document, m: &Model, ctl: &Control) -> Values {
    let v = doc.parameters.iter().map(|p| (p.name.clone(), p.value));
    let mut v: std::collections::HashMap<String, f64> = v.collect();
    let fitted = mathaxis_numeric::fit::values(m, &|n| doc.value(n), ctl);
    v.extend(fitted.into_iter().map(|(n, x)| (n.to_string(), x)));
    Arc::new(v)
}

/// `dark` es el tema de la ventana.
fn shot(s: &Shot, dark: bool) -> capture::Shot {
    capture::Shot {
        size: s.size,
        scale: s.scale,
        dark: s.dark.unwrap_or(dark),
        transparent: s.transparent,
        fit: s.fit,
    }
}

impl Host for Remote {
    fn capture(&self, doc: &Document, s: &Shot) -> Result<(Vec<u8>, [u32; 2]), String> {
        let (d, q, play, dark) = {
            let l = self.0.lock();
            (l.device.clone(), l.queue.clone(), l.play.clone(), l.dark)
        };
        let img = shoot(&d, &q, doc, &play, &shot(s, dark))?;
        Ok((img.png()?, [img.width, img.height]))
    }

    fn latex(
        &self,
        m: &Model,
        input: &str,
        result: Option<&mathaxis_numeric::answer::Answer>,
    ) -> (String, Vec<String>) {
        let s = crate::formula::parse(input, &m.ctx);
        let lines = result.map(|a| crate::list::latex(a, 7)).unwrap_or_default();
        (crate::formula::latex::write(&s), lines)
    }

    fn fit(&self, doc: &Document, rows: Option<&[usize]>) -> Option<View> {
        let size = self.0.lock().size;
        let mut e = Engine::new(Arc::new(|| {}), true);
        e.update(doc);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0], size[1]));
        let (flat, solid) = stage::split(rect, doc.view.mode);
        let plane = flat.map(|r| {
            let w = Map::new(r, &doc.view.plane).window(1.0);
            ([f64::from(r.width()), f64::from(r.height())], w)
        });
        let space = solid.map(|r| [f64::from(r.width()), f64::from(r.height())]);
        e.fit(doc, plane, space, rows)
    }

    fn mesh(
        &self,
        doc: &Document,
        row: Option<usize>,
        r: &MeshRequest,
        ctl: &Control,
    ) -> Result<MeshFile, String> {
        let m = Model::build(doc);
        if let Some(e) = row.and_then(|i| m.rows.get(i)?.error.as_ref()) {
            return Err(en(e.msg.clone()));
        }
        let v = values(doc, &m, ctl);
        let rows = row.map_or_else(|| visible(doc, &m), |i| vec![i]);
        let items: Vec<Item> = rows
            .into_iter()
            .filter_map(|i| Item::of(doc, &m, i, &v))
            .collect();
        if items.is_empty() {
            return Err("Only surfaces can be exported as a mesh.".into());
        }
        let o = MeshOptions {
            scale: r.scale,
            cells: r.cells,
            solid: match r.solid {
                MeshSolid::Open => Solid::Open,
                MeshSolid::Thicken => Solid::Thick,
                MeshSolid::Base => Solid::Base,
            },
            thickness: r.thickness,
            // Como en la primera versión, la zona de referencia por defecto.
            region: Some(r.region.unwrap_or(doc.view.bounds.axes())),
        };
        let p = build(&items, doc, &o, ctl).map_err(en)?;
        let f = match r.format {
            host::MeshFormat::StlBinary => MeshFormat::StlBinary,
            host::MeshFormat::StlAscii => MeshFormat::StlAscii,
            host::MeshFormat::Obj => MeshFormat::Obj,
            host::MeshFormat::ThreeMf => MeshFormat::ThreeMf,
            host::MeshFormat::Glb => MeshFormat::Glb,
        };
        let mut bytes = Vec::new();
        encode(&p, f, &mut bytes).map_err(|e| e.to_string())?;
        Ok(MeshFile {
            bytes,
            objects: p.bodies.len(),
            triangles: p.summary.triangles,
            size: p.summary.size,
            watertight: p.summary.watertight,
            region: p.region,
        })
    }

    fn export(
        &self,
        doc: &Document,
        r: &ExportRequest,
        path: &Path,
        ctl: &Control,
    ) -> Result<ExportFile, String> {
        let (d, q, play, dark, size) = {
            let l = self.0.lock();
            let (d, q) = (l.device.clone(), l.queue.clone());
            (d, q, l.play.clone(), l.dark, l.size)
        };
        let trails = Default::default();
        let done = |pixels, frames| {
            let bytes = std::fs::metadata(path).map_or(0, |m| m.len());
            Ok(ExportFile {
                path: path.to_owned(),
                bytes,
                pixels,
                frames,
            })
        };
        let wrong = |e| Msg::with(S::DrawFailed, [e]);
        match r {
            ExportRequest::Image(s) => {
                let s = shot(s, dark);
                let px = project::write_with(path, |out| {
                    capture::write_png(&d, &q, doc, &play, &trails, &s, out, ctl).map_err(wrong)
                });
                done(Some(px.map_err(en)?), None)
            }
            ExportRequest::Svg(s) => {
                let s = shot(s, dark);
                let text = svg::plane(&d, &q, doc, &play, &trails, &s).map_err(en)?;
                project::write_atomic(path, text.as_bytes()).map_err(en)?;
                done(None, None)
            }
            ExportRequest::Report { title, lang } => {
                let look = report::Look {
                    lang: *lang,
                    name: title.clone(),
                    size: size.map(|x| x.round().max(64.0) as u32),
                };
                let text = report::html(&d, &q, doc, &play, &trails, &look, ctl).map_err(en)?;
                project::write_atomic(path, text.as_bytes()).map_err(en)?;
                done(None, None)
            }
            ExportRequest::Movie(s, m) => {
                let s = shot(s, dark);
                let m = Movie {
                    motion: match &m.motion {
                        host::Motion::Turn(a) => Motion::Turn(*a),
                        host::Motion::Sweep {
                            name,
                            from,
                            to,
                            back,
                        } => Motion::Sweep {
                            name: name.clone(),
                            from: *from,
                            to: *to,
                            back: *back,
                        },
                        host::Motion::Run { system, from, to } => Motion::Run {
                            system: system.clone(),
                            span: [*from, *to],
                        },
                    },
                    seconds: m.seconds,
                    fps: m.fps,
                    film: match m.film {
                        host::Film::Gif => Film::Gif,
                        host::Film::Apng => Film::Apng,
                        host::Film::Frames => Film::Frames,
                    },
                };
                let x = animate::write(&d, &q, doc, &play, &trails, &s, &m, path, ctl);
                let x = x.map_err(en)?;
                Ok(ExportFile {
                    path: x.path,
                    bytes: x.bytes,
                    pixels: Some(x.pixels),
                    frames: Some(x.frames),
                })
            }
        }
    }

    fn table(&self, doc: &Document, r: &TableRequest, ctl: &Control) -> Result<Table, String> {
        let m = Model::build(doc);
        let v = values(doc, &m, ctl);
        if let Some(i) = r.row {
            let form = TableForm::new(r.from, r.to, r.rows);
            let id = &doc.expressions[i].id;
            if let Some(t) = row_table(&m.rows[i].kind, id, doc, &v, &form) {
                return Ok(t);
            }
        }
        let mut list: Vec<_> = (0..m.rows.len())
            .filter(|i| r.row.is_none_or(|k| k == *i))
            .filter_map(|i| system::Source::of(&m, i))
            .collect();
        list.dedup_by_key(|s| s.key());
        let [src] = &list[..] else {
            return Err(if r.row.is_some() {
                "This row has no data to export: use a curve, a surface, a matrix or a system."
            } else {
                "Give the id of the row to export."
            }
            .into());
        };
        let sim = doc.simulation(&src.key());
        if let system::Source::Pde(s) = src {
            let r = mathaxis_numeric::pde::solve(s, &sim, &[], &value(&v), ctl).map_err(en)?;
            return Ok(r.table(&src.key(), r.times.last().copied().unwrap_or(0.0)));
        }
        let cuts = system::Cuts::of(&m, src, &sim).map_err(en)?;
        let run = system::run(src, &sim, &cuts, &value(&v), ctl).map_err(en)?;
        Ok(run.table(&src.key(), &sim))
    }
}

impl App {
    /// Detiene el servidor y lo pone en marcha con la configuración actual.
    pub fn restart_server(&mut self) {
        // El anterior debe soltar el puerto antes de abrir el nuevo.
        self.server = None;
        let mut state = ServerState::Off;
        if self.mcp.enabled {
            let host = Arc::new(Remote(self.look.clone()));
            state = match McpServer::start(&self.mcp, self.hub.clone(), host) {
                Ok(s) => {
                    let a = s.addr();
                    self.server = Some(s);
                    ServerState::Running(a)
                }
                Err(e) => e,
            };
        }
        *self.hub.server.lock() = state;
    }

    /// Atiende lo pedido por los clientes y publica cómo se ve la ventana.
    pub fn attend(&mut self) {
        let list = std::mem::take(&mut *self.hub.requests.lock());
        for r in list {
            match r {
                Request::Notice(text) => {
                    // El cambio de un cliente se tiene que ver.
                    self.home.open = false;
                    self.push_notice(text, false, true);
                }
                Request::Present(what) => self.present(what),
                Request::Play(key) => {
                    let p = Play {
                        time: 0.0,
                        playing: true,
                    };
                    self.engine.play.insert(key, p);
                }
            }
        }
        let mut l = self.look.lock();
        l.play.clone_from(&self.engine.play);
        l.dark = self.settings.dark;
        if self.viewer.size[0] > 1.0 {
            l.size = self.viewer.size;
        }
    }
}
