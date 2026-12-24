//! Bytecode común de una expresión. Lo ejecutan el intérprete por lotes en
//! `f64`, los intervalos, los números duales y el generador de WGSL.

use crate::{
    expr::{CmpOp, Expr, Func, Sym},
    interval::Interval,
    num::Num,
    scalar::{Dual, Scalar},
    strings::{Msg, S},
};
use std::collections::HashMap;

/// Instrucción en forma SSA: los operandos son índices de instrucciones previas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Const(f64),
    Input(u32),
    Add(u32, u32),
    Sub(u32, u32),
    Mul(u32, u32),
    Div(u32, u32),
    Neg(u32),
    Pow(u32, u32),
    PowI(u32, i32),
    PowR(u32, i32, i32),
    F1(Func, u32),
    F2(Func, u32, u32),
    Cmp(CmpOp, u32, u32),
    And(u32, u32),
    Select(u32, u32, u32),
}

/// Complejidad máxima de una expresión compilada.
pub const MAX_OPS: usize = 6000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub ops: Vec<Op>,
    pub outs: Vec<u32>,
    /// Coordenadas, en el orden en que se pasan al evaluar.
    pub coords: Vec<Sym>,
    /// Parámetros que usa, a continuación de las coordenadas.
    pub params: Vec<Sym>,
    /// Instrucciones que dependen de alguna coordenada.
    varying: Vec<u32>,
}

type Key = (u8, u64, u64, u64);

struct Builder<'a> {
    p: Program,
    seen: HashMap<Key, u32>,
    nodes: HashMap<*const Expr, u32>,
    coords: &'a [&'a str],
}

fn key(op: &Op) -> Key {
    match *op {
        Op::Const(x) => (0, x.to_bits(), 0, 0),
        Op::Input(i) => (1, i as u64, 0, 0),
        Op::Add(a, b) => (2, a as u64, b as u64, 0),
        Op::Sub(a, b) => (3, a as u64, b as u64, 0),
        Op::Mul(a, b) => (4, a as u64, b as u64, 0),
        Op::Div(a, b) => (5, a as u64, b as u64, 0),
        Op::Neg(a) => (6, a as u64, 0, 0),
        Op::Pow(a, b) => (7, a as u64, b as u64, 0),
        Op::PowI(a, n) => (8, a as u64, n as u64, 0),
        Op::PowR(a, p, q) => (9, a as u64, p as u64, q as u64),
        Op::F1(f, a) => (10, f as u64, a as u64, 0),
        Op::F2(f, a, b) => (11, f as u64, a as u64, b as u64),
        Op::Cmp(c, a, b) => (12, c as u64, a as u64, b as u64),
        Op::And(a, b) => (13, a as u64, b as u64, 0),
        Op::Select(c, a, b) => (14, c as u64, a as u64, b as u64),
    }
}

impl Builder<'_> {
    fn emit(&mut self, op: Op) -> Result<u32, Msg> {
        let k = key(&op);
        if let Some(i) = self.seen.get(&k) {
            return Ok(*i);
        }
        if self.p.ops.len() >= MAX_OPS {
            return Err(S::TooComplex.into());
        }
        let i = self.p.ops.len() as u32;
        // Las operaciones entre constantes se resuelven al compilar.
        let c = |i: u32| match self.p.ops[i as usize] {
            Op::Const(x) => Some(x),
            _ => None,
        };
        let folded = match op {
            Op::Add(a, b) => c(a).zip(c(b)).map(|(a, b)| a + b),
            Op::Sub(a, b) => c(a).zip(c(b)).map(|(a, b)| a - b),
            Op::Mul(a, b) => c(a).zip(c(b)).map(|(a, b)| a * b),
            Op::Div(a, b) => c(a).zip(c(b)).map(|(a, b)| Scalar::div(a, b)),
            Op::Neg(a) => c(a).map(|a| -a),
            Op::Pow(a, b) => c(a).zip(c(b)).map(|(a, b)| Scalar::pow(a, b)),
            Op::PowI(a, n) => c(a).map(|a| Scalar::powi(a, n)),
            Op::PowR(a, p, q) => c(a).map(|a| Scalar::powr(a, p, q)),
            Op::F1(f, a) => c(a).map(|a| a.f1(f)),
            Op::F2(f, a, b) => c(a).zip(c(b)).map(|(a, b)| a.f2(f, b)),
            _ => None,
        };
        if let Some(x) = folded {
            return self.emit(Op::Const(x));
        }
        self.p.ops.push(op);
        self.seen.insert(k, i);
        Ok(i)
    }

    fn input(&mut self, v: &Sym) -> Result<u32, Msg> {
        let n = self.coords.len();
        let i = match self.coords.iter().position(|c| **c == **v) {
            Some(i) => i,
            None => match self.p.params.iter().position(|p| p == v) {
                Some(i) => n + i,
                None => {
                    self.p.params.push(v.clone());
                    n + self.p.params.len() - 1
                }
            },
        };
        self.emit(Op::Input(i as u32))
    }

    fn expr(&mut self, e: &Expr) -> Result<u32, Msg> {
        let id: *const Expr = e;
        if let Some(i) = self.nodes.get(&id) {
            return Ok(*i);
        }
        let i = self.build(e)?;
        self.nodes.insert(id, i);
        Ok(i)
    }

    fn build(&mut self, e: &Expr) -> Result<u32, Msg> {
        match e {
            Expr::Num(n) => self.emit(Op::Const(n.to_f64())),
            Expr::Const(c) => self.emit(Op::Const(c.value())),
            Expr::Var(v) => self.input(v),
            Expr::Add(v) => {
                let mut acc: Option<u32> = None;
                for t in v {
                    // Un término con coeficiente −1 se compila como resta.
                    let minus = match t {
                        Expr::Mul(f) if f[0] == Expr::int(-1) && f.len() == 2 => Some(&f[1]),
                        _ => None,
                    };
                    acc = Some(match (acc, minus) {
                        (Some(a), Some(m)) => {
                            let b = self.expr(m)?;
                            self.emit(Op::Sub(a, b))?
                        }
                        (Some(a), None) => {
                            let b = self.expr(t)?;
                            self.emit(Op::Add(a, b))?
                        }
                        (None, _) => self.expr(t)?,
                    });
                }
                match acc {
                    Some(i) => Ok(i),
                    None => self.emit(Op::Const(0.0)),
                }
            }
            Expr::Mul(v) => {
                let mut num: Option<u32> = None;
                let mut den: Option<u32> = None;
                let mut neg = false;
                for f in v {
                    if *f == Expr::int(-1) {
                        neg = !neg;
                        continue;
                    }
                    let below = match f {
                        Expr::Pow(b, x) => x.as_num().filter(|n| n.is_neg()).map(|n| (b, n.neg())),
                        _ => None,
                    };
                    let i = match below {
                        Some((b, n)) => {
                            let b = self.expr(b)?;
                            self.power(b, n)?
                        }
                        None => self.expr(f)?,
                    };
                    let slot = if below.is_some() { &mut den } else { &mut num };
                    *slot = Some(match *slot {
                        Some(a) => self.emit(Op::Mul(a, i))?,
                        None => i,
                    });
                }
                let n = match num {
                    Some(n) => n,
                    None => self.emit(Op::Const(1.0))?,
                };
                let mut r = match den {
                    Some(d) => self.emit(Op::Div(n, d))?,
                    None => n,
                };
                if neg {
                    r = self.emit(Op::Neg(r))?;
                }
                Ok(r)
            }
            Expr::Pow(b, x) => {
                if **b == Expr::Const(crate::expr::Const::E) {
                    let x = self.expr(x)?;
                    return self.emit(Op::F1(Func::Exp, x));
                }
                let bi = self.expr(b)?;
                match x.as_num() {
                    Some(n) if n.is_neg() => {
                        let d = self.power(bi, n.neg())?;
                        let one = self.emit(Op::Const(1.0))?;
                        self.emit(Op::Div(one, d))
                    }
                    Some(n) => self.power(bi, n),
                    None => {
                        // `x^(1/3)` escrito como división conserva la raíz real.
                        if let Expr::Mul(v) = &**x {
                            if let Some(n) = quotient(v) {
                                return self.power(bi, n);
                            }
                        }
                        let x = self.expr(x)?;
                        self.emit(Op::Pow(bi, x))
                    }
                }
            }
            Expr::Fn(f, v) => {
                let a: Vec<u32> = v.iter().map(|e| self.expr(e)).collect::<Result<_, _>>()?;
                match f {
                    Func::Min | Func::Max => {
                        let mut acc = a[0];
                        for b in &a[1..] {
                            acc = self.emit(Op::F2(*f, acc, *b))?;
                        }
                        Ok(acc)
                    }
                    Func::Clamp => {
                        let m = self.emit(Op::F2(Func::Max, a[0], a[1]))?;
                        self.emit(Op::F2(Func::Min, m, a[2]))
                    }
                    _ if a.len() == 1 => self.emit(Op::F1(*f, a[0])),
                    _ => self.emit(Op::F2(*f, a[0], a[1])),
                }
            }
            Expr::Piecewise(br, other) => {
                let mut acc = match other {
                    Some(o) => self.expr(o)?,
                    None => self.emit(Op::Const(f64::NAN))?,
                };
                for b in br.iter().rev() {
                    let mut c: Option<u32> = None;
                    for k in &b.conds {
                        let (l, r) = (self.expr(&k.lhs)?, self.expr(&k.rhs)?);
                        let t = self.emit(Op::Cmp(k.op, l, r))?;
                        c = Some(match c {
                            Some(p) => self.emit(Op::And(p, t))?,
                            None => t,
                        });
                    }
                    let v = self.expr(&b.value)?;
                    if let Some(c) = c {
                        acc = self.emit(Op::Select(c, v, acc))?;
                    }
                }
                Ok(acc)
            }
            Expr::Call(f, _) | Expr::Prime(f, ..) => {
                Err(Msg::with(S::UnknownFunction, [f.to_string()]))
            }
            Expr::Op(o, _) => Err(Msg::with(S::OpNotNumeric, [o.name().to_owned()])),
            Expr::Tuple(_) => Err(S::VectorNotNumber.into()),
            Expr::Matrix(_) => Err(S::MatrixNotNumber.into()),
        }
    }

    fn power(&mut self, b: u32, n: Num) -> Result<u32, Msg> {
        match n {
            Num::Rat(1, 1) => Ok(b),
            Num::Rat(2, 1) => self.emit(Op::Mul(b, b)),
            Num::Rat(1, 2) => self.emit(Op::F1(Func::Sqrt, b)),
            Num::Rat(1, 3) => self.emit(Op::F1(Func::Cbrt, b)),
            Num::Rat(p, 1) if p.abs() < 1 << 20 => self.emit(Op::PowI(b, p as i32)),
            Num::Rat(p, q) if p.abs() < 1 << 20 && q < 1 << 20 => {
                self.emit(Op::PowR(b, p as i32, q as i32))
            }
            n => {
                let x = self.emit(Op::Const(n.to_f64()))?;
                self.emit(Op::Pow(b, x))
            }
        }
    }
}

impl crate::complex::Alg for Builder<'_> {
    type V = u32;

    fn num(&mut self, n: Num) -> Result<u32, Msg> {
        self.emit(Op::Const(n.to_f64()))
    }
    fn real(&mut self, e: &Expr) -> Result<u32, Msg> {
        // Puede ser un valor temporal: su dirección no sirve para recordarlo.
        self.build(e)
    }
    fn add(&mut self, a: &u32, b: &u32) -> Result<u32, Msg> {
        match (self.known(a), self.known(b)) {
            (Some(0.0), _) => Ok(*b),
            (_, Some(0.0)) => Ok(*a),
            _ => self.emit(Op::Add(*a, *b)),
        }
    }
    fn sub(&mut self, a: &u32, b: &u32) -> Result<u32, Msg> {
        match (self.known(a), self.known(b)) {
            (_, Some(0.0)) => Ok(*a),
            (Some(0.0), _) => self.emit(Op::Neg(*b)),
            _ => self.emit(Op::Sub(*a, *b)),
        }
    }
    fn mul(&mut self, a: &u32, b: &u32) -> Result<u32, Msg> {
        match (self.known(a), self.known(b)) {
            (Some(1.0), _) => Ok(*b),
            (_, Some(1.0)) => Ok(*a),
            (Some(-1.0), _) => self.emit(Op::Neg(*b)),
            _ => self.emit(Op::Mul(*a, *b)),
        }
    }
    fn div(&mut self, a: &u32, b: &u32) -> Result<u32, Msg> {
        self.emit(Op::Div(*a, *b))
    }
    fn pow(&mut self, a: &u32, b: &u32) -> Result<u32, Msg> {
        match self.known(b) {
            Some(x) if x.fract() == 0.0 && x.abs() < 1024.0 => self.power(*a, Num::int(x as i64)),
            _ => self.emit(Op::Pow(*a, *b)),
        }
    }
    fn f1(&mut self, f: Func, a: &u32) -> Result<u32, Msg> {
        self.emit(Op::F1(f, *a))
    }
    fn f2(&mut self, f: Func, a: &u32, b: &u32) -> Result<u32, Msg> {
        self.emit(Op::F2(f, *a, *b))
    }
    fn select(&mut self, c: &[crate::complex::Test<u32>], a: &u32, b: &u32) -> Result<u32, Msg> {
        let mut all: Option<u32> = None;
        for (l, o, r) in c {
            let t = self.emit(Op::Cmp(*o, *l, *r))?;
            all = Some(match all {
                Some(p) => self.emit(Op::And(p, t))?,
                None => t,
            });
        }
        match all {
            Some(c) => self.emit(Op::Select(c, *a, *b)),
            None => Ok(*a),
        }
    }
    fn known(&self, v: &u32) -> Option<f64> {
        match self.p.ops[*v as usize] {
            Op::Const(x) => Some(x),
            _ => None,
        }
    }
}

/// Cociente de enteros escrito como producto: `1/3`.
fn quotient(v: &[Expr]) -> Option<Num> {
    let mut acc = Num::ONE;
    for f in v {
        acc = acc.mul(match f {
            Expr::Num(n) => *n,
            Expr::Pow(b, x) if x.as_int() == Some(-1) => b.as_num()?.recip(),
            _ => return None,
        });
    }
    acc.is_exact().then_some(acc)
}

/// Puntos por lote del intérprete.
pub const LANES: usize = 64;

impl Program {
    /// Lee alguna coordenada a partir de la `k`.
    pub fn reads_beyond(&self, k: usize) -> bool {
        let own = k as u32..self.coords.len() as u32;
        self.ops
            .iter()
            .any(|o| matches!(o, Op::Input(i) if own.contains(i)))
    }

    /// Compila varias salidas que comparten subexpresiones.
    pub fn new(exprs: &[&Expr], coords: &[&str]) -> Result<Program, Msg> {
        let mut b = Builder {
            p: Program {
                coords: coords.iter().map(|c| crate::expr::sym(c)).collect(),
                ..Default::default()
            },
            seen: HashMap::new(),
            nodes: HashMap::new(),
            coords,
        };
        for e in exprs {
            let i = b.expr(e)?;
            b.p.outs.push(i);
        }
        let mut p = b.p;
        p.sweep();
        Ok(p)
    }

    /// Parte real e imaginaria de una expresión compleja, en `x` e `y`.
    pub fn complex(e: &Expr) -> Result<Program, Msg> {
        Program::complexes(&[e])
    }

    /// Lo mismo con varias expresiones, que dan dos salidas cada una.
    pub fn complexes(list: &[&Expr]) -> Result<Program, Msg> {
        Program::complex_in(list, &["x", "y"])
    }

    fn complex_in(list: &[&Expr], coords: &[&str]) -> Result<Program, Msg> {
        let mut b = Builder {
            p: Program {
                coords: coords.iter().map(|c| crate::expr::sym(c)).collect(),
                ..Default::default()
            },
            seen: HashMap::new(),
            nodes: HashMap::new(),
            coords,
        };
        for e in list {
            let (re, im) = crate::complex::split_with(&mut b, e)?;
            b.p.outs.extend([re, im]);
        }
        let mut p = b.p;
        p.sweep();
        Ok(p)
    }

    /// Función compleja de `z` y `c`, cuyas partes son las coordenadas 0 y 1, 2 y 3.
    pub fn iteration(e: &Expr) -> Result<Program, Msg> {
        let c = Expr::Add(vec![
            Expr::var("𝑢"),
            Expr::Mul(vec![Expr::var(crate::complex::UNIT), Expr::var("𝑣")]),
        ]);
        Program::complex_in(&[&e.subst1("c", &c)], &["x", "y", "𝑢", "𝑣"])
    }

    pub fn one(e: &Expr, coords: &[&str]) -> Result<Program, Msg> {
        Program::new(&[e], coords)
    }

    /// Quita instrucciones sin uso y separa las que dependen de coordenadas.
    fn sweep(&mut self) {
        let mut used = vec![false; self.ops.len()];
        let mut stack = self.outs.clone();
        while let Some(i) = stack.pop() {
            if !std::mem::replace(&mut used[i as usize], true) {
                operands(&self.ops[i as usize], &mut |j| stack.push(j));
            }
        }
        let mut map = vec![0u32; self.ops.len()];
        let mut ops = Vec::new();
        for (i, op) in self.ops.iter().enumerate() {
            if used[i] {
                map[i] = ops.len() as u32;
                ops.push(remap(*op, &map));
            }
        }
        self.outs.iter_mut().for_each(|o| *o = map[*o as usize]);
        self.ops = ops;
        let n = self.coords.len() as u32;
        let mut varies = vec![false; self.ops.len()];
        for (i, op) in self.ops.iter().enumerate() {
            varies[i] = match op {
                Op::Input(k) => *k < n,
                op => {
                    let mut v = false;
                    operands(op, &mut |j| v |= varies[j as usize]);
                    v
                }
            };
        }
        self.varying = (0..self.ops.len() as u32)
            .filter(|i| varies[*i as usize])
            .collect();
    }

    pub fn n_inputs(&self) -> usize {
        self.coords.len() + self.params.len()
    }

    /// La coordenada `i` influye en el resultado.
    pub fn uses_coord(&self, i: usize) -> bool {
        self.ops.contains(&Op::Input(i as u32))
    }

    /// Asocia valores a los parámetros. Los que falten valen `NaN`.
    pub fn bind<'a>(&'a self, value: &dyn Fn(&str) -> Option<f64>) -> Bound<'a> {
        let params = self
            .params
            .iter()
            .map(|p| value(p).unwrap_or(f64::NAN))
            .collect();
        Bound { prog: self, params }
    }

    /// Evalúa con cualquier aritmética.
    pub fn run<T: Scalar>(&self, inputs: &[T], regs: &mut Vec<T>) {
        regs.clear();
        for op in &self.ops {
            let r = |i: u32| regs[i as usize];
            let v = step(op, inputs, &r);
            regs.push(v);
        }
    }
}

fn step<T: Scalar>(op: &Op, inputs: &[T], r: &dyn Fn(u32) -> T) -> T {
    match *op {
        Op::Const(x) => T::constant(x),
        Op::Input(i) => inputs[i as usize],
        Op::Add(a, b) => r(a).add(r(b)),
        Op::Sub(a, b) => r(a).sub(r(b)),
        Op::Mul(a, b) if a == b => r(a).powi(2),
        Op::Mul(a, b) => r(a).mul(r(b)),
        Op::Div(a, b) => r(a).div(r(b)),
        Op::Neg(a) => r(a).neg(),
        Op::Pow(a, b) => r(a).pow(r(b)),
        Op::PowI(a, n) => r(a).powi(n),
        Op::PowR(a, p, q) => r(a).powr(p, q),
        Op::F1(f, a) => r(a).f1(f),
        Op::F2(f, a, b) => r(a).f2(f, r(b)),
        Op::Cmp(c, a, b) => r(a).cmp(c, r(b)),
        Op::And(a, b) => r(a).and(r(b)),
        Op::Select(c, a, b) => r(c).select(r(a), r(b)),
    }
}

pub fn operands(op: &Op, f: &mut dyn FnMut(u32)) {
    match *op {
        Op::Const(_) | Op::Input(_) => {}
        Op::Neg(a) | Op::PowI(a, _) | Op::PowR(a, ..) | Op::F1(_, a) => f(a),
        Op::Add(a, b)
        | Op::Sub(a, b)
        | Op::Mul(a, b)
        | Op::Div(a, b)
        | Op::Pow(a, b)
        | Op::F2(_, a, b)
        | Op::Cmp(_, a, b)
        | Op::And(a, b) => {
            f(a);
            f(b);
        }
        Op::Select(a, b, c) => {
            f(a);
            f(b);
            f(c);
        }
    }
}

fn remap(op: Op, m: &[u32]) -> Op {
    let g = |i: u32| m[i as usize];
    match op {
        Op::Const(_) | Op::Input(_) => op,
        Op::Add(a, b) => Op::Add(g(a), g(b)),
        Op::Sub(a, b) => Op::Sub(g(a), g(b)),
        Op::Mul(a, b) => Op::Mul(g(a), g(b)),
        Op::Div(a, b) => Op::Div(g(a), g(b)),
        Op::Neg(a) => Op::Neg(g(a)),
        Op::Pow(a, b) => Op::Pow(g(a), g(b)),
        Op::PowI(a, n) => Op::PowI(g(a), n),
        Op::PowR(a, p, q) => Op::PowR(g(a), p, q),
        Op::F1(f, a) => Op::F1(f, g(a)),
        Op::F2(f, a, b) => Op::F2(f, g(a), g(b)),
        Op::Cmp(c, a, b) => Op::Cmp(c, g(a), g(b)),
        Op::And(a, b) => Op::And(g(a), g(b)),
        Op::Select(c, a, b) => Op::Select(g(c), g(a), g(b)),
    }
}

/// Programa con los valores de sus parámetros.
#[derive(Clone, Debug)]
pub struct Bound<'a> {
    pub prog: &'a Program,
    pub params: Vec<f64>,
}

impl<'a> Bound<'a> {
    pub fn evaluator(&self) -> Evaluator<'a> {
        Evaluator::new(self.prog, &self.params)
    }

    /// Cotas de cada salida en una caja de coordenadas.
    pub fn interval(&self, region: &[Interval]) -> Vec<Interval> {
        let mut inputs = region.to_vec();
        inputs.extend(self.params.iter().map(|p| Interval::point(*p)));
        let mut regs = Vec::new();
        self.prog.run(&inputs, &mut regs);
        self.prog.outs.iter().map(|o| regs[*o as usize]).collect()
    }

    /// Valor y derivada respecto de la coordenada `k`.
    pub fn dual(&self, at: &[f64], k: usize) -> Vec<Dual> {
        let mut inputs: Vec<Dual> = at.iter().map(|x| Dual::constant(*x)).collect();
        inputs[k].d = 1.0;
        inputs.extend(self.params.iter().map(|p| Dual::constant(*p)));
        let mut regs = Vec::new();
        self.prog.run(&inputs, &mut regs);
        self.prog.outs.iter().map(|o| regs[*o as usize]).collect()
    }
}

/// Intérprete con memoria propia; lo que solo depende de parámetros se calcula una vez.
#[derive(Clone)]
pub struct Evaluator<'a> {
    prog: &'a Program,
    regs: Vec<f64>,
    lanes: Vec<[f64; LANES]>,
}

impl<'a> Evaluator<'a> {
    pub fn new(prog: &'a Program, params: &[f64]) -> Self {
        let mut inputs = vec![f64::NAN; prog.coords.len()];
        inputs.extend_from_slice(params);
        let mut regs = Vec::with_capacity(prog.ops.len());
        prog.run(&inputs, &mut regs);
        Self {
            prog,
            regs,
            lanes: Vec::new(),
        }
    }

    /// Todas las salidas en un punto.
    pub fn eval(&mut self, at: &[f64], out: &mut [f64]) {
        for &i in &self.prog.varying {
            let regs = &self.regs;
            let v = step(&self.prog.ops[i as usize], at, &|j| regs[j as usize]);
            self.regs[i as usize] = v;
        }
        for (o, s) in out.iter_mut().zip(&self.prog.outs) {
            *o = self.regs[*s as usize];
        }
    }

    /// Primera salida en un punto.
    pub fn at(&mut self, at: &[f64]) -> f64 {
        let mut o = [0.0];
        self.eval(at, &mut o);
        o[0]
    }

    /// Evalúa por lotes: `coords[k][i]` es la coordenada `k` del punto `i`.
    pub fn batch(&mut self, coords: &[&[f64]], outs: &mut [Vec<f64>]) {
        let n = coords.first().map_or(0, |c| c.len());
        for o in outs.iter_mut() {
            o.clear();
            o.reserve(n);
        }
        if self.lanes.is_empty() {
            self.lanes = self.regs.iter().map(|r| [*r; LANES]).collect();
        }
        let mut from = 0;
        while from < n {
            let m = LANES.min(n - from);
            for &i in &self.prog.varying {
                let (done, rest) = self.lanes.split_at_mut(i as usize);
                lane(
                    &self.prog.ops[i as usize],
                    done,
                    &mut rest[0],
                    coords,
                    from,
                    m,
                );
            }
            for (o, s) in outs.iter_mut().zip(&self.prog.outs) {
                o.extend_from_slice(&self.lanes[*s as usize][..m]);
            }
            from += m;
        }
    }
}

/// Una instrucción sobre un lote de puntos.
fn lane(
    op: &Op,
    r: &[[f64; LANES]],
    out: &mut [f64; LANES],
    coords: &[&[f64]],
    from: usize,
    m: usize,
) {
    let g = |i: u32| &r[i as usize];
    macro_rules! each1 {
        ($a:expr, $f:expr) => {{
            let a = g($a);
            for i in 0..m {
                out[i] = $f(a[i]);
            }
        }};
    }
    macro_rules! each2 {
        ($a:expr, $b:expr, $f:expr) => {{
            let (a, b) = (g($a), g($b));
            for i in 0..m {
                out[i] = $f(a[i], b[i]);
            }
        }};
    }
    match *op {
        Op::Const(x) => out.fill(x),
        Op::Input(k) => out[..m].copy_from_slice(&coords[k as usize][from..from + m]),
        Op::Add(a, b) => each2!(a, b, |x: f64, y: f64| x + y),
        Op::Sub(a, b) => each2!(a, b, |x: f64, y: f64| x - y),
        Op::Mul(a, b) => each2!(a, b, |x: f64, y: f64| x * y),
        Op::Div(a, b) => each2!(a, b, <f64 as Scalar>::div),
        Op::Neg(a) => each1!(a, |x: f64| -x),
        Op::Pow(a, b) => each2!(a, b, <f64 as Scalar>::pow),
        Op::PowI(a, n) => each1!(a, |x: f64| <f64 as Scalar>::powi(x, n)),
        Op::PowR(a, p, q) => each1!(a, |x: f64| <f64 as Scalar>::powr(x, p, q)),
        Op::F1(f, a) => match f {
            Func::Sin => each1!(a, f64::sin),
            Func::Cos => each1!(a, f64::cos),
            Func::Exp => each1!(a, f64::exp),
            Func::Sqrt => each1!(a, f64::sqrt),
            Func::Abs => each1!(a, f64::abs),
            f => each1!(a, |x: f64| x.f1(f)),
        },
        Op::F2(f, a, b) => each2!(a, b, |x: f64, y: f64| x.f2(f, y)),
        Op::Cmp(c, a, b) => each2!(a, b, |x: f64, y: f64| Scalar::cmp(x, c, y)),
        Op::And(a, b) => each2!(a, b, |x: f64, y: f64| x * y),
        Op::Select(c, a, b) => {
            let (c, a, b) = (g(c), g(a), g(b));
            for i in 0..m {
                out[i] = if c[i] != 0.0 { a[i] } else { b[i] };
            }
        }
    }
}

/// Cota de una expresión para cualquier valor de sus variables.
pub fn const_interval(e: &Expr) -> Option<Interval> {
    let p = Program::one(e, &[]).ok()?;
    let any = Interval {
        lo: f64::NEG_INFINITY,
        hi: f64::INFINITY,
        cont: true,
    };
    let mut regs = Vec::new();
    p.run(&vec![any; p.params.len()], &mut regs);
    let r = regs[p.outs[0] as usize];
    (!r.is_empty()).then_some(r)
}

/// Valor de una expresión con los parámetros dados.
pub fn eval_const(e: &Expr, value: &dyn Fn(&str) -> Option<f64>) -> Result<f64, Msg> {
    let p = Program::one(e, &[])?;
    if let Some(m) = p.params.iter().find(|m| value(m).is_none()) {
        return Err(Msg::with(S::UndefinedSymbol, [m.to_string()]));
    }
    Ok(p.bind(value).evaluator().at(&[]))
}
