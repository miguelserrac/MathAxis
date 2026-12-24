//! Figuras geométricas con números: contornos, cuerpos y las intersecciones
//! que no tienen forma cerrada.

use crate::{
    extent::{self, Extent},
    mesh::{cross, dot, sub, unit, Mesh},
    sheet::Sheet,
    surface::SurfaceProgram,
};
use mathaxis_core::{
    calculus::diff,
    expr::CmpOp,
    geo::{Geo, Skin, Span},
    program::{Bound, Evaluator},
    Expr, Msg, Program,
};
use std::{cell::RefCell, collections::HashMap, f64::consts::TAU};

type P3 = [f64; 3];
type Range3 = [[f64; 2]; 3];
type Value<'a> = &'a dyn Fn(&str) -> Option<f64>;
pub type Figure = Geo<f64>;

/// Lados de una circunferencia dibujada.
const TURN: usize = 128;

/// Evalúa los datos de una figura. Lo que no existe queda como NaN.
pub fn figure(g: &Geo, value: Value) -> Result<Figure, Msg> {
    let mut all: Vec<&Expr> = Vec::new();
    g.visit(&mut |e| all.push(e));
    let p = Program::new(&all, &[])?;
    let b = p.bind(value);
    let mut x = vec![f64::NAN; all.len()];
    b.evaluator().eval(&[], &mut x);
    let mut it = x.into_iter();
    Ok(g.map(&mut |_| it.next().unwrap_or(f64::NAN)))
}

/// Punto con tres coordenadas; en el plano, z = 0.
pub fn p3(v: &[f64]) -> P3 {
    std::array::from_fn(|k| v.get(k).copied().unwrap_or(0.0))
}

pub fn is_finite(p: &P3) -> bool {
    p.iter().all(|x| x.is_finite())
}

fn add(a: P3, k: f64, b: P3) -> P3 {
    std::array::from_fn(|i| a[i] + k * b[i])
}

fn len(a: P3) -> f64 {
    dot(a, a).sqrt()
}

/// Dos direcciones que completan un triedro a derechas con `n`.
pub fn frame(n: P3) -> [P3; 2] {
    let k = (0..3)
        .min_by(|a, b| n[*a].abs().total_cmp(&n[*b].abs()))
        .unwrap_or(0);
    let mut e = [0.0; 3];
    e[k] = 1.0;
    let u = unit(cross(e, n));
    [u, unit(cross(n, u))]
}

pub fn circle(c: P3, r: f64, n: Option<P3>, count: usize) -> Vec<P3> {
    let [u, v] = n.map_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], frame);
    (0..=count)
        .map(|i| {
            let (s, k) = (TAU * (i % count) as f64 / count as f64).sin_cos();
            add(add(c, r * k, u), r * s, v)
        })
        .collect()
}

/// Líneas que dibujan una figura: su trazo, o las aristas de un cuerpo. Las
/// rectas se limitan a `zone`.
pub fn outline(g: &Figure, zone: &Range3) -> Vec<Vec<P3>> {
    let closed = |v: &[Vec<f64>]| {
        let mut l: Vec<P3> = v.iter().map(|p| p3(p)).collect();
        l.push(l[0]);
        l
    };
    let out = match g {
        Geo::Line { p, d, span } => {
            let (p, d) = (p3(p), p3(d));
            match reach(p, d, *span, zone) {
                Some([a, b]) => vec![vec![add(p, a, d), add(p, b, d)]],
                None => Vec::new(),
            }
        }
        Geo::Circle { c, r, n } => {
            vec![circle(p3(c), *r, (!n.is_empty()).then(|| p3(n)), 2 * TURN)]
        }
        Geo::Polygon(v) => vec![closed(v)],
        Geo::Cylinder { a, b, r } => {
            let (a, b) = (p3(a), p3(b));
            let n = Some(sub(b, a));
            vec![circle(a, *r, n, TURN), circle(b, *r, n, TURN)]
        }
        Geo::Cone { a, b, r } => {
            let (a, b) = (p3(a), p3(b));
            vec![circle(a, *r, Some(sub(b, a)), TURN)]
        }
        Geo::Solid { v, f, .. } => {
            let mut seen = std::collections::BTreeSet::new();
            for f in f {
                for i in 0..f.len() {
                    let (a, b) = (f[i], f[(i + 1) % f.len()]);
                    seen.insert((a.min(b), a.max(b)));
                }
            }
            seen.into_iter()
                .map(|(a, b)| vec![p3(&v[a]), p3(&v[b])])
                .collect()
        }
        Geo::Many(v) => v.iter().flat_map(|g| outline(g, zone)).collect(),
        _ => Vec::new(),
    };
    out.into_iter()
        .filter(|l| l.iter().all(is_finite))
        .collect()
}

/// Parte de una recta dentro de una caja.
fn reach(p: P3, d: P3, span: Span, zone: &Range3) -> Option<[f64; 2]> {
    let [mut lo, mut hi] = span.range();
    if span == Span::Segment {
        return Some([lo, hi]);
    }
    if !is_finite(&p) || !is_finite(&d) || d == [0.0; 3] {
        return None;
    }
    for k in 0..3 {
        let [a, b] = zone[k];
        if d[k] == 0.0 || !(a < b) {
            continue;
        }
        let (s, t) = ((a - p[k]) / d[k], (b - p[k]) / d[k]);
        lo = lo.max(s.min(t));
        hi = hi.min(s.max(t));
    }
    (lo < hi && lo.is_finite() && hi.is_finite()).then_some([lo, hi])
}

/// Triángulos de un polígono simple, aunque no sea convexo.
pub fn triangulate(v: &[P3]) -> Vec<[u32; 3]> {
    let n = area_vector(v);
    let k = (0..3)
        .max_by(|a, b| n[*a].abs().total_cmp(&n[*b].abs()))
        .unwrap_or(2);
    // Se proyecta sobre el plano coordenado más parecido, sin darle la vuelta.
    let s = n[k].signum();
    let q: Vec<[f64; 2]> = v
        .iter()
        .map(|p| [p[(k + 1) % 3], s * p[(k + 2) % 3]])
        .collect();
    let turn = |a: usize, b: usize, c: usize| {
        (q[b][0] - q[a][0]) * (q[c][1] - q[a][1]) - (q[b][1] - q[a][1]) * (q[c][0] - q[a][0])
    };
    let mut left: Vec<usize> = (0..v.len()).collect();
    let mut out = Vec::new();
    while left.len() > 3 {
        let m = left.len();
        let ear = (0..m).find(|i| {
            let (a, b, c) = (left[(i + m - 1) % m], left[*i], left[(i + 1) % m]);
            turn(a, b, c) > 0.0
                && left.iter().all(|&p| {
                    p == a
                        || p == b
                        || p == c
                        || !(turn(a, b, p) >= 0.0 && turn(b, c, p) >= 0.0 && turn(c, a, p) >= 0.0)
                })
        });
        // Un polígono que se corta a sí mismo no tiene orejas: se abre igual.
        let i = ear.unwrap_or(1);
        out.push([
            left[(i + m - 1) % m] as u32,
            left[i] as u32,
            left[(i + 1) % m] as u32,
        ]);
        left.remove(i);
    }
    if let [a, b, c] = left[..] {
        out.push([a as u32, b as u32, c as u32]);
    }
    out
}

/// Vector normal con el doble del área.
fn area_vector(v: &[P3]) -> P3 {
    (1..v.len().saturating_sub(1))
        .map(|i| cross(sub(v[i], v[0]), sub(v[i + 1], v[0])))
        .fold([0.0; 3], |a, b| add(a, 1.0, b))
}

/// Parte de la superficie de un cuerpo: su malla, una función que se anula en
/// ella y dónde vale.
struct Patch<'a> {
    mesh: Mesh,
    level: Level<'a>,
    keep: Keep<'a>,
}

/// Funciones de una superficie que no es una figura.
#[derive(Default)]
struct Source {
    field: Option<Program>,
    /// Una salida por condición, no negativa donde se cumple.
    only: Option<Program>,
    sheet: Option<SurfaceProgram>,
}

struct Ready<'a> {
    field: Option<Bound<'a>>,
    only: Option<Bound<'a>>,
    value: Value<'a>,
    sheet: Option<&'a SurfaceProgram>,
    /// Salidas de `field`.
    outs: usize,
}

const XYZ: [&str; 3] = ["x", "y", "z"];

impl Source {
    fn new(g: &Figure) -> Result<Source, Msg> {
        let mut s = Source::default();
        match g {
            // En `z = f(x, y)` hacen falta las tres coordenadas de cada punto.
            Geo::Graph { dim: 3, f } => {
                let e = [&Expr::var("x"), &Expr::var("y"), f];
                s.field = Some(Program::new(&e, &["x", "y"])?);
            }
            Geo::Graph { f, .. } => s.field = Some(Program::one(f, &["x"])?),
            Geo::Skin(k) => match &**k {
                Skin::Sheet(k) => s.sheet = Some(SurfaceProgram::new(k)?),
                Skin::Level { f, only } => {
                    let d: Vec<Expr> = XYZ.iter().map_while(|v| diff(f, v, 1).ok()).collect();
                    let mut e = vec![f];
                    if d.len() == 3 {
                        e.extend(&d);
                    }
                    s.field = Some(Program::new(&e, &XYZ).or_else(|_| Program::one(f, &XYZ))?);
                    if !only.is_empty() {
                        let e: Vec<Expr> = only
                            .iter()
                            .map(|c| match c.op {
                                CmpOp::Lt | CmpOp::Le => c.rhs.clone().sub(c.lhs.clone()),
                                _ => c.lhs.clone().sub(c.rhs.clone()),
                            })
                            .collect();
                        s.only = Some(Program::new(&e.iter().collect::<Vec<_>>(), &XYZ)?);
                    }
                }
            },
            _ => {}
        }
        Ok(s)
    }

    fn bind<'a>(&'a self, value: Value<'a>) -> Ready<'a> {
        Ready {
            field: self.field.as_ref().map(|p| p.bind(value)),
            only: self.only.as_ref().map(|p| p.bind(value)),
            sheet: self.sheet.as_ref(),
            outs: self.field.as_ref().map_or(0, |p| p.outs.len()),
            value,
        }
    }
}

impl<'a> Ready<'a> {
    fn sheet(&self, zone: &Range3) -> Result<Option<Sheet<'a>>, Msg> {
        self.sheet
            .map(|p| Sheet::new(p, zone, &Default::default(), self.value))
            .transpose()
    }

    /// Zona que ocupa la figura, si no es infinita.
    fn extent(&self, g: &Figure) -> Option<Range3> {
        let Geo::Skin(s) = g else { return extent(g) };
        match &**s {
            Skin::Sheet(_) if g.is_bounded() => self.sheet(&[[0.0; 2]; 3]).ok().flatten()?.extent(),
            Skin::Sheet(_) => None,
            Skin::Level { .. } => {
                let f = self.field.as_ref()?;
                let test = |r: &[mathaxis_core::interval::Interval]| {
                    let i = f.interval(r)[0];
                    let off = |i: &mathaxis_core::interval::Interval| i.is_empty() || i.hi < 0.0;
                    !i.is_empty()
                        && i.has_zero()
                        && !self
                            .only
                            .as_ref()
                            .is_some_and(|o| o.interval(r).iter().any(off))
                };
                match extent::extent(&test, &[None; 3]) {
                    Extent::Bounded(r) => Some([r[0], r[1], r[2]]),
                    _ => None,
                }
            }
        }
    }
}

/// Zona que ocupa una figura, también una superficie con ecuación; `None` si no
/// se acaba.
pub fn occupied(g: &Figure, value: Value) -> Option<Range3> {
    Source::new(g).ok()?.bind(value).extent(g)
}

enum Level<'a> {
    Plane(P3, P3),
    Sphere(P3, f64),
    Cylinder(P3, P3, f64),
    /// Base, eje unitario, altura y radio.
    Cone(P3, P3, f64, f64),
    Graph(Bound<'a>),
    /// Función de los tres ejes y, si se conocen, sus derivadas.
    Field(Bound<'a>, usize),
}

enum Keep<'a> {
    All,
    /// Entre dos planos perpendiculares a un eje.
    Slab(P3, P3, f64),
    Disc(P3, f64),
    Face(Vec<P3>, P3),
    /// Condiciones escritas, con el número de ellas.
    Only(RefCell<Evaluator<'a>>, usize),
}

impl Level<'_> {
    fn evaluator(&self) -> Option<Evaluator<'_>> {
        match self {
            Level::Graph(b) | Level::Field(b, _) => Some(b.evaluator()),
            _ => None,
        }
    }

    fn at(&self, ev: &mut Option<Evaluator>, p: P3) -> f64 {
        match self {
            Level::Plane(q, n) => dot(sub(p, *q), *n),
            Level::Sphere(c, r) => len(sub(p, *c)) - r,
            Level::Cylinder(a, n, r) => {
                let w = sub(p, *a);
                len(add(w, -dot(w, *n), *n)) - r
            }
            Level::Cone(a, n, h, r) => {
                let w = sub(p, *a);
                let t = dot(w, *n);
                (len(add(w, -t, *n)) - r * (1.0 - t / h)) * h / h.hypot(*r)
            }
            // El programa de una gráfica devuelve el punto entero.
            Level::Graph(_) => {
                let mut o = [f64::NAN; 3];
                if let Some(e) = ev {
                    e.eval(&[p[0], p[1]], &mut o);
                }
                p[2] - o[2]
            }
            Level::Field(_, n) => {
                let mut o = [f64::NAN; 4];
                if let Some(e) = ev {
                    e.eval(&p, &mut o[..*n]);
                }
                let slope = len([o[1], o[2], o[3]]);
                // Así mide una distancia cerca de la superficie.
                if slope.is_finite() && o[0] != 0.0 {
                    o[0] / slope.max(1e-12 * o[0].abs())
                } else {
                    o[0]
                }
            }
        }
    }

    fn is_flat(&self) -> bool {
        matches!(self, Level::Plane(..))
    }
}

impl Keep<'_> {
    /// No negativo donde vale.
    fn margin(&self, p: P3) -> f64 {
        match self {
            Keep::All => 1.0,
            Keep::Only(ev, n) => {
                let mut o = vec![f64::NAN; *n];
                ev.borrow_mut().eval(&p, &mut o);
                o.into_iter().fold(
                    f64::INFINITY,
                    |a, b| if b.is_nan() { -1.0 } else { a.min(b) },
                )
            }
            Keep::Slab(a, n, h) => {
                let t = dot(sub(p, *a), *n);
                t.min(h - t)
            }
            Keep::Disc(c, r) => r - len(sub(p, *c)),
            Keep::Face(v, n) => {
                let mut inside = false;
                let mut near = f64::INFINITY;
                let [u, w] = frame(*n);
                let q = |p: P3| [dot(p, u), dot(p, w)];
                let [x, y] = q(p);
                for i in 0..v.len() {
                    let ([ax, ay], [bx, by]) = (q(v[i]), q(v[(i + 1) % v.len()]));
                    if (ay > y) != (by > y) && x < ax + (y - ay) * (bx - ax) / (by - ay) {
                        inside = !inside;
                    }
                    let (dx, dy) = (bx - ax, by - ay);
                    let t = ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-300);
                    let t = t.clamp(0.0, 1.0);
                    near = near.min((x - ax - t * dx).hypot(y - ay - t * dy));
                }
                if inside {
                    near
                } else {
                    -near
                }
            }
        }
    }
}

/// Malla de una tira que une dos líneas con el mismo número de puntos.
fn strip(a: &[P3], b: &[P3]) -> Mesh {
    let n = a.len();
    let mut m = Mesh {
        points: a.iter().chain(b).copied().collect(),
        ..Default::default()
    };
    for i in 0..n {
        let j = (i + 1) % n;
        let [p, q, r, s] = [i, j, n + j, n + i].map(|x| x as u32);
        m.triangles.extend([[p, q, r], [p, r, s]]);
    }
    m
}

fn disc(rim: &[P3], c: P3, up: bool) -> Mesh {
    let n = rim.len() as u32;
    let mut m = Mesh {
        points: rim.to_vec(),
        triangles: (0..n)
            .map(|i| {
                let j = (i + 1) % n;
                if up {
                    [i, j, n]
                } else {
                    [j, i, n]
                }
            })
            .collect(),
        ..Default::default()
    };
    m.points.push(c);
    m
}

fn face(v: &[P3]) -> Mesh {
    Mesh {
        points: v.to_vec(),
        triangles: triangulate(v),
        ..Default::default()
    }
}

fn sphere(c: P3, r: f64) -> Mesh {
    let (n, k) = (TURN, TURN / 2);
    let mut m = Mesh::default();
    for i in 1..k {
        let (s, z) = (TAU / 2.0 * i as f64 / k as f64).sin_cos();
        m.points.extend((0..n).map(|j| {
            let (y, x) = (TAU * j as f64 / n as f64).sin_cos();
            add(c, r, [s * x, s * y, z])
        }));
    }
    let at = |i: usize, j: usize| ((i - 1) * n + j % n) as u32;
    let [top, low] = [0, 1].map(|x| (m.points.len() + x) as u32);
    m.points
        .extend([add(c, r, [0.0, 0.0, 1.0]), add(c, r, [0.0, 0.0, -1.0])]);
    for j in 0..n {
        m.triangles.push([top, at(1, j), at(1, j + 1)]);
        for i in 1..k - 1 {
            let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            m.triangles.extend([[a, b, c], [a, c, d]]);
        }
        m.triangles.push([low, at(k - 1, j + 1), at(k - 1, j)]);
    }
    m
}

/// Cuerpo de una figura con las aristas sin suavizar; vacío si no lo tiene.
pub fn body(g: &Figure) -> Mesh {
    let mut out = Mesh::default();
    for p in patches(g, None, &[[0.0; 2]; 3], true) {
        if p.mesh.points.iter().all(is_finite) {
            out.append(&p.mesh);
        }
    }
    out
}

/// `solid` pide además la malla de las superficies que hay que buscar.
fn patches<'a>(
    g: &Figure,
    ready: Option<&Ready<'a>>,
    zone: &Range3,
    solid: bool,
) -> Vec<Patch<'a>> {
    let field = || ready.and_then(|r| r.field.clone());
    let one = |mesh, level, keep| Patch { mesh, level, keep };
    match g {
        Geo::Sphere { c, r } if *r > 0.0 => {
            let c = p3(c);
            vec![one(sphere(c, *r), Level::Sphere(c, *r), Keep::All)]
        }
        Geo::Plane { p, n } => {
            let (p, n) = (p3(p), unit(p3(n)));
            // Un cuadrado que cubre la zona aunque el plano esté inclinado.
            let mid: P3 = std::array::from_fn(|k| (zone[k][0] + zone[k][1]) / 2.0);
            let c = add(mid, -dot(sub(mid, p), n), n);
            let r = 0.51 * len(std::array::from_fn(|k| zone[k][1] - zone[k][0]));
            let [u, v] = frame(n);
            let q = [[-r, -r], [r, -r], [r, r], [-r, r]].map(|[a, b]| add(add(c, a, u), b, v));
            vec![one(face(&q), Level::Plane(p, n), Keep::All)]
        }
        Geo::Cylinder { a, b, r } => {
            let (a, b, r) = (p3(a), p3(b), r.abs());
            let h = len(sub(b, a));
            let n = unit(sub(b, a));
            let mut low = circle(a, r, Some(n), TURN);
            let mut top = circle(b, r, Some(n), TURN);
            low.pop();
            top.pop();
            vec![
                one(
                    strip(&low, &top),
                    Level::Cylinder(a, n, r),
                    Keep::Slab(a, n, h),
                ),
                one(disc(&low, a, false), Level::Plane(a, n), Keep::Disc(a, r)),
                one(disc(&top, b, true), Level::Plane(b, n), Keep::Disc(b, r)),
            ]
        }
        Geo::Cone { a, b, r } => {
            let (a, b, r) = (p3(a), p3(b), r.abs());
            let h = len(sub(b, a));
            let n = unit(sub(b, a));
            let mut low = circle(a, r, Some(n), TURN);
            low.pop();
            // El vértice se repite para que cada lado tenga su propia normal.
            let side = strip(&low, &vec![b; low.len()]);
            vec![
                one(side, Level::Cone(a, n, h, r), Keep::Slab(a, n, h)),
                one(disc(&low, a, false), Level::Plane(a, n), Keep::Disc(a, r)),
            ]
        }
        Geo::Solid { v, f, .. } => {
            let v: Vec<P3> = v.iter().map(|p| p3(p)).collect();
            let mut out: Vec<Patch> = f
                .iter()
                .map(|f| {
                    let q: Vec<P3> = f.iter().map(|i| v[*i]).collect();
                    let n = unit(area_vector(&q));
                    one(face(&q), Level::Plane(q[0], n), Keep::Face(q, n))
                })
                .collect();
            // Una base recorrida al revés deja las caras mirando hacia dentro.
            let inward: f64 = out
                .iter()
                .map(|p| {
                    let t = p.mesh.triangles.iter();
                    t.map(|t| {
                        let [a, b, c] = t.map(|i| p.mesh.points[i as usize]);
                        dot(a, cross(b, c))
                    })
                    .sum::<f64>()
                })
                .sum();
            if inward < 0.0 {
                out.iter_mut().for_each(|p| p.mesh.flip());
            }
            out
        }
        Geo::Graph { dim: 3, .. } => field()
            .map(|b| {
                let m = crate::mesh::grid(&b, [zone[0], zone[1]], 96, 96);
                one(m, Level::Graph(b), Keep::All)
            })
            .into_iter()
            .collect(),
        Geo::Skin(s) => {
            let (Skin::Level { f, only }, Some(b)) = (&**s, field()) else {
                return Vec::new();
            };
            let mesh = match Program::one(f, &XYZ) {
                Ok(p) if solid => {
                    let value = ready.map(|r| r.value);
                    let v = |n: &str| value.and_then(|v| v(n));
                    crate::mesh::implicit(&p.bind(&v), zone, 72, false)
                }
                _ => Mesh::default(),
            };
            let outs = ready.map_or(1, |r| r.outs);
            let keep = match ready.and_then(|r| r.only.as_ref()) {
                Some(b) => Keep::Only(RefCell::new(b.evaluator()), only.len()),
                None => Keep::All,
            };
            vec![one(mesh, Level::Field(b, outs), keep)]
        }
        _ => Vec::new(),
    }
}

/// Lo que tienen en común dos figuras.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Met {
    pub points: Vec<P3>,
    pub curves: Vec<Vec<P3>>,
}

/// Caja de una figura acotada.
pub fn extent(g: &Figure) -> Option<Range3> {
    let pts: Vec<P3> = match g {
        Geo::Sphere { c, r } => {
            let c = p3(c);
            return is_finite(&c).then(|| c.map(|x| [x - r.abs(), x + r.abs()]));
        }
        Geo::Cylinder { .. } | Geo::Cone { .. } | Geo::Solid { .. } => body(g).points,
        Geo::Line {
            span: Span::Segment,
            ..
        }
        | Geo::Circle { .. }
        | Geo::Polygon(_) => outline(g, &[[0.0; 2]; 3]).concat(),
        _ => return None,
    };
    let mut r = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
    for p in pts.iter().filter(|p| is_finite(p)) {
        for k in 0..3 {
            r[k] = [r[k][0].min(p[k]), r[k][1].max(p[k])];
        }
    }
    (r[0][0] <= r[0][1]).then_some(r)
}

/// Intersección numérica de dos figuras; las ilimitadas se buscan en `zone`.
/// Las funciones de las superficies usan los valores de `value`.
pub fn meet(a: &Figure, b: &Figure, value: Value, zone: &Range3) -> Result<Met, Msg> {
    let (sa, sb) = (Source::new(a)?, Source::new(b)?);
    let (ra, rb) = (sa.bind(value), sb.bind(value));
    if a.dim() == 2 {
        return Ok(match (&ra.field, &rb.field) {
            (Some(p), _) => flat(b, p),
            (_, Some(p)) => flat(a, p),
            _ => Met::default(),
        });
    }
    // Basta con buscar donde está la figura acotada.
    let mut zone = *zone;
    let found: Vec<Range3> = [ra.extent(a), rb.extent(b)].into_iter().flatten().collect();
    for k in 0..3 {
        for (n, r) in found.iter().enumerate() {
            let e = 0.02 * (r[k][1] - r[k][0]).max(1e-3);
            let r = [r[k][0] - e, r[k][1] + e];
            zone[k] = match n {
                0 => r,
                _ => [zone[k][0].max(r[0]), zone[k][1].min(r[1])],
            };
        }
        if !(zone[k][0] < zone[k][1]) {
            return Ok(Met::default());
        }
    }
    let size = len(std::array::from_fn(|k| zone[k][1] - zone[k][0]));
    let mut out = Met::default();
    let (ha, hb) = (ra.sheet(&zone)?, rb.sheet(&zone)?);
    if let (Geo::Line { p, d, span }, g, r, h) | (g, Geo::Line { p, d, span }, r, h) = (
        a,
        b,
        if hb.is_some() || rb.field.is_some() {
            &rb
        } else {
            &ra
        },
        ha.as_ref().or(hb.as_ref()),
    ) {
        let (p, d) = (p3(p), p3(d));
        let Some([lo, hi]) = reach(p, d, *span, &zone) else {
            return Ok(out);
        };
        let mut at = |t: f64| push(&mut out.points, add(p, t, d), 1e-7 * size);
        if let Some(h) = h {
            h.pierce(p, d, [lo, hi]).into_iter().for_each(at);
            return Ok(out);
        }
        for s in patches(g, Some(r), &zone, false) {
            let mut ev = s.level.evaluator();
            let mut f = |t: f64| s.level.at(&mut ev, add(p, t, d));
            for t in zeros(&mut f, lo, hi, 400, size) {
                if s.keep.margin(add(p, t, d)) >= -1e-9 * size {
                    at(t);
                }
            }
        }
        return Ok(out);
    }
    let mut parts: Vec<[P3; 2]> = Vec::new();
    match (&ha, &hb) {
        (Some(p), Some(q)) => p.common(q, size, &mut parts),
        (Some(h), None) | (None, Some(h)) => {
            let (g, r) = if ha.is_some() { (b, &rb) } else { (a, &ra) };
            for s in patches(g, Some(r), &zone, false) {
                let mut ev = s.level.evaluator();
                let mut f = |p: P3| s.level.at(&mut ev, p);
                h.cut(&mut f, &|p| s.keep.margin(p), size, &mut parts);
            }
        }
        _ => {
            let (sa, sb) = (
                patches(a, Some(&ra), &zone, true),
                patches(b, Some(&rb), &zone, true),
            );
            for p in &sa {
                for q in &sb {
                    trace(p, q, size, &mut parts);
                }
            }
        }
    }
    out.curves = chain(parts, 1e-6 * size);
    Ok(out)
}

fn push(v: &mut Vec<P3>, p: P3, tol: f64) {
    if is_finite(&p) && !v.iter().any(|q| len(sub(*q, p)) <= tol) {
        v.push(p);
    }
}

/// Ceros de una función en un intervalo, también los que solo tocan el cero.
fn zeros(f: &mut dyn FnMut(f64) -> f64, lo: f64, hi: f64, n: usize, size: f64) -> Vec<f64> {
    let at = |i: usize| lo + (hi - lo) * i as f64 / n as f64;
    let y: Vec<f64> = (0..=n).map(|i| f(at(i))).collect();
    let mut out: Vec<f64> = Vec::new();
    for i in 0..=n {
        if y[i] == 0.0 {
            out.push(at(i));
        } else if i < n && y[i] * y[i + 1] < 0.0 {
            let (mut a, mut b, s) = (at(i), at(i + 1), y[i].signum());
            for _ in 0..60 {
                let m = 0.5 * (a + b);
                if f(m) * s > 0.0 {
                    a = m;
                } else {
                    b = m;
                }
            }
            // Un salto cambia de signo sin pasar por el cero.
            let t = 0.5 * (a + b);
            if f(t).abs() < 1e-6 * (y[i].abs() + y[i + 1].abs() + size * 1e-3) {
                out.push(t);
            }
        } else if i > 0
            && i < n
            && y[i].abs() < y[i - 1].abs()
            && y[i].abs() <= y[i + 1].abs()
            && y[i - 1] * y[i + 1] > 0.0
        {
            // Mínimo del valor absoluto: puede ser un contacto.
            let (mut a, mut b) = (at(i - 1), at(i + 1));
            for _ in 0..80 {
                let (p, q) = (a + 0.382 * (b - a), a + 0.618 * (b - a));
                if f(p).abs() < f(q).abs() {
                    b = q;
                } else {
                    a = p;
                }
            }
            let t = 0.5 * (a + b);
            if f(t).abs() < 1e-10 * size {
                out.push(t);
            }
        }
    }
    out
}

/// Cortes de una figura del plano con `y = f(x)`.
fn flat(g: &Figure, f: &Bound) -> Met {
    let mut ev = f.evaluator();
    let mut out = Met::default();
    let Some(r) = extent(g) else { return out };
    let size = len(std::array::from_fn(|k| r[k][1] - r[k][0]));
    let mut run = |path: &dyn Fn(f64) -> P3, n: usize| {
        let mut h = |t: f64| {
            let p = path(t);
            p[1] - ev.at(&[p[0]])
        };
        for t in zeros(&mut h, 0.0, 1.0, n, size) {
            push(&mut out.points, path(t), 1e-7 * size);
        }
    };
    match g {
        Geo::Circle { c, r, .. } => {
            let c = p3(c);
            run(
                &|t| {
                    let (s, k) = (TAU * t).sin_cos();
                    [c[0] + r * k, c[1] + r * s, 0.0]
                },
                1200,
            );
        }
        g => {
            for l in outline(g, &[[0.0; 2]; 3]) {
                for w in l.windows(2) {
                    let d = sub(w[1], w[0]);
                    run(&|t| add(w[0], t, d), 400);
                }
            }
        }
    }
    out
}

/// Tramos comunes a dos partes de superficie.
fn trace<'a>(a: &'a Patch<'a>, b: &'a Patch<'a>, size: f64, out: &mut Vec<[P3; 2]>) {
    // Se recorre la malla de la curva, que ya es fina; la plana es exacta.
    let (a, b) = if a.level.is_flat() && !b.level.is_flat() {
        (b, a)
    } else {
        (a, b)
    };
    let fine = if b.level.is_flat() {
        a.mesh.clone()
    } else {
        refine(&a.mesh, size / 90.0)
    };
    let (mut ea, mut eb) = (a.level.evaluator(), b.level.evaluator());
    let (mut ea2, mut eb2) = (a.level.evaluator(), b.level.evaluator());
    let y: Vec<f64> = fine
        .points
        .iter()
        .map(|p| b.level.at(&mut eb, *p))
        .collect();
    let curved = !a.level.is_flat() || !b.level.is_flat();
    // Un nudo sobre la otra superficie no puede quedarse a los dos lados; en lo
    // curvo, el punto se afina después.
    let shift = if curved { 1e-12 * size } else { 0.0 };
    let y: Vec<f64> = y.into_iter().map(|y| y - shift).collect();
    // Un extremo de la curva está además en el borde de una de las partes.
    let mut corner = |x: P3| {
        let mut f = |p: P3| {
            let edge = a.keep.margin(p).min(b.keep.margin(p));
            [a.level.at(&mut ea2, p), b.level.at(&mut eb2, p), edge]
        };
        solve3(&mut f, x, size).unwrap_or(x)
    };
    let mut sides: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &fine.triangles {
        for k in 0..3 {
            let (i, j) = (t[k], t[(k + 1) % 3]);
            *sides.entry((i.min(j), i.max(j))).or_default() += 1;
        }
    }
    let mut done: HashMap<(u32, u32), Option<P3>> = HashMap::new();
    let mut cut = |i: u32, j: u32, corner: &mut dyn FnMut(P3) -> P3| -> Option<P3> {
        let e = (i.min(j), i.max(j));
        *done.entry(e).or_insert_with(|| {
            let (p, q) = (fine.points[e.0 as usize], fine.points[e.1 as usize]);
            let (s, t) = (y[e.0 as usize], y[e.1 as usize]);
            let mut x = add(p, s / (s - t), sub(q, p));
            if curved {
                x = settle(&a.level, &mut ea, &b.level, &mut eb, x, size)?;
            }
            Some(if sides[&e] == 1 { corner(x) } else { x })
        })
    };
    for t in &fine.triangles {
        let side = t.map(|i| y[i as usize] >= 0.0);
        if t.iter().any(|i| !y[*i as usize].is_finite()) || side[0] == side[1] && side[1] == side[2]
        {
            continue;
        }
        let mut ends = Vec::new();
        for k in 0..3 {
            let (i, j) = (k, (k + 1) % 3);
            if side[i] != side[j] {
                ends.extend(cut(t[i], t[j], &mut corner));
            }
        }
        if let [p, q] = ends[..] {
            clip(p, q, &b.keep, &a.keep, size, &mut corner, out);
        }
    }
}

/// Lleva un punto a la curva común con el método de Newton.
fn settle(
    a: &Level,
    ea: &mut Option<Evaluator>,
    b: &Level,
    eb: &mut Option<Evaluator>,
    start: P3,
    size: f64,
) -> Option<P3> {
    let mut x = start;
    let h = 1e-6 * size;
    for _ in 0..12 {
        let (f, g) = (a.at(ea, x), b.at(eb, x));
        if f.abs().max(g.abs()) < 1e-12 * size {
            break;
        }
        let slope = |l: &Level, e: &mut Option<Evaluator>| -> P3 {
            std::array::from_fn(|k| {
                let mut p = x;
                p[k] += h;
                let hi = l.at(e, p);
                p[k] -= 2.0 * h;
                (hi - l.at(e, p)) / (2.0 * h)
            })
        };
        let (u, v) = (slope(a, ea), slope(b, eb));
        // El paso más corto que anula las dos funciones.
        let (uu, vv, uv) = (dot(u, u), dot(v, v), dot(u, v));
        let det = uu * vv - uv * uv;
        if !(det > 1e-12 * uu * vv) {
            break;
        }
        let (s, t) = ((f * vv - g * uv) / det, (g * uu - f * uv) / det);
        x = add(add(x, -s, u), -t, v);
    }
    let ok = is_finite(&x) && len(sub(x, start)) < 0.05 * size;
    ok.then_some(x)
}

/// Solución de tres ecuaciones cerca de un punto.
fn solve3(f: &mut dyn FnMut(P3) -> P3, start: P3, size: f64) -> Option<P3> {
    let (mut x, h) = (start, 1e-7 * size);
    for _ in 0..12 {
        let y = f(x);
        // Columnas de la jacobiana.
        let j: [P3; 3] = std::array::from_fn(|k| {
            let (mut p, mut q) = (x, x);
            p[k] += h;
            q[k] -= h;
            let (a, b) = (f(p), f(q));
            std::array::from_fn(|i| (a[i] - b[i]) / (2.0 * h))
        });
        let det = dot(j[0], cross(j[1], j[2]));
        if det.abs() < 1e-9 {
            return None;
        }
        let d = [
            dot(y, cross(j[1], j[2])) / det,
            dot(j[0], cross(y, j[2])) / det,
            dot(j[0], cross(j[1], y)) / det,
        ];
        x = sub(x, d);
        if len(d) < 1e-13 * size {
            break;
        }
    }
    (is_finite(&x) && len(sub(x, start)) < 0.02 * size).then_some(x)
}

/// Divide los triángulos con lados más largos que `h`.
fn refine(m: &Mesh, h: f64) -> Mesh {
    let mut m = m.clone();
    for _ in 0..8 {
        let long = m.triangles.iter().any(|t| {
            (0..3).any(|k| {
                let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                len(sub(m.points[a], m.points[b])) > h
            })
        });
        if !long || m.triangles.len() > 60_000 {
            break;
        }
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        let mut out = Vec::with_capacity(4 * m.triangles.len());
        for t in &m.triangles {
            let q: [u32; 3] = std::array::from_fn(|k| {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    let (p, q) = (m.points[a as usize], m.points[b as usize]);
                    m.points.push(add(p, 0.5, sub(q, p)));
                    m.points.len() as u32 - 1
                })
            });
            out.extend([
                [t[0], q[0], q[2]],
                [q[0], t[1], q[1]],
                [q[2], q[1], t[2]],
                q,
            ]);
        }
        m.triangles = out;
    }
    m
}

/// Conserva la parte de un tramo que pertenece a las dos superficies.
fn clip(
    p: P3,
    q: P3,
    a: &Keep,
    b: &Keep,
    size: f64,
    corner: &mut dyn FnMut(P3) -> P3,
    out: &mut Vec<[P3; 2]>,
) {
    let d = sub(q, p);
    let l = len(d);
    if l <= 1e-12 * size {
        return;
    }
    let n = (l / size * 400.0).ceil().clamp(1.0, 800.0) as usize;
    let tol = 1e-9 * size;
    let inside = |t: f64| {
        let x = add(p, t, d);
        a.margin(x).min(b.margin(x)) >= -tol
    };
    let mut edge = |mut yes: f64, mut no: f64| {
        for _ in 0..50 {
            let m = 0.5 * (yes + no);
            if inside(m) {
                yes = m;
            } else {
                no = m;
            }
        }
        corner(add(p, yes, d))
    };
    let mut from = inside(0.0).then_some(p);
    let mut last = 0.0;
    for i in 1..=n {
        let t = i as f64 / n as f64;
        match (inside(t), from) {
            (true, None) => from = Some(edge(t, last)),
            (false, Some(s)) => {
                out.push([s, edge(last, t)]);
                from = None;
            }
            _ => {}
        }
        last = t;
    }
    if let Some(s) = from {
        out.push([s, q]);
    }
}

/// Une tramos sueltos en líneas quebradas.
pub fn chain(parts: Vec<[P3; 2]>, tol: f64) -> Vec<Vec<P3>> {
    let cell = |p: P3| p.map(|x| (x / tol).round() as i64);
    // Los extremos que coinciden pueden caer en celdas vecinas.
    let mut ids: HashMap<[i64; 3], usize> = HashMap::new();
    let mut nodes: Vec<(P3, Vec<usize>)> = Vec::new();
    let mut find = |p: P3| {
        let c = cell(p);
        for k in 0..27 {
            let q = [c[0] + k % 3 - 1, c[1] + k / 3 % 3 - 1, c[2] + k / 9 - 1];
            if let Some(&i) = ids.get(&q) {
                return i;
            }
        }
        nodes.push((p, Vec::new()));
        ids.insert(c, nodes.len() - 1);
        nodes.len() - 1
    };
    let mut seen = std::collections::HashSet::new();
    let links: Vec<[usize; 2]> = parts
        .iter()
        .map(|p| [find(p[0]), find(p[1])])
        .filter(|[a, b]| a != b && seen.insert((*a.min(b), *a.max(b))))
        .collect();
    for (i, l) in links.iter().enumerate() {
        nodes[l[0]].1.push(i);
        nodes[l[1]].1.push(i);
    }
    let mut used = vec![false; links.len()];
    let mut out = Vec::new();
    // Primero las abiertas, desde un extremo; después las cerradas.
    let mut starts: Vec<usize> = (0..nodes.len())
        .filter(|i| nodes[*i].1.len() != 2)
        .collect();
    starts.extend(0..nodes.len());
    for s in starts {
        while let Some(&first) = nodes[s].1.iter().find(|l| !used[**l]) {
            let mut line = vec![nodes[s].0];
            let (mut at, mut next) = (s, Some(first));
            while let Some(l) = next {
                used[l] = true;
                at = if links[l][0] == at {
                    links[l][1]
                } else {
                    links[l][0]
                };
                line.push(nodes[at].0);
                next = (nodes[at].1.len() == 2)
                    .then(|| nodes[at].1.iter().copied().find(|l| !used[*l]))
                    .flatten();
            }
            out.push(line);
        }
    }
    out
}

/// Longitud de una línea quebrada.
pub fn line_length(l: &[P3]) -> f64 {
    l.windows(2).map(|w| len(sub(w[1], w[0]))).sum()
}
