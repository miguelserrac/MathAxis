//! Representación de las expresiones.

use crate::num::Num;
use std::{collections::BTreeSet, sync::Arc};

pub type Sym = Arc<str>;

pub fn sym(s: &str) -> Sym {
    Arc::from(s)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Const {
    Pi,
    E,
    Tau,
    Inf,
}

impl Const {
    pub fn value(self) -> f64 {
        match self {
            Const::Pi => std::f64::consts::PI,
            Const::E => std::f64::consts::E,
            Const::Tau => std::f64::consts::TAU,
            Const::Inf => f64::INFINITY,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Const::Pi => "π",
            Const::E => "e",
            Const::Tau => "τ",
            Const::Inf => "∞",
        }
    }
}

macro_rules! funcs {
    ($($v:ident $name:literal $min:literal $max:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Func { $($v,)* }
        impl Func {
            pub const ALL: &'static [Func] = &[$(Func::$v,)*];
            pub fn name(self) -> &'static str { match self { $(Func::$v => $name,)* } }
            /// Número mínimo y máximo de argumentos.
            pub fn arity(self) -> (usize, usize) { match self { $(Func::$v => ($min, $max),)* } }
        }
    };
}

funcs! {
    Sin "sin" 1 1, Cos "cos" 1 1, Tan "tan" 1 1,
    Asin "asin" 1 1, Acos "acos" 1 1, Atan "atan" 1 1, Atan2 "atan2" 2 2,
    Sinh "sinh" 1 1, Cosh "cosh" 1 1, Tanh "tanh" 1 1,
    Asinh "asinh" 1 1, Acosh "acosh" 1 1, Atanh "atanh" 1 1,
    Exp "exp" 1 1, Ln "ln" 1 1, Log "log" 1 1, Log2 "log2" 1 1,
    Sqrt "sqrt" 1 1, Cbrt "cbrt" 1 1, NthRoot "nthroot" 2 2,
    Abs "abs" 1 1, Sign "sign" 1 1, Floor "floor" 1 1, Ceil "ceil" 1 1, Round "round" 1 1,
    Min "min" 1 16, Max "max" 1 16, Mod "mod" 2 2, Clamp "clamp" 3 3,
    Gamma "gamma" 1 1, Erf "erf" 1 1, Factorial "factorial" 1 1, Polygamma "polygamma" 2 2,
}

impl Func {
    pub fn from_name(s: &str) -> Option<Func> {
        Func::ALL.iter().copied().find(|f| f.name() == s)
    }
}

macro_rules! ops {
    ($($v:ident $name:literal $min:literal $max:literal,)*) => {
        /// Órdenes de cálculo y álgebra.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum OpKind { $($v,)* }
        impl OpKind {
            pub const ALL: &'static [OpKind] = &[$(OpKind::$v,)*];
            pub fn name(self) -> &'static str { match self { $(OpKind::$v => $name,)* } }
            pub fn arity(self) -> (usize, usize) { match self { $(OpKind::$v => ($min, $max),)* } }
        }
    };
}

ops! {
    Diff "diff" 1 3, Grad "grad" 1 1, Jacobian "jacobian" 1 1,
    Tangent "tangent" 2 3, TangentPlane "tangentplane" 3 3, Taylor "taylor" 4 4,
    Integral "integral" 2 4, Integral2 "integral2" 7 7, Integral3 "integral3" 10 10,
    Roots "roots" 3 3, Extrema "extrema" 3 3, Intersect "intersect" 2 4,
    Revolve "revolve" 4 4, Contour "contour" 2 2,
    Vector "vector" 1 2, Plane "plane" 2 3,
    Transpose "transpose" 1 1, Det "det" 1 1, Inv "inv" 1 1, Rank "rank" 1 1, Trace "trace" 1 1,
    Solve "solve" 1 9, Eig "eig" 1 1, Lu "lu" 1 1, Qr "qr" 1 1, Svd "svd" 1 1,
    Transform "transform" 1 1,
    Segment "segment" 2 2, Line "line" 2 2, Ray "ray" 2 2, Circle "circle" 2 3,
    Polygon "polygon" 3 32, Midpoint "midpoint" 1 2, Center "center" 1 1,
    Perpendicular "perpendicular" 2 2, Parallel "parallel" 2 2, Bisector "bisector" 2 3,
    PointOn "pointon" 2 2, Locus "locus" 2 4,
    Sphere "sphere" 2 2, Cylinder "cylinder" 3 3, Cone "cone" 3 3,
    Prism "prism" 2 2, Pyramid "pyramid" 2 2, Tetrahedron "tetrahedron" 2 2, Cube "cube" 2 2,
    Octahedron "octahedron" 2 2, Dodecahedron "dodecahedron" 2 2, Icosahedron "icosahedron" 2 2,
    Distance "distance" 2 2, Angle "angle" 2 3, Length "length" 1 3,
    Perimeter "perimeter" 1 1, Area "area" 1 3, Volume "volume" 1 1,
    Limit "limit" 3 4, Sum "sum" 4 4, Product "product" 4 4, Fourier "fourier" 2 3,
    Expand "expand" 1 1, Factor "factor" 1 2, Apart "apart" 1 2,
    ImplicitDiff "implicitdiff" 3 3, PolyRoots "polyroots" 1 2,
    Critical "critical" 1 4, Hessian "hessian" 1 1, Lagrange "lagrange" 2 6,
    Descent "descent" 4 4, Div "div" 1 1, Curl "curl" 1 1, Laplacian "laplacian" 1 1,
    LineIntegral "lineintegral" 2 3, SurfaceIntegral "surfaceintegral" 2 4, Flux "flux" 2 4,
    Curvature "curvature" 1 2, Torsion "torsion" 1 2, Frenet "frenet" 2 3,
    Riemann "riemann" 4 5, Newton "newton" 3 3,
    Rref "rref" 1 1, Null "null" 1 1, Col "col" 1 1, GramSchmidt "gramschmidt" 1 1,
    Diagonalize "diagonalize" 1 1, Expm "expm" 1 1, ChangeBasis "changebasis" 2 2, Pca "pca" 1 1,
    Equation "equation" 2 2, Interval "interval" 3 3,
    Mean "mean" 1 1, Median "median" 1 1, Stdev "stdev" 1 1, Total "total" 1 1, Count "count" 1 1,
    Histogram "histogram" 1 3, Spline "spline" 2 3, Interpolate "interpolate" 2 3,
    Normal "normal" 2 4, Binomial "binomial" 2 4, Poisson "poisson" 1 3,
    Student "student" 1 3, ChiSquare "chisq" 1 3, Regression "regression" 2 2,
    List "list" 1 500, Steps "[...]" 2 3, Element "[]" 2 2, Each "for" 2 7,
    Random "random" 1 2, Randn "randn" 1 2,
    Re "re" 1 1, Im "im" 1 1, Arg "arg" 1 1, Conj "conj" 1 1,
    Mandelbrot "mandelbrot" 1 2, Julia "julia" 1 2,
}

impl OpKind {
    pub fn from_name(s: &str) -> Option<OpKind> {
        OpKind::ALL.iter().copied().find(|f| f.name() == s)
    }

    /// Construcción o medición geométrica.
    pub fn is_geometric(self) -> bool {
        self >= OpKind::Segment && self <= OpKind::Volume
    }

    /// Da una lista o uno de sus elementos.
    pub fn is_list(self) -> bool {
        self >= OpKind::List && self <= OpKind::Randn
    }

    /// Solo tiene sentido con números complejos.
    pub fn is_complex(self) -> bool {
        self >= OpKind::Re && self <= OpKind::Julia
    }

    /// Palabra que no existía en los proyectos de la versión 1 del formato.
    pub fn is_recent(self) -> bool {
        self >= OpKind::Segment
    }

    /// Admite ecuaciones `a = b` e intervalos `t = 0..1` entre sus argumentos.
    pub fn takes_equations(self) -> bool {
        use OpKind::*;
        matches!(
            self,
            Solve
                | Intersect
                | ImplicitDiff
                | Critical
                | Lagrange
                | LineIntegral
                | SurfaceIntegral
                | Flux
                | Length
                | Area
                | Frenet
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CmpOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

impl CmpOp {
    pub fn text(self) -> &'static str {
        match self {
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
            CmpOp::Eq => "=",
            CmpOp::Ne => "!=",
        }
    }
    /// Relación equivalente al intercambiar los lados.
    pub fn flip(self) -> CmpOp {
        match self {
            CmpOp::Lt => CmpOp::Gt,
            CmpOp::Le => CmpOp::Ge,
            CmpOp::Gt => CmpOp::Lt,
            CmpOp::Ge => CmpOp::Le,
            c => c,
        }
    }
    pub fn test(self, a: f64, b: f64) -> bool {
        match self {
            CmpOp::Lt => a < b,
            CmpOp::Le => a <= b,
            CmpOp::Gt => a > b,
            CmpOp::Ge => a >= b,
            CmpOp::Eq => a == b,
            CmpOp::Ne => a != b,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cond {
    pub lhs: Expr,
    pub op: CmpOp,
    pub rhs: Expr,
}

/// Rama de una función a trozos: todas las condiciones deben cumplirse.
#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub conds: Vec<Cond>,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(Num),
    Const(Const),
    Var(Sym),
    Add(Vec<Expr>),
    Mul(Vec<Expr>),
    Pow(Box<Expr>, Box<Expr>),
    Fn(Func, Vec<Expr>),
    /// Llamada a una función definida por el usuario.
    Call(Sym, Vec<Expr>),
    /// Derivada de orden `n` de una función del usuario evaluada en un punto.
    Prime(Sym, u32, Vec<Expr>),
    Op(OpKind, Vec<Expr>),
    /// Sin rama aplicable el valor no está definido.
    Piecewise(Vec<Branch>, Option<Box<Expr>>),
    Tuple(Vec<Expr>),
    /// Filas de una matriz rectangular; un vector columna tiene una columna.
    Matrix(Vec<Vec<Expr>>),
}

impl Expr {
    pub fn int(n: i64) -> Expr {
        Expr::Num(Num::int(n))
    }
    pub fn rat(n: i64, d: i64) -> Expr {
        Expr::Num(Num::ratio(n as i128, d as i128))
    }
    pub fn real(x: f64) -> Expr {
        Expr::Num(Num::from_f64(x))
    }
    pub fn var(s: &str) -> Expr {
        Expr::Var(sym(s))
    }
    pub fn neg(self) -> Expr {
        Expr::Mul(vec![Expr::int(-1), self])
    }
    pub fn pow(self, e: Expr) -> Expr {
        Expr::Pow(Box::new(self), Box::new(e))
    }
    pub fn recip(self) -> Expr {
        self.pow(Expr::int(-1))
    }
    pub fn sub(self, o: Expr) -> Expr {
        Expr::Add(vec![self, o.neg()])
    }
    pub fn func(f: Func, x: Expr) -> Expr {
        Expr::Fn(f, vec![x])
    }
    pub fn as_num(&self) -> Option<Num> {
        match self {
            Expr::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        self.as_num().and_then(Num::as_int)
    }
    pub fn is_zero(&self) -> bool {
        self.as_num().is_some_and(Num::is_zero)
    }
    pub fn is_one(&self) -> bool {
        self.as_num().is_some_and(Num::is_one)
    }

    /// Aplica `f` a cada hijo directo.
    pub fn for_children<'a>(&'a self, f: &mut dyn FnMut(&'a Expr)) {
        match self {
            Expr::Num(_) | Expr::Const(_) | Expr::Var(_) => {}
            Expr::Add(v)
            | Expr::Mul(v)
            | Expr::Fn(_, v)
            | Expr::Call(_, v)
            | Expr::Prime(_, _, v)
            | Expr::Op(_, v)
            | Expr::Tuple(v) => v.iter().for_each(f),
            Expr::Pow(a, b) => {
                f(a);
                f(b);
            }
            Expr::Piecewise(br, other) => {
                for b in br {
                    for c in &b.conds {
                        f(&c.lhs);
                        f(&c.rhs);
                    }
                    f(&b.value);
                }
                if let Some(o) = other {
                    f(o);
                }
            }
            Expr::Matrix(rows) => rows.iter().flatten().for_each(f),
        }
    }

    /// Reconstruye el nodo transformando cada hijo directo.
    pub fn try_map<E>(&self, f: &mut dyn FnMut(&Expr) -> Result<Expr, E>) -> Result<Expr, E> {
        let mut list = |v: &[Expr]| v.iter().map(&mut *f).collect::<Result<Vec<_>, E>>();
        Ok(match self {
            Expr::Num(_) | Expr::Const(_) | Expr::Var(_) => self.clone(),
            Expr::Add(v) => Expr::Add(list(v)?),
            Expr::Mul(v) => Expr::Mul(list(v)?),
            Expr::Fn(k, v) => Expr::Fn(*k, list(v)?),
            Expr::Call(k, v) => Expr::Call(k.clone(), list(v)?),
            Expr::Prime(k, n, v) => Expr::Prime(k.clone(), *n, list(v)?),
            Expr::Op(k, v) => Expr::Op(*k, list(v)?),
            Expr::Tuple(v) => Expr::Tuple(list(v)?),
            Expr::Pow(a, b) => Expr::Pow(Box::new(f(a)?), Box::new(f(b)?)),
            Expr::Piecewise(br, other) => {
                let mut out = Vec::with_capacity(br.len());
                for b in br {
                    let mut conds = Vec::with_capacity(b.conds.len());
                    for c in &b.conds {
                        conds.push(Cond {
                            lhs: f(&c.lhs)?,
                            op: c.op,
                            rhs: f(&c.rhs)?,
                        });
                    }
                    out.push(Branch {
                        conds,
                        value: f(&b.value)?,
                    });
                }
                let other = match other {
                    Some(o) => Some(Box::new(f(o)?)),
                    None => None,
                };
                Expr::Piecewise(out, other)
            }
            Expr::Matrix(rows) => {
                Expr::Matrix(rows.iter().map(|r| list(r)).collect::<Result<_, E>>()?)
            }
        })
    }

    pub fn map(&self, f: &mut dyn FnMut(&Expr) -> Expr) -> Expr {
        let r = self.try_map::<std::convert::Infallible>(&mut |e| Ok(f(e)));
        match r {
            Ok(e) => e,
            Err(e) => match e {},
        }
    }

    /// Sustituye variables libres.
    pub fn subst(&self, f: &dyn Fn(&str) -> Option<Expr>) -> Expr {
        match self {
            Expr::Var(v) => f(v).unwrap_or_else(|| self.clone()),
            _ => self.map(&mut |e| e.subst(f)),
        }
    }

    pub fn subst1(&self, name: &str, with: &Expr) -> Expr {
        self.subst(&|v| (v == name).then(|| with.clone()))
    }

    pub fn collect_vars(&self, out: &mut BTreeSet<Sym>) {
        if let Expr::Var(v) = self {
            out.insert(v.clone());
        }
        self.for_children(&mut |e| e.collect_vars(out));
    }

    pub fn vars(&self) -> BTreeSet<Sym> {
        let mut s = BTreeSet::new();
        self.collect_vars(&mut s);
        s
    }

    pub fn has_var(&self, name: &str) -> bool {
        if let Expr::Var(v) = self {
            return &**v == name;
        }
        let mut found = false;
        self.for_children(&mut |e| found = found || e.has_var(name));
        found
    }

    pub fn any(&self, f: &dyn Fn(&Expr) -> bool) -> bool {
        if f(self) {
            return true;
        }
        let mut found = false;
        self.for_children(&mut |e| found = found || e.any(f));
        found
    }

    /// Número de nodos.
    pub fn size(&self) -> usize {
        let mut n = 1;
        self.for_children(&mut |e| n += e.size());
        n
    }

    /// Hay algún literal con decimales: los resultados se escriben igual.
    pub fn has_real(&self) -> bool {
        self.any(&|e| matches!(e, Expr::Num(Num::Real(_))))
    }
}
