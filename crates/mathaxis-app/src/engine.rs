//! Todo lo que se deduce del documento: modelo, resultados y geometría.
//! Lo pesado va en segundo plano; lo usan la ventana, las capturas y el MCP.

use crate::{
    dynamics::{self, MapSystem, Portrait, Run, Source},
    pieces::{self, value, Piece, Prim, Tone, Values, Window},
    plane::{hex, visible, Map},
    space::{self, Tag},
    theme::Tokens,
    worker::{key, Jobs, Notify},
};
use egui::Color32;
use mathaxis_core::{
    calculus,
    document::{Document, Fill, Mechanism, Row, SimView, Simulation, Style},
    expr::Expr,
    model::{calc_view, Calc, Curve, Dom, Kind, Model, Surface, SurfaceForm},
    program::eval_const,
    strings::Msg,
};
use mathaxis_geometry::{
    field::{typical_speed, Field, Flow},
    mesh::{self, Mesh},
    surface::SurfaceProgram,
    ticks,
};
use mathaxis_numeric::{
    answer::{answer, Answer, Mark, MarkKind},
    ode::Track,
    roots::{self, Curve1, ExtremumKind},
    Control,
};
use mathaxis_render::{
    scene::{mesh_shape, Look},
    Eye, Item, Scene, Shader, Shape,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

mod extent;
mod trace;

pub use trace::Hit;

type Res<T> = Result<T, Msg>;

/// Superficie lista para el sombreador, o el motivo por el que no cabe.
pub struct Solid {
    pub program: Option<SurfaceProgram>,
    pub shader: Option<Arc<Shader>>,
    form: Option<SurfaceForm>,
}

/// Reproducción de una trayectoria.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Play {
    pub time: f64,
    pub playing: bool,
}

pub struct Engine {
    pub model: Arc<Model>,
    text: u64,
    kinds: Vec<u64>,
    pub values: Values,
    values_key: u64,
    pub play: HashMap<String, Play>,
    answers: Jobs<Option<Res<Answer>>>,
    flats: Jobs<Res<Vec<Piece>>>,
    solids: Jobs<Res<Solid>>,
    meshes: Jobs<Option<Shape>>,
    /// Mallas para encontrar el punto bajo el cursor.
    traces: Jobs<Option<Mesh>>,
    runs: Jobs<Res<Run>>,
    portraits: Jobs<Res<Portrait>>,
    features: Jobs<Vec<Mark>>,
    /// Piezas ya convertidas, por la dirección de sus datos.
    converted: HashMap<String, (usize, u64, Vec<Shape>, Vec<Tag>)>,
    flows: HashMap<String, (u64, Flow, f64)>,
    patience: Duration,
}

/// Escena del espacio con sus textos.
pub struct Space {
    pub scene: Scene,
    pub tags: Vec<Tag>,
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
            answers: Jobs::new(notify.clone(), sync),
            flats: Jobs::new(notify.clone(), sync),
            solids: Jobs::new(notify.clone(), sync),
            meshes: Jobs::new(notify.clone(), sync),
            traces: Jobs::new(notify.clone(), sync),
            runs: Jobs::new(notify.clone(), sync),
            portraits: Jobs::new(notify.clone(), sync),
            features: Jobs::new(notify, sync),
            converted: HashMap::new(),
            flows: HashMap::new(),
            patience: Duration::ZERO,
        }
    }

    /// Pone al día el modelo. Se llama al empezar cada fotograma.
    pub fn update(&mut self, doc: &Document) {
        let text = key(|k| {
            for r in &doc.expressions {
                k.add(&r.id).add(&r.input).add(r.is_expression());
            }
            for p in &doc.parameters {
                k.add(&p.name);
            }
        });
        if text != self.text || self.model.rows.len() != doc.expressions.len() {
            self.text = text;
            self.model = Arc::new(Model::build(doc));
            self.kinds = self
                .model
                .rows
                .iter()
                .map(|r| {
                    key(|k| {
                        k.debug(&r.kind).add(r.decimals);
                        if let Kind::Ode(i) | Kind::Init(i) = r.kind {
                            k.debug(&self.model.systems[i]);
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
        if values != self.values_key {
            self.values_key = values;
            self.values = Arc::new(
                doc.parameters
                    .iter()
                    .map(|p| (p.name.clone(), p.value))
                    .collect(),
            );
        }
        // Tiempo que un fotograma puede esperar a los cálculos rápidos.
        self.patience = Duration::from_millis(9);
        self.flats.sweep();
        self.portraits.sweep();
        self.answers.sweep();
        self.solids.sweep();
        self.meshes.sweep();
        self.traces.sweep();
        self.runs.sweep();
        self.features.sweep();
        let live: HashSet<&str> = doc.expressions.iter().map(|r| r.id.as_str()).collect();
        self.converted
            .retain(|k, _| live.contains(k.split('|').next().unwrap_or("")));
        self.flows.retain(|k, _| live.contains(k.as_str()));
    }

    pub fn is_sync(&self) -> bool {
        self.flats.sync
    }

    /// Cálculos en curso.
    pub fn busy(&self) -> usize {
        self.answers.busy()
            + self.flats.busy()
            + self.solids.busy()
            + self.meshes.busy()
            + self.runs.busy()
            + self.portraits.busy()
            + self.features.busy()
    }

    /// Clave de una fila con los valores de los parámetros que usa.
    fn row_key(&self, i: usize) -> u64 {
        key(|k| {
            k.add(self.kinds[i]);
            let r = &self.model.rows[i];
            for n in self.row_uses(i) {
                k.add(&n)
                    .num(self.values.get(&n).copied().unwrap_or(f64::NAN));
            }
            if matches!(r.kind, Kind::Field(_)) {
                k.num(self.values.get("t").copied().unwrap_or(0.0));
            }
        })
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
        if !matches!(r.kind, Kind::Calc(_) | Kind::Value(_) | Kind::Matrix(_)) {
            return None;
        }
        let k = self.row_key(i);
        let (kind, dec, v) = (r.kind.clone(), r.decimals, self.values.clone());
        self.answers.get(id, k, &mut self.patience, move |ctl| {
            answer(&kind, dec, &value(&v), ctl)
        })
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
        match &self.model.rows.get(i)?.kind {
            Kind::Ode(k) | Kind::Init(k) => Some(Source::Ode(self.model.systems[*k].clone())),
            Kind::Map { .. } => self.map_source(i),
            Kind::Start(k) => self.map_source(*k),
            _ => None,
        }
    }

    fn map_source(&self, i: usize) -> Option<Source> {
        match &self.model.rows.get(i)?.kind {
            Kind::Map { var, rhs, start } => Some(Source::Map(MapSystem {
                var: var.clone(),
                rhs: rhs.clone(),
                start: start.clone(),
            })),
            _ => None,
        }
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
                    Kind::Map { .. } => r.missing.is_empty(),
                    _ => false,
                }
            })
            .collect()
    }

    /// Solución de un sistema con su configuración.
    pub fn run(&mut self, i: usize, sim: &Simulation) -> Option<Arc<Res<Run>>> {
        let src = self.source(i)?;
        let k = key(|k| {
            k.add(self.row_key(i));
            // La velocidad, la estela y los ejes no cambian la solución.
            let s = Simulation {
                speed: 1.0,
                trail: 0.0,
                axes: Vec::new(),
                view: match sim.view {
                    v @ (SimView::Bifurcation | SimView::Sweep) => v,
                    _ => SimView::Trajectory,
                },
                nullclines: false,
                direction_field: false,
                equilibria: false,
                mechanism: Mechanism::None,
                study: match sim.view {
                    SimView::Bifurcation | SimView::Sweep => sim.study.clone(),
                    _ => Default::default(),
                },
                ..sim.clone()
            };
            k.debug(&s);
        });
        let (sim, v) = (sim.clone(), self.values.clone());
        self.runs
            .get(&src.key(), k, &mut self.patience, move |ctl| {
                dynamics::run(&src, &sim, &v, ctl)
            })
    }

    pub fn run_progress(&self, system: &str) -> Option<f32> {
        self.runs.progress(system)
    }

    pub fn cancel_run(&mut self, system: &str) {
        self.runs.cancel(system);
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
            k.add((s.grid, s.label, s.svd)).num(s.progress.into());
        });
        let id = format!("{}{}", row.id, if w.solid { "|3" } else { "|2" });
        let (kind, style) = (self.model.rows[i].kind.clone(), row.style.clone());
        let (v, w) = (self.values.clone(), *w);
        self.flats.get(&id, k, &mut self.patience, move |ctl| {
            pieces::build(&kind, &style, &v, &w, ctl)
        })
    }

    /// Error al preparar el dibujo de una fila, si lo hay.
    pub fn draw_error(&self, id: &str) -> Option<Msg> {
        for s in ["|2", "|3"] {
            if let Some(Err(e)) = self.flats.peek(&format!("{id}{s}")).map(|a| &**a) {
                return Some(e.clone());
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
        let ax = dynamics::axes(&sim, st.len(), 2);
        let name = |k: usize| italic(&st[*ax.get(k).unwrap_or(&0)]);
        let y = &sim.study;
        match (src.is_map(), sim.view) {
            (_, SimView::Bifurcation) if !y.param.is_empty() => {
                [italic(&y.param), italic(&st[y.observe.min(st.len() - 1)])]
            }
            (true, SimView::Series) => ["𝑛".into(), format!("{}ₙ", name(0))],
            (true, _) => [format!("{}ₙ", name(0)), format!("{}ₙ₊₁", name(0))],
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

    fn drawable(&self, doc: &Document, i: usize) -> bool {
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
        let id = src.key();
        let sim = doc.simulation(&id);
        let run = self.run(i, &sim);
        let mut out = Vec::new();
        let time = self.time(&id);
        if let Source::Map(m) = &src {
            let r = run.as_ref().and_then(|r| r.as_ref().as_ref().ok())?;
            if let (SimView::Bifurcation, Some(d)) = (sim.view, &r.diagram) {
                out.push(Piece::new(Prim::Dots(Arc::new(d.points.clone()))).alpha(0.75));
                return Some(out);
            }
            let n = time.map_or(r.orbit.len(), |t| (t as usize + 1).min(r.orbit.len()));
            if sim.view == SimView::Series {
                return Some(dynamics::orbit_series(&r.orbit[..n]));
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
            SimView::Series => out.extend(dynamics::series(&r.tracks, time)),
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
            _ if states == 1 => out.extend(dynamics::series(&r.tracks, time)),
            _ => out.extend(dynamics::orbits(&r.tracks, &sim, &ax, time)),
        }
        Some(out)
    }

    /// Superficie de una fila, propia o de su orden de cálculo.
    fn solid_kind(k: &Kind) -> Option<Kind> {
        match k {
            Kind::Surface(_) | Kind::Implicit { dim: 3, .. } => Some(k.clone()),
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
            Kind::Calc(c) => calc_view(c).filter(|k| matches!(k, Kind::Surface(_))),
            _ => None,
        }
    }

    /// Programa y sombreador de la superficie de una fila.
    pub fn solid(&mut self, i: usize, id: &str) -> Option<Arc<Res<Solid>>> {
        let kind = Self::solid_kind(&self.model.rows[i].kind)?;
        let k = self.kinds[i];
        self.solids
            .get(id, k, &mut self.patience, move |_| match &kind {
                Kind::Surface(s) => {
                    let p = SurfaceProgram::new(s)?;
                    Ok(Solid {
                        shader: Shader::surface(&p).ok().map(Arc::new),
                        program: Some(p),
                        form: Some(s.form),
                    })
                }
                Kind::Implicit { f, only, .. } => Ok(Solid {
                    shader: Shader::implicit(f, only).ok().map(Arc::new),
                    program: None,
                    form: None,
                }),
                _ => Ok(Solid {
                    shader: None,
                    program: None,
                    form: None,
                }),
            })
    }

    fn look(
        &self,
        row: &Row,
        dom: Option<[[f64; 2]; 2]>,
        solid: &Solid,
        doc: &Document,
        dark: bool,
    ) -> Look {
        let s: &Style = &row.style;
        let b = doc.view.bounds.axes();
        let mesh = match (s.grid || s.fill == Fill::Mesh, dom) {
            (false, _) => [0.0, 0.0],
            (true, Some(d)) => std::array::from_fn(|k| {
                let r = (d[k][1] - d[k][0]).abs();
                // Las formas con ángulos dividen la vuelta en partes iguales.
                if solid.form == Some(SurfaceForm::Z) {
                    ticks::nice_step(r, 10.0) as f32
                } else {
                    (r / 16.0) as f32
                }
            }),
            (true, None) => {
                let r = b.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
                [ticks::nice_step(r, 10.0) as f32; 2]
            }
        };
        let level = if s.contours {
            pieces::level_step(b[2][0], b[2][1], s.contour_count) as f32
        } else {
            0.0
        };
        let c = visible(hex(&row.color), dark);
        Look {
            color: [c.r(), c.g(), c.b()],
            fill: s.fill,
            opacity: s.opacity,
            by_height: s.by_height,
            mesh,
            levels: [level, 0.0],
        }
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
        let eye = Eye::new(&view.camera, &view.bounds, view.equal, size);
        let dark = t.is_dark();
        let b = view.bounds.axes();
        let (segs, mut tags) = space::frame(&eye, view, t);
        let names = self.space_axes(doc);
        for (k, tag) in tags.iter_mut().filter(|t| t.axis).enumerate() {
            if let Some(n) = names.get(k).filter(|n| !n.is_empty()) {
                // Los ejes que no se etiquetan de canto no están en la lista.
                if tag.text == ["𝑥", "𝑦", "𝑧"][k.min(2)] {
                    tag.text.clone_from(n);
                }
            }
        }
        let mut items = vec![Item {
            id: String::new(),
            shape: Shape::Lines(Arc::new(segs)),
        }];
        for c in view.clip_planes.iter().filter(|c| c.enabled) {
            let l = space::clip_outline(&eye, c.normal, c.offset, t.accent);
            items.push(Item {
                id: String::new(),
                shape: Shape::Lines(Arc::new(l)),
            });
        }
        // Un píxel típico en el centro de la escena, para el muestreo.
        let q = 0.5 * eye.pixel_at([0.0; 3]).max(0.0015);
        let w = Window {
            range: b,
            px: std::array::from_fn(|k| {
                let u = q * (b[k][1] - b[k][0]) / (2.0 * eye.half[k]);
                2f64.powf(u.log2().round())
            }),
            solid: true,
        };
        let map = key(|k| {
            k.debug(&(b, view.equal, dark));
        });
        let norm = |p| eye.to_norm(p);
        for i in self.leaders(doc) {
            if let Some(p) = self.system_space(doc, i) {
                let row = &doc.expressions[i];
                let (s, g) = space::shapes(&p, hex(&row.color), &row.style, dark, &norm);
                items.extend(s.into_iter().map(|shape| Item {
                    id: String::new(),
                    shape,
                }));
                tags.extend(g);
            }
        }
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) {
                continue;
            }
            let row = &doc.expressions[i];
            if let Some(s) = self.solid(i, &row.id) {
                if let Ok(s) = &*s {
                    if let Some(shape) = self.solid_shape(doc, i, s, failed, &eye, dark) {
                        items.push(Item {
                            id: row.id.clone(),
                            shape,
                        });
                    }
                }
            }
            if let Some(p) = self.pieces(doc, i, &w) {
                if let Ok(list) = &*p {
                    let ptr = Arc::as_ptr(&p) as usize;
                    let look = key(|k| {
                        k.add(map).add(&row.color).debug(&row.style.dash);
                        k.num(row.style.width.into());
                    });
                    let cached = self
                        .converted
                        .get(&row.id)
                        .is_some_and(|c| c.0 == ptr && c.1 == look);
                    if !cached {
                        let (s, g) = space::shapes(list, hex(&row.color), &row.style, dark, &norm);
                        self.converted.insert(row.id.clone(), (ptr, look, s, g));
                    }
                    if let Some(c) = self.converted.get(&row.id) {
                        items.extend(c.2.iter().map(|s| Item {
                            id: String::new(),
                            shape: s.clone(),
                        }));
                        tags.extend(c.3.iter().cloned());
                    }
                }
            }
            let mut extra = self.marks(doc, i, 3).unwrap_or_default();
            extra.extend(self.flow_pieces(row));
            if !extra.is_empty() {
                let (s, _) = space::shapes(&extra, hex(&row.color), &row.style, dark, &norm);
                items.extend(s.into_iter().map(|shape| Item {
                    id: String::new(),
                    shape,
                }));
            }
        }
        for p in view.pins.iter().filter(|p| !p.flat) {
            let pin = Piece::new(Prim::Point(p.at)).tone(Tone::Palette(1));
            let (s, _) = space::shapes(&[pin], t.accent, &Style::default(), dark, &norm);
            items.extend(s.into_iter().map(|shape| Item {
                id: String::new(),
                shape,
            }));
        }
        Space {
            scene: Scene {
                camera: view.camera,
                bounds: view.bounds,
                equal: view.equal,
                lighting: view.lighting,
                dark,
                clips: view.clip_planes.clone(),
                items,
            },
            tags,
            eye,
        }
    }

    fn space_axes(&self, doc: &Document) -> Vec<String> {
        for i in self.leaders(doc) {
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

    fn system_space(&mut self, doc: &Document, i: usize) -> Option<Vec<Piece>> {
        let src = self.source(i)?;
        if src.is_map() {
            return None;
        }
        let id = src.key();
        let sim = doc.simulation(&id);
        let n = src.states().len();
        if n < 2 || sim.view == SimView::Bifurcation {
            return None;
        }
        let ax = dynamics::axes(&sim, n, n.min(3));
        let run = self.run(i, &sim)?;
        let r = run.as_ref().as_ref().ok()?;
        if sim.view == SimView::Sweep {
            return Some(sweep_pieces(&r.sweep, &sim, &ax));
        }
        Some(dynamics::orbits(&r.tracks, &sim, &ax, self.time(&id)))
    }

    fn solid_shape(
        &mut self,
        doc: &Document,
        i: usize,
        s: &Solid,
        failed: &dyn Fn(u64) -> bool,
        eye: &Eye,
        dark: bool,
    ) -> Option<Shape> {
        let row = &doc.expressions[i];
        let v = self.values.clone();
        let val = value(&v);
        let dom = match &s.program {
            Some(p) => Some(p.domain(&doc.view.bounds, &val).ok()?),
            None => None,
        };
        let look = self.look(row, dom, s, doc, dark);
        if let Some(shader) = s.shader.as_ref().filter(|s| !failed(s.key)) {
            let params = shader
                .params
                .iter()
                .map(|p| val(p).unwrap_or(f64::NAN) as f32)
                .collect();
            return Some(match dom {
                Some(dom) => Shape::Surface {
                    shader: shader.clone(),
                    params,
                    dom,
                    look,
                },
                None => Shape::Implicit {
                    shader: shader.clone(),
                    params,
                    look,
                },
            });
        }
        // Demasiado grande para la GPU: malla calculada en la CPU.
        let b = doc.view.bounds;
        let k = key(|k| {
            k.add(self.row_key(i))
                .debug(&(b, doc.view.equal, look.color));
            k.add(row.style.fill as u8).num(row.style.opacity.into());
        });
        let kind = Self::solid_kind(&self.model.rows[i].kind)?;
        let (eye, fill, opacity) = (*eye, row.style.fill, row.style.opacity);
        let values = self.values.clone();
        let shape = self
            .meshes
            .get(&row.id, k, &mut self.patience, move |ctl| {
                let m = mesh_of(&kind, &b, &values, 128, false, ctl).ok()?;
                let a = if fill == Fill::Solid { 1.0 } else { opacity };
                let [r, g, b] = look.color;
                let c = [r, g, b, (a * 255.0) as u8];
                Some(mesh_shape(&m, &|p| eye.to_norm(p), c, 3))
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
                _ => doc.view.bounds.axes(),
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
    b: &mathaxis_core::document::Bounds,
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
            let d = p.domain(b, &val)?;
            Ok(mesh::grid(&p.prog.bind(&val), d, n, n))
        }
        Kind::Implicit { f, only, .. } => {
            let f = mathaxis_render::scene::restricted(f, only);
            let p = mathaxis_core::Program::one(&f, &["x", "y", "z"])?;
            Ok(mesh::implicit(&p.bind(&val), &b.axes(), n, cap))
        }
        _ => Ok(Mesh::default()),
    }
}

/// Superficie que se puede exportar como malla.
pub fn exportable(k: &Kind) -> Option<Kind> {
    Engine::solid_kind(k)
}

/// Los límites de la caja que encuadran una superficie explícita.
pub fn height_range(
    s: &Surface,
    b: &mathaxis_core::document::Bounds,
    v: &Values,
) -> Option<[f64; 2]> {
    let p = SurfaceProgram::new(s).ok()?;
    let val = value(v);
    let d = p.domain(b, &val).ok()?;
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
    visible(hex(&r.color), dark)
}
