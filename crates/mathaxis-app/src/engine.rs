//! Todo lo que se deduce del documento: modelo, resultados y geometría.
//! Lo pesado va en segundo plano; lo usan la ventana, las capturas y el MCP.

use crate::{
    dynamics::{self, Cuts, Portrait, Run, Source},
    pieces::{self, value, Piece, Prim, Tone, Values, Window},
    plane::{ink, visible, Map},
    space::{self, Tag},
    theme::Tokens,
    worker::{key, Jobs, Notify},
};
use egui::Color32;
use mathaxis_core::{
    calculus,
    document::{
        Document, Fill, Mechanism, PdeLook, Row, SimView, Simulation, SpaceMode, Style, View,
    },
    expr::{Expr, OpKind, Sym},
    geo::Geo,
    model::{calc_view, Calc, Curve, Dom, Kind, Model, Surface, SurfaceForm},
    program::eval_const,
    strings::Msg,
};
use mathaxis_geometry::{
    field::{typical_speed, Field, Flow},
    figure,
    mesh::{self, Mesh},
    net::Net,
    surface::SurfaceProgram,
    ticks,
};
use mathaxis_numeric::{
    answer::{answer, Answer, Mark, MarkKind},
    lyapunov::Exponents,
    ode::Track,
    roots::{self, Curve1, ExtremumKind},
    Control,
};
use mathaxis_render::{
    scene::{mesh_painted, Look, Place},
    Eye, Item, Scene, Shader, Shape,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

mod extent;
pub mod field;
pub mod pde;
pub mod section;
pub mod tint;
pub use tint::{painted_mesh, shade_of, spread_scale};
mod trace;
mod zone;

pub use trace::Hit;
pub use zone::{is_deep, seen, solid_body, Own, Range3, Zone, FIELD};

type Res<T> = Result<T, Msg>;

/// Superficie lista para el sombreador, o el motivo por el que no cabe.
pub struct Solid {
    pub program: Option<SurfaceProgram>,
    pub shader: Option<Arc<Shader>>,
}

/// Reproducción de una trayectoria.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Play {
    pub time: f64,
    pub playing: bool,
}

/// Rastro de cada fila que lo deja. No forma parte del proyecto.
pub type Trails = HashMap<String, Trace>;

/// Sitios por los que ha pasado un objeto.
#[derive(Clone, Default)]
pub struct Trace {
    /// Contenido de la fila la última vez que se apuntó.
    key: u64,
    path: Vec<[f64; 3]>,
    ghosts: std::collections::VecDeque<Arc<Vec<Piece>>>,
    last: Option<Arc<Vec<Piece>>>,
}

/// Separa los sistemas de EDP de los de EDO al contarlos.
const PDES: usize = 1 << 20;

/// Posiciones y figuras que recuerda un rastro.
const PATH: usize = 6000;
const GHOSTS: usize = 160;

pub struct Engine {
    pub model: Arc<Model>,
    text: u64,
    kinds: Vec<u64>,
    pub values: Values,
    values_key: u64,
    pub play: HashMap<String, Play>,
    pub trails: Trails,
    /// Los valores exactos con decimales finitos se escriben así.
    decimals: bool,
    /// Sin los controles que solo sirven en la ventana, como la brújula.
    pub bare: bool,
    /// Resolución de las imágenes del plano respecto a la pantalla.
    pub scale: f64,
    /// Lo que tapa la barra de reproducción de la ventana.
    pub player: Option<egui::Rect>,
    /// Construcción a medias, que se dibuja en el espacio.
    pub sketch: Vec<Piece>,
    /// Superficie de una familia con la que se trabaja.
    member: Option<usize>,
    /// Parámetros que da cada ajuste, por fila.
    fitted: std::collections::BTreeMap<String, Vec<(Sym, f64)>>,
    answers: Jobs<Option<Res<Answer>>>,
    flats: Jobs<Res<Vec<Piece>>>,
    solids: Jobs<Res<Solid>>,
    rasters: Jobs<Res<Arc<mathaxis_render::field::Raster>>>,
    shaders: HashMap<String, field::Shaded>,
    fractals: Jobs<Res<Arc<mathaxis_numeric::fractal::Orbits>>>,
    /// Cuencas de cada sistema en la zona visible.
    basins: Jobs<Res<mathaxis_numeric::basins::Basins>>,
    pdes: Jobs<Res<mathaxis_numeric::pde::Solution>>,
    /// Exponentes de Lyapunov de los sistemas para los que se han pedido.
    exponents: Jobs<Res<Exponents>>,
    /// Sombreadores que la GPU no admite: se dibujan con la CPU.
    pub broken: mathaxis_render::Broken,
    meshes: Jobs<Option<(Shape, Place)>>,
    /// Mallas para encontrar el punto bajo el cursor.
    traces: Jobs<Option<Mesh>>,
    /// Marcas de los ejes: tapada o no, turno en que se miró y para qué vista.
    covered: HashMap<[u64; 3], (bool, u64, u64)>,
    turn: u64,
    runs: Jobs<Res<Run>>,
    portraits: Jobs<Res<Portrait>>,
    features: Jobs<Vec<Mark>>,
    /// Lo que ocupa cada superficie o conjunto por sí mismo.
    bodies: Jobs<Res<zone::Body>>,
    heights: Jobs<Option<[f64; 2]>>,
    nets: Jobs<mathaxis_render::scene::Grid>,
    /// Color de cada fila que lo saca de una expresión.
    tints: Vec<Option<Res<Expr>>>,
    domains: Jobs<[[f64; 2]; 2]>,
    /// Piezas ya convertidas, con la clave de lo que las determina.
    converted: HashMap<String, Converted>,
    /// Trayectorias en el espacio de cada sistema.
    orbits: HashMap<String, (u64, Arc<Vec<Piece>>)>,
    /// Zona de cada campo en el último dibujo del espacio.
    zones: HashMap<String, Range3>,
    /// Región que se muestra mientras se prepara una exportación.
    pub region: Option<Range3>,
    flows: HashMap<String, (u64, Flow, f64)>,
    patience: Duration,
}

/// Geometría de una fila en sus propias coordenadas.
struct Converted {
    key: u64,
    place: Place,
    /// Con los objetos infinitos, la parte finita va aparte.
    shapes: Vec<(Shape, bool)>,
    tags: Vec<Tag>,
}

/// Escena del espacio con sus textos.
pub struct Space {
    /// Quedan marcas por comprobar: hace falta otro fotograma.
    pub more: bool,
    pub scene: Scene,
    pub tags: Vec<Tag>,
    /// Sitio del texto de cada fila que lo tiene.
    pub notes: Vec<(usize, crate::caption::Spot)>,
    pub eye: Eye,
}

impl Engine {
    pub fn new(notify: Notify, sync: bool) -> Engine {
        Engine {
            model: Default::default(),
            text: 0,
            kinds: Vec::new(),
            values: Default::default(),
            values_key: 0,
            play: HashMap::new(),
            trails: Trails::default(),
            decimals: false,
            bare: false,
            scale: 1.0,
            player: None,
            sketch: Vec::new(),
            member: None,
            fitted: Default::default(),
            answers: Jobs::new(notify.clone(), sync),
            flats: Jobs::new(notify.clone(), sync),
            solids: Jobs::new(notify.clone(), sync),
            rasters: Jobs::new(notify.clone(), sync),
            shaders: HashMap::new(),
            fractals: Jobs::new(notify.clone(), sync),
            basins: Jobs::new(notify.clone(), sync),
            pdes: Jobs::new(notify.clone(), sync),
            exponents: Jobs::new(notify.clone(), sync),
            broken: Default::default(),
            meshes: Jobs::new(notify.clone(), sync),
            traces: Jobs::new(notify.clone(), sync),
            covered: HashMap::new(),
            turn: 0,
            runs: Jobs::new(notify.clone(), sync),
            portraits: Jobs::new(notify.clone(), sync),
            features: Jobs::new(notify.clone(), sync),
            bodies: Jobs::new(notify.clone(), sync),
            heights: Jobs::new(notify.clone(), sync),
            nets: Jobs::new(notify.clone(), sync),
            tints: Vec::new(),
            domains: Jobs::new(notify, sync),
            converted: HashMap::new(),
            zones: HashMap::new(),
            orbits: HashMap::new(),
            region: None,
            flows: HashMap::new(),
            patience: Duration::ZERO,
        }
    }

    /// Pone al día el modelo. Se puede llamar varias veces por fotograma.
    pub fn update(&mut self, doc: &Document) {
        let text = key(|k| {
            for r in &doc.expressions {
                k.add(&r.id).add(&r.input).add(r.kind as u8);
                k.add(r.data.as_ref().map(|d| d.stamp()));
                k.add(r.style.paint());
            }
            for p in &doc.parameters {
                k.add(&p.name);
            }
            k.add(doc.seed).add(doc.angles.is_radians());
            k.add(self.decimals);
        });
        let decimals = self.decimals;
        if text != self.text || self.model.rows.len() != doc.expressions.len() {
            self.text = text;
            self.model = Arc::new(Model::build(doc));
            self.read_tints(doc);
            self.kinds = self
                .model
                .rows
                .iter()
                .zip(&self.tints)
                .map(|(r, tint)| {
                    key(|k| {
                        k.debug(&r.kind).add(r.decimals || decimals).debug(tint);
                        if let Kind::Ode(i) | Kind::Init(i) = r.kind {
                            k.debug(&self.model.systems[i]);
                        }
                        if let Kind::Pde(i) | Kind::PdeCond(i) = r.kind {
                            k.debug(&self.model.pdes[i]);
                        }
                    })
                })
                .collect();
        }
        let values = key(|k| {
            for p in &doc.parameters {
                k.add(&p.name).num(p.value);
            }
        });
        let base: Values = Arc::new(
            doc.parameters
                .iter()
                .map(|p| (p.name.clone(), p.value))
                .collect(),
        );
        self.fit_all(doc, &base);
        let values = key(|k| {
            k.add(values);
            for (id, f) in &self.fitted {
                k.add(id);
                f.iter().for_each(|(n, x)| {
                    k.add(n).num(*x);
                });
            }
        });
        if values != self.values_key {
            self.values_key = values;
            let mut all = (*base).clone();
            for (i, _) in self.model.clone().fits() {
                for (n, x) in self
                    .fitted
                    .get(&doc.expressions[i].id)
                    .into_iter()
                    .flatten()
                {
                    if self.model.fitted_by(n) == Some(i) {
                        all.insert(n.to_string(), *x);
                    }
                }
            }
            self.values = Arc::new(all);
        }
        let live: HashSet<&str> = doc.expressions.iter().map(|r| r.id.as_str()).collect();
        self.converted
            .retain(|k, _| live.contains(k.split('|').next().unwrap_or("")));
        self.flows.retain(|k, _| live.contains(k.as_str()));
        self.zones.retain(|k, _| live.contains(k.as_str()));
        if self.orbits.len() > 8 {
            self.orbits.clear();
        }
    }

    /// Pide los ajustes, cuyos valores usan otras filas. Mientras se calcula uno
    /// valen los que había.
    fn fit_all(&mut self, doc: &Document, base: &Values) {
        let model = self.model.clone();
        let mut live = HashSet::new();
        for (i, _) in model.fits() {
            let r = &model.rows[i];
            if r.error.is_some() || !r.missing.is_empty() {
                continue;
            }
            let id = &doc.expressions[i].id;
            let k = self.base_key(i, base);
            let (kind, v) = (r.kind.clone(), base.clone());
            let a = self.answers.get(id, k, &mut self.patience, move |ctl| {
                answer(&kind, false, &value(&v), ctl)
            });
            match a.as_deref() {
                Some(Some(Ok(a))) => {
                    self.fitted.insert(id.clone(), a.fitted.clone());
                }
                Some(_) => continue,
                None => {}
            }
            live.insert(id.clone());
        }
        self.fitted.retain(|id, _| live.contains(id));
    }

    /// Valores con los que se dibuja la fila `i`: un ajuste usa los suyos.
    fn values_of(&self, doc: &Document, i: usize) -> Values {
        match self.fitted.get(&doc.expressions[i].id) {
            Some(f) if f.iter().any(|(n, _)| self.model.fitted_by(n) != Some(i)) => {
                let mut v = (*self.values).clone();
                v.extend(f.iter().map(|(n, x)| (n.to_string(), *x)));
                Arc::new(v)
            }
            _ => match self.member.and_then(|m| {
                pieces::members(&self.model.rows[i].kind, &self.values)
                    .into_iter()
                    .nth(m)
            }) {
                Some(v) => v,
                None => self.values.clone(),
            },
        }
    }

    /// Repite un trabajo con cada superficie de una familia.
    fn each_member(&mut self, i: usize, f: &mut dyn FnMut(&mut Engine)) {
        let old = self.member;
        match &self.model.rows[i].kind {
            Kind::Each(k, d) if old.is_none() && Self::solid_kind(k).is_some() => {
                let n = mathaxis_core::model::length(d);
                let known = |r: &usize| d.iter().all(|s| s.values[*r].is_finite());
                let list: Vec<usize> = (0..n).filter(known).collect();
                for r in list.into_iter().take_while(|_| n <= pieces::SOLIDS) {
                    self.member = Some(r);
                    f(self);
                }
                self.member = old;
            }
            _ => f(self),
        }
    }

    /// Nombre de los resultados de una fila, distinto para cada superficie de una
    /// familia.
    fn slot(&self, row: &Row) -> String {
        match self.member {
            Some(m) => format!("{}#{m}", row.id),
            None => row.id.clone(),
        }
    }

    /// Empieza un fotograma: olvida los cálculos que nadie pidió en el anterior.
    /// Una segunda llamada en el mismo fotograma cancelaría los que están en curso.
    pub fn begin_frame(&mut self) {
        // Tiempo que un fotograma puede esperar a los cálculos rápidos.
        self.patience = Duration::from_millis(9);
        self.flats.sweep();
        self.portraits.sweep();
        self.answers.sweep();
        self.solids.sweep();
        self.rasters.sweep();
        self.fractals.sweep();
        self.basins.sweep();
        self.pdes.sweep();
        self.exponents.sweep();
        if self.shaders.len() > 64 {
            self.shaders.clear();
        }
        self.meshes.sweep();
        self.traces.sweep();
        self.runs.sweep();
        self.features.sweep();
        self.bodies.sweep();
        self.heights.sweep();
        self.nets.sweep();
        self.domains.sweep();
    }

    /// Olvida las imágenes de la CPU: las filas de otro proyecto pueden tener
    /// los mismos identificadores.
    pub fn forget_images(&mut self) {
        // La segunda pasada quita lo que la primera marca como no usado.
        self.rasters.sweep();
        self.rasters.sweep();
    }

    pub fn is_sync(&self) -> bool {
        self.flats.sync
    }

    /// Cálculos en curso.
    pub fn busy(&self) -> usize {
        self.answers.busy()
            + self.flats.busy()
            + self.solids.busy()
            + self.rasters.busy()
            + self.fractals.busy()
            + self.basins.busy()
            + self.pdes.busy()
            + self.exponents.busy()
            + self.meshes.busy()
            + self.runs.busy()
            + self.portraits.busy()
            + self.features.busy()
            + self.bodies.busy()
            + self.heights.busy()
            + self.nets.busy()
            + self.domains.busy()
    }

    /// Clave de una fila con los valores de los parámetros que usa.
    fn row_key(&self, i: usize) -> u64 {
        self.base_key(i, &self.values)
    }

    fn base_key(&self, i: usize, v: &Values) -> u64 {
        key(|k| {
            k.add(self.kinds[i]);
            let r = &self.model.rows[i];
            for n in self.row_uses(i) {
                k.add(&n).num(v.get(&n).copied().unwrap_or(f64::NAN));
            }
            k.add(self.member);
            if matches!(r.kind, Kind::Field(_)) {
                k.num(v.get("t").copied().unwrap_or(0.0));
            }
        })
    }

    /// Identifica lo que dibuja una fila: cambia con su texto y sus parámetros.
    pub fn content(&self, i: usize) -> u64 {
        if i < self.kinds.len() {
            self.row_key(i)
        } else {
            0
        }
    }

    /// Filas que se encuadran con la `i`: todas las de su sistema.
    pub fn companions(&self, i: usize) -> Vec<usize> {
        match self.model.rows.get(i).map(|r| &r.kind) {
            Some(Kind::Ode(k) | Kind::Init(k)) => self.model.systems[*k].rows.clone(),
            Some(Kind::Pde(k) | Kind::PdeCond(k)) => self.model.pdes[*k].rows.clone(),
            _ => vec![i],
        }
    }

    fn row_uses(&self, i: usize) -> Vec<String> {
        let m = &self.model;
        let mut v: Vec<String> = m.rows[i].uses.iter().map(|s| s.to_string()).collect();
        if let Kind::Ode(k) | Kind::Init(k) = m.rows[i].kind {
            // Un sistema usa los parámetros de todas sus filas.
            for (r, x) in m.rows.iter().enumerate() {
                if r != i && matches!(x.kind, Kind::Ode(j) | Kind::Init(j) if j == k) {
                    v.extend(x.uses.iter().map(|s| s.to_string()));
                }
            }
        }
        if let Kind::Pde(k) | Kind::PdeCond(k) = m.rows[i].kind {
            for (r, x) in m.rows.iter().enumerate() {
                if r != i && matches!(x.kind, Kind::Pde(j) | Kind::PdeCond(j) if j == k) {
                    v.extend(x.uses.iter().map(|s| s.to_string()));
                }
            }
        }
        if let Some(e) = self.tint(i) {
            let known = |s: &Sym| self.values.contains_key(&**s);
            v.extend(e.vars().iter().filter(|s| known(s)).map(|s| s.to_string()));
        }
        v.sort();
        v.dedup();
        v
    }

    /// Resultado de una fila de cálculo; `None` mientras se calcula o si no tiene.
    pub fn answer(&mut self, i: usize, id: &str) -> Option<Arc<Option<Res<Answer>>>> {
        let r = &self.model.rows[i];
        if r.error.is_some() || !r.missing.is_empty() {
            return None;
        }
        let given = match r.kind {
            Kind::Calc(_) | Kind::Value(_) | Kind::Matrix(_) | Kind::Geo(_) => false,
            Kind::Each(ref k, _) => !matches!(**k, Kind::Value(_)),
            // Las coordenadas escritas a mano ya se ven.
            Kind::Point(_) => !r.built,
            _ => true,
        };
        if given {
            return None;
        }
        let k = self.row_key(i);
        let dec = r.decimals || self.decimals;
        let (kind, v) = (r.kind.clone(), self.values.clone());
        self.answers.get(id, k, &mut self.patience, move |ctl| {
            answer(&kind, dec, &value(&v), ctl)
        })
    }

    /// Cómo se escriben los valores exactos.
    pub fn set_decimals(&mut self, on: bool) {
        self.decimals = on;
    }

    /// Resultado de una orden que no está en el documento, para el inspector.
    pub fn probe(&mut self, slot: &str, text: &str) -> Option<Arc<Option<Res<Answer>>>> {
        let k = key(|k| {
            k.add(self.text).add(self.values_key).add(text);
        });
        let (m, v, text) = (self.model.clone(), self.values.clone(), text.to_owned());
        self.answers.get(
            &format!("probe|{slot}"),
            k,
            &mut self.patience,
            move |ctl| match m.classify_text(&text) {
                Ok(kind) => answer(&kind, text.contains('.'), &value(&v), ctl),
                Err(e) => Some(Err(e.msg)),
            },
        )
    }

    pub fn answer_progress(&self, id: &str) -> Option<f32> {
        self.answers.progress(id)
    }

    pub fn cancel_answer(&mut self, id: &str) {
        self.answers.cancel(id);
    }

    /// Parámetros del documento que usa la fila o su sistema.
    pub fn params_of(&self, i: usize) -> Vec<String> {
        self.row_uses(i)
            .into_iter()
            .filter(|n| self.values.contains_key(n))
            .collect()
    }

    /// Sistema dinámico al que pertenece la fila `i`.
    pub fn source(&self, i: usize) -> Option<Source> {
        Source::of(&self.model, i)
    }

    /// Filas que encabezan un sistema: la primera visible de cada uno.
    pub fn leaders(&self, doc: &Document) -> Vec<usize> {
        let mut seen = HashSet::new();
        (0..self.model.rows.len())
            .filter(|&i| {
                let r = &self.model.rows[i];
                if !shown(doc, i) || r.error.is_some() {
                    return false;
                }
                match r.kind {
                    Kind::Ode(k) => {
                        let ok = self.model.systems[k]
                            .rows
                            .iter()
                            .all(|j| self.model.rows[*j].missing.is_empty());
                        ok && seen.insert(k)
                    }
                    Kind::Pde(k) => {
                        let own = |x: &mathaxis_core::model::RowModel| {
                            matches!(x.kind, Kind::Pde(j) | Kind::PdeCond(j) if j == k)
                        };
                        let rows = &self.model.rows;
                        let ok = rows.iter().filter(|x| own(x)).all(|x| x.missing.is_empty());
                        ok && seen.insert(PDES + k)
                    }
                    Kind::Map { .. } | Kind::Sequence(_) => r.missing.is_empty(),
                    _ => false,
                }
            })
            .collect()
    }

    /// Solución de un sistema con su configuración.
    pub fn run(&mut self, i: usize, sim: &Simulation) -> Option<Arc<Res<Run>>> {
        let src = self.source(i).filter(|s| !s.is_pde())?;
        let cuts = Cuts::of(&self.model, &src, sim);
        let k = key(|k| {
            k.add(self.row_key(i));
            // Los sucesos pueden usar parámetros que no están en el sistema.
            k.debug(&cuts);
            if let Ok(c) = &cuts {
                for v in c.events.iter().chain(&c.section).flat_map(|c| c.f.vars()) {
                    k.debug(&self.values.get(&*v));
                }
            }
            // La velocidad, la estela y los ejes no cambian la solución.
            let s = Simulation {
                speed: 1.0,
                trail: 0.0,
                axes: Vec::new(),
                view: match sim.view {
                    v if v.is_study() || v == SimView::Poincare => v,
                    _ => SimView::Trajectory,
                },
                nullclines: false,
                direction_field: false,
                equilibria: false,
                mechanism: Mechanism::None,
                study: if sim.view.is_study() {
                    sim.study.clone()
                } else {
                    Default::default()
                },
                ..sim.clone()
            };
            k.debug(&s);
        });
        let (sim, v) = (sim.clone(), self.values.clone());
        self.runs
            .get(&src.key(), k, &mut self.patience, move |ctl| {
                dynamics::run(&src, &sim, &cuts.clone()?, &value(&v), ctl)
            })
    }

    pub fn run_progress(&self, system: &str) -> Option<f32> {
        self.runs
            .progress(system)
            .or_else(|| self.basins.progress(system))
            .or_else(|| self.pdes.progress(system))
            .or_else(|| self.exponents.progress(system))
    }

    pub fn cancel_run(&mut self, system: &str) {
        self.runs.cancel(system);
        self.basins.cancel(system);
        self.pdes.cancel(system);
        self.exponents.cancel(system);
    }

    pub fn exponents_progress(&self, system: &str) -> Option<f32> {
        self.exponents.progress(system)
    }

    /// Exponentes de Lyapunov del sistema de la fila `i`.
    pub fn exponents(&mut self, i: usize, sim: &Simulation) -> Option<Arc<Res<Exponents>>> {
        let src = self.source(i)?;
        let k = key(|k| {
            k.add(self.row_key(i));
            k.debug(&(sim.method, sim.step, sim.rtol, sim.atol));
        });
        let (sim, v) = (sim.clone(), self.values.clone());
        self.exponents
            .get(&src.key(), k, &mut self.patience, move |ctl| {
                let effort = mathaxis_numeric::lyapunov::Effort::FULL;
                mathaxis_numeric::system::exponents(&src, &sim, &value(&v), effort, ctl)
            })
    }

    pub fn portrait(
        &mut self,
        i: usize,
        sim: &Simulation,
        w: &Window,
    ) -> Option<Arc<Res<Portrait>>> {
        let Some(Source::Ode(s)) = self.source(i) else {
            return None;
        };
        let k = key(|k| {
            k.add(self.row_key(i)).debug(w);
            k.add((sim.nullclines, sim.direction_field, sim.equilibria));
        });
        let (sim, v, w) = (sim.clone(), self.values.clone(), *w);
        self.portraits
            .get(&s.key(), k, &mut self.patience, move |ctl| {
                let px = [w.px[0], w.px[1]];
                dynamics::portrait(&s, &sim, &v, [w.range[0], w.range[1]], px, ctl)
            })
    }

    /// Instante que se dibuja: el de la reproducción, o todo si nunca empezó.
    fn time(&self, system: &str) -> Option<f64> {
        self.play.get(system).map(|p| p.time)
    }

    fn pieces(&mut self, doc: &Document, i: usize, w: &Window) -> Option<Arc<Res<Vec<Piece>>>> {
        self.pieces_as(doc, i, w, if w.solid { "|3" } else { "|2" })
    }

    /// Como [`Engine::pieces`], guardado con otro nombre.
    fn pieces_as(
        &mut self,
        doc: &Document,
        i: usize,
        w: &Window,
        slot: &str,
    ) -> Option<Arc<Res<Vec<Piece>>>> {
        let row = &doc.expressions[i];
        let k = key(|k| {
            k.add(self.row_key(i)).debug(w);
            let s = &row.style;
            k.add((
                s.contour_count,
                s.density,
                s.arrows,
                s.streamlines,
                s.projected,
            ));
            let named = s.label && s.caption.is_empty();
            k.add((s.grid, named, s.svd, s.join, s.residuals))
                .num(s.progress.into());
            k.debug(&s.domain);
        });
        let id = format!("{}{slot}", row.id);
        let (kind, style) = (self.model.rows[i].kind.clone(), row.style.clone());
        let (v, w) = (self.values_of(doc, i), *w);
        let name = self.model.rows[i]
            .name
            .clone()
            .filter(|_| style.label && style.caption.is_empty());
        self.flats.get(&id, k, &mut self.patience, move |ctl| {
            let mut list = pieces::build(&kind, &style, &v, &w, ctl)?;
            // Los puntos con nombre lo llevan al lado.
            if let (Some(n), Kind::Point(_), Some(Prim::Point(p))) =
                (name, &kind, list.first().map(|p| p.prim.clone()))
            {
                list.push(Piece::new(Prim::Name(p, italic(&n))));
            }
            Ok(list)
        })
    }

    /// Error al preparar el dibujo de una fila, si lo hay.
    pub fn draw_error(&self, id: &str) -> Option<Msg> {
        for s in ["|2", "|3"] {
            if let Some(Err(e)) = self.flats.peek(&format!("{id}{s}")).map(|a| &**a) {
                return Some(e.clone());
            }
        }
        if let Some(Kind::Pde(k)) = self.model.row(id).map(|r| &r.kind) {
            let k = self.model.pdes.get(*k)?;
            // Se avisa en la primera ecuación del sistema.
            let first = k.rows.first().and_then(|r| self.model.rows.get(*r));
            if first.is_some_and(|r| r.id == id) {
                if let Some(Err(e)) = self.last_pde(&k.key()).map(|s| &**s) {
                    return Some(e.clone());
                }
            }
        }
        match self.solids.peek(id).map(|a| &**a) {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        }
    }

    /// Nombres de los ejes del plano.
    pub fn plane_axes(&self, doc: &Document) -> [String; 2] {
        let xy = ["𝑥".to_owned(), "𝑦".to_owned()];
        let Some(&i) = self.leaders(doc).first() else {
            return xy;
        };
        let Some(src) = self.source(i) else { return xy };
        let sim = doc.simulation(&src.key());
        let st = src.states();
        if let Source::Pde(s) = &src {
            let x = "𝑥".to_owned();
            return match (s.dims, sim.pde.look) {
                (2, _) => xy,
                (_, PdeLook::Map) if !s.is_steady() => [x, "𝑡".into()],
                _ if st.len() > 1 => [x, String::new()],
                _ => [x, italic(&st[0])],
            };
        }
        let ax = dynamics::axes(&sim, st.len(), 2);
        let name = |k: usize| italic(&st[*ax.get(k).unwrap_or(&0)]);
        // `a_n` ya lleva su subíndice.
        let stem = |k: usize| italic(st[k].split("_{").next().unwrap_or(&st[k]));
        let y = &sim.study;
        match (src.is_map(), sim.view) {
            (_, SimView::Bifurcation) if !y.param.is_empty() => {
                [italic(&y.param), italic(&st[y.observe.min(st.len() - 1)])]
            }
            (true, _) if matches!(src, Source::Terms(_)) => {
                [italic(&st[0][st[0].len() - 2..st[0].len() - 1]), name(0)]
            }
            (_, SimView::Lyapunov) if !y.param.is_empty() => [italic(&y.param), "𝜆".into()],
            (true, SimView::Series) => ["𝑛".into(), format!("{}ₙ", stem(0))],
            (true, _) => [format!("{}ₙ", stem(0)), format!("{}ₙ₊₁", stem(0))],
            (false, SimView::Series) => ["𝑡".into(), String::new()],
            (false, SimView::Trajectory) if sim.mechanism != Mechanism::None => xy,
            (false, _) if st.len() >= 2 => [name(0), name(1)],
            _ => ["𝑡".into(), name(0)],
        }
    }

    /// Qué es cada color en las series y los barridos: fila, nombre y tono.
    pub fn legend(&self, doc: &Document) -> Vec<(usize, String, Tone)> {
        let mut out = Vec::new();
        for i in self.leaders(doc) {
            let Some(src) = self.source(i) else { continue };
            if src.is_pde() {
                let list = self.pde_legend(doc, i);
                out.extend(list.into_iter().map(|(s, t)| (i, s, t)));
                continue;
            }
            let sim = doc.simulation(&src.key());
            let st = src.states();
            let y = &sim.study;
            match sim.view {
                SimView::Series if st.len() > 1 => {
                    for (k, s) in st.iter().enumerate() {
                        out.push((i, italic(s), dynamics::tone(k)));
                    }
                }
                SimView::Sweep if !y.param.is_empty() => {
                    for (x, r) in [(y.from, 0.0), ((y.from + y.to) / 2.0, 0.5), (y.to, 1.0)] {
                        let s = format!(
                            "{} = {}",
                            italic(&y.param),
                            mathaxis_core::num::fmt_sig(x, 4)
                        );
                        out.push((i, s, Tone::Ramp(r)));
                    }
                }
                _ => {}
            }
        }
        out.truncate(12);
        out
    }

    /// Piezas del plano por fila, en el orden de dibujo.
    pub fn plane(&mut self, doc: &Document, w: &Window) -> Vec<(usize, Arc<Vec<Piece>>)> {
        let mut out = Vec::new();
        for i in self.leaders(doc) {
            if let Some(p) = self.system_plane(doc, i, w) {
                out.push((i, Arc::new(p)));
            }
        }
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) {
                continue;
            }
            if let Some(p) = self.pieces(doc, i, w) {
                if let Ok(p) = &*p {
                    let past = self.trail(doc, i, p);
                    if !past.is_empty() {
                        out.push((i, Arc::new(past)));
                    }
                    if !p.is_empty() {
                        out.push((i, Arc::new(p.clone())));
                    }
                }
            }
            if let Some(m) = self.marks(doc, i, 2) {
                out.push((i, Arc::new(m)));
            }
        }
        out
    }

    /// Apunta por dónde ha pasado una fila y devuelve su rastro.
    fn trail(&mut self, doc: &Document, i: usize, now: &[Piece]) -> Vec<Piece> {
        let row = &doc.expressions[i];
        if !row.style.trail {
            self.trails.remove(&row.id);
            return Vec::new();
        }
        let k = self.row_key(i);
        let t = self.trails.entry(row.id.clone()).or_default();
        if t.key != k {
            t.key = k;
            if let (Kind::Point(_), Some(Prim::Point(p))) =
                (&self.model.rows[i].kind, now.first().map(|p| &p.prim))
            {
                if t.path.len() >= PATH {
                    t.path.drain(..PATH / 4);
                }
                t.path.push(*p);
            } else {
                if let Some(l) = t.last.take() {
                    t.ghosts.push_back(l);
                }
                if t.ghosts.len() > GHOSTS {
                    t.ghosts.pop_front();
                }
                let lines = now
                    .iter()
                    .filter(|p| matches!(p.prim, Prim::Line(_) | Prim::Point(_)))
                    .cloned()
                    .map(|p| Piece {
                        alpha: 0.3 * p.alpha,
                        width: 0.45 * p.width,
                        ..p
                    });
                t.last = Some(Arc::new(lines.collect()));
            }
        }
        let mut out: Vec<Piece> = t.ghosts.iter().flat_map(|g| g.iter().cloned()).collect();
        if t.path.len() > 1 {
            out.push(
                Piece::new(Prim::Line(t.path.clone()))
                    .width(0.45)
                    .alpha(0.5),
            );
            out.push(Piece::new(Prim::Cloud(Arc::new(t.path.clone()))).width(0.5));
        }
        out
    }

    /// Cómo quedaría un objeto que aún no está en la lista.
    pub fn preview(&self, kind: &Kind, w: &Window) -> Vec<Piece> {
        let mut out = pieces::build(
            kind,
            &Style::default(),
            &self.values,
            w,
            &Control::default(),
        )
        .unwrap_or_default();
        if let Kind::Geo(g) = kind {
            // Una esfera se esboza con tres círculos máximos.
            if let Geo::Sphere { c, r } = &**g {
                for n in 0..3 {
                    let n = (0..3).map(|k| Expr::int(i64::from(k == n))).collect();
                    let g = Geo::Circle {
                        c: c.clone(),
                        r: r.clone(),
                        n,
                    };
                    out.extend(self.preview(&Kind::Geo(Box::new(g)), w));
                }
            }
        }
        out
    }

    pub fn drawable(&self, doc: &Document, i: usize) -> bool {
        let r = &self.model.rows[i];
        shown(doc, i) && r.error.is_none() && r.missing.is_empty() && r.kind.dim().is_some()
    }

    /// Puntos de contacto, raíces y extremos que acompañan a una orden.
    fn marks(&mut self, doc: &Document, i: usize, dim: usize) -> Option<Vec<Piece>> {
        let Kind::Calc(c) = &self.model.rows[i].kind else {
            return None;
        };
        if matches!(**c, Calc::Transform(_)) {
            return None;
        }
        let a = self.answer(i, &doc.expressions[i].id)?;
        let Some(Ok(a)) = &*a else { return None };
        let v: Vec<Piece> = a
            .marks
            .iter()
            .filter(|m| m.at.len() == dim || (dim == 3 && m.at.len() == 2))
            .map(|m| {
                let mut p = [0.0; 3];
                p[..m.at.len()].copy_from_slice(&m.at);
                Piece::new(Prim::Point(p))
            })
            .collect();
        (!v.is_empty()).then_some(v)
    }

    fn system_plane(&mut self, doc: &Document, i: usize, w: &Window) -> Option<Vec<Piece>> {
        let src = self.source(i)?;
        if src.is_pde() {
            return self.pde_plane(doc, i);
        }
        let id = src.key();
        let sim = doc.simulation(&id);
        let run = self.run(i, &sim);
        let mut out = Vec::new();
        let time = self.time(&id);
        if src.is_map() {
            let r = run.as_ref().and_then(|r| r.as_ref().as_ref().ok())?;
            if let (SimView::Bifurcation, Some(d)) = (sim.view, &r.diagram) {
                out.push(Piece::new(Prim::Dots(Arc::new(d.points.clone()))).alpha(0.75));
                return Some(out);
            }
            let n = time.map_or(r.orbit.len(), |t| (t as usize + 1).min(r.orbit.len()));
            let Source::Map(m) = &src else {
                return Some(dynamics::orbit_series(&r.orbit[..n], r.first));
            };
            if sim.view == SimView::Series {
                return Some(dynamics::orbit_series(&r.orbit[..n], r.first));
            }
            if sim.view == SimView::Lyapunov {
                return Some(dynamics::exponent_curve(&r.lyapunov));
            }
            // La telaraña de un ciclo se repite: basta con las primeras vueltas.
            let web = &r.orbit[..n.min(400)];
            return dynamics::cobweb(m, web, &self.values, w.range[0]).ok();
        }
        let states = src.states().len();
        let ax = dynamics::axes(&sim, states, 2);
        if sim.view == SimView::Phase {
            if let Some(p) = self.portrait(i, &sim, w) {
                if let Ok(p) = &*p {
                    out.extend(p.pieces.iter().cloned());
                    out.extend(p.equilibria.points.iter().filter_map(|e| {
                        let at = [*e.at.first()?, *e.at.get(1)?, 0.0];
                        let stable = dynamics::is_stable(e.stability);
                        let tone = Tone::Palette(if stable { 3 } else { 5 });
                        Some(Piece::new(Prim::Point(at)).tone(tone).width(1.3))
                    }));
                }
            }
        }
        let run = run?;
        let r = run.as_ref().as_ref().ok()?;
        match sim.view {
            SimView::Bifurcation => {
                let d = r.diagram.as_ref()?;
                out.push(Piece::new(Prim::Dots(Arc::new(d.points.clone()))).alpha(0.75));
            }
            SimView::Sweep => out.extend(sweep_pieces(&r.sweep, &sim, &ax)),
            SimView::Lyapunov => out.extend(dynamics::exponent_curve(&r.lyapunov)),
            SimView::Series => {
                out.extend(dynamics::series(&r.tracks, time));
                out.extend(dynamics::event_marks(&r.tracks, time, &|h| {
                    h.y.iter().map(|y| [h.t, *y, 0.0]).collect()
                }));
            }
            SimView::Poincare => out.extend(dynamics::sections(&r.tracks, &ax)),
            SimView::Trajectory if sim.mechanism != Mechanism::None => {
                let track = r.tracks.first()?;
                let t = time.unwrap_or(0.0);
                out.extend(dynamics::mechanism_trace(
                    sim.mechanism,
                    track,
                    &self.values,
                    t,
                    sim.trail,
                ));
                out.extend(dynamics::mechanism(
                    sim.mechanism,
                    &track.sample(t),
                    &self.values,
                ));
            }
            _ if states == 1 => {
                out.extend(dynamics::series(&r.tracks, time));
                out.extend(dynamics::event_marks(&r.tracks, time, &|h| {
                    vec![[h.t, h.y[0], 0.0]]
                }));
            }
            _ => {
                out.extend(dynamics::orbits(&r.tracks, &sim, &ax, time));
                out.extend(dynamics::event_marks(&r.tracks, time, &|h| {
                    vec![dynamics::place(&ax, &h.y)]
                }));
                // Sobre los colores de las cuencas, los de la lista se confunden.
                if sim.view == SimView::Basins {
                    out.iter_mut().for_each(|p| p.tone = Tone::Ink);
                    if let Some(Ok(b)) = self.last_basins(&id).map(|b| &**b) {
                        out.extend(b.attractors.iter().flat_map(|a| {
                            let own = if a.points.len() > 1 { 0.45 } else { 1.2 };
                            a.points.iter().map(move |p| {
                                let at = [p[b.axes[0]], p[b.axes[1]], 0.0];
                                Piece::new(Prim::Point(at)).tone(Tone::Ink).width(own)
                            })
                        }));
                    }
                }
            }
        }
        Some(out)
    }

    /// Superficie de una fila, propia o de su orden de cálculo.
    fn solid_kind(k: &Kind) -> Option<Kind> {
        match k {
            Kind::Surface(_) | Kind::Implicit { dim: 3, .. } => Some(k.clone()),
            Kind::Geo(g) => match &**g {
                Geo::Sphere { c, r } => {
                    let square = |e: Expr| e.pow(Expr::int(2));
                    let mut f: Vec<Expr> = ["x", "y", "z"]
                        .iter()
                        .zip(c)
                        .map(|(v, c)| square(Expr::var(v).sub(c.clone())))
                        .collect();
                    f.push(square(r.clone()).neg());
                    Some(Kind::Implicit {
                        dim: 3,
                        f: Expr::Add(f),
                        only: Vec::new(),
                    })
                }
                Geo::Cylinder { .. } | Geo::Cone { .. } | Geo::Solid { .. } => Some(k.clone()),
                _ => None,
            },
            Kind::Plane { point, normal } => {
                let f = ["x", "y", "z"]
                    .iter()
                    .zip(point.iter().zip(normal))
                    .map(|(v, (p, n))| Expr::Mul(vec![n.clone(), Expr::var(v).sub(p.clone())]))
                    .collect();
                Some(Kind::Implicit {
                    dim: 3,
                    f: Expr::Add(f),
                    only: Vec::new(),
                })
            }
            Kind::Each(k, _) => Self::solid_kind(k),
            Kind::Calc(c) => calc_view(c)
                .filter(|k| matches!(k, Kind::Surface(_) | Kind::Implicit { dim: 3, .. })),
            _ => None,
        }
    }

    /// Programa y sombreador de la superficie de una fila.
    pub fn solid(&mut self, i: usize, id: &str) -> Option<Arc<Res<Solid>>> {
        let kind = Self::solid_kind(&self.model.rows[i].kind)?;
        let k = self.kinds[i];
        let tint = self.tint(i).cloned();
        self.solids
            .get(id, k, &mut self.patience, move |_| match &kind {
                Kind::Surface(s) => {
                    let p = SurfaceProgram::painted(s, tint.as_ref())?;
                    Ok(Solid {
                        shader: Shader::surface(&p).ok().map(Arc::new),
                        program: Some(p),
                    })
                }
                Kind::Implicit { f, only, .. } => Ok(Solid {
                    shader: Shader::implicit(f, only, tint.as_ref()).ok().map(Arc::new),
                    program: None,
                }),
                _ => Ok(Solid {
                    shader: None,
                    program: None,
                }),
            })
    }

    fn look(
        &mut self,
        doc: &Document,
        i: usize,
        dom: Option<[[f64; 2]; 2]>,
        solid: &Solid,
        eye: &Eye,
        dark: bool,
    ) -> Look {
        let row = &doc.expressions[i];
        let s: &Style = &row.style;
        let heights = if s.contours {
            self.heights(doc, i, eye)
        } else {
            [0.0, 1.0]
        };
        // Separación de la malla en cada eje; sin caja depende del zoom.
        let range = eye.around(1.0);
        let mesh = match (s.grid || s.fill == Fill::Mesh, dom) {
            (false, _) => [0.0, 0.0],
            (true, Some(d)) => std::array::from_fn(|k| {
                // Las formas con ángulos dividen la vuelta en partes iguales.
                let axis = solid.program.as_ref().map(|p| &p.dom[k]);
                match axis {
                    Some(Dom::Axis(k)) => {
                        let r = range[*k];
                        ticks::nice_step(r[1] - r[0], 10.0) as f32
                    }
                    Some(Dom::Radius) => ticks::nice_step(range[0][1] - range[0][0], 10.0) as f32,
                    _ => ((d[k][1] - d[k][0]).abs() / 16.0) as f32,
                }
            }),
            (true, None) => {
                let r = range.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
                [ticks::nice_step(r, 10.0) as f32; 2]
            }
        };
        let level = if s.contours {
            pieces::level_step(heights[0], heights[1], s.contour_count) as f32
        } else {
            0.0
        };
        let c = visible(ink(&row.color), dark);
        let map = self.tint(i).map(|_| s.colormap);
        let scale = match map {
            Some(_) => self.tint_scale(doc, i, eye),
            None => [0.0, 1.0],
        };
        // Lo que se estudia sobre la superficie debe verse a través de ella.
        let glass = s.fill == Fill::Solid
            && matches!(&self.model.rows[i].kind, Kind::Calc(c)
            if matches!(&**c, Calc::Study(t)
                if matches!(
                    t.op,
                    mathaxis_core::expr::OpKind::Critical | mathaxis_core::expr::OpKind::Descent
                )));
        Look {
            color: [c.r(), c.g(), c.b()],
            fill: if glass { Fill::Translucent } else { s.fill },
            opacity: if glass { 0.45 } else { s.opacity },
            map,
            mesh,
            levels: [level, 0.0],
            scale: scale.map(|x| x as f32),
        }
    }

    /// Convierte unas piezas y guarda el resultado mientras valga.
    fn convert(
        &mut self,
        id: &str,
        content: u64,
        list: &[Piece],
        row: &Row,
        eye: &Eye,
        dark: bool,
    ) -> &Converted {
        let key = key(|k| {
            k.add((content, dark))
                .add(&row.color)
                .debug(&row.style.dash);
            k.num(row.style.width.into());
        });
        let cached = self
            .converted
            .get(id)
            .is_some_and(|c| c.key == key && c.place.suits(eye));
        if !cached {
            let place = Place::of(eye);
            let own = ink(&row.color);
            let mut shapes = Vec::new();
            let mut tags = Vec::new();
            for whole in [false, true] {
                let part: Vec<&Piece> = list.iter().filter(|p| p.whole == whole).collect();
                let (s, t) = space::shapes(&part, own, &row.style, dark, &|p| place.local(p));
                shapes.extend(s.into_iter().map(|s| (s, whole)));
                tags.extend(t);
            }
            let c = Converted {
                key,
                place,
                shapes,
                tags,
            };
            self.converted.insert(id.to_owned(), c);
        }
        &self.converted[id]
    }

    /// Escena completa para una imagen de `size` píxeles.
    pub fn space(
        &mut self,
        doc: &Document,
        size: [f64; 2],
        t: &Tokens,
        failed: &dyn Fn(u64) -> bool,
    ) -> Space {
        let view = &doc.view;
        let eye = eye_of(view, size);
        let dark = t.is_dark();
        let here = Place::of(&eye);
        let (segs, mut tags, floor) = if eye.open {
            space::scenery(&eye, view, t)
        } else {
            let (s, t) = space::frame(&eye, view, t);
            (s, t, None)
        };
        let names = self.space_axes(doc);
        for tag in tags.iter_mut().filter(|t| t.axis) {
            let k = ["𝑥", "𝑦", "𝑧"].iter().position(|n| *n == tag.text);
            if let Some(n) = k.and_then(|k| names.get(k)).filter(|n| !n.is_empty()) {
                tag.text.clone_from(n);
            }
        }
        let item = |id: &str, shape: Shape, place: Place, fade: bool| Item {
            id: id.into(),
            shape,
            place,
            fade,
        };
        let lines = |l| item("", Shape::Lines(Arc::new(l)), here, false);
        let mut items = vec![lines(segs)];
        items.extend(floor.map(|f| item("", Shape::Floor(f), here, false)));
        for c in view.clip_planes.iter().filter(|c| c.enabled) {
            items.push(lines(space::clip_outline(
                &eye, c.normal, c.offset, t.accent,
            )));
        }
        let cut = self.slice_space(doc, &eye, t);
        items.extend(cut.into_iter().map(|s| item("", s, here, false)));
        if let Some(r) = self.region {
            items.push(lines(space::region_outline(&eye, &r, t.accent)));
        }
        for i in self.leaders(doc) {
            if let Some((shape, place)) = self.pde_solid(doc, i, &eye) {
                items.push(item("", shape, place, false));
                let row = &doc.expressions[i];
                let front = self.pde_front(doc, i).unwrap_or_default();
                let front: Vec<&Piece> = front.iter().collect();
                let to = |p| here.local(p);
                let (s, _) = space::shapes(&front, ink(&row.color), &row.style, dark, &to);
                items.extend(s.into_iter().map(|s| item("", s, here, false)));
            }
            if let Some((k, p)) = self.system_space(doc, i) {
                let row = &doc.expressions[i];
                let id = format!("{}|s", row.id);
                let c = self.convert(&id, k, &p, row, &eye, dark);
                items.extend(
                    c.shapes
                        .iter()
                        .map(|s| item("", s.0.clone(), c.place, false)),
                );
                tags.extend(c.tags.iter().cloned());
            }
        }
        let mut notes = Vec::new();
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) {
                continue;
            }
            let row = &doc.expressions[i];
            let cells = match &self.model.rows[i].kind {
                Kind::Field(f) => pieces::field_cells(&row.style, f.len(), eye.open),
                _ => 4,
            };
            let zone = self.zone(doc, i, &eye, cells);
            if matches!(self.model.rows[i].kind, Kind::Field(_)) {
                self.zones.insert(row.id.clone(), zone.range);
            }
            if let Some(s) = self.solid(i, &row.id) {
                if let Ok(s) = &*s {
                    self.each_member(i, &mut |e| {
                        let zone = e.zone(doc, i, &eye, cells);
                        if let Some((shape, place)) =
                            e.solid_shape(doc, i, s, failed, &eye, &zone, dark)
                        {
                            items.push(item(&row.id, shape, place, zone.fade));
                        }
                    });
                }
            }
            let w = self.window(doc, i, &eye, &zone);
            let mut past = Vec::new();
            let drawn = self.pieces(doc, i, &w);
            let list = drawn.as_ref().and_then(|p| p.as_ref().as_ref().ok());
            let spot = self.note(doc, i, &zone.range, list.map(Vec::as_slice));
            notes.extend(spot.map(|s| (i, s)));
            if let Some(p) = drawn {
                if let Ok(list) = &*p {
                    past = self.trail(doc, i, list);
                    let c = self.convert(&row.id, Arc::as_ptr(&p) as u64, list, row, &eye, dark);
                    items.extend(
                        c.shapes
                            .iter()
                            .map(|s| item("", s.0.clone(), c.place, zone.fade && !s.1)),
                    );
                    tags.extend(c.tags.iter().cloned());
                }
            }
            let mut extra = self.marks(doc, i, 3).unwrap_or_default();
            extra.extend(past);
            let mut flow = self.flow_pieces(row);
            if eye.open && !row.style.is_limited() {
                for p in &mut flow {
                    if let Prim::Line(l) = &p.prim {
                        p.alpha *= pieces::rim(&l[0], &zone.range);
                    }
                }
            }
            extra.extend(flow);
            if !extra.is_empty() {
                let all: Vec<&Piece> = extra.iter().collect();
                let to = |p| here.local(p);
                let (s, _) = space::shapes(&all, ink(&row.color), &row.style, dark, &to);
                let fade = zone.fade && row.style.flow;
                items.extend(s.into_iter().map(|s| item("", s, here, fade)));
            }
        }
        for p in view.pins.iter().filter(|p| !p.flat) {
            let pin = Piece::new(Prim::Point(p.at)).tone(Tone::Palette(1));
            let to = |p| here.local(p);
            let (s, _) = space::shapes(&[&pin], t.accent, &Style::default(), dark, &to);
            items.extend(s.into_iter().map(|s| item("", s, here, false)));
        }
        if !self.sketch.is_empty() {
            let all: Vec<&Piece> = self.sketch.iter().collect();
            let to = |p| here.local(p);
            let (s, t) = space::shapes(&all, t.accent, &Style::default(), dark, &to);
            items.extend(s.into_iter().map(|s| item("", s, here, false)));
            tags.extend(t);
        }
        let more = eye.open && self.uncover(doc, &eye, &mut tags);
        Space {
            more,
            scene: Scene {
                camera: view.camera,
                bounds: view.bounds,
                equal: view.equal,
                open: eye.open,
                lighting: view.lighting,
                occlusion: view.occlusion,
                dark,
                clips: view.cuts(),
                items,
            },
            tags,
            notes,
            eye,
        }
    }

    fn space_axes(&self, doc: &Document) -> Vec<String> {
        for i in self.leaders(doc) {
            if let Some(Source::Pde(s)) = self.source(i) {
                let shown = doc.simulation(&s.key()).pde.shown.min(s.vars.len() - 1);
                let depth = if s.dims == 2 { "𝑦" } else { "𝑡" };
                return vec!["𝑥".into(), depth.into(), italic(&s.vars[shown])];
            }
            if let Some(src @ Source::Ode(_)) = self.source(i) {
                let st = src.states();
                if st.len() >= 3 {
                    let sim = doc.simulation(&src.key());
                    return dynamics::axes(&sim, st.len(), 3)
                        .iter()
                        .map(|k| italic(&st[*k]))
                        .collect();
                }
            }
        }
        Vec::new()
    }

    /// Trayectorias de un sistema, con la clave de lo que las determina.
    fn system_space(&mut self, doc: &Document, i: usize) -> Option<(u64, Arc<Vec<Piece>>)> {
        let src = self.source(i)?;
        if src.is_map() || src.is_pde() {
            return None;
        }
        let id = src.key();
        let sim = doc.simulation(&id);
        let n = src.states().len();
        if n < 2 || matches!(sim.view, SimView::Bifurcation | SimView::Lyapunov) {
            return None;
        }
        let ax = dynamics::axes(&sim, n, n.min(3));
        let run = self.run(i, &sim)?;
        let r = run.as_ref().as_ref().ok()?;
        let time = self.time(&id);
        let k = key(|k| {
            k.add(Arc::as_ptr(&run) as usize).debug(&(&sim, time));
        });
        if let Some((_, p)) = self.orbits.get(&id).filter(|o| o.0 == k) {
            return Some((k, p.clone()));
        }
        let p = Arc::new(if sim.view == SimView::Sweep {
            sweep_pieces(&r.sweep, &sim, &ax)
        } else if sim.view == SimView::Poincare {
            dynamics::sections(&r.tracks, &ax)
        } else {
            let mut v = dynamics::orbits(&r.tracks, &sim, &ax, time);
            v.extend(dynamics::event_marks(&r.tracks, time, &|h| {
                vec![dynamics::place(&ax, &h.y)]
            }));
            v
        });
        self.orbits.insert(id, (k, p.clone()));
        Some((k, p))
    }

    #[allow(clippy::too_many_arguments)]
    fn solid_shape(
        &mut self,
        doc: &Document,
        i: usize,
        s: &Solid,
        failed: &dyn Fn(u64) -> bool,
        eye: &Eye,
        zone: &Zone,
        dark: bool,
    ) -> Option<(Shape, Place)> {
        let row = &doc.expressions[i];
        let v = self.values_of(doc, i);
        let val = value(&v);
        let dom = match &s.program {
            Some(p) => Some(self.surface_domain(doc, i, p, eye, zone)?),
            None => None,
        };
        let look = self.look(doc, i, dom, s, eye, dark);
        let here = Place::of(eye);
        // Con mucho zoom, los números de la GPU no distinguen puntos vecinos.
        let deep = is_deep(eye);
        if let Some(shader) = s.shader.as_ref().filter(|s| !deep && !failed(s.key)) {
            let params = shader
                .params
                .iter()
                .map(|p| val(p).unwrap_or(f64::NAN) as f32)
                .collect();
            let (shader, volume) = (shader.clone(), row.style.limits());
            let net = match (&s.program, dom) {
                (Some(p), Some(d)) => self.net(doc, i, p, d, eye),
                _ => None,
            };
            let shape = match dom {
                Some(dom) => Shape::Surface {
                    net,
                    shader,
                    params,
                    dom,
                    volume,
                    look,
                },
                None => {
                    // Lo muy lejano ocupa menos de un píxel y resta precisión.
                    let far = eye.around(400.0);
                    let volume = std::array::from_fn(|k| {
                        let r = zone.range[k];
                        [r[0].max(far[k][0]), r[1].min(far[k][1])]
                    });
                    Shape::Implicit {
                        shader,
                        params,
                        volume,
                        look,
                    }
                }
            };
            return Some((shape, here));
        }
        // Demasiado grande o demasiado ampliada para la GPU: malla de la CPU.
        let mut range = zone.range;
        if deep {
            let near = seen(eye, 4, true);
            range =
                std::array::from_fn(|k| [range[k][0].max(near[k][0]), range[k][1].min(near[k][1])]);
            if range.iter().any(|r| r[0] >= r[1]) {
                return None;
            }
        }
        let own = row.style.domain.clone();
        let k = key(|k| {
            k.add(self.row_key(i)).debug(&(
                range,
                dom,
                &own,
                look.color,
                look.map,
                look.scale,
                eye.unit.map(f64::log2).map(f64::round),
            ));
            k.add(row.style.fill as u8).num(row.style.opacity.into());
        });
        let (kind, values) = (Self::solid_kind(&self.model.rows[i].kind)?, v.clone());
        let (fill, opacity) = (row.style.fill, row.style.opacity);
        let slot = self.slot(row);
        let tint = self.tint(i).cloned();
        let shape = self.meshes.get(&slot, k, &mut self.patience, move |ctl| {
            let m = match (&kind, dom, &tint) {
                (Kind::Surface(s), Some(dom), _) => {
                    let p = SurfaceProgram::painted(s, tint.as_ref()).ok()?;
                    let b = p.prog.bind(&value(&values));
                    cut(mesh::over(&b, dom, &Net::uniform(160, 160), p.tint), &own)
                }
                (_, _, Some(t)) => {
                    tint::painted_mesh(&kind, t, &range, &own, &values, 128, false, ctl).ok()?
                }
                _ => mesh_of(&kind, &range, &own, &values, 128, false, ctl).ok()?,
            };
            let a = if fill == Fill::Solid { 1.0 } else { opacity };
            let r = look.scale.map(f64::from);
            let color = |k: usize| {
                let [r, g, b] = match (look.map, m.paint.get(k)) {
                    (Some(map), Some(v)) => tint::shade_of(*v, map, r),
                    _ => look.color,
                };
                [r, g, b, (a * 255.0) as u8]
            };
            Some((mesh_painted(&m, &|p| here.local(p), &color, 3), here))
        })?;
        (*shape).clone()
    }

    /// Partículas de los campos con animación de flujo.
    fn flow_pieces(&self, row: &Row) -> Vec<Piece> {
        if !row.style.flow {
            return Vec::new();
        }
        let Some((_, f, _)) = self.flows.get(&row.id) else {
            return Vec::new();
        };
        particles(f)
    }

    /// Partículas en el plano, que no dependen del trabajo en segundo plano.
    pub fn plane_flows(&self, doc: &Document) -> Vec<(usize, Vec<Piece>)> {
        (0..self.model.rows.len())
            .filter(|i| self.drawable(doc, *i))
            .map(|i| (i, self.flow_pieces(&doc.expressions[i])))
            .filter(|p| !p.1.is_empty())
            .collect()
    }

    /// Avanza las animaciones de flujo. Devuelve si hay alguna en marcha.
    pub fn advance_flows(&mut self, doc: &Document, dt: f64, w2: Option<&Window>) -> bool {
        let mut any = false;
        for i in 0..self.model.rows.len() {
            let row = &doc.expressions[i];
            let Kind::Field(f) = &self.model.rows[i].kind else {
                continue;
            };
            if !row.style.flow || !self.drawable(doc, i) {
                continue;
            }
            let mut c = ["x", "y", "z"][..f.len()].to_vec();
            c.push("t");
            let e: Vec<&Expr> = f.iter().collect();
            let Ok(p) = mathaxis_core::Program::new(&e, &c) else {
                continue;
            };
            let range = match (f.len(), w2) {
                (2, Some(w)) => w.range,
                _ => match self.zones.get(&row.id) {
                    Some(r) => *r,
                    None => doc.view.bounds.axes(),
                },
            };
            let v = self.values.clone();
            let b = p.bind(&value(&v));
            let mut field = Field {
                ev: b.evaluator(),
                dim: f.len(),
                t: v.get("t").copied().unwrap_or(0.0),
            };
            let k = key(|k| {
                k.add(self.row_key(i)).debug(&range);
            });
            let n = if f.len() == 3 { 700 } else { 1100 };
            let slot = self
                .flows
                .entry(row.id.clone())
                .or_insert_with(|| (0, Flow::new(n), 1.0));
            if slot.0 != k {
                slot.0 = k;
                slot.2 = typical_speed(&mut field, &range);
            }
            slot.1.advance(&mut field, &range, dt.min(0.05), slot.2);
            any = true;
        }
        any
    }

    /// Raíces, extremos y cortes de la curva seleccionada con los ejes y con
    /// las demás curvas visibles.
    pub fn notable(&mut self, doc: &Document, i: usize, w: &Window) -> Vec<Mark> {
        let Some(f) = explicit(&self.model.rows[i].kind) else {
            return Vec::new();
        };
        if !self.drawable(doc, i) {
            return Vec::new();
        }
        let others: Vec<Expr> = (0..self.model.rows.len())
            .filter(|j| *j != i && self.drawable(doc, *j))
            .filter_map(|j| explicit(&self.model.rows[j].kind))
            .take(12)
            .collect();
        let k = key(|k| {
            k.add(self.values_key).debug(&(&f, &others, w.range[0]));
        });
        let (v, x) = (self.values.clone(), w.range[0]);
        self.features
            .get(&doc.expressions[i].id, k, &mut self.patience, move |ctl| {
                notable(&f, &others, &v, x, ctl)
            })
            .map(|a| a.to_vec())
            .unwrap_or_default()
    }

    /// Duración total de una solución, para la reproducción.
    pub fn span(&self, system: &str) -> Option<(f64, f64)> {
        if let Some(Ok(s)) = self.pdes.peek(system).map(|s| &**s) {
            let t = &s.times;
            return (t.len() > 1).then(|| (t[0], t[t.len() - 1]));
        }
        let r = self.runs.peek(system)?;
        let r = r.as_ref().as_ref().ok()?;
        if !r.orbit.is_empty() {
            return Some((0.0, (r.orbit.len() - 1) as f64));
        }
        let ends = r
            .tracks
            .iter()
            .filter_map(|t| Some((*t.t.first()?, *t.t.last()?)));
        ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Solución ya calculada.
    pub fn solution(&self, system: &str) -> Option<&Arc<Res<Run>>> {
        self.runs.peek(system)
    }

    pub fn equilibria(&self, system: &str) -> Option<&Arc<Res<Portrait>>> {
        self.portraits.peek(system)
    }
}

fn particles(f: &Flow) -> Vec<Piece> {
    f.at.iter()
        .zip(&f.prev)
        .zip(&f.life)
        .filter(|((a, b), _)| a != b)
        .map(|((a, b), l)| {
            // La cola alarga el último paso para que se vea la dirección.
            let tail = std::array::from_fn(|k| b[k] - 2.5 * (a[k] - b[k]));
            Piece::new(Prim::Line(vec![tail, *a]))
                .width(0.75)
                .alpha((l * 3.0).min(1.0) * 0.9)
        })
        .collect()
}

fn sweep_pieces(list: &[(f64, Track)], sim: &Simulation, ax: &[usize]) -> Vec<Piece> {
    let n = list.len().max(2) as f32 - 1.0;
    let all = Simulation {
        trail: 0.0,
        ..sim.clone()
    };
    list.iter()
        .enumerate()
        .flat_map(|(i, (_, t))| {
            dynamics::orbits(std::slice::from_ref(t), &all, ax, None)
                .into_iter()
                .filter(|p| matches!(p.prim, Prim::Line(_)))
                .map(move |p| p.tone(Tone::Ramp(i as f32 / n)))
        })
        .collect()
}

/// `y = f(x)` de una fila, si lo es.
fn explicit(k: &Kind) -> Option<Expr> {
    match k {
        Kind::Curve(Curve::Y(e)) => Some(e.clone()),
        _ => None,
    }
}

fn notable(f: &Expr, others: &[Expr], v: &Values, x: [f64; 2], ctl: &Control) -> Vec<Mark> {
    let val = value(v);
    let mut out: Vec<Mark> = Vec::new();
    let mut push = |x: f64, y: f64, kind| {
        if y.is_finite() {
            out.push(Mark {
                at: vec![x, y],
                kind,
            });
        }
    };
    if let Ok(c) = Curve1::new(f, "x", &val) {
        let r = roots::roots(&c, x[0], x[1], ctl);
        for r in r.roots.iter().take(60) {
            push(r.x, 0.0, MarkKind::Root);
        }
        if x[0] <= 0.0 && x[1] >= 0.0 {
            push(0.0, c.eval(0.0), MarkKind::Cross);
        }
    }
    if let Ok(e) = roots::extrema(f, "x", x[0], x[1], &val, ctl) {
        for e in e.points.iter().take(60) {
            let kind = match e.kind {
                ExtremumKind::Max => MarkKind::Max,
                ExtremumKind::Min => MarkKind::Min,
            };
            push(e.x, e.y, kind);
        }
    }
    for g in others {
        let d = f.clone().sub(g.clone());
        if let (Ok(c), Ok(y)) = (Curve1::new(&d, "x", &val), Curve1::new(f, "x", &val)) {
            for r in roots::roots(&c, x[0], x[1], ctl).roots.iter().take(60) {
                push(r.x, y.eval(r.x), MarkKind::Cross);
            }
        }
    }
    out
}

fn shown(doc: &Document, i: usize) -> bool {
    let r = &doc.expressions[i];
    let folder = r.folder.as_ref().and_then(|f| doc.row(f).ok());
    r.visible && folder.is_none_or(|f| f.visible)
}

/// Letras latinas y griegas en cursiva matemática.
pub fn italic(s: &str) -> String {
    let mut out = String::new();
    let mut sub = false;
    for c in s.chars() {
        match c {
            '_' => sub = true,
            '{' => {}
            '}' => sub = false,
            '+' if sub => out.push('₊'),
            '-' if sub => out.push('₋'),
            'a'..='z' if sub && "aehijklmnoprstuvx".contains(c) => {
                let k = "aehijklmnoprstuvx".find(c).unwrap_or(0);
                out.extend("ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ".chars().nth(k));
            }
            '\'' => out.push('′'),
            '0'..='9' if sub => out.extend(char::from_u32('₀' as u32 + c as u32 - '0' as u32)),
            'h' => out.push('ℎ'),
            'a'..='z' => out.extend(char::from_u32(0x1D44E + c as u32 - 'a' as u32)),
            'A'..='Z' => out.extend(char::from_u32(0x1D434 + c as u32 - 'A' as u32)),
            'α'..='ω' => out.extend(char::from_u32(0x1D6FC + c as u32 - 'α' as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Malla de una superficie, para la CPU y para exportar.
pub fn mesh_of(
    kind: &Kind,
    b: &Range3,
    own: &Own,
    v: &Values,
    n: usize,
    cap: bool,
    ctl: &Control,
) -> Res<Mesh> {
    let val = value(v);
    if ctl.is_cancelled() {
        return Err(mathaxis_core::S::Cancelled.into());
    }
    match kind {
        Kind::Surface(s) => {
            let p = SurfaceProgram::new(s)?;
            let d = p.domain(b, own, &val)?;
            Ok(cut(mesh::grid(&p.prog.bind(&val), d, n, n), own))
        }
        Kind::Implicit { f, only, .. } => {
            let f = mathaxis_render::scene::restricted(f, only);
            let p = mathaxis_core::Program::one(&f, &["x", "y", "z"])?;
            Ok(mesh::implicit(&p.bind(&val), b, n, cap))
        }
        Kind::Geo(g) => Ok(cut(figure::body(&figure::figure(g, &val)?), own)),
        _ => Ok(Mesh::default()),
    }
}

/// Recorta una malla con los límites que el usuario ha puesto a los ejes.
fn cut(m: Mesh, own: &Own) -> Mesh {
    let r = ["x", "y", "z"].map(|n| own.get(n).copied());
    if r.iter().all(Option::is_none) {
        return m;
    }
    m.clip_box(&r.map(|r| r.unwrap_or([f64::NEG_INFINITY, f64::INFINITY])))
}

/// Cámara de una vista para una imagen de `size` píxeles.
pub fn eye_of(v: &View, size: [f64; 2]) -> Eye {
    Eye::new(
        &v.camera,
        &v.bounds,
        v.equal,
        v.space == SpaceMode::Open,
        size,
    )
}

/// Zona de una vista que no depende del tamaño de la ventana: la caja o `r`
/// unidades normalizadas alrededor de lo que se mira.
pub fn around(v: &View, r: f64) -> Range3 {
    match v.space {
        SpaceMode::Box => v.bounds.axes(),
        SpaceMode::Open => {
            let e = eye_of(v, [1.0, 1.0]);
            e.around(r).map(extent::nice)
        }
    }
}

/// Superficie que se puede exportar como malla.
pub fn exportable(k: &Kind) -> Option<Kind> {
    Engine::solid_kind(k)
}

/// Alturas de una superficie en una zona, sin las más extremas.
pub fn height_range(s: &Surface, b: &Range3, own: &Own, v: &Values) -> Option<[f64; 2]> {
    let p = SurfaceProgram::new(s).ok()?;
    let val = value(v);
    let d = p.domain(b, own, &val).ok()?;
    let m = mesh::grid(&p.prog.bind(&val), d, 48, 48);
    let mut z: Vec<f64> = m.points.iter().map(|p| p[2]).collect();
    if z.is_empty() {
        return None;
    }
    z.sort_by(f64::total_cmp);
    let q = |t: f64| z[((z.len() - 1) as f64 * t) as usize];
    Some([q(0.01), q(0.99)])
}

/// Punto de una superficie explícita y su derivada, para el trazado.
pub fn gradient_at(s: &Surface, v: &Values, at: [f64; 2]) -> Option<[f64; 3]> {
    let val = |n: &str| match n {
        "x" => Some(at[0]),
        "y" => Some(at[1]),
        n => v.get(n).copied(),
    };
    let z = eval_const(&s.value, &val).ok()?;
    let d = |k: &str| {
        calculus::diff(&s.value, k, 1)
            .ok()
            .and_then(|e| eval_const(&e, &val).ok())
            .unwrap_or(f64::NAN)
    };
    Some([z, d("x"), d("y")])
}

/// Dominio de una superficie paramétrica con sus límites evaluados.
pub fn fixed(d: &Dom, v: &Values) -> Option<[f64; 2]> {
    match d {
        Dom::Fixed(a, b) => Some([
            eval_const(a, &value(v)).ok()?,
            eval_const(b, &value(v)).ok()?,
        ]),
        _ => None,
    }
}

/// Mapa del plano para un rectángulo.
pub fn map_of(doc: &Document, rect: egui::Rect) -> Map {
    Map::new(rect, &doc.view.plane)
}

/// Color de una fila en el tema activo.
pub fn row_color(r: &Row, dark: bool) -> Color32 {
    visible(ink(&r.color), dark)
}
