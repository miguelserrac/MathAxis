//! Mapas discretos, diagramas de bifurcación y barridos de parámetros.

use crate::{
    control::Control,
    ode::{drive, track, Finder, Flow, Probe, Step, Stop, Track},
};
use mathaxis_core::{
    document::Simulation,
    expr::Expr,
    program::{Bound, Program},
    strings::Msg,
};
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Órbita de `x → f(x)` desde `x0`, incluido el punto de partida.
pub fn orbit(b: &Bound, x0: f64, n: usize) -> Vec<f64> {
    let mut ev = b.evaluator();
    let mut x = x0;
    let mut out = vec![x0];
    for _ in 0..n {
        x = ev.at(&[x]);
        out.push(x);
        if !x.is_finite() || x.abs() > 1e12 {
            break;
        }
    }
    out
}

/// Ciclo atractor alcanzado desde `x0`, ordenado; vacío si no es periódico
/// (periodo máximo 64).
pub fn cycle(b: &Bound, x0: f64) -> Vec<f64> {
    let mut ev = b.evaluator();
    let mut x = x0;
    for _ in 0..200_000 {
        x = ev.at(&[x]);
        if !x.is_finite() || x.abs() > 1e12 {
            return Vec::new();
        }
    }
    let start = x;
    let mut pts = vec![x];
    for _ in 0..64 {
        x = ev.at(&[x]);
        if (x - start).abs() <= 1e-10 * (1.0 + start.abs()) {
            pts.sort_by(f64::total_cmp);
            return pts;
        }
        pts.push(x);
    }
    Vec::new()
}

/// Puntos de un diagrama: valor del parámetro y valor visitado.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diagram {
    pub points: Vec<[f32; 2]>,
    /// Valores del parámetro cuya solución diverge o no existe.
    pub diverged: usize,
    pub partial: bool,
}

pub struct Sweep {
    pub from: f64,
    pub to: f64,
    /// Valores del parámetro.
    pub count: usize,
}

impl Sweep {
    pub fn at(&self, i: usize) -> f64 {
        let n = self.count.max(2) - 1;
        self.from + (self.to - self.from) * i as f64 / n as f64
    }
}

fn collect(sweep: &Sweep, ctl: &Control, one: impl Fn(f64) -> Option<Vec<f64>> + Sync) -> Diagram {
    let done = AtomicUsize::new(0);
    let cols: Vec<Option<(f64, Option<Vec<f64>>)>> = (0..sweep.count)
        .into_par_iter()
        .map(|i| {
            if ctl.is_cancelled() {
                return None;
            }
            let p = sweep.at(i);
            let v = one(p);
            let k = done.fetch_add(1, Ordering::Relaxed) + 1;
            ctl.set_progress(k as f64 / sweep.count as f64);
            Some((p, v))
        })
        .collect();
    let mut d = Diagram {
        partial: ctl.is_cancelled(),
        ..Default::default()
    };
    for (p, v) in cols.into_iter().flatten() {
        match v {
            Some(v) => d.points.extend(v.iter().map(|y| [p as f32, *y as f32])),
            None => d.diverged += 1,
        }
    }
    d
}

/// Sustituye el valor de un parámetro del programa.
pub(crate) fn with_param<'a>(b: &Bound<'a>, name: &str, x: f64) -> Bound<'a> {
    let mut b = b.clone();
    if let Some(k) = b.prog.params.iter().position(|p| **p == *name) {
        b.params[k] = x;
    }
    b
}

/// Diagrama de bifurcación de un mapa: se descartan `transient` iteraciones y
/// se dibujan las `keep` siguientes.
pub fn map_bifurcation(
    b: &Bound,
    param: &str,
    sweep: &Sweep,
    x0: f64,
    transient: usize,
    keep: usize,
    ctl: &Control,
) -> Diagram {
    collect(sweep, ctl, |p| {
        let b = with_param(b, param, p);
        let mut ev = b.evaluator();
        let mut x = x0;
        for _ in 0..transient {
            x = ev.at(&[x]);
            if !x.is_finite() || x.abs() > 1e12 {
                return None;
            }
        }
        let mut out: Vec<f64> = Vec::with_capacity(keep);
        for _ in 0..keep {
            x = ev.at(&[x]);
            if !x.is_finite() || x.abs() > 1e12 {
                return None;
            }
            out.push(x);
        }
        // Un ciclo corto repite los mismos puntos.
        out.sort_by(f64::total_cmp);
        out.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * (1.0 + b.abs()));
        Some(out)
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section {
    /// Máximos locales del estado observado.
    Maxima,
    /// Valor del estado observado cuando el estado `state` cruza `level` subiendo.
    Poincare { state: usize, level: f64 },
}

/// Valores del estado `observe` en la sección elegida a partir de `t0 + transient`.
#[allow(clippy::too_many_arguments)]
pub fn section(
    b: &Flow,
    t0: f64,
    y0: &[f64],
    observe: usize,
    kind: Section,
    transient: f64,
    keep: usize,
    cfg: &Simulation,
    ctl: &Control,
) -> Option<Vec<f64>> {
    let mut out = Vec::new();
    let end = t0 + transient + cfg.duration;
    // Función que cambia de signo en la sección, sobre el polinomio del paso.
    let g = |s: &Step, t: f64| match kind {
        Section::Maxima => {
            let h = (s.t1 - s.t0) * 1e-4;
            let (a, b) = ((t - h).max(s.t0), (t + h).min(s.t1));
            -(s.at(b, observe) - s.at(a, observe))
        }
        Section::Poincare { state, level } => s.at(t, state) - level,
    };
    let rep = drive(b, t0, y0, end, cfg, ctl, &mut |s| {
        if s.t0 < t0 + transient {
            return true;
        }
        // Cuatro tramos por paso: un paso largo puede contener más de un cruce.
        const PARTS: usize = 4;
        let at = |i: usize| s.t0 + (s.t1 - s.t0) * i as f64 / PARTS as f64;
        for i in 0..PARTS {
            let (mut l, mut r) = (at(i), at(i + 1));
            if !(g(s, l) < 0.0 && g(s, r) >= 0.0) {
                continue;
            }
            for _ in 0..50 {
                let m = 0.5 * (l + r);
                if g(s, m) < 0.0 {
                    l = m;
                } else {
                    r = m;
                }
            }
            out.push(s.at(r, observe));
        }
        out.len() < keep
    });
    matches!(rep.stop, Stop::End | Stop::Cancelled).then_some(out)
}

/// Puntos en los que la solución cruza una sección de Poincaré, tras descartar
/// `transient` unidades de tiempo. Se detiene con `keep` puntos o cuando pasa
/// mucho tiempo sin cruzarla.
#[allow(clippy::too_many_arguments)]
pub fn poincare(
    b: &Flow,
    t0: f64,
    y0: &[f64],
    cut: &Probe,
    transient: f64,
    keep: usize,
    cfg: &Simulation,
    ctl: &Control,
) -> Track {
    let n = y0.len();
    let mut out = Track {
        n,
        ..Default::default()
    };
    let start = t0 + transient;
    let patience = 10.0 * cfg.duration.max(10.0);
    let mut seen = start;
    let mut finder = Finder::new(cut, n);
    let mut found = Vec::new();
    let rep = drive(b, t0, y0, start + 1e6, cfg, ctl, &mut |s| {
        if s.t1 < start {
            return true;
        }
        found.clear();
        finder.find(s, &mut found);
        for (t, _) in found.iter().filter(|h| h.0 >= start) {
            if out.len() < keep {
                out.push(*t, (0..n).map(|k| s.at(*t, k)));
            }
            seen = *t;
        }
        ctl.set_progress(out.len() as f64 / keep as f64);
        out.len() < keep && s.t1 - seen < patience
    });
    out.stop = rep.stop;
    out.stiff = rep.stiff;
    out.switched = rep.switched;
    out.steps = rep.steps;
    out.rejected = rep.rejected;
    out
}

/// Diagrama de bifurcación de un sistema de ecuaciones diferenciales.
#[allow(clippy::too_many_arguments)]
pub fn ode_bifurcation(
    b: &Flow,
    param: &str,
    sweep: &Sweep,
    t0: f64,
    y0: &[f64],
    observe: usize,
    kind: Section,
    transient: f64,
    keep: usize,
    cfg: &Simulation,
    ctl: &Control,
) -> Diagram {
    collect(sweep, ctl, |p| {
        let b = b.with_param(param, p);
        let mut v = section(&b, t0, y0, observe, kind, transient, keep, cfg, ctl)?;
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() <= 1e-7 * (1.0 + b.abs()));
        Some(v)
    })
}

/// Una trayectoria por cada valor del parámetro.
pub fn sweep(
    b: &Flow,
    param: &str,
    sweep: &Sweep,
    t0: f64,
    y0: &[f64],
    cfg: &Simulation,
    ctl: &Control,
) -> Vec<(f64, Track)> {
    let done = AtomicUsize::new(0);
    (0..sweep.count)
        .into_par_iter()
        .filter_map(|i| {
            if ctl.is_cancelled() {
                return None;
            }
            let p = sweep.at(i);
            let inner = ctl.clone();
            let t = track(&b.with_param(param, p), t0, y0, cfg, &inner);
            let k = done.fetch_add(1, Ordering::Relaxed) + 1;
            ctl.set_progress(k as f64 / sweep.count as f64);
            Some((p, t))
        })
        .collect()
}

/// Compila un mapa de una variable.
pub fn compile_map(var: &str, rhs: &Expr) -> Result<Program, Msg> {
    Program::one(rhs, &[var])
}
