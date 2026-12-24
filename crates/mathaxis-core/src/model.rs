//! De las filas del documento a objetos matemáticos listos para dibujar o calcular.

mod construct;
mod data;
mod list;
mod pde;
mod plane;
mod sequence;
mod study;

pub use data::{columnar, length, Series, TableModel};
use list::is_list;
pub use pde::{Edge, PdeSystem, DERIVATIVES, PDE};
pub use sequence::Sequence;
pub use study::{bend, hessian, side, Mode, Patch, Study};

use crate::{
    calculus,
    document::{Document, Mechanism, SimView, ViewMode},
    expr::{sym, Branch, CmpOp, Cond, Const, Expr, Func, OpKind, Sym},
    geo::Geo,
    lexer::{lex, SynError, Tok},
    matrix::{self, Mat},
    num::Num,
    parser::{literal, parse_row, scan, ComplexRow, ParseCtx, Range, RowAst},
    simplify::{canonical, simplify, tidy_expr},
    strings::{Msg, S},
    zeros::zero_form,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Dominio de una de las dos variables de una superficie.
#[derive(Clone, Debug, PartialEq)]
pub enum Dom {
    /// Límites de la caja en el eje 0, 1 o 2.
    Axis(usize),
    /// De 0 al radio de la caja.
    Radius,
    Fixed(Expr, Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    /// `y = f(x)`.
    Y(Expr),
    /// `x = f(y)`.
    X(Expr),
    /// `r = f(θ)`.
    R(Expr),
    /// `θ = f(r)`.
    Theta(Expr),
    Param {
        var: Sym,
        pos: Vec<Expr>,
        lo: Expr,
        hi: Expr,
    },
}

/// Coordenada despejada en una superficie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceForm {
    Z,
    X,
    Y,
    CylZ,
    CylR,
    CylTheta,
    SphRho,
    SphPhi,
    Param,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub form: SurfaceForm,
    pub vars: [Sym; 2],
    pub dom: [Dom; 2],
    pub pos: [Expr; 3],
    /// Función escalar de la forma explícita.
    pub value: Expr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Calc {
    /// Resultado simbólico exacto; `conds` son restricciones que conserva.
    Symbolic {
        op: OpKind,
        result: Expr,
        conds: Vec<Cond>,
        /// En una derivada: función, variable y orden.
        of: Option<(Expr, Sym, u32)>,
    },
    Tangent {
        f: Expr,
        a: Expr,
        line: Expr,
    },
    TangentPlane {
        f: Expr,
        a: Expr,
        b: Expr,
        z: Expr,
    },
    /// Variables de fuera hacia dentro con sus límites.
    Integral {
        f: Expr,
        over: Vec<Range>,
    },
    Roots {
        f: Expr,
        var: Sym,
        a: Expr,
        b: Expr,
    },
    Extrema {
        f: Expr,
        var: Sym,
        a: Expr,
        b: Expr,
    },
    Intersect {
        f: Expr,
        g: Expr,
        var: Sym,
        a: Expr,
        b: Expr,
    },
    Revolve {
        f: Expr,
        a: Expr,
        b: Expr,
        axis: Axis,
    },
    Contour {
        f: Expr,
        levels: Vec<Expr>,
        /// Número de niveles repartidos automáticamente si `levels` está vacío.
        count: usize,
    },
    /// Número complejo, dibujado como un punto.
    Complex {
        re: Expr,
        im: Expr,
    },
    /// `det`, `inv`, `rank`, `trace`, `eig`, `lu`, `qr`, `svd`.
    Matrix(OpKind, Mat),
    Solve(Mat, Mat),
    Transform(Mat),
    /// Las demás órdenes, con su dibujo.
    Study(Study),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Empty,
    /// La fila tiene un error; se explica en [`RowModel::error`].
    Error,
    Param(Sym, f64),
    /// Valor escalar sin coordenadas libres.
    Value(Expr),
    Matrix(Mat),
    Curve(Curve),
    Surface(Box<Surface>),
    /// `f = 0` en 2 o 3 dimensiones, con restricciones opcionales.
    Implicit {
        dim: usize,
        f: Expr,
        only: Vec<Cond>,
    },
    Region(Vec<Cond>),
    Point(Vec<Expr>),
    Vector {
        origin: Vec<Expr>,
        dir: Vec<Expr>,
    },
    Plane {
        point: [Expr; 3],
        normal: [Expr; 3],
    },
    Field(Vec<Expr>),
    /// Ecuación o condición inicial del sistema indicado.
    Ode(usize),
    Init(usize),
    /// Ecuación o condición del sistema de EDP indicado.
    Pde(usize),
    PdeCond(usize),
    Map {
        var: Sym,
        rhs: Expr,
        /// Valor inicial escrito como `x(0) = …`.
        start: Option<Expr>,
        /// Lugar del valor inicial.
        first: i64,
    },
    /// Función de `z`: se dibuja con el color de su argumento.
    Complex(Box<Expr>),
    /// Conjunto que se dibuja repitiendo una función de `z`.
    Fractal(Box<Fractal>),
    /// Sucesión cuyos términos dependen de varios anteriores o de su lugar.
    Sequence(Box<Sequence>),
    /// Valor inicial del mapa de la fila indicada.
    Start(usize),
    /// Construcción o medición geométrica.
    Geo(Box<Geo>),
    /// Función sin dibujo propio.
    Func,
    Calc(Box<Calc>),
    /// Tabla de datos, que dibuja sus columnas como puntos.
    Table(Box<TableModel>),
    /// Un objeto por cada elemento de unas listas.
    Each(Box<Kind>, Vec<Series>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowModel {
    pub id: String,
    pub kind: Kind,
    pub error: Option<SynError>,
    /// Símbolos libres que usa y que son parámetros.
    pub uses: Vec<Sym>,
    /// Símbolos sin definir, que se ofrecen como parámetros.
    pub missing: Vec<Sym>,
    /// Nombre que define la fila.
    pub name: Option<Sym>,
    /// La entrada tiene decimales: los resultados se escriben igual.
    pub decimals: bool,
    /// Se obtiene con una construcción: su valor no está a la vista.
    pub built: bool,
}

/// Sistema de EDO reducido a primer orden.
#[derive(Clone, Debug, PartialEq)]
pub struct OdeSystem {
    /// Variables escritas por el usuario, en orden.
    pub vars: Vec<Sym>,
    /// Estados: cada variable y sus derivadas de orden inferior.
    pub states: Vec<Sym>,
    pub rhs: Vec<Expr>,
    pub init: Vec<Option<Expr>>,
    pub t0: Option<Expr>,
    /// Filas de las ecuaciones.
    pub rows: Vec<usize>,
}

impl OdeSystem {
    /// Clave estable para asociar su configuración.
    pub fn key(&self) -> String {
        self.vars
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FractalSet {
    /// Valores de `c` cuya órbita desde 0 no se escapa.
    Mandelbrot,
    /// Puntos de partida cuya órbita no se escapa.
    Julia,
    /// Raíz a la que llega el método de Newton desde cada punto.
    Newton,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fractal {
    pub set: FractalSet,
    /// Función escrita, de `z` y, en Mandelbrot, de `c`.
    pub f: Expr,
    /// Función que se repite.
    pub step: Expr,
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub rows: Vec<RowModel>,
    pub systems: Vec<OdeSystem>,
    pub pdes: Vec<PdeSystem>,
    pub ctx: ParseCtx,
    /// Alguna fila tiene muestras que dependen de la semilla del proyecto.
    pub sampled: bool,
    env: Env,
}

type Res<T> = Result<T, Msg>;

#[derive(Clone, Debug, PartialEq)]
struct FuncDef {
    args: Vec<Sym>,
    body: Expr,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Env {
    funcs: HashMap<Sym, FuncDef>,
    defs: HashMap<Sym, Expr>,
    params: BTreeSet<Sym>,
    /// Intervalo de cada parámetro.
    sliders: HashMap<Sym, [f64; 2]>,
    /// Columnas de las tablas con datos escritos.
    data: HashMap<Sym, Series>,
    /// Todas las columnas, en orden.
    columns: Vec<Sym>,
    /// Nombres definidos en filas `complex:`.
    complex: HashMap<Sym, ComplexRow>,
    /// Sucesiones definidas por recurrencia.
    sequences: HashMap<Sym, sequence::Recurrence>,
    /// Los ángulos se escriben en grados.
    degrees: bool,
    /// Semilla de las muestras aleatorias.
    seed: u64,
    /// Parámetros cuyo valor sale de un ajuste, con la fila que los da.
    fitted: HashMap<Sym, usize>,
}

/// Tamaño máximo de una expresión tras sustituir definiciones.
const MAX_SIZE: usize = 20_000;

struct Resolver<'a> {
    env: &'a Env,
    /// Definiciones en curso, para detectar ciclos.
    stack: Vec<Sym>,
    done: HashMap<Sym, Expr>,
    /// Figuras con nombre ya construidas.
    figures: HashMap<Sym, Geo>,
    /// Listas escritas en las propias fórmulas.
    lists: BTreeMap<Sym, Series>,
    spent: usize,
}

fn has(e: &Expr, names: &[&str]) -> bool {
    names.iter().any(|n| e.has_var(n))
}

impl Env {
    /// Lo define una fila: una función, una expresión o una columna.
    fn is_named(&self, n: &str) -> bool {
        self.funcs.contains_key(n) || self.defs.contains_key(n) || self.data.contains_key(n)
    }
}

impl<'a> Resolver<'a> {
    fn new(env: &'a Env) -> Resolver<'a> {
        Resolver {
            env,
            stack: Vec::new(),
            done: HashMap::new(),
            figures: HashMap::new(),
            lists: BTreeMap::new(),
            spent: 0,
        }
    }
}

impl Resolver<'_> {
    fn enter<T>(&mut self, name: &Sym, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        if let Some(i) = self.stack.iter().position(|s| s == name) {
            let mut path: Vec<String> = self.stack[i..].iter().map(|s| s.to_string()).collect();
            path.push(name.to_string());
            return Err(Msg::with(S::Cycle, [path.join(" → ")]));
        }
        if self.stack.len() > 32 {
            return Err(S::TooComplex.into());
        }
        self.stack.push(name.clone());
        let r = f(self);
        self.stack.pop();
        r
    }

    fn definition(&mut self, name: &Sym) -> Res<Option<Expr>> {
        if let Some(e) = self.done.get(name) {
            return Ok(Some(e.clone()));
        }
        let Some(raw) = self.env.defs.get(name) else {
            let e = self.sequence_term(name)?;
            if let Some(e) = &e {
                self.done.insert(name.clone(), e.clone());
            }
            return Ok(e);
        };
        let e = self.enter(name, |s| s.resolve(raw, &[]))?;
        self.done.insert(name.clone(), e.clone());
        Ok(Some(e))
    }

    fn body(&mut self, name: &Sym) -> Res<(Vec<Sym>, Expr)> {
        let env = self.env;
        let f = env
            .funcs
            .get(name)
            .ok_or_else(|| Msg::with(S::UnknownFunction, [name.to_string()]))?;
        let b = self.enter(name, |s| s.resolve(&f.body, &f.args))?;
        Ok((f.args.clone(), b))
    }

    fn call(&mut self, name: &Sym, args: &[Expr], bound: &[Sym]) -> Res<Expr> {
        let (params, body) = self.body(name)?;
        self.check_args(name, params.len(), args.len())?;
        let args: Vec<Expr> = args
            .iter()
            .map(|a| self.resolve(a, bound))
            .collect::<Res<_>>()?;
        let args = self.as_lists(args)?;
        if args
            .iter()
            .any(|a| matches!(a, Expr::Tuple(_) | Expr::Matrix(_)))
        {
            return Err(Msg::with(S::ScalarArgs, [name.to_string()]));
        }
        Ok(substitute(&body, &params, &args))
    }

    fn check_args(&self, name: &Sym, want: usize, got: usize) -> Res<()> {
        if want == got {
            Ok(())
        } else {
            Err(Msg::with(
                S::Arity,
                [name.to_string(), want.to_string(), got.to_string()],
            ))
        }
    }

    /// Sustituye definiciones y funciones y opera con vectores y matrices.
    fn resolve(&mut self, e: &Expr, bound: &[Sym]) -> Res<Expr> {
        self.spent += 1;
        if self.spent > MAX_SIZE * 4 {
            return Err(S::TooComplex.into());
        }
        let out = match e {
            Expr::Num(_) | Expr::Const(_) => e.clone(),
            Expr::Var(v) => {
                if bound.contains(v) {
                    return Ok(e.clone());
                }
                if let Some(d) = self.definition(v)? {
                    d
                } else if self.env.funcs.contains_key(v) {
                    return Err(Msg::with(S::FunctionNeedsArgs, [v.to_string()]));
                } else {
                    e.clone()
                }
            }
            Expr::Call(f, args) => self.call(f, args, bound)?,
            Expr::Prime(f, n, args) => {
                let (params, body) = self.body(f)?;
                if params.len() != 1 {
                    return Err(Msg::with(S::PrimeOneVar, [f.to_string()]));
                }
                self.check_args(f, 1, args.len())?;
                let a = self.resolve(&args[0], bound)?;
                substitute(&calculus::diff(&body, &params[0], *n)?, &params, &[a])
            }
            Expr::Op(o, args) => self.inline_op(*o, args, bound)?,
            Expr::Add(v) => {
                let v = self.list(v, bound)?;
                combine_sum(self.mixed(v, true)?)?
            }
            Expr::Mul(v) => {
                let v = self.list(v, bound)?;
                combine_product(self.mixed(v, false)?)?
            }
            Expr::Pow(b, x) => {
                let (mut b, x) = (self.resolve(b, bound)?, self.resolve(x, bound)?);
                let x = self.as_list(x)?;
                if matches!(&b, Expr::Matrix(m) if m.len() > 1) {
                    b = self.as_list(b)?;
                }
                match b {
                    Expr::Matrix(m) => {
                        let n = canonical(&x)
                            .as_int()
                            .ok_or_else(|| Msg::from(S::MatrixPower))?;
                        Expr::Matrix(matrix::power(&m, n)?)
                    }
                    Expr::Tuple(_) => return Err(S::VectorNotNumber.into()),
                    b => {
                        scalar(&x)?;
                        b.pow(x)
                    }
                }
            }
            Expr::Fn(f, v) => {
                let v = self.list(v, bound)?;
                let v = self.as_lists(v)?;
                if matches!(f, Func::Min | Func::Max) && v.len() == 1 {
                    if let Some(e) = self.extreme(*f, &v[0])? {
                        return Ok(e);
                    }
                }
                if *f == Func::Abs && v.len() == 1 {
                    if let Expr::Tuple(c) = &v[0] {
                        // |v| es la norma.
                        let s = c.iter().map(|e| e.clone().pow(Expr::int(2))).collect();
                        return Ok(Expr::func(Func::Sqrt, Expr::Add(s)));
                    }
                }
                v.iter().try_for_each(scalar)?;
                Expr::Fn(*f, v)
            }
            Expr::Tuple(v) => {
                let v = self.list(v, bound)?;
                let v = self.as_lists(v)?;
                v.iter().try_for_each(scalar)?;
                Expr::Tuple(v)
            }
            Expr::Matrix(rows) => {
                let mut out = Vec::new();
                for r in rows {
                    let r = self.list(r, bound)?;
                    r.iter().try_for_each(scalar)?;
                    out.push(r);
                }
                Expr::Matrix(out)
            }
            Expr::Piecewise(..) => {
                let e = e.try_map(&mut |c| {
                    let c = self.resolve(c, bound)?;
                    self.as_list(c)
                })?;
                // Una restricción sobre un vector se reparte entre sus componentes.
                match &e {
                    Expr::Piecewise(br, None) if br.len() == 1 => match &br[0].value {
                        Expr::Tuple(v) => Expr::Tuple(
                            v.iter()
                                .map(|c| {
                                    Expr::Piecewise(
                                        vec![Branch {
                                            conds: br[0].conds.clone(),
                                            value: c.clone(),
                                        }],
                                        None,
                                    )
                                })
                                .collect(),
                        ),
                        _ => e,
                    },
                    Expr::Piecewise(br, o) => {
                        br.iter().try_for_each(|b| scalar(&b.value))?;
                        if let Some(o) = o {
                            scalar(o)?;
                        }
                        e
                    }
                    _ => e,
                }
            }
        };
        if out.size() > MAX_SIZE {
            return Err(S::TooComplex.into());
        }
        Ok(out)
    }

    fn list(&mut self, v: &[Expr], bound: &[Sym]) -> Res<Vec<Expr>> {
        v.iter().map(|e| self.resolve(e, bound)).collect()
    }

    /// Función pasada como argumento: su cuerpo y sus variables.
    fn function(&mut self, e: &Expr, bound: &[Sym]) -> Res<(Expr, Option<Vec<Sym>>)> {
        if let Expr::Var(v) = e {
            if self.env.funcs.contains_key(v) && !bound.contains(v) {
                let (args, body) = self.body(v)?;
                return Ok((body, Some(args)));
            }
        }
        Ok((self.resolve(e, bound)?, None))
    }

    /// Función de una variable, expresada en `x`.
    fn univariate(&mut self, e: &Expr) -> Res<(Expr, Sym)> {
        let (body, args) = self.function(e, &[])?;
        scalar(&body)?;
        match args {
            Some(a) if a.len() == 1 => Ok((body.subst1(&a[0], &Expr::var("x")), sym("x"))),
            Some(a) => Err(Msg::with(
                S::NeedsOneVar,
                [e.to_string(), a.len().to_string()],
            )),
            None => {
                let v = ["x", "t", "θ", "y"].into_iter().find(|v| body.has_var(v));
                let v = v.unwrap_or("x");
                Ok((body.subst1(v, &Expr::var("x")), sym("x")))
            }
        }
    }

    /// Función de dos variables, expresada en `x` e `y`.
    fn bivariate(&mut self, e: &Expr) -> Res<Expr> {
        let (body, args) = self.function(e, &[])?;
        scalar(&body)?;
        match args {
            Some(a) if a.len() == 2 => Ok(substitute(&body, &a, &[Expr::var("x"), Expr::var("y")])),
            Some(a) => Err(Msg::with(
                S::NeedsTwoVars,
                [e.to_string(), a.len().to_string()],
            )),
            None => Ok(body),
        }
    }

    fn variable(&self, e: &Expr) -> Res<Sym> {
        match e {
            Expr::Var(v) => Ok(v.clone()),
            e => Err(Msg::with(S::NotAVariable, [e.to_string()])),
        }
    }

    /// La expresión es una matriz o un vector.
    fn is_matrix(&mut self, e: &Expr) -> bool {
        matches!(self.resolve(e, &[]), Ok(Expr::Matrix(_)))
    }

    fn matrix_arg(&mut self, e: &Expr, bound: &[Sym]) -> Res<Mat> {
        match self.resolve(e, bound)? {
            Expr::Matrix(m) => Ok(m),
            Expr::Tuple(v) => Ok(v.into_iter().map(|e| vec![e]).collect()),
            _ => Err(S::NeedsMatrix.into()),
        }
    }

    /// Variables de una función o de una expresión, en orden habitual.
    fn natural_vars(body: &Expr, args: Option<Vec<Sym>>) -> Vec<Sym> {
        args.unwrap_or_else(|| {
            let v: Vec<Sym> = ["x", "y", "z", "r", "θ", "φ", "ρ", "u", "v", "t"]
                .into_iter()
                .filter(|v| body.has_var(v))
                .map(sym)
                .collect();
            if v.is_empty() {
                vec![sym("x")]
            } else {
                v
            }
        })
    }

    /// Órdenes que pueden formar parte de otra expresión.
    /// Función, variable y orden de `diff(f, x, n)`.
    fn derivative(&mut self, a: &[Expr], bound: &[Sym]) -> Res<(Expr, Sym, u32)> {
        let (body, args) = self.function(&a[0], bound)?;
        let var = match a.get(1) {
            Some(v) => self.variable(v)?,
            None => {
                let v = Self::natural_vars(&body, args);
                if v.len() > 1 {
                    return Err(S::WhichVariable.into());
                }
                v[0].clone()
            }
        };
        let n = match a.get(2) {
            Some(n) => canonical(n)
                .as_int()
                .filter(|n| (0..=12).contains(n))
                .ok_or_else(|| Msg::from(S::BadOrder))?,
            None => 1,
        };
        Ok((body, var, n as u32))
    }

    fn inline_op(&mut self, o: OpKind, a: &[Expr], bound: &[Sym]) -> Res<Expr> {
        Ok(match o {
            OpKind::Diff => {
                let (body, var, n) = self.derivative(a, bound)?;
                calculus::diff(&body, &var, n)?
            }
            OpKind::Grad => {
                let (body, args) = self.function(&a[0], bound)?;
                scalar(&body)?;
                let v = Self::natural_vars(&body, args);
                let v: Vec<&str> = v.iter().map(|s| &**s).collect();
                Expr::Tuple(calculus::gradient(&body, &v)?)
            }
            OpKind::Jacobian => {
                let (body, args) = self.function(&a[0], bound)?;
                let comps = match body {
                    Expr::Tuple(v) => v,
                    Expr::Matrix(m) if m.iter().all(|r| r.len() == 1) => {
                        m.into_iter().flatten().collect()
                    }
                    e => vec![e],
                };
                let v = Self::natural_vars(&Expr::Tuple(comps.clone()), args);
                let v: Vec<&str> = v.iter().map(|s| &**s).filter(|v| *v != "t").collect();
                Expr::Matrix(calculus::jacobian(&comps, &v)?)
            }
            OpKind::Taylor => {
                let (mut body, args) = self.function(&a[0], bound)?;
                let var = self.variable(&a[1])?;
                if let Some(args) = args {
                    if args.len() == 1 {
                        body = body.subst1(&args[0], &a[1]);
                    }
                }
                scalar(&body)?;
                let at = canonical(&self.resolve(&a[2], bound)?);
                let n = canonical(&self.resolve(&a[3], bound)?);
                self.taylor(&body, &var, &at, &n)?
            }
            OpKind::Mean | OpKind::Median | OpKind::Stdev | OpKind::Total | OpKind::Count => {
                self.statistic(o, a, bound)?
            }
            OpKind::Spline | OpKind::Interpolate => self.interpolation(o, a, bound)?,
            o if o.is_complex() => Expr::Op(o, self.list(a, bound)?),
            o if o.is_list() => self.list_op(o, a, bound)?,
            o if study::is_study(o, a) => self.embed(o, a, bound)?,
            o if o.is_geometric() => self.embedded(o, a)?,
            OpKind::Intersect if a.len() < 4 => self.embedded(o, a)?,
            OpKind::Tangent => {
                if self.is_figure(&a[0]) || a.len() > 2 {
                    return Err(Msg::with(S::OpAlone, [o.name().to_owned()]));
                }
                let (f, _) = self.univariate(&a[0])?;
                let at = canonical(&self.resolve(&a[1], bound)?);
                tangent_line(&f, &at)?
            }
            OpKind::TangentPlane => {
                let f = self.bivariate(&a[0])?;
                let p = canonical(&self.resolve(&a[1], bound)?);
                let q = canonical(&self.resolve(&a[2], bound)?);
                tangent_plane(&f, &p, &q)?
            }
            OpKind::Vector => {
                let v = self.list(a, bound)?;
                v.into_iter().last().unwrap_or(Expr::int(0))
            }
            OpKind::Transpose => Expr::Matrix(matrix::transpose(&self.matrix_arg(&a[0], bound)?)),
            OpKind::Trace => matrix::trace(&self.matrix_arg(&a[0], bound)?)?,
            OpKind::Det => matrix::det(&self.matrix_arg(&a[0], bound)?)?
                .ok_or_else(|| Msg::with(S::OpAlone, [o.name().to_owned()]))?,
            OpKind::Inv => Expr::Matrix(
                matrix::inverse(&self.matrix_arg(&a[0], bound)?)?
                    .ok_or_else(|| Msg::with(S::OpAlone, [o.name().to_owned()]))?,
            ),
            _ => return Err(Msg::with(S::OpAlone, [o.name().to_owned()])),
        })
    }
}

fn substitute(body: &Expr, params: &[Sym], args: &[Expr]) -> Expr {
    body.subst(&|v| {
        params
            .iter()
            .position(|p| &**p == v)
            .map(|i| args[i].clone())
    })
}

fn scalar(e: &Expr) -> Res<()> {
    match e {
        Expr::Tuple(_) => Err(S::VectorNotNumber.into()),
        Expr::Matrix(_) => Err(S::MatrixNotNumber.into()),
        _ => Ok(()),
    }
}

fn combine_sum(v: Vec<Expr>) -> Res<Expr> {
    if v.iter().any(|e| matches!(e, Expr::Matrix(_))) {
        let mut acc: Option<Mat> = None;
        for e in v {
            let Expr::Matrix(m) = e else {
                return Err(S::MatrixPlusNumber.into());
            };
            acc = Some(match acc {
                Some(a) => matrix::sum(&a, &m)?,
                None => m,
            });
        }
        return Ok(Expr::Matrix(acc.unwrap_or_default()));
    }
    if v.iter().any(|e| matches!(e, Expr::Tuple(_))) {
        let mut acc: Vec<Vec<Expr>> = Vec::new();
        for e in v {
            let Expr::Tuple(t) = e else {
                return Err(S::VectorPlusNumber.into());
            };
            if acc.is_empty() {
                acc = t.into_iter().map(|e| vec![e]).collect();
            } else if acc.len() != t.len() {
                return Err(Msg::with(
                    S::SizeMismatch,
                    [acc.len().to_string(), t.len().to_string()],
                ));
            } else {
                for (a, e) in acc.iter_mut().zip(t) {
                    a.push(e);
                }
            }
        }
        return Ok(Expr::Tuple(acc.into_iter().map(Expr::Add).collect()));
    }
    Ok(Expr::Add(v))
}

fn combine_product(v: Vec<Expr>) -> Res<Expr> {
    let mats = v.iter().filter(|e| matches!(e, Expr::Matrix(_))).count();
    let tuples = v.iter().filter(|e| matches!(e, Expr::Tuple(_))).count();
    if mats == 0 && tuples == 0 {
        return Ok(Expr::Mul(v));
    }
    if tuples > 1 {
        return Err(S::VectorProduct.into());
    }
    let mut k: Vec<Expr> = Vec::new();
    let mut acc: Option<Mat> = None;
    let mut last_tuple = false;
    for e in v {
        let m = match e {
            Expr::Matrix(m) => m,
            Expr::Tuple(t) => {
                last_tuple = true;
                t.into_iter().map(|e| vec![e]).collect()
            }
            Expr::Pow(b, _) if matches!(*b, Expr::Matrix(_)) => {
                return Err(S::MatrixPower.into());
            }
            e => {
                k.push(e);
                continue;
            }
        };
        acc = Some(match acc {
            Some(a) => matrix::product(&a, &m)?,
            None => m,
        });
    }
    let mut m = acc.unwrap_or_default();
    if !k.is_empty() {
        m = matrix::scale(&m, &Expr::Mul(k));
    }
    if last_tuple {
        return Ok(Expr::Tuple(m.into_iter().flatten().collect()));
    }
    Ok(Expr::Matrix(m))
}

fn at_x(f: &Expr, a: &Expr) -> Expr {
    tidy_expr(&f.subst1("x", a))
}

/// `f(a) + f'(a) (x − a)`.
fn tangent_line(f: &Expr, a: &Expr) -> Res<Expr> {
    let m = at_x(&calculus::diff(f, "x", 1)?, a);
    let b = at_x(f, a);
    let h = Expr::Add(vec![Expr::var("x"), a.clone().neg()]);
    Ok(tidy_expr(&Expr::Add(vec![b, Expr::Mul(vec![m, h])])))
}

fn tangent_plane(f: &Expr, a: &Expr, b: &Expr) -> Res<Expr> {
    let at = |e: &Expr| {
        tidy_expr(&e.subst(&|v| match v {
            "x" => Some(a.clone()),
            "y" => Some(b.clone()),
            _ => None,
        }))
    };
    let (fx, fy) = (calculus::diff(f, "x", 1)?, calculus::diff(f, "y", 1)?);
    let step = |v: &str, c: &Expr| Expr::Add(vec![Expr::var(v), c.clone().neg()]);
    Ok(tidy_expr(&Expr::Add(vec![
        at(f),
        Expr::Mul(vec![at(&fx), step("x", a)]),
        Expr::Mul(vec![at(&fy), step("y", b)]),
    ])))
}

fn tau() -> Expr {
    Expr::Mul(vec![Expr::int(2), Expr::Const(Const::Pi)])
}

fn f1(f: Func, v: &str) -> Expr {
    Expr::func(f, Expr::var(v))
}

fn prod(v: Vec<Expr>) -> Expr {
    Expr::Mul(v)
}

/// Superficie a partir de la coordenada despejada y su valor.
fn surface(form: SurfaceForm, e: Expr) -> Surface {
    use SurfaceForm::*;
    let v = |s: &str| Expr::var(s);
    let turn = || Dom::Fixed(Expr::int(0), tau());
    let half = || Dom::Fixed(Expr::int(0), Expr::Const(Const::Pi));
    let (a, b, da, db, pos) = match form {
        Z => (
            "x",
            "y",
            Dom::Axis(0),
            Dom::Axis(1),
            [v("x"), v("y"), e.clone()],
        ),
        Y => (
            "x",
            "z",
            Dom::Axis(0),
            Dom::Axis(2),
            [v("x"), e.clone(), v("z")],
        ),
        X => (
            "y",
            "z",
            Dom::Axis(1),
            Dom::Axis(2),
            [e.clone(), v("y"), v("z")],
        ),
        CylZ => (
            "r",
            "θ",
            Dom::Radius,
            turn(),
            [
                prod(vec![v("r"), f1(Func::Cos, "θ")]),
                prod(vec![v("r"), f1(Func::Sin, "θ")]),
                e.clone(),
            ],
        ),
        CylR => (
            "θ",
            "z",
            turn(),
            Dom::Axis(2),
            [
                prod(vec![e.clone(), f1(Func::Cos, "θ")]),
                prod(vec![e.clone(), f1(Func::Sin, "θ")]),
                v("z"),
            ],
        ),
        CylTheta => (
            "r",
            "z",
            Dom::Radius,
            Dom::Axis(2),
            [
                prod(vec![v("r"), Expr::func(Func::Cos, e.clone())]),
                prod(vec![v("r"), Expr::func(Func::Sin, e.clone())]),
                v("z"),
            ],
        ),
        SphRho => (
            "θ",
            "φ",
            turn(),
            half(),
            [
                prod(vec![e.clone(), f1(Func::Sin, "φ"), f1(Func::Cos, "θ")]),
                prod(vec![e.clone(), f1(Func::Sin, "φ"), f1(Func::Sin, "θ")]),
                prod(vec![e.clone(), f1(Func::Cos, "φ")]),
            ],
        ),
        SphPhi => (
            "ρ",
            "θ",
            Dom::Radius,
            turn(),
            [
                prod(vec![
                    v("ρ"),
                    Expr::func(Func::Sin, e.clone()),
                    f1(Func::Cos, "θ"),
                ]),
                prod(vec![
                    v("ρ"),
                    Expr::func(Func::Sin, e.clone()),
                    f1(Func::Sin, "θ"),
                ]),
                prod(vec![v("ρ"), Expr::func(Func::Cos, e.clone())]),
            ],
        ),
        Param => (
            "u",
            "v",
            turn(),
            half(),
            [Expr::int(0), Expr::int(0), Expr::int(0)],
        ),
    };
    Surface {
        form,
        vars: [sym(a), sym(b)],
        dom: [da, db],
        pos,
        value: e,
    }
}

/// Sustituye coordenadas polares, cilíndricas o esféricas por cartesianas.
fn to_cartesian(e: &Expr) -> Expr {
    let sq = |v: &str| Expr::var(v).pow(Expr::int(2));
    let r = || Expr::func(Func::Sqrt, Expr::Add(vec![sq("x"), sq("y")]));
    let rho = || Expr::func(Func::Sqrt, Expr::Add(vec![sq("x"), sq("y"), sq("z")]));
    e.subst(&|v| match v {
        "r" => Some(r()),
        "ρ" => Some(rho()),
        "θ" => Some(Expr::Fn(Func::Atan2, vec![Expr::var("y"), Expr::var("x")])),
        "φ" => Some(Expr::Fn(Func::Atan2, vec![r(), Expr::var("z")])),
        _ => None,
    })
}

/// Quita las restricciones de los lados de una ecuación y las devuelve aparte.
fn split_restriction(e: Expr, only: &mut Vec<Cond>) -> Expr {
    match e {
        Expr::Piecewise(mut br, None) if br.len() == 1 => {
            let b = br.remove(0);
            only.extend(b.conds);
            split_restriction(b.value, only)
        }
        e => e,
    }
}

fn restrict(e: Expr, conds: Vec<Cond>) -> Expr {
    if conds.is_empty() {
        e
    } else {
        Expr::Piecewise(vec![Branch { conds, value: e }], None)
    }
}

const POLAR: [&str; 4] = ["r", "θ", "φ", "ρ"];

struct Classifier<'a> {
    r: Resolver<'a>,
    /// Coordenadas que en este documento son parámetros de un sistema.
    as_params: BTreeSet<Sym>,
}

impl Classifier<'_> {
    fn classify(&mut self, ast: &RowAst) -> Res<Kind> {
        let k = self.object(ast)?;
        data::lift(&self.r, k)
    }

    fn object(&mut self, ast: &RowAst) -> Res<Kind> {
        match ast {
            RowAst::Fit(l, r) => Ok(Kind::Calc(Box::new(Calc::Study(self.r.regression(l, r)?)))),
            RowAst::Empty => Ok(Kind::Empty),
            RowAst::Expr(e, ranges) => self.expression(e, ranges),
            RowAst::Eq(l, r, ranges) => self.equation(l, r, ranges),
            RowAst::Ineq(conds) => self.inequality(conds),
            RowAst::FuncDef(name, args, _, ranges) => self.function(name, args, ranges),
            RowAst::Map(v, e) => {
                let rhs = self.r.resolve(e, std::slice::from_ref(v))?;
                scalar(&rhs)?;
                Ok(Kind::Map {
                    var: v.clone(),
                    rhs,
                    start: None,
                    first: 0,
                })
            }
            // Los sistemas se construyen aparte.
            RowAst::Ode(..) | RowAst::Init(..) | RowAst::Pde(..) | RowAst::PdeCond(..) => {
                Ok(Kind::Empty)
            }
            RowAst::Complex(r) => self.complex(r),
        }
    }

    fn inequality(&mut self, conds: &[Cond]) -> Res<Kind> {
        let mut out = Vec::new();
        for c in conds {
            let (l, r) = (self.r.resolve(&c.lhs, &[])?, self.r.resolve(&c.rhs, &[])?);
            let l = split_restriction(self.r.as_list(l)?, &mut out);
            let r = split_restriction(self.r.as_list(r)?, &mut out);
            scalar(&l)?;
            scalar(&r)?;
            out.push(Cond {
                lhs: l,
                op: c.op,
                rhs: r,
            });
        }
        let any = |n: &[&str]| out.iter().any(|c| has(&c.lhs, n) || has(&c.rhs, n));
        let cart = any(&["x", "y"]);
        if any(&["z"]) || (!cart && any(&["φ", "ρ"])) {
            return Err(S::Inequality3D.into());
        }
        if !cart {
            if !any(&["r", "θ"]) {
                return Err(S::NoCoordinates.into());
            }
            for c in &mut out {
                c.lhs = to_cartesian(&c.lhs);
                c.rhs = to_cartesian(&c.rhs);
            }
        }
        Ok(Kind::Region(out))
    }

    fn ranges(&mut self, ranges: &[Range]) -> Res<Vec<Range>> {
        ranges
            .iter()
            .map(|r| {
                let (lo, hi) = (self.r.resolve(&r.lo, &[])?, self.r.resolve(&r.hi, &[])?);
                scalar(&lo)?;
                scalar(&hi)?;
                Ok(Range {
                    var: r.var.clone(),
                    lo,
                    hi,
                })
            })
            .collect()
    }

    /// Tupla con parámetros libres: punto, curva o superficie.
    fn tuple(&mut self, v: Vec<Expr>, ranges: Vec<Range>) -> Res<Kind> {
        if !(2..=3).contains(&v.len()) {
            return Err(S::TupleSize.into());
        }
        let whole = Expr::Tuple(v.clone());
        let free = |n: &str| whole.has_var(n) && !self.r.env.params.contains(n);
        let mut ranges = ranges;
        if ranges.is_empty() {
            if free("u") && free("v") {
                ranges = vec![
                    Range {
                        var: sym("u"),
                        lo: Expr::int(0),
                        hi: tau(),
                    },
                    Range {
                        var: sym("v"),
                        lo: Expr::int(0),
                        hi: Expr::Const(Const::Pi),
                    },
                ];
            } else if free("t") {
                ranges = vec![Range {
                    var: sym("t"),
                    lo: Expr::int(0),
                    hi: tau(),
                }];
            }
        }
        match ranges.len() {
            0 => Ok(Kind::Point(v)),
            1 => {
                let r = ranges.remove(0);
                Ok(Kind::Curve(Curve::Param {
                    var: r.var,
                    pos: v,
                    lo: r.lo,
                    hi: r.hi,
                }))
            }
            _ => {
                let [x, y, z]: [Expr; 3] = v.try_into().map_err(|_| Msg::from(S::SurfaceNeeds3))?;
                let b = ranges.remove(1);
                let a = ranges.remove(0);
                Ok(Kind::Surface(Box::new(Surface {
                    form: SurfaceForm::Param,
                    vars: [a.var, b.var],
                    dom: [Dom::Fixed(a.lo, a.hi), Dom::Fixed(b.lo, b.hi)],
                    pos: [x, y, z],
                    value: Expr::int(0),
                })))
            }
        }
    }

    fn expression(&mut self, e: &Expr, ranges: &[Range]) -> Res<Kind> {
        if let Expr::Op(o, a) = e {
            if ranges.is_empty() && !o.is_list() {
                return self.command(*o, a);
            }
            // Una familia de figuras es la figura con listas en sus medidas.
            if let (OpKind::Each, [body @ Expr::Op(..), by @ ..]) = (o, &a[..]) {
                if self.r.is_figure(body) && !self.r.is_measure(body) {
                    let e = self.r.figures(body, by)?;
                    return self.expression(&e, ranges);
                }
            }
        }
        let vars: Vec<Sym> = ranges.iter().map(|r| r.var.clone()).collect();
        let v = self.r.resolve(e, &vars)?;
        let ranges = self.ranges(ranges)?;
        match v {
            Expr::Tuple(t) => self.tuple(t, ranges),
            Expr::Matrix(m) => Ok(Kind::Matrix(
                m.iter()
                    .map(|r| r.iter().map(tidy_expr).collect())
                    .collect(),
            )),
            v => {
                let mut v = v;
                let mut conds = Vec::new();
                for r in ranges {
                    conds.extend(range_conds(&r));
                }
                v = restrict(v, conds);
                let free = |n: &str| v.has_var(n) && !self.r.env.params.contains(n);
                Ok(if free("z") {
                    return Err(S::UseEquation.into());
                } else if free("y") {
                    Kind::Surface(Box::new(surface(SurfaceForm::Z, v)))
                } else if free("x") {
                    Kind::Curve(Curve::Y(v))
                } else if free("θ") {
                    Kind::Curve(Curve::R(v))
                } else {
                    Kind::Value(v)
                })
            }
        }
    }

    fn explicit(&mut self, name: &str, rhs: Expr) -> Option<Kind> {
        use SurfaceForm::*;
        let h = |n: &[&str]| has(&rhs, n);
        let surf = |f, e| Some(Kind::Surface(Box::new(surface(f, e))));
        match name {
            "y" if h(&["z"]) => surf(Y, rhs),
            "y" => Some(Kind::Curve(Curve::Y(rhs))),
            "x" if h(&["z"]) => surf(X, rhs),
            "x" => Some(Kind::Curve(Curve::X(rhs))),
            "z" if !h(&["x", "y"]) && h(&["r", "θ"]) => surf(CylZ, rhs),
            "z" => surf(Z, rhs),
            "r" if h(&["x", "y"]) => None,
            "r" if h(&["z"]) => surf(CylR, rhs),
            "r" => Some(Kind::Curve(Curve::R(rhs))),
            "ρ" if h(&["x", "y", "z", "r"]) => None,
            "ρ" => surf(SphRho, rhs),
            "θ" if h(&["x", "y"]) => None,
            "θ" if h(&["z"]) => surf(CylTheta, rhs),
            "θ" => Some(Kind::Curve(Curve::Theta(rhs))),
            "φ" if h(&["x", "y", "z", "r"]) => None,
            "φ" => surf(SphPhi, rhs),
            _ => None,
        }
    }

    fn equation(&mut self, l: &Expr, r: &Expr, ranges: &[Range]) -> Res<Kind> {
        if let Expr::Var(name) = l {
            let coord = matches!(&**name, "x" | "y" | "z" | "r" | "θ" | "φ" | "ρ");
            if !coord {
                // Definición: su valor ya está en el entorno.
                if let Expr::Op(o, a) = r {
                    if !o.is_list() {
                        return self.command(*o, a);
                    }
                }
                if let Some(x) = literal(r) {
                    return Ok(Kind::Param(name.clone(), x));
                }
                if &**name == "t" {
                    return Err(Msg::with(S::ReservedName, [name.to_string()]));
                }
                let k = self.expression(r, ranges)?;
                return match k {
                    Kind::Curve(Curve::Y(_) | Curve::R(_)) | Kind::Surface(_)
                        if !matches!(r, Expr::Tuple(_)) && ranges.is_empty() =>
                    {
                        let e = self.r.resolve(r, &[])?;
                        let v = Resolver::natural_vars(&e, None);
                        let v: Vec<&str> = v.iter().map(|s| &**s).collect();
                        Err(Msg::with(
                            S::DefineAsFunction,
                            [format!("{name}({}) = {r}", v.join(", "))],
                        ))
                    }
                    k => Ok(k),
                };
            }
            if self.as_params.contains(name) {
                if let Some(x) = literal(r) {
                    return Ok(Kind::Param(name.clone(), x));
                }
            }
        }
        let mut l = self.r.resolve(l, &[])?;
        let mut r = self.r.resolve(r, &[])?;
        l = self.r.as_list(l)?;
        r = self.r.as_list(r)?;
        scalar(&l)?;
        scalar(&r)?;
        let extra: Vec<Cond> = self.ranges(ranges)?.iter().flat_map(range_conds).collect();
        if let Expr::Var(name) = &l {
            if !r.has_var(name) {
                let rhs = restrict(r.clone(), extra.clone());
                if let Some(k) = self.explicit(name, rhs) {
                    return Ok(k);
                }
            }
        }
        if let (Expr::Var(name), false) = (&r, matches!(l, Expr::Var(_))) {
            // `x^2 = y` también es explícita.
            if matches!(&**name, "x" | "y" | "z" | "r" | "ρ") && !l.has_var(name) {
                let rhs = restrict(l.clone(), extra.clone());
                if let Some(k) = self.explicit(name, rhs) {
                    return Ok(k);
                }
            }
        }
        let mut only = extra;
        l = split_restriction(l, &mut only);
        r = split_restriction(r, &mut only);
        let mut f = l.sub(r);
        let cart = has(&f, &["x", "y"]);
        if !cart && has(&f, &POLAR) {
            let dim3 = has(&f, &["z", "φ", "ρ"]);
            f = to_cartesian(&f);
            for c in &mut only {
                c.lhs = to_cartesian(&c.lhs);
                c.rhs = to_cartesian(&c.rhs);
            }
            return Ok(Kind::Implicit {
                dim: if dim3 { 3 } else { 2 },
                f: zero_form(&f),
                only,
            });
        }
        if !cart && !f.has_var("z") {
            return Err(S::NoCoordinates.into());
        }
        let dim = if f.has_var("z") { 3 } else { 2 };
        let f = zero_form(&f);
        Ok(Kind::Implicit { dim, f, only })
    }

    fn function(&mut self, name: &Sym, args: &[Sym], ranges: &[Range]) -> Res<Kind> {
        let (_, b) = self.r.body(name)?;
        let ranges = self.ranges(ranges)?;
        if let Some(r) = ranges.iter().find(|r| !args.contains(&r.var)) {
            return Err(Msg::with(S::RangeVariable, [r.var.to_string()]));
        }
        let spatial: Vec<&Sym> = args
            .iter()
            .filter(|a| matches!(&***a, "x" | "y" | "z"))
            .collect();
        match b {
            Expr::Tuple(v) => {
                if !spatial.is_empty() {
                    let ok = args.iter().all(|a| matches!(&**a, "x" | "y" | "z" | "t"));
                    if !ok || v.len() != spatial.len() || !(2..=3).contains(&v.len()) {
                        return Err(S::FieldSize.into());
                    }
                    if v.len() == 2 && spatial.iter().any(|a| &***a == "z") {
                        return Err(S::FieldSize.into());
                    }
                    return Ok(Kind::Field(v));
                }
                match args.len() {
                    1 => {
                        let r = ranges.into_iter().next().unwrap_or(Range {
                            var: args[0].clone(),
                            lo: Expr::int(0),
                            hi: tau(),
                        });
                        self.tuple(v, vec![r])
                    }
                    2 if v.len() == 3 => {
                        let get = |a: &Sym, hi: Expr| {
                            ranges
                                .iter()
                                .find(|r| r.var == *a)
                                .cloned()
                                .unwrap_or(Range {
                                    var: a.clone(),
                                    lo: Expr::int(0),
                                    hi,
                                })
                        };
                        let r = vec![get(&args[0], tau()), get(&args[1], Expr::Const(Const::Pi))];
                        self.tuple(v, r)
                    }
                    _ => Ok(Kind::Func),
                }
            }
            Expr::Matrix(_) => Ok(Kind::Func),
            b => {
                let conds: Vec<Cond> = ranges.iter().flat_map(range_conds).collect();
                let b = restrict(b, conds);
                let names: Vec<&str> = args.iter().map(|a| &**a).collect();
                // El argumento va en grados y la coordenada, en radianes.
                let b = if self.r.env.degrees {
                    b.subst(&|v| {
                        let angle = matches!(v, "θ" | "φ") && names.contains(&v);
                        angle.then(|| {
                            let k = Expr::Const(Const::Pi).recip();
                            Expr::Mul(vec![Expr::var(v), Expr::int(180), k])
                        })
                    })
                } else {
                    b
                };
                Ok(match names[..] {
                    ["θ"] => Kind::Curve(Curve::R(b)),
                    [a] => Kind::Curve(Curve::Y(b.subst1(a, &Expr::var("x")))),
                    ["r", "θ"] => Kind::Surface(Box::new(surface(SurfaceForm::CylZ, b))),
                    ["θ", "φ"] => Kind::Surface(Box::new(surface(SurfaceForm::SphRho, b))),
                    [_, _] => {
                        let e = substitute(&b, args, &[Expr::var("x"), Expr::var("y")]);
                        Kind::Surface(Box::new(surface(SurfaceForm::Z, e)))
                    }
                    _ => Kind::Func,
                })
            }
        }
    }

    fn command(&mut self, o: OpKind, a: &[Expr]) -> Res<Kind> {
        let calc = |c| Ok(Kind::Calc(Box::new(c)));
        match o {
            OpKind::Mean | OpKind::Median | OpKind::Stdev | OpKind::Total | OpKind::Count => {
                let e = self.r.statistic(o, a, &[])?;
                self.expression(&e, &[])
            }
            OpKind::Regression => calc(Calc::Study(self.r.regression(&a[0], &a[1])?)),
            o if o >= OpKind::Histogram => {
                if matches!(o, OpKind::Spline | OpKind::Interpolate) && a.len() == 3 {
                    let e = self.r.interpolation(o, a, &[])?;
                    if !e.vars().iter().all(|v| self.r.env.params.contains(v)) {
                        return self.expression(&e, &[]);
                    }
                }
                calc(Calc::Study(self.r.chart(o, a)?))
            }
            OpKind::Expand
            | OpKind::Factor
            | OpKind::Apart
            | OpKind::ImplicitDiff
            | OpKind::Hessian
            | OpKind::Laplacian
            | OpKind::Div
            | OpKind::Curl => calc(Calc::Symbolic {
                op: o,
                result: self.r.embed(o, a, &[])?,
                conds: Vec::new(),
                of: None,
            }),
            OpKind::Curvature | OpKind::Torsion if a.len() == 1 => calc(Calc::Symbolic {
                op: o,
                result: self.r.embed(o, a, &[])?,
                conds: Vec::new(),
                of: None,
            }),
            OpKind::Sum | OpKind::Product => {
                // Con más variables es una función, como una serie de Taylor.
                let s = self.r.study(o, a)?;
                let own = |v: &str| s.f[0].has_var(v) && *s.vars[0] != *v;
                if ["x", "y"].into_iter().any(own) {
                    let result = self.r.embed(o, a, &[])?;
                    let conds = Vec::new();
                    return calc(Calc::Symbolic {
                        op: o,
                        result,
                        conds,
                        of: None,
                    });
                }
                calc(Calc::Study(s))
            }
            o if study::is_study(o, a) => calc(Calc::Study(self.r.study(o, a)?)),
            OpKind::Locus => self.r.locus(a),
            OpKind::Intersect if a.len() < 4 => construct::kind_of(self.r.figure(&whole_op(o, a))?),
            OpKind::Tangent if self.r.is_figure(&a[0]) => {
                construct::kind_of(self.r.figure(&whole_op(o, a))?)
            }
            OpKind::Length | OpKind::Area if !self.r.is_figure(&a[0]) => Err(Msg::with(
                S::NeedsRanges,
                [
                    o.name().to_owned(),
                    if o == OpKind::Area { "2" } else { "1" }.to_owned(),
                ],
            )),
            OpKind::Tangent if a.len() > 2 => Err(Msg::with(
                S::WrongObject,
                [o.name().to_owned(), a[0].to_string()],
            )),
            o if o.is_geometric() => construct::kind_of(self.r.figure(&whole_op(o, a))?),
            OpKind::Plane if a.len() == 3 => construct::kind_of(self.r.figure(&whole_op(o, a))?),
            OpKind::Diff | OpKind::Grad | OpKind::Jacobian | OpKind::Taylor | OpKind::Transpose => {
                let result = self.r.inline_op(o, a, &[])?;
                let conds = Vec::new();
                let of = match o {
                    OpKind::Diff => Some(self.r.derivative(a, &[])?),
                    _ => None,
                };
                calc(Calc::Symbolic {
                    op: o,
                    result,
                    conds,
                    of,
                })
            }
            OpKind::Tangent => {
                let (f, _) = self.r.univariate(&a[0])?;
                let a = canonical(&self.r.resolve(&a[1], &[])?);
                let line = tangent_line(&f, &a)?;
                calc(Calc::Tangent { f, a, line })
            }
            OpKind::TangentPlane => {
                let f = self.r.bivariate(&a[0])?;
                let p = canonical(&self.r.resolve(&a[1], &[])?);
                let q = canonical(&self.r.resolve(&a[2], &[])?);
                let z = tangent_plane(&f, &p, &q)?;
                calc(Calc::TangentPlane { f, a: p, b: q, z })
            }
            OpKind::Integral if a.len() == 3 => Err(Msg::with(
                S::Arity,
                [o.name().into(), "2, 4".into(), "3".into()],
            )),
            OpKind::Integral | OpKind::Integral2 | OpKind::Integral3 => {
                let n = (a.len() - 1) / 3;
                let mut over: Vec<Range> = Vec::new();
                let mut bound: Vec<Sym> = Vec::new();
                for k in 0..n {
                    let var = self.r.variable(&a[1 + 3 * k])?;
                    if bound.contains(&var) {
                        return Err(Msg::with(S::RepeatedRange, [var.to_string()]));
                    }
                    let lo = self.r.resolve(&a[2 + 3 * k], &bound)?;
                    let hi = self.r.resolve(&a[3 + 3 * k], &bound)?;
                    scalar(&lo)?;
                    scalar(&hi)?;
                    bound.push(var.clone());
                    over.push(Range { var, lo, hi });
                }
                let (mut f, args) = self.r.function(&a[0], &bound)?;
                if let Some(args) = args {
                    // `integral(f, x, 0, 1)`: los argumentos toman las variables dadas.
                    if args.len() != n && !args.iter().all(|a| bound.contains(a)) {
                        return Err(Msg::with(
                            S::Arity,
                            [a[0].to_string(), args.len().to_string(), n.to_string()],
                        ));
                    }
                    if !args.iter().all(|a| bound.contains(a)) {
                        let v: Vec<Expr> = bound.iter().map(|b| Expr::Var(b.clone())).collect();
                        f = substitute(&f, &args, &v);
                    }
                }
                scalar(&f)?;
                calc(Calc::Integral { f, over })
            }
            OpKind::Roots | OpKind::Extrema => {
                let (f, var) = self.r.univariate(&a[0])?;
                let lo = self.r.resolve(&a[1], &[])?;
                let hi = self.r.resolve(&a[2], &[])?;
                calc(if o == OpKind::Roots {
                    Calc::Roots {
                        f,
                        var,
                        a: lo,
                        b: hi,
                    }
                } else {
                    Calc::Extrema {
                        f,
                        var,
                        a: lo,
                        b: hi,
                    }
                })
            }
            OpKind::Intersect => {
                let (f, var) = match self.r.as_function(&a[0])? {
                    Some(f) => (f, sym("x")),
                    None => self.r.univariate(&a[0])?,
                };
                let g = match self.r.as_function(&a[1])? {
                    Some(g) => g,
                    None => self.r.univariate(&a[1])?.0,
                };
                calc(Calc::Intersect {
                    f,
                    g,
                    var,
                    a: self.r.resolve(&a[2], &[])?,
                    b: self.r.resolve(&a[3], &[])?,
                })
            }
            OpKind::Revolve => {
                let (f, _) = self.r.univariate(&a[0])?;
                let axis = match &a[3] {
                    Expr::Var(v) if &**v == "x" => Axis::X,
                    Expr::Var(v) if &**v == "y" => Axis::Y,
                    _ => return Err(S::RevolveAxis.into()),
                };
                calc(Calc::Revolve {
                    f,
                    a: self.r.resolve(&a[1], &[])?,
                    b: self.r.resolve(&a[2], &[])?,
                    axis,
                })
            }
            OpKind::Contour => {
                let f = self.r.bivariate(&a[0])?;
                let l = self.r.resolve(&a[1], &[])?;
                let (levels, count) = match l {
                    Expr::Matrix(m) => (m.into_iter().flatten().collect(), 0),
                    e => match canonical(&e).as_int() {
                        Some(n @ 1..=60) => (Vec::new(), n as usize),
                        _ => return Err(S::ContourLevels.into()),
                    },
                };
                calc(Calc::Contour { f, levels, count })
            }
            OpKind::Vector => {
                let mut v = Vec::new();
                for e in a {
                    match self.r.resolve(e, &[])? {
                        Expr::Tuple(t) if (2..=3).contains(&t.len()) => v.push(t),
                        _ => return Err(S::NeedsVector.into()),
                    }
                }
                let dir = v.pop().unwrap_or_default();
                let origin = v.pop().unwrap_or_else(|| vec![Expr::int(0); dir.len()]);
                if origin.len() != dir.len() {
                    return Err(Msg::with(
                        S::SizeMismatch,
                        [origin.len().to_string(), dir.len().to_string()],
                    ));
                }
                Ok(Kind::Vector { origin, dir })
            }
            OpKind::Plane => {
                let mut get = |e: &Expr| -> Res<[Expr; 3]> {
                    match self.r.resolve(e, &[])? {
                        Expr::Tuple(t) => t.try_into().map_err(|_| Msg::from(S::NeedsVector3)),
                        _ => Err(S::NeedsVector3.into()),
                    }
                };
                Ok(Kind::Plane {
                    point: get(&a[0])?,
                    normal: get(&a[1])?,
                })
            }
            OpKind::Solve
                if a.len() != 2
                    || a.iter()
                        .any(|e| matches!(e, Expr::Op(OpKind::Equation | OpKind::Interval, _)))
                    || !self.r.is_matrix(&a[0]) =>
            {
                calc(Calc::Study(self.r.study(o, a)?))
            }
            OpKind::Solve => {
                let m = self.r.matrix_arg(&a[0], &[])?;
                let b = self.r.matrix_arg(&a[1], &[])?;
                if m.len() != b.len() {
                    return Err(Msg::with(
                        S::SizeMismatch,
                        [matrix::size_text(&m), matrix::size_text(&b)],
                    ));
                }
                calc(Calc::Solve(m, b))
            }
            OpKind::Transform => {
                let m = self.r.matrix_arg(&a[0], &[])?;
                if !matches!(matrix::dims(&m), (2, 2) | (3, 3)) {
                    return Err(Msg::with(S::TransformSize, [matrix::size_text(&m)]));
                }
                calc(Calc::Transform(m))
            }
            OpKind::Det
            | OpKind::Inv
            | OpKind::Trace
            | OpKind::Rank
            | OpKind::Eig
            | OpKind::Lu
            | OpKind::Qr
            | OpKind::Svd => {
                let m = self.r.matrix_arg(&a[0], &[])?;
                let square = !matches!(o, OpKind::Rank | OpKind::Lu | OpKind::Qr | OpKind::Svd);
                let (r, c) = matrix::dims(&m);
                if square && r != c {
                    return Err(Msg::with(S::NeedsSquare, [matrix::size_text(&m)]));
                }
                calc(Calc::Matrix(o, m))
            }
            _ => Err(Msg::with(S::OpAlone, [o.name().to_owned()])),
        }
    }
}

fn whole_op(o: OpKind, a: &[Expr]) -> Expr {
    Expr::Op(o, a.to_vec())
}

fn range_conds(r: &Range) -> Vec<Cond> {
    let v = Expr::Var(r.var.clone());
    vec![
        Cond {
            lhs: r.lo.clone(),
            op: CmpOp::Le,
            rhs: v.clone(),
        },
        Cond {
            lhs: v,
            op: CmpOp::Le,
            rhs: r.hi.clone(),
        },
    ]
}

impl Calc {
    fn exprs<'a>(&'a self, f: &mut dyn FnMut(&'a Expr)) {
        let conds = |c: &'a [Cond], f: &mut dyn FnMut(&'a Expr)| {
            for c in c {
                f(&c.lhs);
                f(&c.rhs);
            }
        };
        match self {
            Calc::Symbolic {
                result, conds: c, ..
            } => {
                f(result);
                conds(c, f);
            }
            Calc::Tangent { f: e, a, line } => [e, a, line].into_iter().for_each(f),
            Calc::Complex { re, im } => [re, im].into_iter().for_each(f),
            Calc::TangentPlane { f: e, a, b, z } => [e, a, b, z].into_iter().for_each(f),
            Calc::Integral { f: e, over } => {
                f(e);
                for r in over {
                    f(&r.lo);
                    f(&r.hi);
                }
            }
            Calc::Roots { f: e, a, b, .. }
            | Calc::Extrema { f: e, a, b, .. }
            | Calc::Revolve { f: e, a, b, .. } => [e, a, b].into_iter().for_each(f),
            Calc::Intersect { f: e, g, a, b, .. } => [e, g, a, b].into_iter().for_each(f),
            Calc::Contour { f: e, levels, .. } => {
                f(e);
                levels.iter().for_each(f);
            }
            Calc::Matrix(_, m) | Calc::Transform(m) => m.iter().flatten().for_each(f),
            Calc::Solve(m, b) => m.iter().chain(b).flatten().for_each(f),
            Calc::Study(s) => s.exprs(f),
        }
    }

    /// Variables ligadas por la orden.
    fn bound(&self) -> Vec<&str> {
        match self {
            Calc::Symbolic { op, .. } => match op {
                OpKind::Transpose => vec![],
                _ => vec!["x", "y", "z", "r", "θ", "φ", "ρ", "u", "v", "t"],
            },
            Calc::Tangent { .. }
            | Calc::Roots { .. }
            | Calc::Extrema { .. }
            | Calc::Intersect { .. }
            | Calc::Revolve { .. } => vec!["x"],
            Calc::TangentPlane { .. } | Calc::Contour { .. } => vec!["x", "y"],
            Calc::Integral { over, .. } => over.iter().map(|r| &*r.var).collect(),
            Calc::Matrix(..) | Calc::Solve(..) | Calc::Transform(_) | Calc::Complex { .. } => {
                vec![]
            }
            Calc::Study(s) => s.bound(),
        }
    }
}

impl Kind {
    pub fn exprs<'a>(&'a self, f: &mut dyn FnMut(&'a Expr)) {
        let conds = |c: &'a [Cond], f: &mut dyn FnMut(&'a Expr)| {
            for c in c {
                f(&c.lhs);
                f(&c.rhs);
            }
        };
        match self {
            Kind::Empty
            | Kind::Error
            | Kind::Param(..)
            | Kind::Ode(_)
            | Kind::Init(_)
            | Kind::Pde(_)
            | Kind::PdeCond(_)
            | Kind::Start(_)
            | Kind::Func => {}
            Kind::Value(e) => f(e),
            Kind::Matrix(m) => m.iter().flatten().for_each(f),
            Kind::Curve(c) => match c {
                Curve::Y(e) | Curve::X(e) | Curve::R(e) | Curve::Theta(e) => f(e),
                Curve::Param { pos, lo, hi, .. } => {
                    pos.iter().for_each(&mut *f);
                    f(lo);
                    f(hi);
                }
            },
            Kind::Surface(s) => {
                s.pos.iter().for_each(&mut *f);
                for d in &s.dom {
                    if let Dom::Fixed(a, b) = d {
                        f(a);
                        f(b);
                    }
                }
            }
            Kind::Implicit { f: e, only, .. } => {
                f(e);
                conds(only, f);
            }
            Kind::Region(c) => conds(c, f),
            Kind::Complex(e) => f(e),
            Kind::Fractal(x) => f(&x.f),
            Kind::Point(v) | Kind::Field(v) => v.iter().for_each(f),
            Kind::Vector { origin, dir } => origin.iter().chain(dir).for_each(f),
            Kind::Plane { point, normal } => point.iter().chain(normal).for_each(f),
            Kind::Map { rhs, start, .. } => {
                f(rhs);
                start.iter().for_each(f);
            }
            Kind::Sequence(s) => std::iter::once(&s.rhs).chain(&s.start).for_each(f),
            Kind::Geo(g) => {
                g.graphs(&mut |_, e| f(e));
                g.visit(f);
            }
            Kind::Calc(c) => c.exprs(f),
            Kind::Table(t) => t.cols.iter().for_each(f),
            Kind::Each(k, _) => k.exprs(f),
        }
    }

    /// Variables propias del objeto; las demás son parámetros.
    pub fn coords(&self) -> Vec<&str> {
        match self {
            Kind::Curve(c) => match c {
                Curve::Y(_) => vec!["x"],
                Curve::X(_) => vec!["y"],
                Curve::R(_) => vec!["θ"],
                Curve::Theta(_) => vec!["r"],
                Curve::Param { var, .. } => vec![&**var],
            },
            Kind::Surface(s) => s.vars.iter().map(|v| &**v).collect(),
            Kind::Implicit { dim, .. } => {
                if *dim == 3 {
                    vec!["x", "y", "z"]
                } else {
                    vec!["x", "y"]
                }
            }
            Kind::Region(_) => vec!["x", "y"],
            Kind::Complex(_) => vec!["x", "y", "z", crate::complex::UNIT],
            Kind::Fractal(_) => vec!["x", "y", "z", "c", crate::complex::UNIT],
            Kind::Field(v) => ["x", "y", "z"][..v.len()].to_vec(),
            Kind::Map { var, .. } => vec![&**var],
            Kind::Sequence(s) => s.back.iter().chain([&s.letter]).map(|v| &**v).collect(),
            Kind::Calc(c) => c.bound(),
            Kind::Each(k, _) => k.coords(),
            Kind::Geo(g) => {
                let mut n = 1;
                g.graphs(&mut |dim, _| n = n.max(dim));
                ["x", "y"][..n - 1].to_vec()
            }
            _ => vec![],
        }
    }

    /// Dimensión del dibujo; `None` si no dibuja nada.
    pub fn dim(&self) -> Option<usize> {
        match self {
            Kind::Curve(Curve::Param { pos, .. }) => Some(pos.len()),
            Kind::Curve(_)
            | Kind::Region(_)
            | Kind::Sequence(_)
            | Kind::Complex(_)
            | Kind::Fractal(_) => Some(2),
            Kind::Surface(_) | Kind::Plane { .. } => Some(3),
            Kind::Implicit { dim, .. } => Some(*dim),
            Kind::Geo(g) => Some(g.dim()),
            Kind::Table(t) => (t.cols.len() > 1).then_some(t.dim),
            Kind::Each(k, _) => k.dim(),
            Kind::Point(v) | Kind::Field(v) => Some(v.len()),
            Kind::Vector { dir, .. } => Some(dir.len()),
            Kind::Calc(c) => match &**c {
                Calc::Tangent { .. } | Calc::Contour { .. } | Calc::Complex { .. } => Some(2),
                Calc::TangentPlane { .. } | Calc::Revolve { .. } => Some(3),
                Calc::Symbolic { op, result, .. } => {
                    symbolic_view(*op, result).and_then(|k| k.dim())
                }
                Calc::Integral { over, .. } if over.len() == 1 => Some(2),
                Calc::Roots { .. } | Calc::Extrema { .. } | Calc::Intersect { .. } => Some(2),
                Calc::Transform(m) => Some(m.len()),
                Calc::Study(s) => s.dim,
                _ => None,
            },
            _ => None,
        }
    }
}

/// Objeto que dibuja un resultado simbólico: la curva de una derivada, etc.
pub fn symbolic_view(op: OpKind, e: &Expr) -> Option<Kind> {
    if op == OpKind::Curl {
        return match e {
            Expr::Tuple(v) => Some(Kind::Field(v.clone())),
            _ => None,
        };
    }
    if !matches!(
        op,
        OpKind::Diff | OpKind::Taylor | OpKind::Sum | OpKind::Product
    ) {
        return None;
    }
    match e {
        Expr::Tuple(_) | Expr::Matrix(_) => None,
        e if has(e, &["z", "θ", "φ", "ρ"]) => None,
        e if e.has_var("y") => Some(Kind::Surface(Box::new(surface(SurfaceForm::Z, e.clone())))),
        e => Some(Kind::Curve(Curve::Y(
            if !e.has_var("x") && e.has_var("t") {
                e.subst1("t", &Expr::var("x"))
            } else {
                e.clone()
            },
        ))),
    }
}

/// Objeto auxiliar que dibuja una orden junto a sus datos.
pub fn calc_view(c: &Calc) -> Option<Kind> {
    match c {
        Calc::Symbolic { op, result, .. } => symbolic_view(*op, result),
        Calc::Study(s) => s.show.first().cloned(),
        Calc::Complex { re, im } => Some(Kind::Point(vec![re.clone(), im.clone()])),
        Calc::Tangent { line, .. } => Some(Kind::Curve(Curve::Y(line.clone()))),
        Calc::TangentPlane { z, .. } => {
            Some(Kind::Surface(Box::new(surface(SurfaceForm::Z, z.clone()))))
        }
        Calc::Roots { f, .. } | Calc::Extrema { f, .. } | Calc::Intersect { f, .. } => {
            Some(Kind::Curve(Curve::Y(f.clone())))
        }
        Calc::Integral { f, over } if over.len() == 1 => {
            let v = &over[0].var;
            Some(Kind::Curve(Curve::Y(f.subst1(v, &Expr::var("x")))))
        }
        Calc::Revolve { f, a, b, axis } => {
            let t = || Dom::Fixed(Expr::int(0), tau());
            let x = || Expr::var("x");
            // Sobre x: radio f(x). Sobre y: radio x y altura f(x).
            let pos = match axis {
                Axis::X => [
                    x(),
                    prod(vec![f.clone(), f1(Func::Cos, "θ")]),
                    prod(vec![f.clone(), f1(Func::Sin, "θ")]),
                ],
                Axis::Y => [
                    prod(vec![x(), f1(Func::Cos, "θ")]),
                    f.clone(),
                    prod(vec![x(), f1(Func::Sin, "θ")]),
                ],
            };
            Some(Kind::Surface(Box::new(Surface {
                form: SurfaceForm::Param,
                vars: [sym("x"), sym("θ")],
                dom: [Dom::Fixed(a.clone(), b.clone()), t()],
                pos,
                value: f.clone(),
            })))
        }
        _ => None,
    }
}

fn whole(m: Msg, input: &str) -> SynError {
    SynError::new(0, input.chars().count(), m)
}

/// Posición de un identificador en la entrada, para señalar el error.
fn locate(input: &str, name: &str) -> (usize, usize) {
    if let Ok(t) = lex(input) {
        for t in t {
            if matches!(&t.tok, Tok::Ident(n, _) if **n == *name) {
                return (t.pos, t.len);
            }
        }
    }
    (0, input.chars().count())
}

impl Model {
    pub fn build(doc: &Document) -> Model {
        let inputs = || {
            doc.expressions
                .iter()
                .filter(|r| r.is_expression())
                .map(|r| r.input.as_str())
        };
        let mut ctx = scan(inputs());
        ctx.degrees = !doc.angles.is_radians();
        let parsed: Vec<Result<RowAst, SynError>> = doc
            .expressions
            .iter()
            .map(|r| {
                if r.is_expression() {
                    parse_row(&r.input, &ctx)
                } else {
                    Ok(RowAst::Empty)
                }
            })
            .collect();
        let mut env = Env {
            seed: doc.seed,
            degrees: ctx.degrees,
            params: doc.parameters.iter().map(|p| sym(&p.name)).collect(),
            sliders: doc
                .parameters
                .iter()
                .map(|p| (sym(&p.name), [p.min, p.max]))
                .collect(),
            ..Default::default()
        };
        // Coordenadas que un sistema o un mapa usan como parámetros.
        let mut as_params = BTreeSet::new();
        for p in parsed.iter().flatten() {
            let (own, e) = match p {
                RowAst::Ode(_, _, e) => (None, e),
                RowAst::Map(v, e) => (Some(v), e),
                _ => continue,
            };
            as_params.extend(
                e.vars()
                    .into_iter()
                    .filter(|v| !ctx.states.contains(v) && Some(v) != own && &**v != "t"),
            );
        }
        // En una construcción, `r` es un radio y no la coordenada polar.
        for p in parsed.iter().flatten() {
            if let RowAst::Expr(e, _) | RowAst::Eq(_, e, _) = p {
                if matches!(e, Expr::Op(o, _) if o.is_geometric()) && e.has_var("r") {
                    as_params.insert(sym("r"));
                }
            }
        }
        let mut repeated: HashMap<usize, Sym> = HashMap::new();
        // Columnas de las tablas: datos, o definiciones si son fórmulas.
        let mut bad_tables: HashMap<usize, SynError> = HashMap::new();
        let mut tables: HashMap<usize, Vec<Sym>> = HashMap::new();
        for (i, r) in doc.expressions.iter().enumerate() {
            let Some(t) = &r.data else { continue };
            for (k, c) in t.columns().iter().enumerate() {
                let Some(name) = crate::data::canonical_name(&c.name).map(|n| sym(&n)) else {
                    continue;
                };
                if env.columns.contains(&name) {
                    repeated.insert(i, name);
                    continue;
                }
                env.columns.push(name.clone());
                tables.entry(i).or_default().push(name.clone());
                if !c.is_formula() {
                    let s = Series {
                        name: name.clone(),
                        exact: None,
                        values: c.values.clone(),
                        stamp: t.stamp(),
                    };
                    env.data.insert(name, s);
                    continue;
                }
                match crate::parser::parse_expr(&c.formula, &ctx) {
                    Ok(e) => {
                        env.defs.insert(name, e);
                    }
                    Err(e) => {
                        bad_tables.insert(i, SynError::new(k, 1, e.msg));
                    }
                }
            }
        }
        let mut bad_sequences: HashMap<usize, Msg> = HashMap::new();
        let mut sequences: HashMap<usize, Sym> = HashMap::new();
        {
            let written: BTreeSet<&Sym> = parsed
                .iter()
                .flatten()
                .filter_map(|p| match p {
                    RowAst::Eq(Expr::Var(v), ..) => Some(v),
                    _ => None,
                })
                .chain(&env.params)
                .collect();
            let known = |v: &str| written.contains(&sym(v));
            let mut found = HashMap::new();
            for (i, p) in parsed.iter().enumerate() {
                let Ok(RowAst::Eq(l, r, ranges)) = p else {
                    continue;
                };
                match sequence::read(l, r, &known).filter(|_| ranges.is_empty()) {
                    Some(Ok((name, _))) if found.contains_key(&name) => {
                        repeated.insert(i, name);
                    }
                    Some(Ok((name, r))) => {
                        sequences.insert(i, name.clone());
                        found.insert(name, r);
                    }
                    Some(Err(e)) => {
                        bad_sequences.insert(i, e);
                    }
                    None => {}
                }
            }
            env.sequences = found;
        }
        for (i, p) in parsed.iter().enumerate() {
            if let Ok(RowAst::Complex(r)) = p {
                if let Some(n) = &r.name {
                    if env.complex.contains_key(n) {
                        repeated.insert(i, n.clone());
                    } else {
                        env.complex.insert(n.clone(), (**r).clone());
                    }
                }
            }
        }
        for (i, p) in parsed.iter().enumerate() {
            let Ok(p) = p else { continue };
            if sequences.contains_key(&i) || bad_sequences.contains_key(&i) {
                continue;
            }
            match p {
                RowAst::FuncDef(name, args, body, _) => {
                    let f = FuncDef {
                        args: args.clone(),
                        body: body.clone(),
                    };
                    if env.is_named(name) {
                        repeated.insert(i, name.clone());
                    } else {
                        env.funcs.insert(name.clone(), f);
                    }
                }
                RowAst::Eq(Expr::Var(name), rhs, ranges) => {
                    let coord = matches!(&**name, "x" | "y" | "z" | "r" | "θ" | "φ" | "ρ");
                    if coord && !(as_params.contains(name) && literal(rhs).is_some()) {
                        continue;
                    }
                    if literal(rhs).is_some() && !env.is_named(name) {
                        // El valor vivo está en la lista de parámetros.
                        env.params.insert(name.clone());
                        continue;
                    }
                    if env.is_named(name) {
                        repeated.insert(i, name.clone());
                    } else if ranges.is_empty() {
                        env.defs.insert(name.clone(), rhs.clone());
                    }
                }
                _ => {}
            }
        }
        // Una definición propia prevalece sobre un parámetro homónimo.
        for n in env.defs.keys().chain(env.funcs.keys()).chain(&env.columns) {
            env.params.remove(n);
        }
        // Los parámetros ajustados se pueden usar en las demás filas.
        let mut fitted = HashMap::new();
        for (i, p) in parsed.iter().enumerate() {
            if let Ok(RowAst::Fit(l, r)) = p {
                if let Ok(s) = Resolver::new(&env).regression(l, r) {
                    for v in s.vars {
                        fitted.entry(v).or_insert(i);
                    }
                }
            }
        }
        env.fitted = fitted;
        let sampled = parsed.iter().flatten().any(|p| p.any(&free_sample));
        let mut model = Model {
            sampled,
            ctx,
            env,
            ..Default::default()
        };
        let mut rows = Vec::with_capacity(doc.expressions.len());
        let resolver = Resolver::new(&model.env);
        let mut c = Classifier {
            r: resolver,
            as_params,
        };
        for (i, (r, ast)) in doc.expressions.iter().zip(&parsed).enumerate() {
            let mut m = RowModel {
                id: r.id.clone(),
                kind: Kind::Empty,
                error: None,
                uses: Vec::new(),
                missing: Vec::new(),
                name: None,
                decimals: r.input.contains('.') && !only_ranges(&r.input),
                built: matches!(
                    ast,
                    Ok(RowAst::Expr(Expr::Op(..), _) | RowAst::Eq(Expr::Var(_), Expr::Op(..), _))
                ),
            };
            c.r.spent = 0;
            c.r.stack.clear();
            match ast {
                Err(e) => {
                    m.kind = Kind::Error;
                    m.error = Some(e.clone());
                }
                Ok(_) if repeated.contains_key(&i) => {
                    let n = repeated[&i].to_string();
                    m.kind = Kind::Error;
                    m.error = Some(SynError::new(
                        0,
                        n.chars().count(),
                        Msg::with(S::Repeated, [n]),
                    ));
                }
                Ok(_) if bad_tables.contains_key(&i) => {
                    m.kind = Kind::Error;
                    m.error = Some(bad_tables[&i].clone());
                }
                Ok(_) if tables.contains_key(&i) => {
                    let n = r.data.as_ref().map_or(0, |t| t.rows());
                    match c.r.table(&tables[&i], n) {
                        Ok(t) => m.kind = Kind::Table(Box::new(t)),
                        // La posición del error es la columna.
                        Err((k, e)) => {
                            m.kind = Kind::Error;
                            m.error = Some(SynError::new(k, 1, e));
                        }
                    }
                }
                Ok(_) if bad_sequences.contains_key(&i) => {
                    m.kind = Kind::Error;
                    m.error = Some(whole(bad_sequences[&i].clone(), &r.input));
                }
                Ok(_) if sequences.contains_key(&i) => match c.r.sequence_kind(&sequences[&i]) {
                    Ok(k) => m.kind = k,
                    Err(e) => {
                        m.kind = Kind::Error;
                        m.error = Some(whole(e, &r.input));
                    }
                },
                Ok(ast) => {
                    m.name = match ast {
                        RowAst::FuncDef(n, ..) => Some(n.clone()),
                        RowAst::Eq(Expr::Var(n), rhs, _)
                            if c.r.env.defs.contains_key(n) || literal(rhs).is_some() =>
                        {
                            Some(n.clone())
                        }
                        _ => None,
                    };
                    match c.classify(ast) {
                        Ok(k) => m.kind = k,
                        Err(e) => {
                            m.kind = Kind::Error;
                            m.error = Some(whole(e, &r.input));
                        }
                    }
                }
            }
            rows.push(m);
        }
        let (systems, mut errors) = build_systems(&mut c.r, &parsed);
        let (pdes, conds, wrong) = pde::build(&mut c.r, &model.ctx.unknowns, &parsed);
        errors.extend(wrong);
        for (k, s) in pdes.iter().enumerate() {
            for &i in &s.rows {
                rows[i].kind = Kind::Pde(k);
            }
        }
        for (i, (k, _)) in &conds {
            rows[*i].kind = Kind::PdeCond(*k);
        }
        for (k, s) in systems.iter().enumerate() {
            for &i in &s.rows {
                rows[i].kind = Kind::Ode(k);
            }
        }
        for (i, p) in parsed.iter().enumerate() {
            if let Ok(RowAst::Init(v, order, _, val)) = p {
                let map = rows
                    .iter()
                    .position(|r| matches!(&r.kind, Kind::Map { var, .. } if var == v))
                    .filter(|_| *order == 0);
                match (systems.iter().position(|s| s.vars.contains(v)), map) {
                    (Some(k), _) => rows[i].kind = Kind::Init(k),
                    (None, Some(k)) => {
                        c.r.spent = 0;
                        match c.r.resolve(val, &[]) {
                            Ok(e) => {
                                if let Kind::Map { start, .. } = &mut rows[k].kind {
                                    *start = Some(e);
                                }
                                rows[i].kind = Kind::Start(k);
                            }
                            Err(m) => {
                                rows[i].kind = Kind::Error;
                                rows[i].error = Some(whole(m, &doc.expressions[i].input));
                            }
                        }
                    }
                    (None, None) => {
                        rows[i].kind = Kind::Error;
                        rows[i].error = Some(whole(
                            Msg::with(S::NoEquationFor, [v.to_string()]),
                            &doc.expressions[i].input,
                        ));
                    }
                }
            }
        }
        for (i, e) in errors {
            rows[i].kind = Kind::Error;
            rows[i].error = Some(whole(e, &doc.expressions[i].input));
        }
        // Símbolos libres de cada fila.
        for (i, m) in rows.iter_mut().enumerate() {
            let mut free = BTreeSet::new();
            let mut own: BTreeSet<Sym> = m.kind.coords().into_iter().map(sym).collect();
            m.kind.exprs(&mut |e| e.collect_vars(&mut free));
            if let Kind::Ode(k) = m.kind {
                let s = &systems[k];
                own.extend(s.states.iter().cloned());
                own.insert(sym("t"));
                let at = s.rows.iter().position(|r| *r == i);
                if let (Some(_), Ok(RowAst::Ode(v, n, _))) = (at, &parsed[i]) {
                    let top = state_name(v, n - 1);
                    if let Some(j) = s.states.iter().position(|x| **x == *top) {
                        s.rhs[j].collect_vars(&mut free);
                    }
                }
            }
            if let (Kind::Init(k), Ok(RowAst::Init(v, n, ..))) = (&m.kind, &parsed[i]) {
                let s = &systems[*k];
                let name = state_name(v, *n);
                if let Some(j) = s.states.iter().position(|x| **x == *name) {
                    if let Some(e) = &s.init[j] {
                        e.collect_vars(&mut free);
                    }
                }
                if let Some(t) = &s.t0 {
                    t.collect_vars(&mut free);
                }
            }
            if let Kind::Pde(k) = m.kind {
                let s = &pdes[k];
                own.extend(s.own());
                let at = s.rows.iter().position(|r| *r == i);
                let ends = s.space.iter().flatten().chain(&s.time);
                at.iter()
                    .map(|j| &s.rhs[*j])
                    .chain(ends)
                    .for_each(|e| e.collect_vars(&mut free));
            }
            if let Some((_, own)) = conds.get(&i) {
                free.extend(own.iter().cloned());
            }
            for v in free {
                if own.contains(&v) {
                    continue;
                }
                if model.env.data.contains_key(&v) || is_list(&v) {
                    // En un sistema no hay dónde repartir los elementos.
                    if matches!(
                        m.kind,
                        Kind::Ode(_)
                            | Kind::Init(_)
                            | Kind::Pde(_)
                            | Kind::PdeCond(_)
                            | Kind::Map { .. }
                            | Kind::Sequence(_)
                    ) {
                        m.error = Some(whole(S::ListNotHere.into(), &doc.expressions[i].input));
                    }
                } else if model.env.params.contains(&v) || model.env.fitted.contains_key(&v) {
                    m.uses.push(v);
                } else {
                    m.missing.push(v);
                }
            }
            if m.error.is_none() {
                if let Some(v) = m
                    .missing
                    .iter()
                    .find(|v| matches!(&***v, "x" | "y" | "z") || v.contains('\''))
                {
                    let (pos, len) = locate(&doc.expressions[i].input, v.trim_end_matches('\''));
                    m.error = Some(SynError::new(
                        pos,
                        len,
                        Msg::with(S::UnexpectedCoord, [v.to_string()]),
                    ));
                    m.kind = Kind::Error;
                    m.missing.clear();
                }
            }
        }
        model.rows = rows;
        model.systems = systems;
        model.pdes = pdes;
        model
    }

    /// Resuelve una expresión suelta con las definiciones del documento.
    pub fn resolve_text(&self, input: &str) -> Result<Expr, SynError> {
        let e = crate::parser::parse_expr(input, &self.ctx)?;
        self.resolve(&e).map_err(|m| whole(m, input))
    }

    /// Función escalar de variables propias, como los estados de un sistema;
    /// una igualdad se convierte en la diferencia de sus miembros.
    pub fn resolve_with(&self, input: &str, bound: &[Sym]) -> Result<Expr, SynError> {
        let side = |text: &str| -> Result<Expr, SynError> {
            let e = crate::parser::parse_expr(text, &self.ctx)?;
            self.resolver()
                .resolve(&e, bound)
                .and_then(|e| scalar(&e).map(|()| e))
                .map_err(|m| whole(m, text))
        };
        match input.split_once('=') {
            Some((l, r)) => Ok(side(l)?.sub(side(r)?)),
            None => side(input),
        }
    }

    pub fn resolve(&self, e: &Expr) -> Result<Expr, Msg> {
        self.resolver().resolve(e, &[])
    }

    /// Figura que nombra o construye una expresión.
    pub fn figure(&self, e: &Expr) -> Result<Geo, Msg> {
        self.resolver().figure(e)
    }

    /// Clasifica una fila suelta sin añadirla al documento.
    pub fn classify_text(&self, input: &str) -> Result<Kind, SynError> {
        let ast = parse_row(input, &self.ctx)?;
        let mut c = Classifier {
            r: self.resolver(),
            as_params: BTreeSet::new(),
        };
        c.classify(&ast).map_err(|m| whole(m, input))
    }

    fn resolver(&self) -> Resolver<'_> {
        Resolver::new(&self.env)
    }

    pub fn is_param(&self, name: &str) -> bool {
        self.env.params.contains(name)
    }

    /// Nombre ya usado por una función o una definición.
    pub fn is_defined(&self, name: &str) -> bool {
        self.env.is_named(name)
            || self.env.params.contains(name)
            || self.env.fitted.contains_key(name)
    }

    /// Filas que ajustan un modelo y los parámetros que dan a las demás.
    pub fn fits(&self) -> impl Iterator<Item = (usize, &Study)> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| match &r.kind {
                Kind::Calc(c) => match &**c {
                    Calc::Study(s) if s.op == OpKind::Regression => Some((i, s)),
                    _ => None,
                },
                _ => None,
            })
    }

    /// Fila cuyo ajuste da valor a un parámetro.
    pub fn fitted_by(&self, name: &str) -> Option<usize> {
        self.env.fitted.get(name).copied()
    }

    /// Columna de datos con ese nombre.
    pub fn is_column(&self, name: &str) -> bool {
        self.env.columns.iter().any(|c| **c == *name) || is_list(name)
    }

    pub fn row(&self, id: &str) -> Option<&RowModel> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// Filas que dibujan algo.
    pub fn drawable(&self) -> impl Iterator<Item = &RowModel> {
        self.rows
            .iter()
            .filter(|r| r.error.is_none() && r.missing.is_empty() && self.dim(r).is_some())
    }

    /// Dimensión de lo que dibuja una fila, también si es parte de un sistema.
    fn dim(&self, r: &RowModel) -> Option<usize> {
        match &r.kind {
            Kind::Ode(i) => Some(self.systems.get(*i)?.states.len().clamp(2, 3)),
            Kind::Map { .. } | Kind::Pde(_) => Some(2),
            k => k.dim(),
        }
    }

    /// El estudio elegido para un sistema se dibuja en el plano: series, fases,
    /// mecanismos y trayectorias con solo dos ejes.
    fn studied_flat(&self, doc: &Document, r: &RowModel) -> bool {
        let Kind::Ode(i) = &r.kind else { return false };
        self.systems.get(*i).is_some_and(|s| {
            let s = doc.simulation(&s.key());
            !matches!(s.view, SimView::Trajectory | SimView::Sweep)
                || s.mechanism != Mechanism::None
                || s.axes.len() == 2
        })
    }

    /// Vista que corresponde al primer objeto dibujado.
    pub fn natural_mode(&self, doc: &Document) -> ViewMode {
        let solid = |r: &RowModel| self.dim(r) == Some(3) && !self.studied_flat(doc, r);
        if self.drawable().next().is_some_and(solid) {
            ViewMode::D3
        } else {
            ViewMode::D2
        }
    }

    /// Símbolos sin definir de todo el documento.
    pub fn missing(&self) -> Vec<Sym> {
        let mut v: BTreeSet<Sym> = BTreeSet::new();
        for r in &self.rows {
            v.extend(r.missing.iter().cloned());
        }
        v.into_iter().collect()
    }
}

/// `random(n)` sin semilla: el analizador le añade el lugar donde está escrita.
fn free_sample(e: &Expr) -> bool {
    matches!(e, Expr::Op(OpKind::Random | OpKind::Randn, v) if v.len() == 3)
}

/// El único punto de la fila pertenece a un intervalo `a..b`.
fn only_ranges(s: &str) -> bool {
    !s.replace("..", "").contains('.')
}

pub fn state_name(v: &str, order: u32) -> String {
    format!("{v}{}", "'".repeat(order as usize))
}

/// Orden máximo de una ecuación y número máximo de estados.
const MAX_ORDER: u32 = 6;
pub const MAX_STATES: usize = 24;

fn build_systems(
    r: &mut Resolver<'_>,
    parsed: &[Result<RowAst, SynError>],
) -> (Vec<OdeSystem>, Vec<(usize, Msg)>) {
    let mut errors = Vec::new();
    // Fila, variable, orden y segundo miembro.
    let mut eqs: Vec<(usize, Sym, u32, Expr)> = Vec::new();
    let all: Vec<(Sym, u32)> = parsed
        .iter()
        .flatten()
        .filter_map(|p| match p {
            RowAst::Ode(v, n, _) => Some((v.clone(), *n)),
            _ => None,
        })
        .collect();
    let mut bound: Vec<Sym> = vec![sym("t")];
    for (v, n) in &all {
        for k in 0..*n.min(&MAX_ORDER) {
            bound.push(sym(&state_name(v, k)));
        }
    }
    for (i, p) in parsed.iter().enumerate() {
        let Ok(RowAst::Ode(v, n, e)) = p else {
            continue;
        };
        r.spent = 0;
        r.stack.clear();
        if *n > MAX_ORDER {
            errors.push((i, Msg::with(S::OrderTooHigh, [MAX_ORDER.to_string()])));
            continue;
        }
        if eqs.iter().any(|q| q.1 == *v) {
            errors.push((i, Msg::with(S::Repeated, [state_name(v, *n)])));
            continue;
        }
        match r.resolve(e, &bound).and_then(|e| scalar(&e).map(|()| e)) {
            Ok(e) => eqs.push((i, v.clone(), *n, e)),
            Err(m) => errors.push((i, m)),
        }
    }
    // Componentes conexas por referencias mutuas.
    let n = eqs.len();
    let mut group: Vec<usize> = (0..n).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for i in 0..n {
        for j in 0..n {
            let v = &eqs[j].1;
            let refs = (0..eqs[j].2).any(|k| eqs[i].3.has_var(&state_name(v, k)));
            if i != j && refs {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                // La raíz es la primera ecuación escrita.
                let (a, b) = (a.min(b), a.max(b));
                group[b] = a;
            }
        }
    }
    let mut systems: Vec<OdeSystem> = Vec::new();
    for lead in 0..n {
        if root(&mut group, lead) != lead {
            continue;
        }
        let members: Vec<usize> = (0..n).filter(|i| root(&mut group, *i) == lead).collect();
        let mut s = OdeSystem {
            vars: Vec::new(),
            states: Vec::new(),
            rhs: Vec::new(),
            init: Vec::new(),
            t0: None,
            rows: Vec::new(),
        };
        for &m in &members {
            let (row, v, order, e) = &eqs[m];
            s.vars.push(v.clone());
            s.rows.push(*row);
            for k in 0..*order {
                s.states.push(sym(&state_name(v, k)));
                s.rhs.push(if k + 1 == *order {
                    e.clone()
                } else {
                    Expr::var(&state_name(v, k + 1))
                });
                s.init.push(None);
            }
        }
        if s.states.len() > MAX_STATES {
            for &row in &s.rows {
                errors.push((row, Msg::with(S::TooManyStates, [MAX_STATES.to_string()])));
            }
            continue;
        }
        for (i, p) in parsed.iter().enumerate() {
            let Ok(RowAst::Init(v, k, at, val)) = p else {
                continue;
            };
            if !s.vars.contains(v) {
                continue;
            }
            let name = state_name(v, *k);
            let Some(j) = s.states.iter().position(|x| **x == *name) else {
                errors.push((i, Msg::with(S::InitOrder, [name])));
                continue;
            };
            r.spent = 0;
            let both = r
                .resolve(at, &[])
                .and_then(|a| r.resolve(val, &[]).map(|v| (a, v)));
            match both {
                Err(m) => errors.push((i, m)),
                Ok((a, v)) => {
                    let a = canonical(&a);
                    if s.t0.as_ref().is_some_and(|t| *t != a) {
                        errors.push((i, S::InitTimes.into()));
                    } else if s.init[j].is_some() {
                        errors.push((i, Msg::with(S::Repeated, [name])));
                    } else {
                        s.t0 = Some(a);
                        s.init[j] = Some(v);
                    }
                }
            }
        }
        systems.push(s);
    }
    (systems, errors)
}

/// Resultado exacto con sus restricciones, listo para mostrar.
pub fn exact_text(e: &Expr, decimals: bool) -> String {
    crate::print::to_text(&simplify(e).into_expr(), decimals)
}

/// Un racional suelto, si la expresión lo es.
pub fn exact_number(e: &Expr) -> Option<Num> {
    canonical(e).as_num().filter(|n| n.is_exact())
}
