//! Resultados de un sistema dinámico y su dibujo.

use crate::pieces::{value, Piece, Prim, Tone, Values, P3};
use mathaxis_core::{
    document::{Dash, Mechanism, SectionKind, SimView, Simulation},
    expr::{Expr, Sym},
    model::OdeSystem,
    program::{eval_const, Program},
    strings::Msg,
};
use mathaxis_geometry::{
    field::{self, Field},
    implicit2::{self, Lattice},
};
use mathaxis_numeric::{
    maps::{self, Diagram, Section, Sweep},
    ode::{self, System, Track},
    phase::{self, Equilibria, Stability},
    Control,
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

pub fn run(src: &Source, sim: &Simulation, v: &Values, ctl: &Control) -> Result<Run, Msg> {
    let val = value(v);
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
            let b = p.bind(&val);
            let x0 = match &m.start {
                Some(e) => eval_const(e, &val)?,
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
            let b = maps::bind(&sys, &val);
            let (t0, y0) = ode::initial(s, &val)?;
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

/// Color de la trayectoria `i`: la primera lleva el de la fila.
pub fn tone(i: usize) -> Tone {
    if i == 0 {
        Tone::Own
    } else {
        Tone::Palette(i + 1)
    }
}

/// Posición de un punto del estado en los ejes elegidos.
fn place(ax: &[usize], s: &[f64]) -> P3 {
    let mut p = [0.0; 3];
    for (p, k) in p.iter_mut().zip(ax) {
        *p = s[*k];
    }
    p
}

/// Trayectorias hasta el instante `time`, con la estela configurada.
pub fn orbits(tracks: &[Track], sim: &Simulation, ax: &[usize], time: Option<f64>) -> Vec<Piece> {
    let mut out = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let end = time.map_or(t.len(), |x| t.t.partition_point(|v| *v <= x));
        let from = match time {
            Some(x) if sim.trail > 0.0 => t.t.partition_point(|v| *v < x - sim.trail),
            _ => 0,
        };
        let mut line: Vec<P3> = (from..end).map(|k| place(ax, t.state(k))).collect();
        let head = match time {
            Some(x) => t.sample(x.min(*t.t.last().unwrap_or(&0.0))),
            None if !t.is_empty() => t.state(t.len() - 1).to_vec(),
            None => continue,
        };
        let head = place(ax, &head);
        line.push(head);
        line.retain(|p| p.iter().all(|x| x.is_finite()));
        if line.len() > 1 {
            out.push(Piece::new(Prim::Line(line)).tone(tone(i)).width(0.7));
        }
        if time.is_some() {
            out.push(Piece::new(Prim::Point(head)).tone(tone(i)));
        } else if !t.is_empty() {
            out.push(Piece::new(Prim::Point(place(ax, t.state(0)))).tone(tone(i)));
        }
    }
    out
}

/// Series temporales: `t` en horizontal y cada estado en vertical.
pub fn series(tracks: &[Track], time: Option<f64>) -> Vec<Piece> {
    let mut out = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        for k in 0..t.n {
            let line = (0..t.len())
                .map(|j| [t.t[j], t.state(j)[k], 0.0])
                .filter(|p| p[1].is_finite())
                .collect();
            let mut p = Piece::new(Prim::Line(line)).tone(tone(k)).width(0.75);
            if i > 0 {
                p = p.alpha(0.45);
            }
            out.push(p);
            if let Some(x) = time {
                let s = t.sample(x);
                if let Some(y) = s.get(k).filter(|y| y.is_finite()) {
                    out.push(Piece::new(Prim::Point([x, *y, 0.0])).tone(tone(k)));
                }
            }
        }
    }
    out
}

/// Diagrama de telaraña de un mapa: la función, la diagonal y la órbita.
pub fn cobweb(m: &MapSystem, orbit: &[f64], v: &Values, x: [f64; 2]) -> Result<Vec<Piece>, Msg> {
    let p = maps::compile_map(&m.var, &m.rhs)?;
    let b = p.bind(&value(v));
    let mut ev = b.evaluator();
    let n = 800;
    let mut out = vec![
        Piece::new(Prim::Line(vec![[x[0], x[0], 0.0], [x[1], x[1], 0.0]]))
            .tone(Tone::Muted)
            .width(0.5),
    ];
    let mut line: Vec<P3> = Vec::new();
    for i in 0..=n {
        let u = x[0] + (x[1] - x[0]) * i as f64 / n as f64;
        let y = ev.at(&[u]);
        if y.is_finite() {
            line.push([u, y, 0.0]);
        }
    }
    out.push(Piece::new(Prim::Line(line)));
    let mut web = Vec::new();
    for w in orbit.windows(2) {
        web.push([w[0], w[0], 0.0]);
        web.push([w[0], w[1], 0.0]);
    }
    out.push(
        Piece::new(Prim::Line(web))
            .tone(Tone::Palette(2))
            .width(0.45)
            .alpha(0.8),
    );
    Ok(out)
}

/// Valores de la órbita de un mapa frente al número de iteración.
pub fn orbit_series(orbit: &[f64]) -> Vec<Piece> {
    let line: Vec<P3> = orbit
        .iter()
        .enumerate()
        .map(|(i, x)| [i as f64, *x, 0.0])
        .collect();
    let mut out = vec![Piece::new(Prim::Line(line.clone())).width(0.45).alpha(0.6)];
    if line.len() <= 400 {
        out.extend(
            line.into_iter()
                .map(|p| Piece::new(Prim::Point(p)).width(0.5)),
        );
    }
    out
}

/// Retrato de fases en la ventana visible.
#[derive(Clone, Debug, Default)]
pub struct Portrait {
    pub pieces: Vec<Piece>,
    pub equilibria: Equilibria,
    pub autonomous: bool,
}

/// Símbolo con el que se dibuja cada equilibrio: relleno si es estable.
pub fn is_stable(s: Stability) -> bool {
    matches!(s, Stability::StableNode | Stability::StableFocus)
}

/// Campo de direcciones, nulclinas y equilibrios de un sistema de dos estados.
pub fn portrait(
    s: &OdeSystem,
    sim: &Simulation,
    v: &Values,
    window: [[f64; 2]; 2],
    px: [f64; 2],
    ctl: &Control,
) -> Result<Portrait, Msg> {
    let sys = System::new(s)?;
    let val = value(v);
    let b = maps::bind(&sys, &val);
    let mut out = Portrait {
        autonomous: !s.rhs.iter().any(|e| e.has_var("t")),
        ..Default::default()
    };
    if s.states.len() != 2 {
        return Ok(out);
    }
    let range = [window[0], window[1], [0.0, 0.0]];
    if sim.direction_field {
        let mut f = Field {
            ev: b.evaluator(),
            dim: 2,
            t: v.get("t").copied().unwrap_or(0.0),
        };
        out.pieces
            .extend(field::arrows(&mut f, &range, 24).into_iter().map(|a| {
                let tip = std::array::from_fn(|k| a.at[k] + a.dir[k]);
                Piece::new(Prim::Arrow(a.at, tip))
                    .tone(Tone::Muted)
                    .width(0.45)
                    .alpha(0.3 + 0.4 * a.strength as f32)
            }));
    }
    if sim.nullclines && out.autonomous {
        let (x, y) = (&*s.states[0], &*s.states[1]);
        let w = ((window[0][1] - window[0][0]) / px[0]).max((window[1][1] - window[1][0]) / px[1]);
        let lat = Lattice::new(window[0], window[1], w, 5.0);
        for (k, f) in s.rhs.iter().enumerate() {
            let p = Program::one(f, &[x, y])?;
            for l in implicit2::contours(&p.bind(&val), &lat, &[0.0]).remove_first() {
                let l = l.into_iter().map(|p| [p[0], p[1], 0.0]).collect();
                out.pieces.push(
                    Piece::new(Prim::Line(l))
                        .tone(Tone::Palette(2 + k))
                        .width(0.6)
                        .dash(Dash::Dashed),
                );
            }
        }
    }
    if sim.equilibria {
        out.equilibria = phase::equilibria(s, &window, &val, ctl)?;
    }
    Ok(out)
}

trait First<T> {
    fn remove_first(self) -> T;
}
impl<T: Default> First<T> for Vec<T> {
    fn remove_first(mut self) -> T {
        if self.is_empty() {
            T::default()
        } else {
            self.swap_remove(0)
        }
    }
}

/// Barras y masas de un péndulo en el instante dado, en metros.
pub fn mechanism(kind: Mechanism, s: &[f64], v: &Values) -> Vec<Piece> {
    let len = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| v.get(*n))
            .copied()
            .filter(|x| *x > 0.0)
            .unwrap_or(1.0)
    };
    let (mut at, mut rods) = ([0.0; 3], Vec::new());
    let mut add = |l: f64, a: f64| {
        let b = [at[0] + l * a.sin(), at[1] - l * a.cos(), 0.0];
        rods.push((at, b));
        at = b;
    };
    match kind {
        Mechanism::None => return Vec::new(),
        Mechanism::Pendulum if !s.is_empty() => add(len(&["L", "l"]), s[0]),
        Mechanism::DoublePendulum if s.len() >= 4 => {
            add(len(&["L_1", "L1", "l_1", "L"]), s[0]);
            add(len(&["L_2", "L2", "l_2", "L"]), s[2]);
        }
        _ => return Vec::new(),
    }
    let mut out = vec![Piece::new(Prim::Point([0.0; 3])).tone(Tone::Muted)];
    for (a, b) in rods {
        out.push(
            Piece::new(Prim::Line(vec![a, b]))
                .tone(Tone::Muted)
                .width(1.3),
        );
        out.push(Piece::new(Prim::Point(b)).width(2.0));
    }
    out
}

/// Recorrido de la masa final de un mecanismo.
pub fn mechanism_trace(
    kind: Mechanism,
    t: &Track,
    v: &Values,
    time: f64,
    trail: f64,
) -> Option<Piece> {
    let end = t.t.partition_point(|x| *x <= time);
    let span = if trail > 0.0 { trail } else { 6.0 };
    let from = t.t.partition_point(|x| *x < time - span);
    let line: Vec<P3> = (from..end)
        .filter_map(|i| match mechanism(kind, t.state(i), v).pop()?.prim {
            Prim::Point(p) => Some(p),
            _ => None,
        })
        .collect();
    (line.len() > 1).then(|| Piece::new(Prim::Line(line)).width(0.6).alpha(0.7))
}
