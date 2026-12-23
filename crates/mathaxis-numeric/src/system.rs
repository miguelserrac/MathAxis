//! Sistemas dinámicos: del modelo a sus soluciones, barridos y diagramas.

use crate::{
    maps::{self, Diagram, Section, Sweep},
    ode::{self, System, Track},
    Control,
};
use mathaxis_core::{
    document::{Mechanism, SectionKind, SimView, Simulation},
    expr::{Expr, Sym},
    model::OdeSystem,
    program::eval_const,
    strings::Msg,
    table::Table,
    Kind, Model,
};

/// Mapa discreto de una variable con su valor inicial.
#[derive(Clone, Debug, PartialEq)]
pub struct MapSystem {
    pub var: Sym,
    pub rhs: Expr,
    pub start: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Ode(OdeSystem),
    Map(MapSystem),
}

impl Source {
    /// Sistema al que pertenece la fila `i`.
    pub fn of(m: &Model, i: usize) -> Option<Source> {
        match &m.rows.get(i)?.kind {
            Kind::Ode(k) | Kind::Init(k) => Some(Source::Ode(m.systems[*k].clone())),
            Kind::Map { var, rhs, start } => Some(Source::Map(MapSystem {
                var: var.clone(),
                rhs: rhs.clone(),
                start: start.clone(),
            })),
            Kind::Start(k) if *k != i => Source::of(m, *k),
            _ => None,
        }
    }

    pub fn key(&self) -> String {
        match self {
            Source::Ode(s) => s.key(),
            Source::Map(m) => format!("map {}", m.var),
        }
    }

    pub fn states(&self) -> Vec<String> {
        match self {
            Source::Ode(s) => s.states.iter().map(|s| s.to_string()).collect(),
            Source::Map(m) => vec![m.var.to_string()],
        }
    }

    pub fn is_map(&self) -> bool {
        matches!(self, Source::Map(_))
    }
}

/// Lo que se calcula de una vez; el retrato de fases depende de la ventana y
/// va aparte.
#[derive(Clone, Debug, Default)]
pub struct Run {
    pub states: Vec<String>,
    pub tracks: Vec<Track>,
    pub diagram: Option<Diagram>,
    /// Trayectorias de un barrido con el valor de cada una.
    pub sweep: Vec<(f64, Track)>,
    /// Órbita de un mapa.
    pub orbit: Vec<f64>,
    pub cycle: Vec<f64>,
}

/// Trayectorias que se dibujan como mucho en un barrido.
pub const MAX_TRACKS: u32 = 60;

/// Ejes que se dibujan: los elegidos o los primeros estados.
pub fn axes(sim: &Simulation, states: usize, n: usize) -> Vec<usize> {
    let chosen: Vec<usize> = sim.axes.iter().copied().filter(|i| *i < states).collect();
    if chosen.len() >= n {
        return chosen[..n].to_vec();
    }
    if sim.mechanism == Mechanism::DoublePendulum && states >= 4 && n == 2 {
        return vec![0, 2];
    }
    (0..states).take(n).collect()
}

/// Resuelve un sistema con su configuración.
pub fn run(
    src: &Source,
    sim: &Simulation,
    val: &dyn Fn(&str) -> Option<f64>,
    ctl: &Control,
) -> Result<Run, Msg> {
    let y = &sim.study;
    let swept = matches!(sim.view, SimView::Bifurcation | SimView::Sweep) && !y.param.is_empty();
    let range = |count: u32| Sweep {
        from: y.from,
        to: y.to,
        count: count as usize,
    };
    let mut out = Run {
        states: src.states(),
        ..Default::default()
    };
    match src {
        Source::Map(m) => {
            let p = maps::compile_map(&m.var, &m.rhs)?;
            let b = p.bind(val);
            let x0 = match &m.start {
                Some(e) => eval_const(e, val)?,
                None => 0.5,
            };
            let n = (sim.duration as usize).clamp(2, 5000);
            out.orbit = maps::orbit(&b, x0, n);
            out.cycle = maps::cycle(&b, x0);
            if swept {
                let (skip, keep) = (y.transient as usize, y.keep as usize);
                out.diagram = Some(maps::map_bifurcation(
                    &b,
                    &y.param,
                    &range(y.count),
                    x0,
                    skip,
                    keep,
                    ctl,
                ));
            }
        }
        Source::Ode(s) => {
            let sys = System::new(s)?;
            let b = maps::bind(&sys, val);
            let (t0, y0) = ode::initial(s, val)?;
            if swept && sim.view == SimView::Bifurcation {
                let kind = match y.section {
                    SectionKind::Maxima => Section::Maxima,
                    SectionKind::Poincare => Section::Poincare {
                        state: y.cross.min(sys.n - 1),
                        level: y.level,
                    },
                };
                out.diagram = Some(maps::ode_bifurcation(
                    &b,
                    &y.param,
                    &range(y.count),
                    t0,
                    &y0,
                    y.observe.min(sys.n - 1),
                    kind,
                    y.transient,
                    y.keep as usize,
                    sim,
                    ctl,
                ));
                return Ok(out);
            }
            if swept {
                out.sweep = maps::sweep(
                    &b,
                    &y.param,
                    &range(y.count.min(MAX_TRACKS)),
                    t0,
                    &y0,
                    sim,
                    ctl,
                );
                return Ok(out);
            }
            let starts = std::iter::once(y0.clone())
                .chain(sim.starts.iter().filter(|s| s.len() == sys.n).cloned());
            for s in starts {
                out.tracks.push(ode::track(&b, t0, &s, sim, ctl));
            }
        }
    }
    Ok(out)
}

impl Run {
    /// Datos calculados, en columnas.
    pub fn table(&self, key: &str, sim: &Simulation) -> Table {
        let r = self;
        let y = &sim.study;
        if let (SimView::Bifurcation, Some(d)) = (sim.view, &r.diagram) {
            let seen = r.states.get(y.observe).map_or("value", String::as_str);
            let mut t = Table::new(key, &[&y.param, seen]);
            t.rows = d
                .points
                .iter()
                .map(|p| vec![f64::from(p[0]), f64::from(p[1])])
                .collect();
            return t;
        }
        if !r.orbit.is_empty() {
            let mut t = Table::new(key, &["n", &r.states[0]]);
            t.rows = r
                .orbit
                .iter()
                .enumerate()
                .map(|(n, x)| vec![n as f64, *x])
                .collect();
            return t;
        }
        if sim.view == SimView::Sweep && !r.sweep.is_empty() {
            let mut t = Table::new(key, &[&y.param, "t"]);
            t.columns.extend(r.states.iter().cloned());
            for (p, track) in &r.sweep {
                for j in 0..track.len() {
                    let mut row = vec![*p, track.t[j]];
                    row.extend(track.state(j));
                    t.rows.push(row);
                }
            }
            return t;
        }
        let many = r.tracks.len() > 1;
        let mut t = Table::new(key, if many { &["run", "t"] } else { &["t"] });
        t.columns.extend(r.states.iter().cloned());
        for (k, track) in r.tracks.iter().enumerate() {
            for j in 0..track.len() {
                let mut row = if many { vec![(k + 1) as f64] } else { vec![] };
                row.push(track.t[j]);
                row.extend(track.state(j));
                t.rows.push(row);
            }
        }
        t
    }
}
