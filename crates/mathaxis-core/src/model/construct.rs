//! Órdenes geométricas: de los nombres y los puntos escritos a las figuras.

use super::*;
use crate::geo::{self, Geo, Regular, Skin, Span, What};

/// Variable de los lugares geométricos que recorren un punto sin parámetro.
const RUNNER: &str = "𝑡";

fn wrong(o: OpKind, e: &Expr) -> Msg {
    Msg::with(S::WrongObject, [o.name().to_owned(), e.to_string()])
}

impl Resolver<'_> {
    /// Una expresión que nombra o construye una figura.
    pub(super) fn is_figure(&self, e: &Expr) -> bool {
        match e {
            Expr::Op(o, _) => o.is_geometric() || matches!(o, OpKind::Plane | OpKind::Intersect),
            Expr::Var(v) => self.env.defs.get(v).is_some_and(|d| {
                matches!(d, Expr::Op(..)) && self.is_figure(d) || matches!(d, Expr::Tuple(_))
            }),
            Expr::Tuple(_) => true,
            _ => false,
        }
    }

    /// Figura que nombra o construye una expresión.
    pub(super) fn figure(&mut self, e: &Expr) -> Res<Geo> {
        self.spent += 1;
        if self.spent > MAX_SIZE {
            return Err(S::TooComplex.into());
        }
        match e {
            Expr::Var(v) if self.env.defs.contains_key(v) => {
                if let Some(g) = self.figures.get(v) {
                    return Ok(g.clone());
                }
                if self.done.contains_key(v) {
                    return self.plain(e);
                }
                let raw = self.env.defs[v].clone();
                let g = self.enter(v, |s| s.figure(&raw))?;
                self.figures.insert(v.clone(), g.clone());
                Ok(g)
            }
            Expr::Var(v) if self.env.funcs.contains_key(v) => {
                let (args, f) = self.body(v)?;
                if let (Expr::Tuple(p), [a, b]) = (&f, &args[..]) {
                    let over = |v: &Sym, hi| Range {
                        var: v.clone(),
                        lo: Expr::int(0),
                        hi,
                    };
                    return sheet(p, over(a, tau()), over(b, Expr::Const(Const::Pi)));
                }
                scalar(&f)?;
                let to = [Expr::var("x"), Expr::var("y")];
                match args.len() {
                    n @ (1 | 2) => Ok(Geo::Graph {
                        dim: n + 1,
                        f: substitute(&f, &args, &to[..n]),
                    }),
                    n => Err(Msg::with(S::NeedsTwoVars, [v.to_string(), n.to_string()])),
                }
            }
            Expr::Var(v) if !self.env.params.contains(v) && !is_coordinate(v) => {
                Err(Msg::with(S::UnknownObject, [v.to_string()]))
            }
            Expr::Op(o, a) if o.is_geometric() || matches!(o, OpKind::Plane) => {
                self.construct(*o, a)
            }
            Expr::Op(OpKind::Intersect, a) if a.len() < 4 => self.crossing(a),
            Expr::Op(OpKind::Equation, a) => self.skin(&a[0], &a[1]),
            Expr::Op(OpKind::Tangent, a) if self.is_figure(&a[0]) => self.touching(a),
            _ => self.plain(e),
        }
    }

    /// Superficie que cumple una ecuación.
    fn skin(&mut self, l: &Expr, r: &Expr) -> Res<Geo> {
        let (l, r) = (self.resolve(l, &[])?, self.resolve(r, &[])?);
        scalar(&l)?;
        scalar(&r)?;
        let mut only = Vec::new();
        let l = split_restriction(l, &mut only);
        let r = split_restriction(r, &mut only);
        let mut f = l.clone().sub(r.clone());
        if !has(&f, &["x", "y", "z", "r", "θ", "φ", "ρ"]) {
            return Err(S::NoCoordinates.into());
        }
        f = zero_form(&to_cartesian(&f));
        for c in &mut only {
            c.lhs = to_cartesian(&c.lhs);
            c.rhs = to_cartesian(&c.rhs);
        }
        Ok(match Geo::level(f, only) {
            // Con la altura despejada no hace falta buscar la superficie.
            Geo::Skin(s) if matches!(&*s, Skin::Level { only, .. } if only.is_empty()) => {
                match (l, r) {
                    (Expr::Var(z), f) | (f, Expr::Var(z)) if &*z == "z" && !f.has_var("z") => {
                        Geo::Graph {
                            dim: 3,
                            f: to_cartesian(&f),
                        }
                    }
                    _ => Geo::Skin(s),
                }
            }
            g => g,
        })
    }

    /// Un punto o la gráfica de una función escrita ahí mismo.
    fn plain(&mut self, e: &Expr) -> Res<Geo> {
        match self.resolve(e, &[])? {
            Expr::Tuple(v) if v.len() == 3 && has(&Expr::Tuple(v.clone()), &["u", "v"]) => {
                let over = |v: &str, hi| Range {
                    var: sym(v),
                    lo: Expr::int(0),
                    hi,
                };
                sheet(&v, over("u", tau()), over("v", Expr::Const(Const::Pi)))
            }
            Expr::Tuple(v) if (2..=3).contains(&v.len()) => Ok(Geo::Point(v)),
            f if !matches!(f, Expr::Matrix(_)) && has(&f, &["x", "y"]) => Ok(Geo::Graph {
                dim: if f.has_var("y") { 3 } else { 2 },
                f,
            }),
            _ => Err(Msg::with(S::NotAnObject, [e.to_string()])),
        }
    }

    /// Un punto; de una intersección con una sola solución vale ella misma.
    fn point(&mut self, o: OpKind, e: &Expr) -> Res<Vec<Expr>> {
        match self.figure(e)? {
            Geo::Point(v) => Ok(v),
            Geo::Many(mut l) if l.len() == 1 && matches!(l[0], Geo::Point(_)) => {
                match l.remove(0) {
                    Geo::Point(v) => Ok(v),
                    _ => Err(S::TooComplex.into()),
                }
            }
            Geo::Many(_) => Err(Msg::with(S::WhichOne, [e.to_string()])),
            _ => Err(Msg::with(
                S::NeedsPoint,
                [o.name().to_owned(), e.to_string()],
            )),
        }
    }

    fn points(&mut self, o: OpKind, a: &[Expr]) -> Res<Vec<Vec<Expr>>> {
        let v: Vec<_> = a.iter().map(|e| self.point(o, e)).collect::<Res<_>>()?;
        same_size(&v)?;
        Ok(v)
    }

    fn points3(&mut self, o: OpKind, a: &[Expr]) -> Res<Vec<Vec<Expr>>> {
        let v = self.points(o, a)?;
        if v[0].len() != 3 {
            return Err(Msg::with(S::Needs3D, [o.name().to_owned()]));
        }
        Ok(v)
    }

    fn number(&mut self, e: &Expr) -> Res<Expr> {
        let x = self.resolve(e, &[])?;
        scalar(&x)?;
        Ok(canonical(&x))
    }

    /// Recta, plano u otra figura que no sea un punto, ya elegida.
    fn object(&mut self, e: &Expr) -> Res<Geo> {
        match self.figure(e)? {
            Geo::Many(mut l) if l.len() == 1 => Ok(l.remove(0)),
            Geo::Many(_) => Err(Msg::with(S::WhichOne, [e.to_string()])),
            g => Ok(g),
        }
    }

    /// Una de varias soluciones, si se pide.
    fn choose(&mut self, g: Geo, n: Option<&Expr>, e: &str) -> Res<Geo> {
        let Some(n) = n else { return Ok(g) };
        let k = canonical(&self.resolve(n, &[])?)
            .as_int()
            .filter(|k| (1..=64).contains(k))
            .ok_or_else(|| Msg::from(S::BadIndex))? as usize;
        let dim = g.dim();
        match g {
            Geo::Many(l) => Ok(l
                .into_iter()
                .nth(k - 1)
                .unwrap_or_else(|| Geo::Point(vec![Expr::real(f64::NAN); dim]))),
            g if k == 1 && !matches!(g, Geo::Meet(..)) => Ok(g),
            Geo::Meet(..) => Err(Msg::with(S::NoClosedForm, [e.to_owned()])),
            _ => Err(S::BadIndex.into()),
        }
    }

    fn crossing(&mut self, a: &[Expr]) -> Res<Geo> {
        let (g, h) = (self.object(&a[0])?, self.object(&a[1])?);
        let names = [a[0].to_string(), a[1].to_string()];
        let flat =
            |e: &Expr| matches!(e, Expr::Op(OpKind::Equation, _)) && !has(e, &["z", "φ", "ρ"]);
        if flat(&a[0]) && flat(&a[1]) {
            return Err(Msg::with(S::FlatEquations, names));
        }
        if g.dim() != h.dim() {
            return Err(S::MixedDimensions.into());
        }
        let unbounded = |g: &Geo| matches!(g, Geo::Graph { dim: 2, .. }) || !g.is_bounded();
        let m = geo::intersect(&g, &h).ok_or_else(|| {
            if g.dim() == 2 && unbounded(&g) && unbounded(&h) {
                Msg::with(S::NeedsInterval, names.clone())
            } else {
                Msg::with(S::NoMeet, names.clone())
            }
        })?;
        let text = format!("intersect({}, {})", names[0], names[1]);
        self.choose(m, a.get(2), &text)
    }

    fn touching(&mut self, a: &[Expr]) -> Res<Geo> {
        let g = self.object(&a[0])?;
        let q = self.point(OpKind::Tangent, &a[1])?;
        let Geo::Circle { c, r, n } = &g else {
            return Err(wrong(OpKind::Tangent, &a[0]));
        };
        if !n.is_empty() || q.len() != 2 {
            return Err(Msg::with(S::Needs2D, [OpKind::Tangent.name().to_owned()]));
        }
        let text = format!("tangent({}, {})", a[0], a[1]);
        self.choose(geo::tangents(c, r, &q), a.get(2), &text)
    }

    fn construct(&mut self, o: OpKind, a: &[Expr]) -> Res<Geo> {
        use OpKind::*;
        let line = |v: &[Vec<Expr>], span| Geo::Line {
            p: v[0].clone(),
            d: geo::sub(&v[1], &v[0]),
            span,
        };
        Ok(match o {
            Segment => line(&self.points(o, a)?, Span::Segment),
            Ray => line(&self.points(o, a)?, Span::Ray),
            Line => line(&self.points(o, a)?, Span::Line),
            Circle => self.circle(a)?,
            Polygon => {
                let v = self.points(o, a)?;
                Geo::Polygon(v)
            }
            Midpoint if a.len() == 2 => {
                let v = self.points(o, a)?;
                Geo::Point(geo::midpoint(&v[0], &v[1]))
            }
            Midpoint | Center => {
                let g = self.object(&a[0])?;
                Geo::Point(geo::center(&g).ok_or_else(|| wrong(o, &a[0]))?)
            }
            Perpendicular | Parallel => {
                let g = self.object(&a[0])?;
                let q = self.point(o, &a[1])?;
                if g.dim() != q.len() {
                    return Err(S::MixedDimensions.into());
                }
                let r = if o == Parallel {
                    geo::parallel(&g, &q)
                } else {
                    geo::perpendicular(&g, &q)
                };
                r.ok_or_else(|| wrong(o, &a[0]))?
            }
            Bisector => {
                let v = self.points(o, a)?;
                match &v[..] {
                    [a, b] => geo::mediator(a, b),
                    [a, b, c] => geo::bisector(a, b, c),
                    _ => return Err(S::TooComplex.into()),
                }
            }
            PointOn => {
                let g = self.object(&a[0])?;
                let t = self.number(&a[1])?;
                Geo::Point(geo::point_on(&g, &t).ok_or_else(|| wrong(o, &a[0]))?)
            }
            Plane if a.len() == 3 => {
                let v = self.points3(o, a)?;
                geo::plane3(&v[0], &v[1], &v[2])
            }
            Plane => {
                let v = self.points3(o, a)?;
                Geo::Plane {
                    p: v[0].clone(),
                    n: v[1].clone(),
                }
            }
            Sphere => {
                let c = self.points3(o, &a[..1])?.remove(0);
                let r = self.radius(o, &c, &a[1])?;
                Geo::Sphere { c, r }
            }
            Cylinder | Cone => {
                let mut v = self.points3(o, &a[..2])?;
                let r = self.number(&a[2])?;
                let (b, a) = (v.remove(1), v.remove(0));
                if o == Cone {
                    Geo::Cone { a, b, r }
                } else {
                    Geo::Cylinder { a, b, r }
                }
            }
            Prism | Pyramid => {
                let g = self.object(&a[0])?;
                let Geo::Polygon(v) = &g else {
                    return Err(wrong(o, &a[0]));
                };
                // Una base del plano se apoya en z = 0.
                let base: Vec<Vec<Expr>> = v
                    .iter()
                    .map(|p| {
                        let mut p = p.clone();
                        p.resize(3, Expr::int(0));
                        p
                    })
                    .collect();
                let h = if self.is_figure(&a[1]) {
                    self.points3(o, &a[1..])?.remove(0)
                } else {
                    vec![self.number(&a[1])?]
                };
                if o == Prism {
                    geo::prism(&base, &h)
                } else {
                    geo::pyramid(&base, &h)
                }
            }
            Tetrahedron | Cube | Octahedron | Dodecahedron | Icosahedron => {
                let c = self.points3(o, &a[..1])?.remove(0);
                let s = self.number(&a[1])?;
                let k = match o {
                    Tetrahedron => Regular::Tetrahedron,
                    Cube => Regular::Cube,
                    Octahedron => Regular::Octahedron,
                    Dodecahedron => Regular::Dodecahedron,
                    _ => Regular::Icosahedron,
                };
                geo::regular(k, &c, &s)
            }
            Distance | Angle | Length | Perimeter | Area | Volume => self.measure(o, a)?,
            _ => return Err(Msg::with(S::OpAlone, [o.name().to_owned()])),
        })
    }

    /// Radio escrito como número o como un punto por el que pasa.
    fn radius(&mut self, o: OpKind, c: &[Expr], e: &Expr) -> Res<Expr> {
        if !self.is_figure(e) {
            return self.number(e);
        }
        if self.is_measure(e) {
            return self.number(e);
        }
        let q = self.point(o, e)?;
        same_size(&[c.to_vec(), q.clone()])?;
        Ok(geo::norm(&geo::sub(&q, c)))
    }

    pub(super) fn is_measure(&self, e: &Expr) -> bool {
        use OpKind::*;
        match e {
            Expr::Op(o, _) => matches!(o, Distance | Angle | Length | Perimeter | Area | Volume),
            Expr::Var(v) => self.env.defs.get(v).is_some_and(|d| self.is_measure(d)),
            _ => false,
        }
    }

    fn circle(&mut self, a: &[Expr]) -> Res<Geo> {
        let o = OpKind::Circle;
        let three = a.len() == 3 && self.is_figure(&a[1]) && !self.is_measure(&a[1]);
        if three {
            let v = self.points(o, a)?;
            return Ok(geo::circle3(&v[0], &v[1], &v[2]));
        }
        let c = self.point(o, &a[0])?;
        let r = self.radius(o, &c, &a[1])?;
        let n = match a.get(2) {
            Some(n) => {
                let n = self.point(o, n)?;
                same_size(&[c.clone(), n.clone()])?;
                n
            }
            None => Vec::new(),
        };
        if (c.len() == 3) != (n.len() == 3) {
            return Err(S::CircleNormal.into());
        }
        Ok(Geo::Circle { c, r, n })
    }

    fn measure(&mut self, o: OpKind, a: &[Expr]) -> Res<Geo> {
        if a.len() == 3 {
            let v = self.points(o, a)?;
            let value = geo::between(&geo::sub(&v[0], &v[1]), &geo::sub(&v[2], &v[1]));
            return Ok(Geo::Measure {
                what: What::Angle,
                value,
                of: v.into_iter().map(Geo::Point).collect(),
            });
        }
        let of: Vec<Geo> = a.iter().map(|e| self.object(e)).collect::<Res<_>>()?;
        let one = |f: fn(&Geo) -> Option<Expr>| f(&of[0]).ok_or_else(|| wrong(o, &a[0]));
        let two = |f: fn(&Geo, &Geo) -> Option<Expr>| {
            f(&of[0], &of[1]).ok_or_else(|| {
                Msg::with(
                    S::NoMeasure,
                    [o.name().to_owned(), a[0].to_string(), a[1].to_string()],
                )
            })
        };
        let (what, value) = match o {
            OpKind::Distance => (What::Distance, two(geo::distance)?),
            OpKind::Angle => (What::Angle, two(geo::angle)?),
            OpKind::Length => (What::Length, one(geo::length)?),
            OpKind::Perimeter => (What::Perimeter, one(geo::perimeter)?),
            OpKind::Area => (What::Area, one(geo::area)?),
            _ => (What::Volume, one(geo::volume)?),
        };
        Ok(Geo::Measure { what, value, of })
    }

    /// Una orden geométrica dentro de otra expresión: un punto o un número.
    pub(super) fn embedded(&mut self, o: OpKind, a: &[Expr]) -> Res<Expr> {
        if o == OpKind::Locus {
            return Err(Msg::with(S::OpAlone, [o.name().to_owned()]));
        }
        let e = Expr::Op(o, a.to_vec());
        match self.object(&e)? {
            Geo::Point(v) => Ok(Expr::Tuple(v)),
            // El seno de un ángulo medido lo espera en la unidad del proyecto.
            Geo::Measure {
                what: What::Angle,
                value,
                ..
            } if self.env.degrees => Ok(Expr::Mul(vec![
                value,
                Expr::int(180),
                Expr::Const(Const::Pi).recip(),
            ])),
            Geo::Measure { value, .. } => Ok(value),
            Geo::Meet(..) => Err(Msg::with(S::NoClosedForm, [e.to_string()])),
            _ => Err(Msg::with(S::FigureInFormula, [e.to_string()])),
        }
    }

    /// Curva que describe un punto al recorrer otro su objeto, o un parámetro
    /// su intervalo.
    pub(super) fn locus(&mut self, a: &[Expr]) -> Res<Kind> {
        if a.len() == 3 {
            return Err(S::LocusRange.into());
        }
        let Expr::Var(name) = &a[1] else {
            return Err(Msg::with(S::LocusDriver, [a[1].to_string()]));
        };
        let raw = self.env.defs.get(name).cloned();
        let (var, mut range) = match &raw {
            None if self.env.params.contains(name) => {
                let r = self.env.sliders.get(name).copied().unwrap_or([-10.0, 10.0]);
                (name.clone(), r.map(short))
            }
            Some(Expr::Op(OpKind::PointOn, p)) => {
                let on = self.object(&p[0])?;
                let r = geo::run(&on).map(Expr::int);
                match &p[1] {
                    Expr::Var(v) if self.env.params.contains(v) => {
                        let s = self.env.sliders.get(v).copied();
                        (v.clone(), s.map_or(r, |s| s.map(short)))
                    }
                    _ => {
                        // El punto deja su sitio y recorre todo el objeto.
                        let t = Expr::var(RUNNER);
                        let at =
                            geo::point_on(&on, &t).ok_or_else(|| wrong(OpKind::PointOn, &p[0]))?;
                        self.done.clear();
                        self.figures.clear();
                        self.done.insert(name.clone(), Expr::Tuple(at.clone()));
                        self.figures.insert(name.clone(), Geo::Point(at));
                        (sym(RUNNER), r)
                    }
                }
            }
            // Con sus límites, una letra libre es la variable del recorrido.
            None if a.len() == 4 => (name.clone(), [0, 1].map(Expr::int)),
            None if !is_coordinate(name) => {
                return Err(Msg::with(S::UnknownObject, [name.to_string()]))
            }
            _ => return Err(Msg::with(S::LocusDriver, [name.to_string()])),
        };
        let pos = self.point(OpKind::Locus, &a[0]);
        if var.as_ref() == RUNNER {
            self.done.clear();
            self.figures.clear();
        }
        let pos = pos?;
        if !pos.iter().any(|e| e.has_var(&var)) {
            return Err(Msg::with(
                S::LocusFixed,
                [a[0].to_string(), name.to_string()],
            ));
        }
        if a.len() == 4 {
            range = [self.number(&a[2])?, self.number(&a[3])?];
        }
        let [lo, hi] = range;
        Ok(Kind::Curve(Curve::Param { var, pos, lo, hi }))
    }

    /// Recta del plano escrita como función de `x`, para cortarla con curvas.
    pub(super) fn as_function(&mut self, e: &Expr) -> Res<Option<Expr>> {
        if !self.is_figure(e) {
            return Ok(None);
        }
        match self.object(e)? {
            Geo::Line { p, d, .. } if p.len() == 2 => {
                let m = Expr::Mul(vec![d[1].clone(), d[0].clone().recip()]);
                let x = Expr::var("x").sub(p[0].clone());
                Ok(Some(canonical(&Expr::Add(vec![
                    p[1].clone(),
                    Expr::Mul(vec![m, x]),
                ]))))
            }
            _ => Err(wrong(OpKind::Intersect, e)),
        }
    }
}

/// Superficie paramétrica con sus dos intervalos.
fn sheet(p: &[Expr], a: Range, b: Range) -> Res<Geo> {
    let [x, y, z] = p else {
        return Err(S::SurfaceNeeds3.into());
    };
    Ok(Geo::Skin(Box::new(Skin::Sheet(Box::new(Surface {
        form: SurfaceForm::Param,
        vars: [a.var, b.var],
        dom: [Dom::Fixed(a.lo, a.hi), Dom::Fixed(b.lo, b.hi)],
        pos: [x.clone(), y.clone(), z.clone()],
        value: Expr::int(0),
    })))))
}

fn is_coordinate(v: &str) -> bool {
    matches!(v, "x" | "y" | "z" | "r" | "θ" | "φ" | "ρ" | "t" | "u" | "v")
}

/// Extremo de un deslizador como número corto.
fn short(x: f64) -> Expr {
    let n = crate::num::parse_decimal(&format!("{}", x.abs()));
    let e = n.map_or(Expr::real(x.abs()), Expr::Num);
    if x < 0.0 {
        canonical(&e.neg())
    } else {
        e
    }
}

fn same_size(v: &[Vec<Expr>]) -> Res<()> {
    match v.iter().find(|p| p.len() != v[0].len()) {
        Some(_) => Err(S::MixedDimensions.into()),
        None => Ok(()),
    }
}

/// Clase de fila de una figura: los puntos y los planos son los de siempre.
pub(super) fn kind_of(g: Geo) -> Res<Kind> {
    Ok(match g {
        Geo::Point(v) => Kind::Point(v),
        Geo::Plane { p, n } => {
            let three = |v: Vec<Expr>| <[Expr; 3]>::try_from(v).map_err(|_| S::NeedsVector3);
            Kind::Plane {
                point: three(p)?,
                normal: three(n)?,
            }
        }
        g => Kind::Geo(Box::new(g)),
    })
}
