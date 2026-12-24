//! Sistemas dinámicos: del modelo a sus soluciones, barridos y diagramas.

use crate::{
    lyapunov::{self, Curve, Effort, Exponents},
    maps::{self, Diagram, Section, Sweep},
    ode::{self, Probe, System, Track},
    Control,
};
use mathaxis_core::{
    calculus,
    document::{Crossing, Mechanism, SectionKind, SimView, Simulation, SEQUENCE},
    expr::{Expr, Func, Sym},
    model::{OdeSystem, PdeSystem, Sequence},
    num::{fmt_sig, Num},
    program::{eval_const, Program},
    simplify::simplify,
    strings::{Msg, S},
    table::Table,
    Kind, Model,
};
use rayon::prelude::*;
use std::cell::RefCell;

/// Mapa discreto de una variable con su valor inicial.
#[derive(Clone, Debug, PartialEq)]
pub struct MapSystem {
    pub var: Sym,
    pub rhs: Expr,
    pub start: Option<Expr>,
    /// Lugar del valor inicial.
    pub first: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Ode(OdeSystem),
    Map(MapSystem),
    /// Sucesión que depende de varios términos anteriores o de su lugar.
    Terms(Sequence),
    /// Ecuaciones en derivadas parciales; se resuelven en [`crate::pde`].
    Pde(PdeSystem),
}

impl Source {
    /// Sistema al que pertenece la fila `i`.
    pub fn of(m: &Model, i: usize) -> Option<Source> {
        match &m.rows.get(i)?.kind {
            Kind::Ode(k) | Kind::Init(k) => Some(Source::Ode(m.systems[*k].clone())),
            Kind::Pde(k) | Kind::PdeCond(k) => Some(Source::Pde(m.pdes[*k].clone())),
            Kind::Map {
                var,
                rhs,
                start,
                first,
            } => Some(Source::Map(MapSystem {
                var: var.clone(),
                rhs: rhs.clone(),
                start: start.clone(),
                first: *first,
            })),
            Kind::Sequence(s) => Some(Source::Terms((**s).clone())),
            Kind::Start(k) if *k != i => Source::of(m, *k),
            _ => None,
        }
    }

    pub fn key(&self) -> String {
        match self {
            Source::Ode(s) => s.key(),
            Source::Pde(s) => s.key(),
            Source::Map(m) => match m.var.split_once("_{") {
                Some((name, _)) => format!("{SEQUENCE}{name}"),
                None => format!("map {}", m.var),
            },
            Source::Terms(s) => format!("{SEQUENCE}{}", s.name),
        }
    }

    pub fn states(&self) -> Vec<String> {
        match self {
            Source::Ode(s) => s.states.iter().map(|s| s.to_string()).collect(),
            Source::Pde(s) => s.vars.iter().map(|s| s.to_string()).collect(),
            Source::Map(m) => vec![m.var.to_string()],
            Source::Terms(s) => vec![format!("{}_{{{}}}", s.name, s.letter)],
        }
    }

    /// Avanza a pasos enteros, sin tiempo continuo.
    pub fn is_map(&self) -> bool {
        matches!(self, Source::Map(_) | Source::Terms(_))
    }

    pub fn is_pde(&self) -> bool {
        matches!(self, Source::Pde(_))
    }

    /// Lugar del primer término.
    pub fn first(&self) -> i64 {
        match self {
            Source::Ode(_) | Source::Pde(_) => 0,
            Source::Map(m) => m.first,
            Source::Terms(s) => s.first,
        }
    }
}

/// Primeros términos de una sucesión, `n + 1` como mucho.
pub fn terms(s: &Sequence, val: &dyn Fn(&str) -> Option<f64>, n: usize) -> Result<Vec<f64>, Msg> {
    let mut names: Vec<&str> = s.back.iter().map(|v| &**v).collect();
    names.push(&s.letter);
    let p = Program::one(&s.rhs, &names)?;
    let b = p.bind(val);
    let mut ev = b.evaluator();
    let mut out = s
        .start
        .iter()
        .map(|e| eval_const(e, val))
        .collect::<Result<Vec<f64>, Msg>>()?;
    let mut at = vec![0.0; names.len()];
    while out.len() <= n {
        let k = out.len();
        for (j, x) in at[..s.back.len()].iter_mut().enumerate() {
            *x = out[k - 1 - j];
        }
        at[s.back.len()] = (s.first + k as i64) as f64;
        let x = ev.at(&at);
        out.push(x);
        let lost = !x.is_finite() && !s.back.is_empty();
        if lost || x.abs() > 1e12 {
            break;
        }
    }
    Ok(out)
}

/// Función cuyos ceros se buscan durante la integración, ya resuelta.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub f: Expr,
    pub direction: Crossing,
    pub stop: bool,
}

/// Sucesos y sección de Poincaré de una simulación.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cuts {
    pub events: Vec<Cut>,
    pub section: Option<Cut>,
}

impl Cuts {
    /// Interpreta los textos de la simulación con las definiciones del modelo.
    pub fn of(m: &Model, src: &Source, sim: &Simulation) -> Result<Cuts, Msg> {
        let Source::Ode(sys) = src else {
            return Ok(Cuts::default());
        };
        let mut bound = sys.states.clone();
        bound.push(mathaxis_core::expr::sym("t"));
        let read = |text: &str| -> Result<Expr, Msg> {
            let e = m.resolve_with(text, &bound).map_err(|e| e.msg)?;
            match e
                .vars()
                .iter()
                .find(|v| !bound.contains(v) && !m.is_param(v))
            {
                Some(v) => Err(Msg::with(S::UndefinedSymbol, [v.to_string()])),
                None => Ok(e),
            }
        };
        let events = sim
            .events
            .iter()
            .filter(|e| !e.expr.trim().is_empty())
            .map(|e| {
                Ok(Cut {
                    f: read(&e.expr)?,
                    direction: e.direction,
                    stop: e.stop,
                })
            })
            .collect::<Result<_, Msg>>()?;
        let p = &sim.poincare;
        let section = match sim.view {
            SimView::Poincare if p.expr.trim().is_empty() => return Err(S::NoSection.into()),
            SimView::Poincare => Some(Cut {
                f: read(&p.expr)?,
                direction: p.direction,
                stop: false,
            }),
            _ => None,
        };
        Ok(Cuts { events, section })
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
    /// Lugar del primer término de la órbita.
    pub first: i64,
    pub cycle: Vec<f64>,
    /// Mayor exponente de Lyapunov según el parámetro.
    pub lyapunov: Curve,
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

/// Sección propuesta para un sistema: una vez por periodo si hay una fuerza
/// periódica; si no, el valor medio del último estado.
pub fn suggest_section(s: &OdeSystem, tracks: &[Track]) -> (String, Crossing) {
    for e in &s.rhs {
        let phase = RefCell::new(None);
        e.any(&|x| {
            let Expr::Fn(Func::Sin | Func::Cos, a) = x else {
                return false;
            };
            let steady = a[0].has_var("t")
                && !s.states.iter().any(|v| a[0].has_var(v))
                && calculus::diff(&a[0], "t", 1).is_ok_and(|d| !d.has_var("t"));
            if steady {
                *phase.borrow_mut() = Some(a[0].clone());
            }
            steady
        });
        if let Some(p) = phase.into_inner() {
            let half = Expr::Mul(vec![Expr::Num(Num::ratio(1, 2)), p]);
            let text = mathaxis_core::print::to_text(&simplify(&half).into_expr(), false);
            return (format!("sin({text})"), Crossing::Both);
        }
    }
    let k = s.states.len() - 1;
    let range = tracks
        .iter()
        .flat_map(|t| t.series(k))
        .filter(|x| x.is_finite())
        .fold((f64::MAX, f64::MIN), |r, x| (r.0.min(x), r.1.max(x)));
    let mid = if range.0 < range.1 && k >= 2 {
        fmt_sig((range.0 + range.1) / 2.0, 2)
    } else {
        "0".into()
    };
    (format!("{} = {mid}", s.states[k]), Crossing::Up)
}

/// Resuelve un sistema con su configuración.
pub fn run(
    src: &Source,
    sim: &Simulation,
    cuts: &Cuts,
    val: &(dyn Fn(&str) -> Option<f64> + Sync),
    ctl: &Control,
) -> Result<Run, Msg> {
    let y = &sim.study;
    let swept = sim.view.is_study() && !y.param.is_empty();
    let range = |count: u32| Sweep {
        from: y.from,
        to: y.to,
        count: count as usize,
    };
    let mut out = Run {
        states: src.states(),
        first: src.first(),
        ..Default::default()
    };
    match src {
        Source::Pde(_) => return Err(S::PdeOwn.into()),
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
            if swept && sim.view == SimView::Lyapunov {
                let d = lyapunov::map_derivative(&m.var, &m.rhs)?;
                out.lyapunov =
                    lyapunov::map_sweep(&b, &d.bind(val), &y.param, &range(y.count), x0, ctl);
            } else if swept {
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
        Source::Terms(s) => {
            let n = (sim.duration as usize).clamp(2, 5000);
            out.orbit = terms(s, val, n)?;
        }
        Source::Ode(s) => {
            let sys = System::new(s)?;
            let mut coords: Vec<&str> = s.states.iter().map(|v| &**v).collect();
            coords.push("t");
            let compile = |c: &Cut| Program::one(&c.f, &coords);
            let probe = |p, c: &Cut| Probe {
                g: Program::bind(p, val),
                direction: c.direction,
                stop: c.stop,
            };
            let progs = cuts
                .events
                .iter()
                .map(compile)
                .collect::<Result<Vec<_>, _>>()?;
            let events = progs.iter().zip(&cuts.events);
            let b = sys
                .bind(val)
                .watch(events.map(|(p, c)| probe(p, c)).collect());
            let (t0, y0) = ode::initial(s, val)?;
            if swept && sim.view == SimView::Lyapunov {
                let r = range(y.count);
                out.lyapunov = lyapunov::ode_sweep(&b, &y.param, &r, (t0, &y0), sim, ctl);
                return Ok(out);
            }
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
            if let Some(c) = &cuts.section {
                let g = compile(c)?;
                let cut = probe(&g, c);
                let p = &sim.poincare;
                let starts: Vec<_> = starts.collect();
                out.tracks = starts
                    .par_iter()
                    .map(|s| {
                        maps::poincare(&b, t0, s, &cut, p.transient, p.keep as usize, sim, ctl)
                    })
                    .collect();
                return Ok(out);
            }
            for s in starts {
                out.tracks.push(ode::track(&b, t0, &s, sim, ctl));
            }
        }
    }
    Ok(out)
}

/// Exponentes de Lyapunov de un sistema desde sus condiciones iniciales.
pub fn exponents(
    src: &Source,
    sim: &Simulation,
    val: &(dyn Fn(&str) -> Option<f64> + Sync),
    effort: Effort,
    ctl: &Control,
) -> Result<Exponents, Msg> {
    match src {
        Source::Terms(_) => Err(S::WhyTerms.into()),
        Source::Pde(_) => Err(S::PdeOwn.into()),
        Source::Map(m) => {
            let f = maps::compile_map(&m.var, &m.rhs)?;
            let d = lyapunov::map_derivative(&m.var, &m.rhs)?;
            let x0 = match &m.start {
                Some(e) => eval_const(e, val)?,
                None => 0.5,
            };
            lyapunov::map_exponent(&f.bind(val), &d.bind(val), x0, effort.skip, effort.steps)
        }
        Source::Ode(s) => {
            let sys = System::new(s)?;
            let (t0, y0) = ode::initial(s, val)?;
            lyapunov::exponents(&sys.bind(val), t0, &y0, sim, effort, ctl)
        }
    }
}

impl Run {
    /// Sucesos de todas las trayectorias, en columnas.
    pub fn events(&self, key: &str) -> Table {
        let mut t = Table::new(key, &["run", "event", "t"]);
        t.columns.extend(self.states.iter().cloned());
        for (k, track) in self.tracks.iter().enumerate() {
            for h in &track.hits {
                let mut row = vec![(k + 1) as f64, (h.event + 1) as f64, h.t];
                row.extend(&h.y);
                t.rows.push(row);
            }
        }
        t
    }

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
        if sim.view == SimView::Lyapunov && !r.lyapunov.is_empty() {
            let mut t = Table::new(key, &[&y.param, "lyapunov"]);
            let row = |(p, l): &(f64, Option<f64>)| vec![*p, l.unwrap_or(f64::NAN)];
            t.rows = r.lyapunov.iter().map(row).collect();
            return t;
        }
        if !r.orbit.is_empty() {
            let mut t = Table::new(key, &["n", &r.states[0]]);
            t.rows = r
                .orbit
                .iter()
                .enumerate()
                .map(|(n, x)| vec![(r.first + n as i64) as f64, *x])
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
