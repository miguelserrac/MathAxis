//! Construcciones geométricas en forma cerrada: cada figura guarda las
//! expresiones de sus datos, de modo que un cambio en un punto o en un
//! parámetro llega a todo lo que depende de él.

use crate::{
    calculus::diff,
    expr::{Branch, CmpOp, Cond, Const, Expr, Func},
    model::{Dom, Surface},
    program::eval_const,
    simplify::canonical,
    strings::S,
};

type V = Vec<Expr>;

/// Parte de una recta que ocupa un objeto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Segment,
    Ray,
    Line,
}

impl Span {
    pub fn range(self) -> [f64; 2] {
        match self {
            Span::Segment => [0.0, 1.0],
            Span::Ray => [0.0, f64::INFINITY],
            Span::Line => [f64::NEG_INFINITY, f64::INFINITY],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Distance,
    Angle,
    Length,
    Perimeter,
    Area,
    Volume,
}

/// Figura con sus datos: expresiones, o números al dibujarla.
#[derive(Clone, Debug, PartialEq)]
pub enum Geo<T = Expr> {
    Point(Vec<T>),
    /// `p + t d` con `t` en el intervalo de `span`.
    Line {
        p: Vec<T>,
        d: Vec<T>,
        span: Span,
    },
    /// En el espacio, `n` es la normal de su plano; en el plano está vacía.
    Circle {
        c: Vec<T>,
        r: T,
        n: Vec<T>,
    },
    Polygon(Vec<Vec<T>>),
    Plane {
        p: Vec<T>,
        n: Vec<T>,
    },
    Sphere {
        c: Vec<T>,
        r: T,
    },
    /// Con tapas en `a` y `b`.
    Cylinder {
        a: Vec<T>,
        b: Vec<T>,
        r: T,
    },
    /// Base en `a` y vértice en `b`.
    Cone {
        a: Vec<T>,
        b: Vec<T>,
        r: T,
    },
    /// Poliedro: vértices y caras.
    Solid {
        v: Vec<Vec<T>>,
        f: Vec<Vec<usize>>,
        area: T,
        volume: T,
    },
    /// Gráfica de una función: `y = f(x)` o `z = f(x, y)`.
    Graph {
        dim: usize,
        f: Expr,
    },
    /// Superficie escrita por el usuario.
    Skin(Box<Skin>),
    /// Varias soluciones; alguna puede no existir.
    Many(Vec<Geo<T>>),
    /// Intersección sin forma cerrada: se calcula al dibujarla.
    Meet(Box<Geo<T>>, Box<Geo<T>>),
    Measure {
        what: What,
        value: T,
        of: Vec<Geo<T>>,
    },
}

/// Superficie que no es una de las figuras.
#[derive(Clone, Debug, PartialEq)]
pub enum Skin {
    /// `f(x, y, z) = 0` donde se cumplen las condiciones.
    Level { f: Expr, only: Vec<Cond> },
    /// Paramétrica, o en coordenadas cilíndricas o esféricas.
    Sheet(Box<Surface>),
}

impl<T> Geo<T> {
    pub fn visit<'a>(&'a self, f: &mut dyn FnMut(&'a T)) {
        match self {
            Geo::Point(v) => v.iter().for_each(f),
            Geo::Line { p, d, .. } => p.iter().chain(d).for_each(f),
            Geo::Circle { c, r, n } => c.iter().chain([r]).chain(n).for_each(f),
            Geo::Polygon(v) => v.iter().flatten().for_each(f),
            Geo::Plane { p, n } => p.iter().chain(n).for_each(f),
            Geo::Sphere { c, r } => c.iter().chain([r]).for_each(f),
            Geo::Cylinder { a, b, r } | Geo::Cone { a, b, r } => {
                a.iter().chain(b).chain([r]).for_each(f);
            }
            Geo::Solid {
                v, area, volume, ..
            } => v.iter().flatten().chain([area, volume]).for_each(f),
            Geo::Graph { .. } | Geo::Skin(_) => {}
            Geo::Many(v) => v.iter().for_each(|g| g.visit(f)),
            Geo::Meet(a, b) => {
                a.visit(f);
                b.visit(f);
            }
            Geo::Measure { value, of, .. } => {
                f(value);
                of.iter().for_each(|g| g.visit(f));
            }
        }
    }

    /// La misma figura con otros datos, en el orden de [`Geo::visit`].
    pub fn map<U>(&self, f: &mut dyn FnMut(&T) -> U) -> Geo<U> {
        fn all<T, U>(v: &[T], f: &mut dyn FnMut(&T) -> U) -> Vec<U> {
            v.iter().map(f).collect()
        }
        match self {
            Geo::Point(v) => Geo::Point(all(v, f)),
            Geo::Line { p, d, span } => Geo::Line {
                p: all(p, f),
                d: all(d, f),
                span: *span,
            },
            Geo::Circle { c, r, n } => Geo::Circle {
                c: all(c, f),
                r: f(r),
                n: all(n, f),
            },
            Geo::Polygon(v) => Geo::Polygon(v.iter().map(|p| all(p, f)).collect()),
            Geo::Plane { p, n } => Geo::Plane {
                p: all(p, f),
                n: all(n, f),
            },
            Geo::Sphere { c, r } => Geo::Sphere {
                c: all(c, f),
                r: f(r),
            },
            Geo::Cylinder { a, b, r } => Geo::Cylinder {
                a: all(a, f),
                b: all(b, f),
                r: f(r),
            },
            Geo::Cone { a, b, r } => Geo::Cone {
                a: all(a, f),
                b: all(b, f),
                r: f(r),
            },
            Geo::Solid {
                v,
                f: faces,
                area,
                volume,
            } => Geo::Solid {
                v: v.iter().map(|p| all(p, f)).collect(),
                f: faces.clone(),
                area: f(area),
                volume: f(volume),
            },
            Geo::Graph { dim, f } => Geo::Graph {
                dim: *dim,
                f: f.clone(),
            },
            Geo::Skin(s) => Geo::Skin(s.clone()),
            Geo::Many(v) => Geo::Many(v.iter().map(|g| g.map(f)).collect()),
            Geo::Meet(a, b) => Geo::Meet(Box::new(a.map(f)), Box::new(b.map(f))),
            Geo::Measure { what, value, of } => Geo::Measure {
                what: *what,
                value: f(value),
                of: of.iter().map(|g| g.map(f)).collect(),
            },
        }
    }

    /// Dimensión del espacio en el que vive.
    pub fn dim(&self) -> usize {
        match self {
            Geo::Point(v) => v.len(),
            Geo::Line { p, .. } => p.len(),
            Geo::Circle { c, .. } => c.len(),
            Geo::Polygon(v) => v.first().map_or(2, Vec::len),
            Geo::Graph { dim, .. } => *dim,
            Geo::Many(v) => v.first().map_or(2, Geo::dim),
            Geo::Meet(a, b) => a.dim().max(b.dim()),
            Geo::Measure { of, .. } => of.iter().map(Geo::dim).max().unwrap_or(2),
            _ => 3,
        }
    }

    /// Superficie del espacio, con cuerpo o sin él.
    pub fn is_surface(&self) -> bool {
        matches!(
            self,
            Geo::Plane { .. }
                | Geo::Sphere { .. }
                | Geo::Cylinder { .. }
                | Geo::Cone { .. }
                | Geo::Solid { .. }
                | Geo::Graph { dim: 3, .. }
                | Geo::Skin(_)
        )
    }

    /// No se extiende hasta el infinito.
    pub fn is_bounded(&self) -> bool {
        match self {
            Geo::Line { span, .. } => *span == Span::Segment,
            Geo::Plane { .. } | Geo::Graph { .. } => false,
            Geo::Skin(s) => match &**s {
                Skin::Level { .. } => false,
                Skin::Sheet(s) => s.dom.iter().all(|d| matches!(d, Dom::Fixed(..))),
            },
            Geo::Many(v) => v.iter().all(Geo::is_bounded),
            Geo::Meet(a, b) => a.is_bounded() || b.is_bounded(),
            _ => true,
        }
    }

    pub fn noun(&self) -> S {
        match self {
            Geo::Point(_) => S::Point,
            Geo::Line { span, .. } => match span {
                Span::Segment => S::Segment,
                Span::Ray => S::Ray,
                Span::Line => S::StraightLine,
            },
            Geo::Circle { .. } => S::Circle,
            Geo::Polygon(_) => S::Polygon,
            Geo::Plane { .. } => S::PlaneObject,
            Geo::Sphere { .. } => S::Sphere,
            Geo::Cylinder { .. } => S::Cylinder,
            Geo::Cone { .. } => S::Cone,
            Geo::Solid { .. } => S::Polyhedron,
            Geo::Graph { .. } => S::Function,
            Geo::Skin(_) => S::Surface,
            Geo::Many(v) => match v.first() {
                Some(Geo::Line { .. }) => S::Lines,
                _ => S::Points,
            },
            Geo::Meet(..) => S::Intersection,
            Geo::Measure { what, .. } => what.noun(),
        }
    }
}

impl What {
    pub fn noun(self) -> S {
        match self {
            What::Distance => S::Distance,
            What::Angle => S::Angle,
            What::Length => S::Length,
            What::Perimeter => S::Perimeter,
            What::Area => S::Area,
            What::Volume => S::Volume,
        }
    }
}

impl Geo {
    /// Funciones de las gráficas y superficies que intervienen.
    pub fn functions<'a>(&'a self, f: &mut dyn FnMut(&'a Expr)) {
        match self {
            Geo::Graph { f: e, .. } => f(e),
            Geo::Skin(s) => match &**s {
                Skin::Level { f: e, only } => {
                    f(e);
                    only.iter().for_each(|c| {
                        f(&c.lhs);
                        f(&c.rhs);
                    });
                }
                Skin::Sheet(s) => {
                    s.pos.iter().for_each(&mut *f);
                    for d in &s.dom {
                        if let Dom::Fixed(a, b) = d {
                            f(a);
                            f(b);
                        }
                    }
                }
            },
            Geo::Many(v) => v.iter().for_each(|g| g.functions(f)),
            Geo::Meet(a, b) => {
                a.functions(f);
                b.functions(f);
            }
            Geo::Measure { of, .. } => of.iter().for_each(|g| g.functions(f)),
            _ => {}
        }
    }

    /// Variables de esas funciones.
    pub fn coords<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Geo::Graph { dim, .. } => out.extend(&["x", "y"][..dim - 1]),
            Geo::Skin(s) => match &**s {
                Skin::Level { .. } => out.extend(["x", "y", "z"]),
                Skin::Sheet(s) => out.extend(s.vars.iter().map(|v| &**v)),
            },
            Geo::Many(v) => v.iter().for_each(|g| g.coords(out)),
            Geo::Meet(a, b) => {
                a.coords(out);
                b.coords(out);
            }
            Geo::Measure { of, .. } => of.iter().for_each(|g| g.coords(out)),
            _ => {}
        }
        let mut seen = std::collections::HashSet::new();
        out.retain(|v| seen.insert(*v));
    }

    /// Superficie `f(x, y, z) = 0`; un plano o una esfera se reconocen, y sus
    /// cortes son exactos.
    pub fn level(f: Expr, only: Vec<Cond>) -> Geo {
        let known = only
            .is_empty()
            .then(|| plane_of(&f).or_else(|| sphere_of(&f)));
        known
            .flatten()
            .unwrap_or_else(|| Geo::Skin(Box::new(Skin::Level { f, only })))
    }
}

const XYZ: [&str; 3] = ["x", "y", "z"];

fn at_origin(e: &Expr) -> Expr {
    fold(&e.subst(&|v| XYZ.contains(&v).then(|| Expr::int(0))))
}

/// Derivadas de `f` por coordenadas, si ninguna de ellas depende del punto.
fn gradient(f: &Expr) -> Option<V> {
    XYZ.iter()
        .map(|v| diff(f, v, 1).ok().map(|e| canonical(&e)))
        .collect()
}

fn fixed(e: &Expr) -> bool {
    !XYZ.iter().any(|v| e.has_var(v))
}

fn plane_of(f: &Expr) -> Option<Geo> {
    if f.size() > FOLD {
        return None;
    }
    let n = gradient(f)?;
    if !n.iter().all(fixed) || n.iter().all(Expr::is_zero) {
        return None;
    }
    let k = div(&at_origin(f).neg(), &dot(&n, &n));
    let p = n.iter().map(|x| fold(&mul(&k, x))).collect();
    Some(Geo::Plane { p, n })
}

fn sphere_of(f: &Expr) -> Option<Geo> {
    if f.size() > FOLD {
        return None;
    }
    let g = gradient(f)?;
    let k = canonical(&diff(&g[0], "x", 1).ok()?);
    if !fixed(&k) || k.is_zero() {
        return None;
    }
    // El gradiente de una esfera es `k (p - c)`: crece igual en los tres ejes.
    for (i, e) in g.iter().enumerate() {
        for (j, v) in XYZ.iter().enumerate() {
            let d = canonical(&diff(e, v, 1).ok()?);
            if (i == j && d != k) || (i != j && !d.is_zero()) {
                return None;
            }
        }
    }
    let c: V = g
        .iter()
        .map(|e| fold(&div(&at_origin(e).neg(), &k)))
        .collect();
    let r2 = fold(&minus(
        &dot(&c, &c),
        &div(&mul(&Expr::int(2), &at_origin(f)), &k),
    ));
    if constant(&r2).is_some_and(|r| r <= 0.0) {
        return None;
    }
    let r = fold(&Expr::func(Func::Sqrt, r2));
    Some(Geo::Sphere { c, r })
}

// ----------------------------------------------------------------- vectores

/// A partir de este tamaño, lo que no depende de nada pasa a ser un número.
const FOLD: usize = 60;

fn fold(e: &Expr) -> Expr {
    let n = e.size();
    if n > 3000 {
        return e.clone();
    }
    let c = canonical(e);
    let big = |e: &Expr| e.size() > FOLD || e.any(&|x| matches!(x, Expr::Piecewise(..)));
    if big(&c) && c.vars().is_empty() {
        if let Ok(x) = eval_const(&c, &|_| None) {
            return Expr::real(x);
        }
    }
    c
}

fn sum(v: Vec<Expr>) -> Expr {
    fold(&Expr::Add(v))
}
fn mul(a: &Expr, b: &Expr) -> Expr {
    fold(&Expr::Mul(vec![a.clone(), b.clone()]))
}
fn div(a: &Expr, b: &Expr) -> Expr {
    fold(&Expr::Mul(vec![a.clone(), b.clone().recip()]))
}
fn minus(a: &Expr, b: &Expr) -> Expr {
    fold(&a.clone().sub(b.clone()))
}
fn sqrt(a: &Expr) -> Expr {
    fold(&Expr::func(Func::Sqrt, a.clone()))
}
fn abs(a: &Expr) -> Expr {
    fold(&Expr::func(Func::Abs, a.clone()))
}
pub fn sub(a: &[Expr], b: &[Expr]) -> V {
    a.iter().zip(b).map(|(a, b)| minus(a, b)).collect()
}
pub fn dot(a: &[Expr], b: &[Expr]) -> Expr {
    sum(a.iter().zip(b).map(|(a, b)| mul(a, b)).collect())
}
fn scale(k: &Expr, v: &[Expr]) -> V {
    v.iter().map(|x| mul(k, x)).collect()
}
/// `p + k d`.
fn along(p: &[Expr], k: &Expr, d: &[Expr]) -> V {
    p.iter()
        .zip(d)
        .map(|(p, d)| sum(vec![p.clone(), mul(k, d)]))
        .collect()
}
pub fn cross(a: &[Expr], b: &[Expr]) -> V {
    let m = |i: usize, j: usize| minus(&mul(&a[i], &b[j]), &mul(&a[j], &b[i]));
    vec![m(1, 2), m(2, 0), m(0, 1)]
}
/// Componente del producto vectorial de dos vectores del plano.
fn wedge(a: &[Expr], b: &[Expr]) -> Expr {
    minus(&mul(&a[0], &b[1]), &mul(&a[1], &b[0]))
}
fn perp(a: &[Expr]) -> V {
    vec![fold(&a[1].clone().neg()), a[0].clone()]
}
pub fn norm(a: &[Expr]) -> Expr {
    sqrt(&dot(a, a))
}
fn half(e: &Expr) -> Expr {
    mul(&Expr::rat(1, 2), e)
}
fn undefined() -> Expr {
    Expr::real(f64::NAN)
}

fn constant(e: &Expr) -> Option<f64> {
    e.vars()
        .is_empty()
        .then(|| eval_const(e, &|_| None).ok())
        .flatten()
}

/// Un punto que solo existe si se cumplen unas condiciones.
fn only_if(p: V, conds: Vec<(Expr, CmpOp, Expr)>) -> V {
    let mut left = Vec::new();
    for (a, op, b) in conds {
        match (constant(&a), constant(&b)) {
            (Some(x), Some(y)) => {
                // Tocar justo en el extremo cuenta, aunque el redondeo diga que no.
                let e = 1e-12 * (1.0 + x.abs().max(y.abs()));
                let ok = match op {
                    CmpOp::Le | CmpOp::Lt => x <= y + e,
                    _ => x >= y - e,
                };
                if !ok {
                    return vec![undefined(); p.len()];
                }
            }
            _ => left.push(Cond { lhs: a, op, rhs: b }),
        }
    }
    if left.is_empty() {
        return p;
    }
    p.into_iter()
        .map(|value| {
            Expr::Piecewise(
                vec![Branch {
                    conds: left.clone(),
                    value,
                }],
                None,
            )
        })
        .collect()
}

fn inside(t: &Expr, span: Span) -> Vec<(Expr, CmpOp, Expr)> {
    let lo = (t.clone(), CmpOp::Ge, Expr::int(0));
    match span {
        Span::Line => Vec::new(),
        Span::Ray => vec![lo],
        Span::Segment => vec![lo, (t.clone(), CmpOp::Le, Expr::int(1))],
    }
}

fn exists(g: &Geo) -> bool {
    let mut ok = true;
    g.visit(&mut |e| ok &= constant(e).is_none_or(f64::is_finite));
    ok
}

// ------------------------------------------------------------ construcciones

pub fn midpoint(a: &[Expr], b: &[Expr]) -> V {
    a.iter()
        .zip(b)
        .map(|(a, b)| half(&sum(vec![a.clone(), b.clone()])))
        .collect()
}

/// Circunferencia que pasa por tres puntos.
pub fn circle3(a: &[Expr], b: &[Expr], c: &[Expr]) -> Geo {
    let (u, v) = (sub(b, a), sub(c, a));
    let (uu, vv, uv) = (dot(&u, &u), dot(&v, &v), dot(&u, &v));
    // El centro es `a + s u + t v`.
    let den = fold(&Expr::Mul(vec![
        Expr::int(2),
        minus(&mul(&uu, &vv), &mul(&uv, &uv)),
    ]));
    let s = div(&mul(&vv, &minus(&uu, &uv)), &den);
    let t = div(&mul(&uu, &minus(&vv, &uv)), &den);
    let w: V = u
        .iter()
        .zip(&v)
        .map(|(x, y)| sum(vec![mul(&s, x), mul(&t, y)]))
        .collect();
    Geo::Circle {
        c: a.iter()
            .zip(&w)
            .map(|(a, w)| sum(vec![a.clone(), w.clone()]))
            .collect(),
        r: norm(&w),
        n: if a.len() == 3 {
            cross(&u, &v)
        } else {
            Vec::new()
        },
    }
}

pub fn plane3(a: &[Expr], b: &[Expr], c: &[Expr]) -> Geo {
    Geo::Plane {
        p: a.to_vec(),
        n: cross(&sub(b, a), &sub(c, a)),
    }
}

/// Mediatriz de dos puntos; en el espacio, el plano mediador.
pub fn mediator(a: &[Expr], b: &[Expr]) -> Geo {
    let (p, d) = (midpoint(a, b), sub(b, a));
    if a.len() == 3 {
        Geo::Plane { p, n: d }
    } else {
        Geo::Line {
            p,
            d: perp(&d),
            span: Span::Line,
        }
    }
}

/// Bisectriz del ángulo `abc`.
pub fn bisector(a: &[Expr], b: &[Expr], c: &[Expr]) -> Geo {
    let (u, v) = (sub(a, b), sub(c, b));
    let (nu, nv) = (norm(&u), norm(&v));
    // Los dos lados con la misma longitud: así no hay divisiones.
    Geo::Line {
        p: b.to_vec(),
        d: u.iter()
            .zip(&v)
            .map(|(u, v)| sum(vec![mul(&nv, u), mul(&nu, v)]))
            .collect(),
        span: Span::Line,
    }
}

/// Perpendicular a una recta o a un plano por un punto.
pub fn perpendicular(g: &Geo, q: &[Expr]) -> Option<Geo> {
    let d = match g {
        Geo::Line { d, .. } if d.len() == 2 => perp(d),
        // En el espacio, la que además corta a la recta.
        Geo::Line { p, d, .. } => {
            let t = div(&dot(&sub(q, p), d), &dot(d, d));
            sub(&along(p, &t, d), q)
        }
        Geo::Plane { n, .. } => n.clone(),
        _ => return None,
    };
    Some(Geo::Line {
        p: q.to_vec(),
        d,
        span: Span::Line,
    })
}

pub fn parallel(g: &Geo, q: &[Expr]) -> Option<Geo> {
    match g {
        Geo::Line { d, .. } => Some(Geo::Line {
            p: q.to_vec(),
            d: d.clone(),
            span: Span::Line,
        }),
        Geo::Plane { n, .. } => Some(Geo::Plane {
            p: q.to_vec(),
            n: n.clone(),
        }),
        _ => None,
    }
}

/// Tangentes a una circunferencia desde un punto.
pub fn tangents(c: &[Expr], r: &Expr, q: &[Expr]) -> Geo {
    let u = sub(q, c);
    let d2 = dot(&u, &u);
    let r2 = mul(r, r);
    let a = div(&r2, &d2);
    let h = div(&mul(r, &sqrt(&minus(&d2, &r2))), &d2);
    let w = perp(&u);
    let one = |h: &Expr| {
        let v: V = u
            .iter()
            .zip(&w)
            .map(|(u, w)| sum(vec![mul(&a, u), mul(h, w)]))
            .collect();
        Geo::Line {
            p: along(c, &Expr::int(1), &v),
            d: perp(&v),
            span: Span::Line,
        }
    };
    let (a, b) = (one(&h), one(&fold(&h.clone().neg())));
    // Desde un punto de la propia circunferencia solo hay una.
    if constant(&h) == Some(0.0) {
        a
    } else {
        Geo::Many(vec![a, b])
    }
}

/// Punto de un objeto según un número: de 0 a 1 en los que se recorren enteros
/// y la abscisa en una gráfica.
pub fn point_on(g: &Geo, t: &Expr) -> Option<V> {
    Some(match g {
        Geo::Line { p, d, .. } => along(p, t, d),
        Geo::Circle { c, r, n } if n.is_empty() => {
            let a = fold(&Expr::Mul(vec![
                Expr::int(2),
                Expr::Const(Const::Pi),
                t.clone(),
            ]));
            let f = |f| fold(&Expr::func(f, a.clone()));
            along(c, r, &[f(Func::Cos), f(Func::Sin)])
        }
        Geo::Polygon(v) => {
            let n = v.len();
            let k = |i: usize| Expr::rat(i as i64, n as i64);
            (0..v[0].len())
                .map(|j| {
                    let br = (0..n)
                        .map(|i| {
                            let (a, b) = (&v[i][j], &v[(i + 1) % n][j]);
                            let s =
                                fold(&Expr::Mul(vec![Expr::int(n as i64), t.clone().sub(k(i))]));
                            Branch {
                                conds: vec![
                                    Cond {
                                        lhs: k(i),
                                        op: CmpOp::Le,
                                        rhs: t.clone(),
                                    },
                                    Cond {
                                        lhs: t.clone(),
                                        op: CmpOp::Le,
                                        rhs: k(i + 1),
                                    },
                                ],
                                value: sum(vec![a.clone(), mul(&s, &minus(b, a))]),
                            }
                        })
                        .collect();
                    fold(&Expr::Piecewise(br, None))
                })
                .collect()
        }
        Geo::Graph { dim: 2, f } => vec![t.clone(), fold(&f.subst1("x", t))],
        _ => return None,
    })
}

/// Intervalo del número que recorre un objeto en [`point_on`].
pub fn run(g: &Geo) -> [i64; 2] {
    match g {
        Geo::Line {
            span: Span::Line, ..
        }
        | Geo::Graph { .. } => [-10, 10],
        Geo::Line {
            span: Span::Ray, ..
        } => [0, 10],
        _ => [0, 1],
    }
}

// ------------------------------------------------------------------- cuerpos

/// Prisma sobre un polígono; `h` es su altura o la arista lateral.
pub fn prism(base: &[V], h: &V) -> Geo {
    let up = if h.len() == 1 {
        rise(base, &h[0])
    } else {
        h.clone()
    };
    let n = base.len();
    let mut v = base.to_vec();
    v.extend(base.iter().map(|p| along(p, &Expr::int(1), &up)));
    let mut f = vec![(0..n).rev().collect(), (n..2 * n).collect()];
    f.extend((0..n).map(|i| {
        let j = (i + 1) % n;
        vec![i, j, n + j, n + i]
    }));
    let (area2, sides) = (doubled(base), sides(base));
    let side = sides
        .iter()
        .map(|s| norm(&cross(s, &up)))
        .chain([norm(&area2)]);
    Geo::Solid {
        area: sum(side.collect()),
        volume: half(&abs(&dot(&area2, &up))),
        v,
        f,
    }
}

/// Pirámide sobre un polígono; `h` es su altura o su vértice.
pub fn pyramid(base: &[V], h: &V) -> Geo {
    let n = base.len();
    let top = if h.len() == 1 {
        let mid = centroid(base);
        along(&mid, &Expr::int(1), &rise(base, &h[0]))
    } else {
        h.clone()
    };
    let mut f: Vec<Vec<usize>> = vec![(0..n).rev().collect()];
    f.extend((0..n).map(|i| vec![i, (i + 1) % n, n]));
    let area2 = doubled(base);
    let slant = sides(base)
        .iter()
        .zip(base)
        .map(|(s, p)| half(&norm(&cross(s, &sub(&top, p)))))
        .chain([half(&norm(&area2))])
        .collect();
    let to = sub(&top, &base[0]);
    let mut v = base.to_vec();
    v.push(top);
    Geo::Solid {
        area: sum(slant),
        volume: mul(&Expr::rat(1, 6), &abs(&dot(&area2, &to))),
        v,
        f,
    }
}

fn sides(v: &[V]) -> Vec<V> {
    (0..v.len())
        .map(|i| sub(&v[(i + 1) % v.len()], &v[i]))
        .collect()
}

/// Vector normal a un polígono del espacio con el doble de su área.
fn doubled(v: &[V]) -> V {
    let parts: Vec<V> = (1..v.len() - 1)
        .map(|i| cross(&sub(&v[i], &v[0]), &sub(&v[i + 1], &v[0])))
        .collect();
    (0..3)
        .map(|k| sum(parts.iter().map(|p| p[k].clone()).collect()))
        .collect()
}

/// Vector perpendicular a un polígono con la longitud `h`.
fn rise(base: &[V], h: &Expr) -> V {
    let n = doubled(base);
    scale(&div(h, &norm(&n)), &n)
}

/// Media de los vértices.
pub fn centroid(v: &[V]) -> V {
    let k = Expr::rat(1, v.len() as i64);
    (0..v[0].len())
        .map(|j| mul(&k, &sum(v.iter().map(|p| p[j].clone()).collect())))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regular {
    Tetrahedron,
    Cube,
    Octahedron,
    Dodecahedron,
    Icosahedron,
}

/// Poliedro regular de centro `c` y arista `a`.
pub fn regular(kind: Regular, c: &[Expr], a: &Expr) -> Geo {
    use Regular::*;
    let root = |n: i64| Expr::func(Func::Sqrt, Expr::int(n));
    let q = |n, d| Expr::rat(n, d);
    let prod = |v: Vec<Expr>| canonical(&Expr::Mul(v));
    let one = Expr::int(1);
    let phi = canonical(&Expr::Mul(vec![
        q(1, 2),
        Expr::Add(vec![one.clone(), root(5)]),
    ]));
    let inv = canonical(&Expr::Add(vec![phi.clone(), Expr::int(-1)]));
    let zero = Expr::int(0);
    // Vértices para la arista 1, área y volumen.
    let signs = |p: [Expr; 3], out: &mut Vec<V>| {
        for k in 0..8 {
            let v: V = (0..3)
                .map(|j| {
                    if k >> j & 1 == 1 {
                        canonical(&p[j].clone().neg())
                    } else {
                        p[j].clone()
                    }
                })
                .collect();
            if !out.contains(&v) {
                out.push(v);
            }
        }
    };
    let turns = |p: [Expr; 3], out: &mut Vec<V>| {
        let [x, y, z] = p;
        signs([x.clone(), y.clone(), z.clone()], out);
        signs([z.clone(), x.clone(), y.clone()], out);
        signs([y, z, x], out);
    };
    let mut v: Vec<V> = Vec::new();
    let (area, volume) = match kind {
        Tetrahedron => {
            // Apoyado en una cara horizontal.
            let low = prod(vec![q(-1, 12), root(6)]);
            let r = prod(vec![q(1, 3), root(3)]);
            let back = prod(vec![q(-1, 6), root(3)]);
            v.push(vec![r, zero.clone(), low.clone()]);
            v.push(vec![back.clone(), q(1, 2), low.clone()]);
            v.push(vec![back, q(-1, 2), low]);
            v.push(vec![zero.clone(), zero, prod(vec![q(1, 4), root(6)])]);
            (root(3), prod(vec![q(1, 12), root(2)]))
        }
        Cube => {
            signs([q(1, 2), q(1, 2), q(1, 2)], &mut v);
            (Expr::int(6), one)
        }
        Octahedron => {
            let r = prod(vec![q(1, 2), root(2)]);
            turns([r, zero.clone(), zero], &mut v);
            (
                prod(vec![Expr::int(2), root(3)]),
                prod(vec![q(1, 3), root(2)]),
            )
        }
        Dodecahedron => {
            let k = prod(vec![q(1, 2), phi.clone()]);
            let h = |e: &Expr| crate::simplify::expand(&Expr::Mul(vec![k.clone(), e.clone()]));
            signs([h(&one), h(&one), h(&one)], &mut v);
            turns([zero, h(&inv), h(&phi)], &mut v);
            (
                prod(vec![
                    Expr::int(3),
                    Expr::func(
                        Func::Sqrt,
                        Expr::Add(vec![Expr::int(25), Expr::Mul(vec![Expr::int(10), root(5)])]),
                    ),
                ]),
                canonical(&Expr::Mul(vec![
                    q(1, 4),
                    Expr::Add(vec![Expr::int(15), Expr::Mul(vec![Expr::int(7), root(5)])]),
                ])),
            )
        }
        Icosahedron => {
            turns([zero, q(1, 2), prod(vec![q(1, 2), phi])], &mut v);
            (
                prod(vec![Expr::int(5), root(3)]),
                canonical(&Expr::Mul(vec![
                    q(5, 12),
                    Expr::Add(vec![Expr::int(3), root(5)]),
                ])),
            )
        }
    };
    let at: Vec<[f64; 3]> = v
        .iter()
        .map(|p| std::array::from_fn(|k| constant(&p[k]).unwrap_or(0.0)))
        .collect();
    let size = abs(a);
    Geo::Solid {
        f: hull(&at),
        v: v.iter().map(|p| along(c, a, p)).collect(),
        area: fold(&Expr::Mul(vec![area, size.clone().pow(Expr::int(2))])),
        volume: fold(&Expr::Mul(vec![volume, size.pow(Expr::int(3))])),
    }
}

/// Caras de la envolvente convexa de unos pocos puntos, vistas desde fuera en
/// sentido antihorario.
fn hull(v: &[[f64; 3]]) -> Vec<Vec<usize>> {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let n = v.len();
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let mut m = cross(sub(v[j], v[i]), sub(v[k], v[i]));
                let side: Vec<f64> = v.iter().map(|p| dot(m, sub(*p, v[i]))).collect();
                if side.iter().any(|s| *s > 1e-9) {
                    if side.iter().any(|s| *s < -1e-9) {
                        continue;
                    }
                    m = m.map(|x| -x);
                }
                let mut f: Vec<usize> = (0..n).filter(|p| side[*p].abs() < 1e-9).collect();
                let c: [f64; 3] = std::array::from_fn(|q| {
                    f.iter().map(|p| v[*p][q]).sum::<f64>() / f.len() as f64
                });
                let u = sub(v[f[0]], c);
                let w = cross(m, u);
                let (lu, lw) = (dot(u, u).sqrt(), dot(w, w).sqrt());
                let angle = |p: &usize| {
                    let q = sub(v[*p], c);
                    (dot(q, w) / lw).atan2(dot(q, u) / lu)
                };
                f.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
                let first = f.iter().enumerate().min_by_key(|p| *p.1).map_or(0, |p| p.0);
                f.rotate_left(first);
                if !out.contains(&f) {
                    out.push(f);
                }
            }
        }
    }
    out
}

// ------------------------------------------------------------ intersecciones

/// Intersección de dos objetos: en forma cerrada si la hay y, si no, pendiente
/// de cálculo. `None` si no se sabe calcular.
pub fn intersect(a: &Geo, b: &Geo) -> Option<Geo> {
    if let Some(g) = closed(a, b).or_else(|| closed(b, a)) {
        return Some(g);
    }
    let meet = || Some(Geo::Meet(Box::new(a.clone()), Box::new(b.clone())));
    let flat = |g: &Geo| {
        matches!(g, Geo::Line { p, span, .. } if p.len() == 2 && *span == Span::Segment)
            || matches!(g, Geo::Circle { n, .. } if n.is_empty())
            || matches!(g, Geo::Polygon(v) if v[0].len() == 2)
    };
    let graph = |g: &Geo| matches!(g, Geo::Graph { dim: 2, .. });
    if (flat(a) && graph(b)) || (graph(a) && flat(b)) {
        return meet();
    }
    let line = |g: &Geo| matches!(g, Geo::Line { p, .. } if p.len() == 3);
    let s = [a.is_surface(), b.is_surface()];
    if s == [true, true] || (line(a) && s[1]) || (s[0] && line(b)) {
        return meet();
    }
    None
}

fn many(v: Vec<Geo>) -> Geo {
    let mut out: Vec<Geo> = Vec::new();
    let same = |a: &Geo, b: &Geo| {
        let (mut x, mut y) = (Vec::new(), Vec::new());
        a.visit(&mut |e| x.push(constant(e)));
        b.visit(&mut |e| y.push(constant(e)));
        x.iter().zip(&y).all(|(x, y)| match (x, y) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-9 * (1.0 + x.abs()),
            _ => false,
        })
    };
    // Con datos fijos se sabe ya cuáles existen y cuáles se repiten.
    let mut none = None;
    for g in v {
        if !exists(&g) {
            none = none.or(Some(g));
        } else if !out.iter().any(|o| same(o, &g)) {
            out.push(g);
        }
    }
    // Sin ninguna se conserva una que no existe: así se sabe su dimensión.
    if out.is_empty() {
        out.extend(none);
    }
    Geo::Many(out)
}

fn closed(a: &Geo, b: &Geo) -> Option<Geo> {
    match (a, b) {
        (
            Geo::Line { p, d, span },
            Geo::Line {
                p: q,
                d: e,
                span: other,
            },
        ) if p.len() == q.len() => Some(Geo::Point(lines(p, d, *span, q, e, *other))),
        (Geo::Line { p, d, span }, Geo::Circle { c, r, n }) if n.is_empty() && p.len() == 2 => {
            Some(through(p, d, *span, c, r))
        }
        (Geo::Line { p, d, span }, Geo::Sphere { c, r }) if p.len() == 3 => {
            Some(through(p, d, *span, c, r))
        }
        (Geo::Line { p, d, span }, Geo::Plane { p: q, n }) if p.len() == 3 => {
            let t = div(&dot(&sub(q, p), n), &dot(d, n));
            Some(Geo::Point(only_if(along(p, &t, d), inside(&t, *span))))
        }
        (
            Geo::Circle { c, r, n },
            Geo::Circle {
                c: c2,
                r: r2,
                n: n2,
            },
        ) if n.is_empty() && n2.is_empty() => {
            let u = sub(c2, c);
            let (k, h) = lens(&u, r, r2);
            let m = along(c, &k, &u);
            let w = perp(&u);
            Some(many(vec![
                Geo::Point(along(&m, &h, &w)),
                Geo::Point(along(&m, &fold(&h.neg()), &w)),
            ]))
        }
        (Geo::Polygon(v), g @ (Geo::Line { .. } | Geo::Circle { .. } | Geo::Polygon(_)))
            if v[0].len() == 2 && g.dim() == 2 =>
        {
            let mut out = Vec::new();
            for (p, d) in v.iter().zip(sides(v)) {
                let side = Geo::Line {
                    p: p.clone(),
                    d,
                    span: Span::Segment,
                };
                match closed(&side, g).or_else(|| closed(g, &side))? {
                    Geo::Many(l) => out.extend(l),
                    g => out.push(g),
                }
            }
            Some(many(out))
        }
        (Geo::Plane { p, n }, Geo::Plane { p: q, n: m }) => {
            let d = cross(n, m);
            let (h, k) = (dot(n, p), dot(m, q));
            let (nn, mm, nm) = (dot(n, n), dot(m, m), dot(n, m));
            let dd = dot(&d, &d);
            let a = div(&minus(&mul(&h, &mm), &mul(&k, &nm)), &dd);
            let b = div(&minus(&mul(&k, &nn), &mul(&h, &nm)), &dd);
            let p = scale(&a, n)
                .iter()
                .zip(scale(&b, m))
                .map(|(x, y)| sum(vec![x.clone(), y]))
                .collect();
            Some(Geo::Line {
                p,
                d,
                span: Span::Line,
            })
        }
        (Geo::Plane { p, n }, Geo::Sphere { c, r }) => {
            let nn = dot(n, n);
            let h = dot(&sub(p, c), n);
            Some(Geo::Circle {
                c: along(c, &div(&h, &nn), n),
                r: sqrt(&minus(&mul(r, r), &div(&mul(&h, &h), &nn))),
                n: n.clone(),
            })
        }
        (Geo::Sphere { c, r }, Geo::Sphere { c: c2, r: r2 }) => {
            let u = sub(c2, c);
            let (k, h) = lens(&u, r, r2);
            Some(Geo::Circle {
                c: along(c, &k, &u),
                r: mul(&h, &norm(&u)),
                n: u,
            })
        }
        _ => None,
    }
}

fn lines(p: &V, d: &V, s: Span, q: &V, e: &V, o: Span) -> V {
    let w = sub(q, p);
    let (t, u, mut conds);
    if p.len() == 2 {
        let den = wedge(d, e);
        t = div(&wedge(&w, e), &den);
        u = div(&wedge(&w, d), &den);
        conds = Vec::new();
    } else {
        let m = cross(d, e);
        let mm = dot(&m, &m);
        t = div(&dot(&cross(&w, e), &m), &mm);
        u = div(&dot(&cross(&w, d), &m), &mm);
        // Solo se cortan si están en un mismo plano.
        let gap = fold(&Expr::Mul(vec![dot(&w, &m), norm(&m).recip()]));
        let size = sum(vec![Expr::int(1), norm(&w)]);
        conds = vec![(abs(&gap), CmpOp::Le, mul(&Expr::real(1e-9), &size))];
    }
    conds.extend(inside(&t, s));
    conds.extend(inside(&u, o));
    only_if(along(p, &t, d), conds)
}

/// Cortes de una recta con una circunferencia o una esfera.
fn through(p: &V, d: &V, span: Span, c: &V, r: &Expr) -> Geo {
    let f = sub(p, c);
    let (a, b) = (dot(d, d), dot(&f, d));
    let k = minus(&dot(&f, &f), &mul(r, r));
    let root = sqrt(&minus(&mul(&b, &b), &mul(&a, &k)));
    let at = |s: Expr| {
        let t = div(&minus(&s, &b), &a);
        Geo::Point(only_if(along(p, &t, d), inside(&t, span)))
    };
    many(vec![at(fold(&root.clone().neg())), at(root)])
}

/// Dónde se cruzan dos circunferencias cuyos centros separa `u`: fracción de
/// `u` y semianchura relativa a su longitud.
fn lens(u: &V, r: &Expr, r2: &Expr) -> (Expr, Expr) {
    let dd = dot(u, u);
    let (a, b) = (mul(r, r), mul(r2, r2));
    let k = div(
        &sum(vec![a.clone(), b.neg(), dd.clone()]),
        &mul(&Expr::int(2), &dd),
    );
    let h = sqrt(&minus(&div(&a, &dd), &mul(&k, &k)));
    (k, h)
}

// ---------------------------------------------------------------- mediciones

/// Distancia de un punto a una recta, semirrecta o segmento.
fn to_line(q: &[Expr], p: &V, d: &V, span: Span) -> Expr {
    let w = sub(q, p);
    if span == Span::Line {
        let area = if p.len() == 2 {
            abs(&wedge(&w, d))
        } else {
            norm(&cross(&w, d))
        };
        return div(&area, &norm(d));
    }
    let mut t = div(&dot(&w, d), &dot(d, d));
    t = fold(&Expr::Fn(Func::Max, vec![Expr::int(0), t]));
    if span == Span::Segment {
        t = fold(&Expr::Fn(Func::Min, vec![Expr::int(1), t]));
    }
    norm(&sub(q, &along(p, &t, d)))
}

pub fn distance(a: &Geo, b: &Geo) -> Option<Expr> {
    let plane = |q: &V, p: &V, n: &V| div(&abs(&dot(&sub(q, p), n)), &norm(n));
    let one = |a: &Geo, b: &Geo| {
        Some(match (a, b) {
            (Geo::Point(p), Geo::Point(q)) => norm(&sub(q, p)),
            (Geo::Point(q), Geo::Line { p, d, span }) => to_line(q, p, d, *span),
            (Geo::Point(q), Geo::Plane { p, n }) => plane(q, p, n),
            (Geo::Point(q), Geo::Circle { c, r, n }) if n.is_empty() => {
                abs(&minus(&norm(&sub(q, c)), r))
            }
            (Geo::Point(q), Geo::Sphere { c, r }) => abs(&minus(&norm(&sub(q, c)), r)),
            // Dos rectas del espacio que se cruzan.
            (
                Geo::Line {
                    p,
                    d,
                    span: Span::Line,
                },
                Geo::Line {
                    p: q,
                    d: e,
                    span: Span::Line,
                },
            ) if p.len() == 3 => {
                let m = cross(d, e);
                if m.iter().all(|e| constant(e) == Some(0.0)) {
                    to_line(q, p, d, Span::Line)
                } else {
                    plane(q, p, &m)
                }
            }
            _ => return None,
        })
    };
    if a.dim() != b.dim() {
        return None;
    }
    one(a, b).or_else(|| one(b, a))
}

/// Ángulo entre dos vectores.
pub fn between(u: &[Expr], v: &[Expr]) -> Expr {
    let d = dot(u, v);
    let exact = |e: &Expr| e.vars().is_empty() && !e.has_real();
    if u.iter().chain(v).all(exact) {
        return fold(&Expr::func(Func::Acos, div(&d, &mul(&norm(u), &norm(v)))));
    }
    // El arcocoseno pierde precisión con los ángulos pequeños.
    let c = if u.len() == 2 {
        abs(&wedge(u, v))
    } else {
        norm(&cross(u, v))
    };
    fold(&Expr::Fn(Func::Atan2, vec![c, d]))
}

/// Ángulo agudo entre rectas y planos.
pub fn angle(a: &Geo, b: &Geo) -> Option<Expr> {
    let axis = |g: &Geo| match g {
        Geo::Line { d, .. } => Some((d.clone(), false)),
        Geo::Plane { n, .. } => Some((n.clone(), true)),
        // Dos puntos se entienden como vectores.
        Geo::Point(v) => Some((v.clone(), false)),
        _ => None,
    };
    let ((u, p), (v, q)) = (axis(a)?, axis(b)?);
    if u.len() != v.len() {
        return None;
    }
    if matches!((a, b), (Geo::Point(_), Geo::Point(_))) {
        return Some(between(&u, &v));
    }
    let t = between(&u, &v);
    let right = Expr::Mul(vec![Expr::rat(1, 2), Expr::Const(Const::Pi)]);
    // El suplementario si es obtuso.
    let acute = right.clone().sub(abs(&right.clone().sub(t)));
    let e = if p == q { acute } else { right.sub(acute) };
    Some(fold(&e))
}

pub fn length(g: &Geo) -> Option<Expr> {
    match g {
        Geo::Line {
            d,
            span: Span::Segment,
            ..
        } => Some(norm(d)),
        Geo::Circle { .. } | Geo::Polygon(_) => perimeter(g),
        _ => None,
    }
}

pub fn perimeter(g: &Geo) -> Option<Expr> {
    match g {
        Geo::Circle { r, .. } => Some(fold(&Expr::Mul(vec![
            Expr::int(2),
            Expr::Const(Const::Pi),
            abs(r),
        ]))),
        Geo::Polygon(v) => Some(sum(sides(v).iter().map(|s| norm(s)).collect())),
        _ => None,
    }
}

/// Área de `k r l π`, con `r` y `l` longitudes.
fn round(k: Expr, r: &Expr, l: &Expr) -> Expr {
    fold(&Expr::Mul(vec![
        k,
        Expr::Const(Const::Pi),
        r.clone(),
        l.clone(),
    ]))
}

pub fn area(g: &Geo) -> Option<Expr> {
    Some(match g {
        Geo::Circle { r, .. } => round(Expr::int(1), r, r),
        Geo::Polygon(v) if v[0].len() == 2 => {
            let n = v.len();
            let parts = (1..n - 1)
                .map(|i| wedge(&sub(&v[i], &v[0]), &sub(&v[i + 1], &v[0])))
                .collect();
            half(&abs(&sum(parts)))
        }
        Geo::Polygon(v) => half(&norm(&doubled(v))),
        Geo::Sphere { r, .. } => round(Expr::int(4), r, r),
        Geo::Cylinder { a, b, r } => {
            let r = abs(r);
            let side = sum(vec![norm(&sub(b, a)), r.clone()]);
            crate::simplify::canonical(&round(Expr::int(2), &r, &side))
        }
        Geo::Cone { a, b, r } => {
            let h = sub(b, a);
            let r = abs(r);
            let slant = sqrt(&sum(vec![dot(&h, &h), mul(&r, &r)]));
            round(Expr::int(1), &r, &sum(vec![slant, r.clone()]))
        }
        Geo::Solid { area, .. } => area.clone(),
        _ => return None,
    })
}

pub fn volume(g: &Geo) -> Option<Expr> {
    let r2 = |r: &Expr| mul(r, r);
    Some(match g {
        Geo::Sphere { r, .. } => round(Expr::rat(4, 3), &r2(r), &abs(r)),
        Geo::Cylinder { a, b, r } => round(Expr::int(1), &r2(r), &norm(&sub(b, a))),
        Geo::Cone { a, b, r } => round(Expr::rat(1, 3), &r2(r), &norm(&sub(b, a))),
        Geo::Solid { volume, .. } => volume.clone(),
        _ => return None,
    })
}

/// Punto central de un objeto.
pub fn center(g: &Geo) -> Option<V> {
    Some(match g {
        Geo::Line {
            p,
            d,
            span: Span::Segment,
        } => along(p, &Expr::rat(1, 2), d),
        Geo::Circle { c, .. } | Geo::Sphere { c, .. } => c.clone(),
        Geo::Polygon(v) | Geo::Solid { v, .. } => centroid(v),
        Geo::Cylinder { a, b, .. } => midpoint(a, b),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(v: &[i64]) -> V {
        v.iter().map(|x| Expr::int(*x)).collect()
    }
    fn num(e: &Expr) -> f64 {
        constant(e).unwrap()
    }

    #[test]
    fn regular_solids_are_closed_and_match_their_formulas() {
        use Regular::*;
        for (k, faces, sides, vertices) in [
            (Tetrahedron, 4, 3, 4),
            (Cube, 6, 4, 8),
            (Octahedron, 8, 3, 6),
            (Dodecahedron, 12, 5, 20),
            (Icosahedron, 20, 3, 12),
        ] {
            let g = regular(k, &at(&[1, 2, 3]), &Expr::int(2));
            let Geo::Solid { v, f, area, volume } = &g else {
                panic!()
            };
            assert_eq!((f.len(), v.len()), (faces, vertices), "{k:?}");
            assert!(f.iter().all(|f| f.len() == sides), "{k:?}");
            let p: Vec<[f64; 3]> = v
                .iter()
                .map(|p| [num(&p[0]), num(&p[1]), num(&p[2])])
                .collect();
            let (mut s, mut vol) = (0.0, 0.0);
            for f in f {
                for i in 0..f.len() {
                    let (a, b) = (p[f[i]], p[f[(i + 1) % f.len()]]);
                    let d: f64 = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum();
                    assert!((d - 4.0).abs() < 1e-12, "{k:?} arista {d}");
                }
                for i in 1..f.len() - 1 {
                    let (a, b, c) = (p[f[0]], p[f[i]], p[f[i + 1]]);
                    let u: [f64; 3] = std::array::from_fn(|k| b[k] - a[k]);
                    let w: [f64; 3] = std::array::from_fn(|k| c[k] - a[k]);
                    let n = [
                        u[1] * w[2] - u[2] * w[1],
                        u[2] * w[0] - u[0] * w[2],
                        u[0] * w[1] - u[1] * w[0],
                    ];
                    s += 0.5 * n.iter().map(|x| x * x).sum::<f64>().sqrt();
                    vol += (n[0] * a[0] + n[1] * a[1] + n[2] * a[2]) / 6.0;
                }
            }
            assert!((s - num(area)).abs() < 1e-10, "{k:?} área {s}");
            assert!((vol - num(volume)).abs() < 1e-10, "{k:?} volumen {vol}");
        }
    }
}
