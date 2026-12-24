//! Resultados de un sistema dinámico y su dibujo.

pub use mathaxis_numeric::system::{
    axes, run, suggest_section, Cuts, MapSystem, Run, Source, MAX_TRACKS,
};

use crate::pieces::{value, Piece, Prim, Tone, Values, P3};
use mathaxis_core::{
    document::{Dash, Mechanism, Simulation},
    model::OdeSystem,
    program::Program,
    strings::Msg,
};
use mathaxis_geometry::{
    field::{self, Field},
    implicit2::{self, Lattice},
};
use mathaxis_numeric::{
    maps,
    ode::{Hit, System, Track},
    phase::{self, Equilibria, Stability},
    Control,
};
use std::sync::Arc;

/// Color de la trayectoria `i`: la primera lleva el de la fila.
pub fn tone(i: usize) -> Tone {
    if i == 0 {
        Tone::Own
    } else {
        Tone::Palette(i + 1)
    }
}

/// Posición de un punto del estado en los ejes elegidos.
pub fn place(ax: &[usize], s: &[f64]) -> P3 {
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

/// Sucesos marcados sobre las trayectorias ya recorridas en el instante `time`.
pub fn event_marks(
    tracks: &[Track],
    time: Option<f64>,
    at: &dyn Fn(&Hit) -> Vec<P3>,
) -> Option<Piece> {
    let seen = |h: &&Hit| time.is_none_or(|t| h.t <= t);
    let v: Vec<P3> = tracks
        .iter()
        .flat_map(|t| t.hits.iter().filter(seen).flat_map(at))
        .filter(|p| p.iter().all(|x| x.is_finite()))
        .collect();
    let width = if v.len() > 200 { 2.0 } else { 3.6 };
    (!v.is_empty()).then(|| {
        Piece::new(Prim::Cloud(Arc::new(v)))
            .tone(Tone::Palette(5))
            .width(width)
    })
}

/// Cortes con la sección de Poincaré, una nube por trayectoria.
pub fn sections(tracks: &[Track], ax: &[usize]) -> Vec<Piece> {
    let cloud = |(i, t): (usize, &Track)| {
        let v = (0..t.len()).map(|k| place(ax, t.state(k))).collect();
        Piece::new(Prim::Cloud(Arc::new(v))).tone(tone(i))
    };
    tracks.iter().enumerate().map(cloud).collect()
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

/// Mayor exponente de Lyapunov según el parámetro, con el cero marcado: por
/// encima hay caos.
pub fn exponent_curve(list: &[(f64, Option<f64>)]) -> Vec<Piece> {
    let (Some(a), Some(b)) = (list.first(), list.last()) else {
        return Vec::new();
    };
    let zero = Piece::new(Prim::Line(vec![[a.0, 0.0, 0.0], [b.0, 0.0, 0.0]]));
    let mut out = vec![zero.tone(Tone::Muted).width(0.5)];
    for part in list.split(|p| p.1.is_none()).filter(|p| p.len() > 1) {
        let line = part.iter().map(|p| [p.0, p.1.unwrap_or(0.0), 0.0]);
        out.push(Piece::new(Prim::Line(line.collect())).width(0.6));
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
pub fn orbit_series(orbit: &[f64], first: i64) -> Vec<Piece> {
    let line: Vec<P3> = orbit
        .iter()
        .enumerate()
        .map(|(i, x)| [(first + i as i64) as f64, *x, 0.0])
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
    let b = sys.bind(&val).f;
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

/// Longitudes de las barras de un mecanismo, desde el pivote.
fn rods(kind: Mechanism, v: &Values) -> Vec<f64> {
    let len = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| v.get(*n))
            .copied()
            .filter(|x| *x > 0.0)
            .unwrap_or(1.0)
    };
    match kind {
        Mechanism::None => Vec::new(),
        Mechanism::Pendulum => vec![len(&["L", "l"])],
        Mechanism::DoublePendulum => vec![
            len(&["L_1", "L1", "l_1", "L"]),
            len(&["L_2", "L2", "l_2", "L"]),
        ],
    }
}

/// Distancia máxima al pivote: lo que hay que ver siempre.
pub fn reach(kind: Mechanism, v: &Values) -> f64 {
    rods(kind, v).iter().sum()
}

/// Barras y masas de un péndulo en el instante dado, en metros.
pub fn mechanism(kind: Mechanism, s: &[f64], v: &Values) -> Vec<Piece> {
    let len = rods(kind, v);
    let (mut at, mut bars) = ([0.0; 3], Vec::new());
    let mut add = |l: f64, a: f64| {
        let b = [at[0] + l * a.sin(), at[1] - l * a.cos(), 0.0];
        bars.push((at, b));
        at = b;
    };
    match kind {
        Mechanism::None => return Vec::new(),
        Mechanism::Pendulum if !s.is_empty() => add(len[0], s[0]),
        Mechanism::DoublePendulum if s.len() >= 4 => {
            add(len[0], s[0]);
            add(len[1], s[2]);
        }
        _ => return Vec::new(),
    }
    let mut out = vec![Piece::new(Prim::Point([0.0; 3])).tone(Tone::Muted)];
    for (a, b) in bars {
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
