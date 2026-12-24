//! Geometría de cada fila como piezas sencillas (líneas, áreas, puntos y
//! flechas), válidas para el plano y para el espacio.

use mathaxis_core::{
    document::{Dash, Style},
    expr::{CmpOp, Cond, Expr, OpKind},
    matrix::Mat,
    model::{calc_view, Calc, Curve, Dom, Kind, SurfaceForm},
    program::{eval_const, Program},
    strings::Msg,
};
use mathaxis_geometry::{
    curve::{self, CurveProgram, Metric},
    field::{self, Field},
    implicit2::{self, Lattice},
    ticks,
};
use mathaxis_numeric::{linalg, Control};
use std::{collections::HashMap, f64::consts::TAU, sync::Arc};

pub mod data;
mod figures;
mod study;
pub use data::{members, SOLIDS};
pub use figures::anchors;

pub type P3 = [f64; 3];
pub type Values = Arc<HashMap<String, f64>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// Color de la fila.
    Own,
    /// Gris de apoyo.
    Muted,
    /// El del texto, para lo que va sobre una imagen.
    Ink,
    /// Color de la paleta.
    Palette(usize),
    /// Degradado de 0 a 1.
    Ramp(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Line(Vec<P3>),
    /// Triángulos.
    Fill(Vec<P3>, Vec<[u32; 3]>),
    Point(P3),
    Arrow(P3, P3),
    Label(P3, String),
    /// Nombre junto a un punto, desplazado para no taparlo.
    Name(P3, String),
    /// Nube de puntos de un píxel.
    Dots(Arc<Vec<[f32; 2]>>),
    /// Nube de puntos en el plano o en el espacio.
    Cloud(Arc<Vec<P3>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub prim: Prim,
    pub tone: Tone,
    /// Factor sobre el grosor de la fila.
    pub width: f32,
    pub dash: Option<Dash>,
    pub alpha: f32,
    /// Parte finita de un objeto infinito: no se desvanece con él.
    pub whole: bool,
}

impl Piece {
    pub fn new(prim: Prim) -> Piece {
        Piece {
            prim,
            tone: Tone::Own,
            width: 1.0,
            dash: None,
            alpha: 1.0,
            whole: false,
        }
    }
    pub fn tone(mut self, t: Tone) -> Piece {
        self.tone = t;
        self
    }
    pub fn width(mut self, w: f32) -> Piece {
        self.width = w;
        self
    }
    pub fn dash(mut self, d: Dash) -> Piece {
        self.dash = Some(d);
        self
    }
    pub fn alpha(mut self, a: f32) -> Piece {
        self.alpha = a;
        self
    }
    pub fn whole(mut self) -> Piece {
        self.whole = true;
        self
    }
}

/// Zona que se dibuja y tamaño de un píxel en cada eje.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub range: [[f64; 2]; 3],
    pub px: P3,
    /// Se dibuja en el espacio.
    pub solid: bool,
    /// Sin caja: nada finito se limita a `range`.
    pub open: bool,
    /// Alturas que reparten las curvas de nivel de una superficie.
    pub heights: [f64; 2],
}

impl Window {
    /// Tamaño de la ventana de cálculo del plano respecto a la visible.
    pub const MARGIN: f64 = 1.8;
}

impl Window {
    fn metric(&self) -> Metric {
        // Margen vertical: una curva que sale y vuelve no pierde su punta.
        let m = |[a, b]: [f64; 2]| [a - 0.5 * (b - a), b + 0.5 * (b - a)];
        Metric {
            scale: self.px,
            window: self.range.map(m),
        }
    }

    fn lattice(&self, size: f64) -> Lattice {
        let [x, y, _] = self.range;
        let pixels = ((x[1] - x[0]) / self.px[0]).max((y[1] - y[0]) / self.px[1]);
        Lattice::new(x, y, pixels, size)
    }

    fn radius(&self) -> f64 {
        let m = |r: [f64; 2]| r[0].abs().max(r[1].abs());
        m(self.range[0]).hypot(m(self.range[1]))
    }
}

pub fn value(v: &Values) -> impl Fn(&str) -> Option<f64> + '_ {
    move |n| v.get(n).copied()
}

type Res = Result<Vec<Piece>, Msg>;

/// Curva como líneas, con el intervalo que le corresponde en la ventana o el
/// que ha elegido el usuario.
fn curve_lines(c: &Curve, own: &Style, v: &Values, w: &Window) -> Result<Vec<Vec<P3>>, Msg> {
    let value = value(v);
    let (lo, hi) = match c {
        Curve::Y(_) => (w.range[0][0], w.range[0][1]),
        Curve::X(_) => (w.range[1][0], w.range[1][1]),
        // Doce vueltas: las rosas de período largo salen completas.
        Curve::R(e) => {
            let turns = if periodic(e, &value) { 1.0 } else { 12.0 };
            (0.0, turns * TAU)
        }
        Curve::Theta(_) => (0.0, w.radius()),
        Curve::Param { lo, hi, .. } => (eval_const(lo, &value)?, eval_const(hi, &value)?),
    };
    let name = match c {
        Curve::Y(_) => "x",
        Curve::X(_) => "y",
        Curve::R(_) => "θ",
        Curve::Theta(_) => "r",
        Curve::Param { var, .. } => var,
    };
    let (lo, hi) = match own.domain.get(name) {
        // En una recta infinita basta con la parte que se ve.
        Some([a, b]) if matches!(c, Curve::Y(_) | Curve::X(_)) => (lo.max(*a), hi.min(*b)),
        Some([a, b]) => (*a, *b),
        None => (lo, hi),
    };
    if lo >= hi {
        return Ok(Vec::new());
    }
    let p = CurveProgram::new(c)?;
    let n = match c {
        Curve::R(_) => (400.0 * (hi - lo) / TAU).min(2400.0) as usize,
        Curve::Param { .. } => 600,
        _ => ((hi - lo) / w.px[0].min(w.px[1]) / 2.0).clamp(200.0, 2400.0) as usize,
    };
    let b = p.prog.bind(&value);
    let mut m = w.metric();
    if p.dim == 3 || w.open {
        // En el espacio no se descarta lo que queda fuera.
        m.window = [[f64::NEG_INFINITY, f64::INFINITY]; 3];
    }
    Ok(curve::sample(&b, p.dim, lo, hi, n, &m))
}

/// La función polar repite sus valores a cada vuelta.
fn periodic(e: &Expr, value: &dyn Fn(&str) -> Option<f64>) -> bool {
    let Ok(p) = Program::one(e, &["θ"]) else {
        return false;
    };
    let b = p.bind(value);
    let mut ev = b.evaluator();
    (0..64).all(|i| {
        let t = 0.05 + i as f64 * 0.0973;
        let (a, b) = (ev.at(&[t]), ev.at(&[t + TAU]));
        (a.is_nan() && b.is_nan()) || (a - b).abs() <= 1e-9 * (1.0 + a.abs())
    })
}

/// Diferencias que deben ser positivas para cumplir las condiciones.
fn margins(conds: &[Cond]) -> Vec<Expr> {
    conds
        .iter()
        .map(|c| match c.op {
            CmpOp::Lt | CmpOp::Le => c.rhs.clone().sub(c.lhs.clone()),
            _ => c.lhs.clone().sub(c.rhs.clone()),
        })
        .collect()
}

/// Curva `f = 0` limitada a donde se cumplen `only`.
fn zero_set(f: &Expr, only: &[Cond], v: &Values, w: &Window) -> Result<Vec<Vec<P3>>, Msg> {
    let value = value(v);
    let p = Program::one(f, &["x", "y"])?;
    let mut l = implicit2::contours(&p.bind(&value), &w.lattice(5.0), &[0.0]);
    let mut lines = l.pop().unwrap_or_default();
    if !only.is_empty() {
        let one = mathaxis_render::scene::restricted(&Expr::int(1), only);
        let p = Program::one(&one, &["x", "y"])?;
        lines = implicit2::clip(lines, &p.bind(&value));
    }
    Ok(flat(lines, 0.0))
}

fn flat(lines: Vec<Vec<[f64; 2]>>, z: f64) -> Vec<Vec<P3>> {
    lines
        .into_iter()
        .map(|l| l.into_iter().map(|p| [p[0], p[1], z]).collect())
        .collect()
}

fn lines(v: Vec<Vec<P3>>) -> Vec<Piece> {
    v.into_iter().map(|l| Piece::new(Prim::Line(l))).collect()
}

fn vec3(e: &[Expr], v: &Values) -> Result<P3, Msg> {
    let mut p = [0.0; 3];
    for (p, e) in p.iter_mut().zip(e) {
        *p = eval_const(e, &value(v))?;
    }
    Ok(p)
}

/// Niveles redondos que recorren los valores de `f` en la ventana.
fn auto_levels(p: &Program, v: &Values, w: &Window, count: usize) -> Vec<f64> {
    let b = p.bind(&value(v));
    let mut ev = b.evaluator();
    // En el plano solo cuenta la parte visible, el centro de la ventana.
    let shrink = |r: [f64; 2]| {
        let (c, h) = (0.5 * (r[0] + r[1]), 0.5 * (r[1] - r[0]));
        let h = if w.solid { h } else { h / Window::MARGIN };
        [c - h, c + h]
    };
    let (x, y) = (shrink(w.range[0]), shrink(w.range[1]));
    let n = 40;
    let mut s: Vec<f64> = (0..n * n)
        .map(|i| {
            let u = ((i % n) as f64 + 0.5) / n as f64;
            let t = ((i / n) as f64 + 0.5) / n as f64;
            ev.at(&[x[0] + (x[1] - x[0]) * u, y[0] + (y[1] - y[0]) * t])
        })
        .filter(|z| z.is_finite())
        .collect();
    if s.is_empty() {
        return Vec::new();
    }
    s.sort_by(f64::total_cmp);
    let q = |t: f64| s[((s.len() - 1) as f64 * t) as usize];
    let (mut lo, mut hi) = (q(0.02), q(0.98));
    if w.solid && !w.open {
        lo = lo.max(w.range[2][0]);
        hi = hi.min(w.range[2][1]);
    }
    ticks::levels(lo, hi, count)
}

/// Curvas de nivel; `height` decide a qué altura se dibuja cada una.
fn contour_pieces(
    f: &Expr,
    levels: &[f64],
    v: &Values,
    w: &Window,
    height: &dyn Fn(f64) -> f64,
    labels: bool,
) -> Res {
    let p = Program::one(f, &["x", "y"])?;
    let set = implicit2::contours(&p.bind(&value(v)), &w.lattice(6.0), levels);
    let step = levels
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(f64::INFINITY, f64::min);
    let mut out = Vec::new();
    for (c, l) in levels.iter().zip(set) {
        if labels {
            // La etiqueta va en mitad de la línea más larga.
            if let Some(l) = l.iter().max_by_key(|l| l.len()).filter(|l| l.len() > 24) {
                let m = l[l.len() / 2];
                let s = if step.is_finite() {
                    ticks::label(*c, step)
                } else {
                    format!("{c}")
                };
                out.push(Piece::new(Prim::Label([m[0], m[1], height(*c)], s)));
            }
        }
        out.extend(
            lines(flat(l, height(*c)))
                .into_iter()
                .map(|p| p.width(0.65)),
        );
    }
    Ok(out)
}

/// Piezas de un objeto. Las superficies tienen su propio sombreador y aquí
/// solo aportan sus curvas de nivel.
pub fn build(kind: &Kind, style: &Style, v: &Values, w: &Window, ctl: &Control) -> Res {
    let list = shape(kind, style, v, w, ctl)?;
    if !style.is_limited() {
        return Ok(list);
    }
    // Los límites del usuario cortan con un borde nítido.
    let own = limits(style, w);
    let inside = |p: &P3| (0..3).all(|k| p[k] >= own[k][0] && p[k] <= own[k][1]);
    let mut out = Vec::new();
    for p in list {
        match p.prim {
            Prim::Line(ref l) => out.extend(
                curve::clip_box(vec![l.clone()], &own)
                    .into_iter()
                    .map(|l| Piece {
                        prim: Prim::Line(l),
                        ..p.clone()
                    }),
            ),
            Prim::Fill(ref points, ref triangles) => {
                let m = mathaxis_geometry::Mesh {
                    points: points.clone(),
                    triangles: triangles.clone(),
                    ..Default::default()
                }
                .clip_box(&own);
                if !m.triangles.is_empty() {
                    out.push(Piece {
                        prim: Prim::Fill(m.points, m.triangles),
                        ..p
                    });
                }
            }
            Prim::Point(a) | Prim::Label(a, _) | Prim::Name(a, _) if !inside(&a) => {}
            Prim::Arrow(a, b) if !(inside(&a) && inside(&b)) => {}
            _ => out.push(p),
        }
    }
    Ok(out)
}

/// Límites del usuario; en el plano la altura no cuenta.
fn limits(style: &Style, w: &Window) -> [[f64; 2]; 3] {
    let mut own = style.limits();
    if !w.solid {
        own[2] = [f64::NEG_INFINITY, f64::INFINITY];
    }
    own
}

/// Ejes y parámetros que se pueden limitar en un objeto.
pub fn domain_names(kind: &Kind) -> Vec<String> {
    let list = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match kind {
        Kind::Curve(c) => {
            let mut v = match c {
                Curve::R(_) => list(&["θ"]),
                Curve::Theta(_) => list(&["r"]),
                Curve::Param { var, .. } => list(&[var]),
                _ => Vec::new(),
            };
            v.extend(list(&["x", "y"]));
            if matches!(c, Curve::Param { pos, .. } if pos.len() == 3) {
                v.push("z".into());
            }
            v
        }
        Kind::Implicit { dim, .. } => list(&["x", "y", "z"][..*dim]),
        Kind::Region(_) => list(&["x", "y"]),
        Kind::Field(f) => list(&["x", "y", "z"][..f.len()]),
        Kind::Geo(g) => list(&["x", "y", "z"][..g.dim()]),
        Kind::Plane { .. } => list(&["x", "y", "z"]),
        Kind::Surface(s) => {
            let mut v = list(&[&*s.vars[0], &*s.vars[1]]);
            for n in ["x", "y", "z"] {
                if !v.iter().any(|x| x == n) {
                    v.push(n.into());
                }
            }
            v
        }
        Kind::Each(k, _) => domain_names(k),
        Kind::Calc(c) => match &**c {
            Calc::Contour { .. } => list(&["x", "y"]),
            Calc::Study(s) if s.op >= OpKind::Normal && s.op != OpKind::Regression => list(&["x"]),
            c => calc_view(c).map(|k| domain_names(&k)).unwrap_or_default(),
        },
        _ => Vec::new(),
    }
}

/// Intervalo con el que se empieza a limitar `name`: el que ya tiene, o lo que
/// se ve.
pub fn default_range(kind: &Kind, name: &str, around: &[[f64; 2]; 3], v: &Values) -> [f64; 2] {
    if let Some(k) = ["x", "y", "z"].iter().position(|n| *n == name) {
        return around[k];
    }
    let fixed = |lo: &Expr, hi: &Expr| {
        let r = [
            eval_const(lo, &value(v)).ok()?,
            eval_const(hi, &value(v)).ok()?,
        ];
        (r[0] < r[1]).then_some(r)
    };
    let found = match kind {
        Kind::Curve(Curve::Param { lo, hi, .. }) => fixed(lo, hi),
        Kind::Surface(s) => (0..2)
            .find(|k| *s.vars[*k] == *name)
            .and_then(|k| match &s.dom[k] {
                Dom::Fixed(a, b) => fixed(a, b),
                Dom::Axis(k) => Some(around[*k]),
                Dom::Radius => Some([0.0, around[0][1].abs().max(1.0)]),
            }),
        Kind::Calc(c) => calc_view(c).map(|k| default_range(&k, name, around, v)),
        Kind::Each(k, _) => Some(default_range(k, name, around, v)),
        _ => None,
    };
    found.unwrap_or(if name == "θ" {
        [0.0, TAU]
    } else {
        [0.0, around[0][1].abs().max(1.0)]
    })
}

/// El objeto se acaba por sí solo o por los límites del usuario. Las
/// superficies y los conjuntos definidos por ecuaciones se estudian aparte.
pub fn is_finite(kind: &Kind, style: &Style) -> bool {
    let has = |n: &str| style.domain.contains_key(n);
    match kind {
        Kind::Curve(Curve::Y(_)) => has("x"),
        Kind::Curve(Curve::X(_)) => has("y"),
        Kind::Curve(Curve::Theta(_)) => has("r"),
        Kind::Field(f) => ["x", "y", "z"][..f.len()].iter().all(|n| has(n)),
        Kind::Implicit { .. } | Kind::Region(_) | Kind::Plane { .. } => false,
        Kind::Surface(s) => s.form == SurfaceForm::Param,
        Kind::Geo(g) => g.is_bounded(),
        Kind::Calc(c) => match &**c {
            Calc::Contour { .. } => has("x") && has("y"),
            // La densidad de una distribución continua no se acaba.
            Calc::Study(s) if s.op >= OpKind::Normal && s.op != OpKind::Regression => {
                has("x") || matches!(s.op, OpKind::Binomial | OpKind::Poisson)
            }
            c => calc_view(c).is_none_or(|k| is_finite(&k, style)),
        },
        Kind::Each(k, _) => is_finite(k, style),
        _ => true,
    }
}

fn shape(kind: &Kind, style: &Style, v: &Values, w: &Window, ctl: &Control) -> Res {
    let val = value(v);
    // Nada fuera de los límites del usuario: se calcula solo lo que hace falta.
    let mut near = *w;
    if style.is_limited() && !is_finite(kind, style) {
        let own = limits(style, w);
        for k in 0..3 {
            let r = [w.range[k][0].max(own[k][0]), w.range[k][1].min(own[k][1])];
            if r[0] >= r[1] {
                return Ok(Vec::new());
            }
            near.range[k] = r;
        }
    }
    let w = &near;
    Ok(match kind {
        Kind::Curve(c) => {
            if matches!(c, Curve::Param { pos, .. } if pos.len() == 3) && !w.solid {
                return Ok(Vec::new());
            }
            lines(curve_lines(c, style, v, w)?)
        }
        Kind::Implicit { dim: 2, f, only } => lines(zero_set(f, only, v, w)?),
        Kind::Region(conds) => {
            let g = margins(conds);
            let e: Vec<&Expr> = g.iter().collect();
            let p = Program::new(&e, &["x", "y"])?;
            let a = implicit2::region(&p.bind(&val), &w.lattice(5.0));
            let points = a.points.iter().map(|p| [p[0], p[1], 0.0]).collect();
            let mut out = vec![Piece::new(Prim::Fill(points, a.triangles)).alpha(0.22)];
            for (i, c) in conds.iter().enumerate() {
                let rest: Vec<Cond> = conds
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != i)
                    .map(|(_, c)| c.clone())
                    .collect();
                let strict = matches!(c.op, CmpOp::Lt | CmpOp::Gt);
                // El borde excluido se dibuja discontinuo.
                out.extend(lines(zero_set(&g[i], &rest, v, w)?).into_iter().map(|p| {
                    if strict {
                        p.dash(Dash::Dashed)
                    } else {
                        p
                    }
                }));
            }
            out
        }
        Kind::Point(e) if e.len() == 2 || w.solid => {
            let p = vec3(e, v)?;
            // Un punto que no existe, como el corte de dos paralelas, no se dibuja.
            if p.iter().all(|x| x.is_finite()) {
                vec![Piece::new(Prim::Point(p))]
            } else {
                Vec::new()
            }
        }
        Kind::Vector { origin, dir } if dir.len() == 2 || w.solid => {
            let (o, d) = (vec3(origin, v)?, vec3(dir, v)?);
            vec![Piece::new(Prim::Arrow(
                o,
                std::array::from_fn(|k| o[k] + d[k]),
            ))]
        }
        Kind::Field(f) if f.len() == 2 || w.solid => field_pieces(f, style, v, w)?,
        Kind::Surface(s) if s.form == SurfaceForm::Z => {
            let p = Program::one(&s.value, &["x", "y"])?;
            if !w.solid {
                let l = auto_levels(&p, v, w, style.contour_count as usize);
                return contour_pieces(&s.value, &l, v, w, &|_| 0.0, true);
            }
            if !style.projected {
                return Ok(Vec::new());
            }
            let [lo, hi] = w.heights;
            let step = level_step(lo, hi, style.contour_count);
            let l = ticks::multiples(lo, hi, step);
            // Un poco por encima del suelo de la caja, para no confundirse con
            // él; sin caja, claramente por debajo de la superficie.
            let base = lo + if w.open { -0.15 } else { 1e-3 } * (hi - lo);
            contour_pieces(&s.value, &l, v, w, &|_| base, false)?
        }
        // Su imagen se calcula píxel a píxel.
        Kind::Complex(_) | Kind::Fractal(_) => Vec::new(),
        Kind::Calc(c) => calc_pieces(c, style, v, w, ctl)?,
        Kind::Geo(g) => figures::draw(g, v, w)?,
        Kind::Table(t) => data::table(t, style, v, w)?,
        Kind::Each(k, d) => data::each(k, d, style, v, w, ctl)?,
        _ => Vec::new(),
    })
}

/// Paso entre curvas de nivel para `count` curvas en la altura de la caja.
pub fn level_step(lo: f64, hi: f64, count: u32) -> f64 {
    ticks::nice_step(hi - lo, f64::from(count))
}

fn calc_pieces(c: &Calc, style: &Style, v: &Values, w: &Window, ctl: &Control) -> Res {
    let val = value(v);
    let mut out = Vec::new();
    match c {
        Calc::Contour { f, levels, count } => {
            let l = if levels.is_empty() {
                auto_levels(&Program::one(f, &["x", "y"])?, v, w, *count)
            } else {
                levels
                    .iter()
                    .map(|e| eval_const(e, &val))
                    .collect::<Result<_, _>>()?
            };
            let solid = w.solid;
            let up = move |c: f64| if solid { c } else { 0.0 };
            return contour_pieces(f, &l, v, w, &up, style.label);
        }
        Calc::Complex { re, im } => {
            let p = vec3(&[re.clone(), im.clone()], v)?;
            if p.iter().all(|x| x.is_finite()) {
                out.push(Piece::new(Prim::Point(p)));
            }
        }
        Calc::Integral { f, over } if over.len() == 1 => {
            let r = &over[0];
            let f = f.subst1(&r.var, &Expr::var("x"));
            let p = Program::one(&f, &["x"])?;
            let b = p.bind(&val);
            let mut ev = b.evaluator();
            let [a, z] = [eval_const(&r.lo, &val)?, eval_const(&r.hi, &val)?];
            let (mut lo, mut hi) = (a.min(z), a.max(z));
            if !w.open {
                (lo, hi) = (lo.max(w.range[0][0]), hi.min(w.range[0][1]));
            }
            if hi > lo {
                let n = 600;
                let (mut pts, mut tri) = (Vec::new(), Vec::new());
                let mut prev: Option<(f64, f64)> = None;
                let mut limit = w.metric().window[1];
                if w.open {
                    limit = limit.map(|y| 1e3 * y);
                }
                let [ylo, yhi] = limit;
                for i in 0..=n {
                    let x = lo + (hi - lo) * i as f64 / n as f64;
                    let y = ev.at(&[x]).clamp(ylo, yhi);
                    if let Some((px, py)) = prev.filter(|_| !y.is_nan()) {
                        let k = pts.len() as u32;
                        if py * y < 0.0 {
                            // Cambio de signo: dos triángulos, uno a cada lado del eje.
                            let m = px + (x - px) * py / (py - y);
                            pts.extend([[px, 0.0, 0.0], [px, py, 0.0], [m, 0.0, 0.0]]);
                            pts.extend([[m, 0.0, 0.0], [x, y, 0.0], [x, 0.0, 0.0]]);
                            tri.extend([[k, k + 1, k + 2], [k + 3, k + 4, k + 5]]);
                        } else {
                            pts.extend([[px, 0.0, 0.0], [px, py, 0.0], [x, y, 0.0], [x, 0.0, 0.0]]);
                            tri.extend([[k, k + 1, k + 2], [k, k + 2, k + 3]]);
                        }
                    }
                    prev = (!y.is_nan()).then_some((x, y));
                }
                out.push(Piece::new(Prim::Fill(pts, tri)).alpha(0.25).whole());
            }
        }
        Calc::Transform(m) => return transform(m, style, v, w),
        Calc::Study(s) => return study::draw(s, style, v, w, ctl),
        _ => {}
    }
    if let Some(k) = calc_view(c) {
        let aux = Style {
            contours: false,
            ..style.clone()
        };
        out.extend(shape(&k, &aux, v, w, ctl)?);
    }
    Ok(out)
}

/// Opacidad que se pierde al llegar a la esfera inscrita en una zona.
pub fn rim(p: &P3, zone: &[[f64; 2]; 3]) -> f32 {
    let r: f64 = (0..3)
        .map(|k| {
            let [a, b] = zone[k];
            ((2.0 * p[k] - a - b) / (b - a)).powi(2)
        })
        .sum::<f64>()
        .sqrt();
    let s = ((1.0 - r) / 0.4).clamp(0.0, 1.0);
    (s * s * (3.0 - 2.0 * s)) as f32
}

/// Flechas por lado de un campo de `dim` dimensiones.
pub fn field_cells(style: &Style, dim: usize, open: bool) -> usize {
    let n = style.density as usize;
    if dim == 3 {
        // Sin caja se cubre más sitio con la misma separación.
        let wide = if open && !style.is_limited() {
            crate::engine::FIELD
        } else {
            1.0
        };
        ((n as f64 * 7.0 / 12.0 * wide) as usize).clamp(2, 14)
    } else {
        (n * 5 / 3).clamp(2, 60)
    }
}

fn field_pieces(f: &[Expr], style: &Style, v: &Values, w: &Window) -> Res {
    let e: Vec<&Expr> = f.iter().collect();
    let mut c = ["x", "y", "z"][..f.len()].to_vec();
    c.push("t");
    let p = Program::new(&e, &c)?;
    let b = p.bind(&value(v));
    let mut field = Field {
        ev: b.evaluator(),
        dim: f.len(),
        t: v.get("t").copied().unwrap_or(0.0),
    };
    let mut out = Vec::new();
    if style.streamlines {
        let n = if f.len() == 3 { 60 } else { 140 };
        out.extend(
            field::streamlines(&mut field, &w.range, n)
                .into_iter()
                .map(|l| Piece::new(Prim::Line(l)).width(0.55).alpha(0.8)),
        );
    }
    if style.arrows {
        let n = field_cells(style, f.len(), w.open);
        let soft = f.len() == 3 && w.open && !style.is_limited();
        out.extend(field::arrows(&mut field, &w.range, n).into_iter().map(|a| {
            let tip = std::array::from_fn(|k| a.at[k] + a.dir[k]);
            Piece::new(Prim::Arrow(a.at, tip)).width(0.6).alpha(
                (0.45 + 0.55 * a.strength as f32) * if soft { rim(&a.at, &w.range) } else { 1.0 },
            )
        }));
        out.retain(|p| p.alpha > 0.03);
    }
    Ok(out)
}

/// Valores numéricos de una matriz.
pub fn dense(m: &Mat, v: &Values) -> Result<linalg::Dense, Msg> {
    m.iter()
        .map(|r| r.iter().map(|e| eval_const(e, &value(v))).collect())
        .collect()
}

fn mul3(m: &[P3; 3], p: P3) -> P3 {
    std::array::from_fn(|i| (0..3).map(|k| m[i][k] * p[k]).sum())
}

/// Matriz que se aplica en el instante `s` de la animación.
pub fn partial(m: &linalg::Dense, s: f64, svd: bool) -> [P3; 3] {
    let n = m.len();
    let id = |i: usize, j: usize| (i == j) as u8 as f64;
    let full = |f: &dyn Fn(usize, usize) -> f64| -> [P3; 3] {
        std::array::from_fn(|i| {
            std::array::from_fn(|j| if i < n && j < n { f(i, j) } else { id(i, j) })
        })
    };
    if !svd {
        return full(&|i, j| id(i, j) * (1.0 - s) + m[i][j] * s);
    }
    let Some(mut d) = linalg::svd(m) else {
        return partial(m, s, false);
    };
    // Vᵀ, después Σ y por último U. Con un cambio de signo por parejas V y U
    // son giros y la reflexión, si la hay, queda en Σ.
    let last = n - 1;
    let flip = |q: &mut linalg::Dense| q.iter_mut().for_each(|r| r[last] = -r[last]);
    if linalg::det(&d.v).is_some_and(|x| x < 0.0) {
        flip(&mut d.v);
        flip(&mut d.u);
    }
    if linalg::det(&d.u).is_some_and(|x| x < 0.0) {
        flip(&mut d.u);
        d.s[last] = -d.s[last];
    }
    let vt: linalg::Dense = (0..n)
        .map(|i| (0..n).map(|j| d.v[j][i]).collect())
        .collect();
    let part = |k: f64| (3.0 * s - k).clamp(0.0, 1.0);
    let turn = |r: &linalg::Dense, a: f64| -> [P3; 3] {
        if n == 2 {
            let w = r[1][0].atan2(r[0][0]) * a;
            return [
                [w.cos(), -w.sin(), 0.0],
                [w.sin(), w.cos(), 0.0],
                [0.0, 0.0, 1.0],
            ];
        }
        rotate(r, a)
    };
    let a = turn(&vt, part(0.0));
    let k = part(1.0);
    let e = full(&|i, j| id(i, j) * (1.0 - k + k * d.s[i]));
    let b = turn(&d.u, part(2.0));
    let mm = |x: &[P3; 3], y: &[P3; 3]| -> [P3; 3] {
        std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| x[i][k] * y[k][j]).sum()))
    };
    mm(&b, &mm(&e, &a))
}

/// Fracción `a` de un giro en el espacio, alrededor de su eje.
fn rotate(r: &linalg::Dense, a: f64) -> [P3; 3] {
    let c = ((r[0][0] + r[1][1] + r[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
    let w = c.acos();
    let id = |i: usize, j: usize| (i == j) as u8 as f64;
    if w < 1e-9 {
        return std::array::from_fn(|i| std::array::from_fn(|j| id(i, j)));
    }
    let mut k = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
    if (std::f64::consts::PI - w).abs() < 1e-6 {
        // Media vuelta: el eje sale de la diagonal de (R + I) / 2.
        let i = (0..3)
            .max_by(|a, b| r[*a][*a].total_cmp(&r[*b][*b]))
            .unwrap_or(0);
        k = std::array::from_fn(|j| (r[i][j] + id(i, j)) / 2.0);
    }
    let k = mathaxis_geometry::mesh::unit(k);
    let (s, c) = ((w * a).sin(), (w * a).cos());
    let x = [[0.0, -k[2], k[1]], [k[2], 0.0, -k[0]], [-k[1], k[0], 0.0]];
    std::array::from_fn(|i| {
        std::array::from_fn(|j| c * id(i, j) + s * x[i][j] + (1.0 - c) * k[i] * k[j])
    })
}

/// Cuadrícula, figura unidad, base y direcciones propias, antes y después.
fn transform(m: &Mat, style: &Style, v: &Values, w: &Window) -> Res {
    let a = dense(m, v)?;
    let n = a.len();
    if n == 3 && !w.solid {
        return Ok(Vec::new());
    }
    let t = partial(&a, f64::from(style.progress), style.svd);
    let mut out = Vec::new();
    let seg = |a: P3, b: P3| Prim::Line(vec![a, b]);
    let size = w
        .range
        .iter()
        .take(n)
        .map(|r| r[0].abs().max(r[1].abs()))
        .fold(0.0, f64::max);
    if style.grid {
        let step = ticks::nice_step(size, if n == 3 { 2.0 } else { 6.0 });
        let k = (size / step).ceil().min(12.0) as i32;
        let r = f64::from(k) * step;
        for i in -k..=k {
            let c = f64::from(i) * step;
            let heights: Vec<f64> = if n == 3 {
                (-k..=k).map(|z| f64::from(z) * step).collect()
            } else {
                vec![0.0]
            };
            for z in heights {
                let mut ends = vec![([c, -r, z], [c, r, z]), ([-r, c, z], [r, c, z])];
                if n == 3 {
                    ends.push(([c, z, -r], [c, z, r]));
                }
                for (p, q) in ends {
                    let alpha = if i == 0 && z == 0.0 { 0.7 } else { 0.32 };
                    out.push(
                        Piece::new(seg(mul3(&t, p), mul3(&t, q)))
                            .tone(Tone::Palette(2))
                            .width(0.5)
                            .alpha(alpha),
                    );
                }
            }
        }
    }
    let corner = |i: usize| -> P3 { std::array::from_fn(|k| ((i >> k) & 1) as f64) };
    let faces: &[[usize; 4]] = if n == 3 {
        &[
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ]
    } else {
        &[[0, 1, 3, 2]]
    };
    for (after, tone, alpha) in [(false, Tone::Muted, 0.10), (true, Tone::Own, 0.24)] {
        let at = |i: usize| {
            if after {
                mul3(&t, corner(i))
            } else {
                corner(i)
            }
        };
        for f in faces {
            let p = f.map(at);
            out.push(
                Piece::new(Prim::Fill(p.to_vec(), vec![[0, 1, 2], [0, 2, 3]]))
                    .tone(tone)
                    .alpha(alpha),
            );
            let l = f.iter().chain([&f[0]]).map(|i| at(*i)).collect();
            let edge = Piece::new(Prim::Line(l)).tone(tone).width(0.7);
            out.push(if after { edge } else { edge.dash(Dash::Dashed) });
        }
    }
    // Direcciones propias reales: rectas que la matriz no gira.
    if let Some(e) = linalg::eigen(&a) {
        for (l, x) in e.values.iter().zip(&e.vectors) {
            if l.1.abs() > 1e-9 * (1.0 + l.0.abs()) {
                continue;
            }
            let mut d = [0.0; 3];
            for (d, c) in d.iter_mut().zip(x) {
                *d = c.0;
            }
            let d = mathaxis_geometry::mesh::unit(d);
            let r = 1.5 * size;
            out.push(
                Piece::new(seg(d.map(|x| -x * r), d.map(|x| x * r)))
                    .tone(Tone::Palette(5))
                    .width(0.6)
                    .dash(Dash::Dashed),
            );
            let p = mul3(&t, d);
            out.push(Piece::new(Prim::Arrow([0.0; 3], p)).tone(Tone::Palette(5)));
        }
    }
    for k in 0..n {
        let mut e = [0.0; 3];
        e[k] = 1.0;
        let tone = Tone::Palette([0, 3, 4][k]);
        out.push(
            Piece::new(Prim::Arrow([0.0; 3], e))
                .tone(Tone::Muted)
                .width(0.7),
        );
        let p = mul3(&t, e);
        out.push(Piece::new(Prim::Arrow([0.0; 3], p)).tone(tone).width(1.2));
        if style.label {
            let name = ["e₁", "e₂", "e₃"][k];
            let q = p.map(|x| x * 1.08);
            out.push(Piece::new(Prim::Label(q, name.into())).tone(tone));
        }
    }
    Ok(out)
}
