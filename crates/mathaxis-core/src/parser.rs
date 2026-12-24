//! Análisis sintáctico: de una fila de texto a su estructura.

use crate::{
    complex::UNIT,
    expr::{sym, Branch, CmpOp, Cond, Const, Expr, Func, OpKind, Sym},
    lexer::{beheaded, headed, lex, lex_complex, lex_pde, split_derivative, SynError, Tok, Token},
    num::Num,
    strings::{Msg, S},
};
use std::collections::BTreeSet;

/// Nombres que cambian la lectura de una fila.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParseCtx {
    /// Funciones definidas: `f(x)` es una llamada y no un producto.
    pub functions: BTreeSet<Sym>,
    /// Variables de estado: `x(0) = 1` es una condición inicial.
    pub states: BTreeSet<Sym>,
    /// Las funciones trigonométricas trabajan en grados.
    pub degrees: bool,
    /// Letras de ángulo que un sistema usa como cantidad propia y no como
    /// coordenada.
    pub plain: BTreeSet<Sym>,
    /// Funciones definidas en filas `complex:`, que solo valen en ellas.
    pub complex: BTreeSet<Sym>,
    /// Incógnitas de las filas `pde:`.
    pub unknowns: BTreeSet<Sym>,
}

/// Intervalo de un parámetro: `t = 0..6pi`.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub var: Sym,
    pub lo: Expr,
    pub hi: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowAst {
    Empty,
    Expr(Expr, Vec<Range>),
    /// `lhs = rhs`.
    Eq(Expr, Expr, Vec<Range>),
    /// Inecuación, quizá encadenada.
    Ineq(Vec<Cond>),
    FuncDef(Sym, Vec<Sym>, Expr, Vec<Range>),
    /// Derivada de orden `n` de una variable de estado.
    Ode(Sym, u32, Expr),
    /// Variable, orden, instante y valor.
    Init(Sym, u32, Expr, Expr),
    Map(Sym, Expr),
    /// `complex: w = z^2`.
    Complex(Box<ComplexRow>),
    /// `pde: u_t = 0.1 u_xx, x = 0..1`.
    Pde(Expr, Expr, Vec<Range>),
    /// `u(x, 0) = sin(pi x)`.
    PdeCond(Box<PdeCond>),
    /// `y_1 ~ m x_1 + b`: ajuste de un modelo a unos datos.
    Fit(Expr, Expr),
}

impl RowAst {
    /// Alguna de sus expresiones, o de lo que contienen, cumple `f`.
    pub fn any(&self, f: &dyn Fn(&Expr) -> bool) -> bool {
        let all = |l: &[&Expr]| l.iter().any(|e| e.any(f));
        match self {
            RowAst::Empty => false,
            RowAst::Expr(e, _) | RowAst::FuncDef(_, _, e, _) => all(&[e]),
            RowAst::Ode(_, _, e) | RowAst::Map(_, e) => all(&[e]),
            RowAst::Eq(a, b, _) | RowAst::Init(_, _, a, b) | RowAst::Fit(a, b) => all(&[a, b]),
            RowAst::Ineq(c) => c.iter().any(|c| all(&[&c.lhs, &c.rhs])),
            RowAst::Complex(r) => all(&[&r.body]),
            RowAst::Pde(a, b, _) => all(&[a, b]),
            RowAst::PdeCond(c) => all(&[&c.value]) || c.args.iter().any(|e| all(&[e])),
        }
    }
}

/// Fila de números complejos.
#[derive(Clone, Debug, PartialEq)]
pub struct ComplexRow {
    pub name: Option<Sym>,
    /// Variable de una función: `f(z) = …`.
    pub arg: Option<Sym>,
    pub body: Expr,
    pub ranges: Vec<Range>,
}

/// Condición inicial o de contorno de una EDP.
#[derive(Clone, Debug, PartialEq)]
pub struct PdeCond {
    pub var: Sym,
    /// Derivada que se impone: `x` en `u_x(0, t) = 0`.
    pub der: Option<Sym>,
    pub args: Vec<Expr>,
    pub value: Expr,
    /// Extremo opuesto en `u(0, t) = u(1, t)`.
    pub wrap: Option<Vec<Expr>>,
}

/// Profundidad máxima de anidamiento.
const MAX_DEPTH: u32 = 64;
/// Longitud máxima de una fila en caracteres.
pub const MAX_INPUT: usize = 4000;

struct Parser<'a> {
    toks: Vec<Token>,
    i: usize,
    ctx: &'a ParseCtx,
    end: usize,
    depth: u32,
    /// Hay un valor absoluto abierto y `|` lo cierra.
    in_abs: bool,
    /// Fila de números complejos.
    complex: bool,
    src: &'a str,
    /// Argumentos de la función que se define y letras de un sistema: no son
    /// coordenadas angulares.
    plain: Vec<Sym>,
}

/// `e · a / b`.
fn scaled(e: Expr, a: Expr, b: Expr) -> Expr {
    match e {
        Expr::Num(n) if n.is_zero() => e,
        e => Expr::Mul(vec![e, a, b.recip()]),
    }
}

fn to_radians(e: Expr) -> Expr {
    scaled(e, Expr::Const(Const::Pi), Expr::int(180))
}

fn to_degrees(e: Expr) -> Expr {
    scaled(e, Expr::int(180), Expr::Const(Const::Pi))
}

type R<T> = Result<T, SynError>;

/// Función definida por la fila, si lo es: `f(x, y) = …`.
fn func_head(t: &[Token], ctx: &ParseCtx) -> Option<(Sym, Vec<Sym>, usize)> {
    let Tok::Ident(name, 0) = &t.first()?.tok else {
        return None;
    };
    if ctx.states.contains(name) || ctx.unknowns.contains(name) || t.get(1)?.tok != Tok::LParen {
        return None;
    }
    let mut args = Vec::new();
    let mut i = 2;
    loop {
        let Tok::Ident(a, 0) = &t.get(i)?.tok else {
            return None;
        };
        if a == name || args.contains(a) {
            return None;
        }
        args.push(a.clone());
        i += 1;
        match &t.get(i)?.tok {
            Tok::Comma => i += 1,
            Tok::RParen => break,
            _ => return None,
        }
    }
    (t.get(i + 1)?.tok == Tok::Cmp(CmpOp::Eq)).then_some((name.clone(), args, i + 2))
}

/// Primera pasada sobre todas las filas: funciones y variables de estado.
pub fn scan<'a>(rows: impl Iterator<Item = &'a str> + Clone) -> ParseCtx {
    let mut ctx = ParseCtx::default();
    for r in rows.clone() {
        if let Some(k) = headed(r, "pde") {
            let Ok(t) = lex_pde(&beheaded(r, k)) else {
                continue;
            };
            for (i, x) in t.iter().enumerate() {
                match &x.tok {
                    Tok::Ident(n, 0) => {
                        if let Some((v, _)) = split_derivative(n) {
                            ctx.unknowns.insert(sym(v));
                        }
                    }
                    Tok::Op(OpKind::Laplacian) => {
                        if let Some(Token {
                            tok: Tok::Ident(v, 0),
                            ..
                        }) = t.get(i + 2)
                        {
                            ctx.unknowns.insert(v.clone());
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }
        let Ok(t) = lex(r) else { continue };
        if let [Token {
            tok: Tok::Ident(n, p),
            ..
        }, Token {
            tok: Tok::Cmp(CmpOp::Eq),
            ..
        }, ..] = &t[..]
        {
            if *p > 0 {
                ctx.states.insert(n.clone());
            }
        }
        let system = matches!(
            &t[..],
            [Token { tok: Tok::Map, .. }, ..]
                | [
                    Token {
                        tok: Tok::Ident(_, 1..),
                        ..
                    },
                    Token {
                        tok: Tok::Cmp(CmpOp::Eq),
                        ..
                    },
                    ..
                ]
        );
        if system {
            ctx.plain.extend(t.iter().filter_map(|t| match &t.tok {
                Tok::Ident(n, _) if is_angle(n) => Some(n.clone()),
                _ => None,
            }));
        }
    }
    for r in rows {
        if let Some(k) = headed(r, "complex") {
            let head = lex_complex(&beheaded(r, k)).ok();
            if let Some((name, ..)) = head.and_then(|t| func_head(&t, &ctx)) {
                ctx.complex.insert(name);
            }
            continue;
        }
        if headed(r, "pde").is_some() {
            continue;
        }
        let Ok(t) = lex(r) else { continue };
        if let Some((name, ..)) = func_head(&t, &ctx) {
            if !RESERVED.contains(&&*name) {
                ctx.functions.insert(name);
            }
        }
    }
    ctx
}

fn is_angle(name: &str) -> bool {
    matches!(name, "θ" | "φ")
}

/// Coordenadas que no pueden nombrar una función.
pub const RESERVED: [&str; 8] = ["x", "y", "z", "t", "r", "θ", "φ", "ρ"];

pub fn parse_row(input: &str, ctx: &ParseCtx) -> R<RowAst> {
    let n = input.chars().count();
    if n > MAX_INPUT {
        return Err(SynError::new(MAX_INPUT, 1, S::TooLong));
    }
    if let Some(k) = headed(input, "complex") {
        return complex_row(&beheaded(input, k), ctx);
    }
    if let Some(k) = headed(input, "pde") {
        return pde_row(&beheaded(input, k), ctx);
    }
    if !ctx.unknowns.is_empty() {
        let toks = lex_pde(input)?;
        if condition_end(&toks, ctx).is_some() {
            return pde_condition(input, toks, ctx);
        }
    }
    let toks = lex(input)?;
    if toks.is_empty() {
        return Ok(RowAst::Empty);
    }
    let head = func_head(&toks, ctx);
    let mut p = Parser {
        toks,
        i: 0,
        ctx,
        end: n,
        depth: 0,
        in_abs: false,
        complex: false,
        src: input,
        plain: ctx.plain.iter().cloned().collect(),
    };
    if let Some((name, args, i)) = head {
        if RESERVED.contains(&&*name) {
            return Err(SynError::new(
                p.toks[0].pos,
                p.toks[0].len,
                Msg::with(S::ReservedName, [name.to_string()]),
            ));
        }
        p.i = i;
        p.plain.extend(args.iter().cloned());
        let mut body = p.expr()?;
        let ranges = p.ranges()?;
        p.family(None, &mut body)?;
        p.finish()?;
        return Ok(RowAst::FuncDef(name, args, body, ranges));
    }
    if p.eat(&Tok::Map) {
        p.expect(&Tok::Colon, ":")?;
        let Some(Tok::Ident(v, 0)) = p.peek().cloned() else {
            return Err(p.err(S::ExpectedVariable));
        };
        p.i += 1;
        p.expect(&Tok::Arrow, "->")?;
        let e = p.expr()?;
        p.finish()?;
        return Ok(RowAst::Map(v, e));
    }
    if let Some(Tok::Ident(v, k)) = p.peek().cloned() {
        // `x(0) = 1` siempre es una condición inicial, aunque aún no haya ecuación.
        let at_zero = matches!(
            p.toks.get(1..5),
            Some([
                Token { tok: Tok::LParen, .. },
                Token { tok: Tok::Num(n), .. },
                Token { tok: Tok::RParen, .. },
                Token { tok: Tok::Cmp(CmpOp::Eq), .. },
            ]) if n.is_zero()
        ) && RESERVED.contains(&&*v);
        if at_zero || ctx.states.contains(&v) {
            let next = p.toks.get(1).map(|t| t.tok.clone());
            if k > 0 && next == Some(Tok::Cmp(CmpOp::Eq)) {
                p.i = 2;
                let e = p.expr()?;
                p.finish()?;
                return Ok(RowAst::Ode(v, k, e));
            }
            if next == Some(Tok::LParen) {
                // `x(0) = 1`: solo si tras el paréntesis viene el signo igual.
                let mut q = 2;
                let mut open = 1;
                while q < p.toks.len() && open > 0 {
                    match p.toks[q].tok {
                        Tok::LParen => open += 1,
                        Tok::RParen => open -= 1,
                        _ => {}
                    }
                    q += 1;
                }
                if p.toks.get(q).map(|t| &t.tok) == Some(&Tok::Cmp(CmpOp::Eq)) {
                    p.i = 2;
                    let at = p.expr()?;
                    p.expect(&Tok::RParen, ")")?;
                    p.i += 1;
                    let e = p.expr()?;
                    p.finish()?;
                    return Ok(RowAst::Init(v, k, at, e));
                }
            }
        }
    }
    let mut lhs = p.expr()?;
    if p.eat(&Tok::Tilde) {
        let rhs = p.expr()?;
        p.finish()?;
        return Ok(RowAst::Fit(lhs, rhs));
    }
    let mut rels: Vec<(CmpOp, Expr, usize)> = Vec::new();
    while let Some(Tok::Cmp(op)) = p.peek().cloned() {
        let pos = p.pos();
        p.i += 1;
        rels.push((op, p.expr()?, pos));
    }
    let ranges = p.ranges()?;
    match &mut rels[..] {
        [] => p.family(None, &mut lhs)?,
        [(CmpOp::Eq, rhs, _)] => p.family(Some(&mut lhs), rhs)?,
        _ => {}
    }
    // Restricción escrita tras la relación: ya la recoge `expr` en el último lado.
    p.finish()?;
    if rels.is_empty() {
        return Ok(RowAst::Expr(lhs, ranges));
    }
    if rels.len() == 1 && rels[0].0 == CmpOp::Eq {
        let (_, mut rhs, _) = rels.remove(0);
        // `θ = 45` con los ángulos en grados.
        for a in ["θ", "φ"] {
            if p.is_coordinate(a) && lhs == to_degrees(Expr::var(a)) {
                (lhs, rhs) = (Expr::var(a), to_radians(rhs));
            }
        }
        return Ok(RowAst::Eq(lhs, rhs, ranges));
    }
    if let Some(r) = rels.iter().find(|r| matches!(r.0, CmpOp::Eq | CmpOp::Ne)) {
        return Err(SynError::new(r.2, 1, S::MixedRelation));
    }
    if !ranges.is_empty() {
        return Err(SynError::new(0, 1, S::RangeMisplaced));
    }
    let mut prev = lhs;
    let mut conds = Vec::new();
    for (op, e, _) in rels {
        conds.push(Cond {
            lhs: std::mem::replace(&mut prev, e.clone()),
            op,
            rhs: e,
        });
    }
    Ok(RowAst::Ineq(conds))
}

fn plain_parser<'a>(toks: Vec<Token>, src: &'a str, ctx: &'a ParseCtx) -> Parser<'a> {
    Parser {
        toks,
        i: 0,
        ctx,
        end: src.chars().count(),
        depth: 0,
        in_abs: false,
        complex: false,
        src,
        plain: ctx.plain.iter().cloned().collect(),
    }
}

fn pde_row(input: &str, ctx: &ParseCtx) -> R<RowAst> {
    let toks = lex_pde(input)?;
    if condition_end(&toks, ctx).is_some() {
        return pde_condition(input, toks, ctx);
    }
    let mut p = plain_parser(toks, input, ctx);
    let lhs = p.expr()?;
    p.expect(&Tok::Cmp(CmpOp::Eq), "=")?;
    let rhs = p.expr()?;
    let ranges = p.ranges_upto(3)?;
    p.finish()?;
    Ok(RowAst::Pde(lhs, rhs, ranges))
}

/// Incógnita y derivada con las que empieza `u_x(0, t)`.
fn unknown_head(t: &[Token], ctx: &ParseCtx) -> Option<(Sym, Option<Sym>)> {
    let [Token {
        tok: Tok::Ident(n, 0),
        ..
    }, Token {
        tok: Tok::LParen, ..
    }, ..] = t
    else {
        return None;
    };
    if let Some(v) = ctx.unknowns.get(n) {
        return Some((v.clone(), None));
    }
    let (v, d) = split_derivative(n)?;
    Some((ctx.unknowns.get(v)?.clone(), Some(sym(d))))
}

/// Lugar que sigue al paréntesis que se abre en `from`.
fn after_paren(t: &[Token], from: usize) -> Option<usize> {
    let mut open = 0;
    for (k, x) in t.iter().enumerate().skip(from) {
        match x.tok {
            Tok::LParen => open += 1,
            Tok::RParen => {
                open -= 1;
                if open == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Lugar del signo igual de `u(0, t) = …`, si la fila es una condición.
fn condition_end(t: &[Token], ctx: &ParseCtx) -> Option<usize> {
    unknown_head(t, ctx)?;
    let k = after_paren(t, 1)?;
    (t.get(k)?.tok == Tok::Cmp(CmpOp::Eq)).then_some(k)
}

fn pde_condition(input: &str, toks: Vec<Token>, ctx: &ParseCtx) -> R<RowAst> {
    let head = unknown_head(&toks, ctx).zip(condition_end(&toks, ctx));
    let ((var, der), eq) = head.ok_or_else(|| SynError::new(0, 1, S::MissingOperand))?;
    // `u(0, t) = u(1, t)`: el otro lado es la misma incógnita en otro lugar.
    let other = unknown_head(&toks[eq + 1..], ctx);
    let wraps = after_paren(&toks, eq + 2) == Some(toks.len());
    let mut p = plain_parser(toks, input, ctx);
    let args = |p: &mut Parser<'_>, at: usize| -> R<Vec<Expr>> {
        p.i = at + 2;
        let mut out = vec![p.expr()?];
        while p.eat(&Tok::Comma) {
            out.push(p.expr()?);
        }
        p.expect(&Tok::RParen, ")")?;
        Ok(out)
    };
    let own = args(&mut p, 0)?;
    let mut wrap = None;
    let value = match other.filter(|_| wraps) {
        Some((v, d)) if v == var && d == der => {
            wrap = Some(args(&mut p, eq + 1)?);
            Expr::int(0)
        }
        _ => {
            p.i = eq + 1;
            p.expr()?
        }
    };
    p.finish()?;
    Ok(RowAst::PdeCond(Box::new(PdeCond {
        var,
        der,
        args: own,
        value,
        wrap,
    })))
}

fn complex_row(input: &str, ctx: &ParseCtx) -> R<RowAst> {
    let toks = lex_complex(input)?;
    // Los ángulos de un número complejo se miden siempre en radianes.
    let ctx = ParseCtx {
        functions: ctx.functions.union(&ctx.complex).cloned().collect(),
        states: BTreeSet::new(),
        degrees: false,
        ..ctx.clone()
    };
    let head = func_head(&toks, &ctx);
    let mut p = Parser {
        toks,
        i: 0,
        ctx: &ctx,
        end: input.chars().count(),
        depth: 0,
        in_abs: false,
        complex: true,
        src: input,
        plain: Vec::new(),
    };
    let (mut name, mut arg) = (None, None);
    if let Some((f, args, i)) = head {
        if args.len() > 1 {
            return Err(p.err(Msg::with(
                S::NeedsOneVar,
                [f.to_string(), args.len().to_string()],
            )));
        }
        (name, arg) = (Some(f), args.into_iter().next());
        p.i = i;
    } else if let [Token {
        tok: Tok::Ident(n, 0),
        ..
    }, Token {
        tok: Tok::Cmp(CmpOp::Eq),
        ..
    }, ..] = &p.toks[..]
    {
        name = Some(n.clone());
        p.i = 2;
    }
    if let Some(n) = name
        .iter()
        .chain(&arg)
        .find(|n| Some(*n) != arg.as_ref() && RESERVED.contains(&&***n) || &***n == UNIT)
    {
        let m = Msg::with(S::ReservedName, [n.to_string().replace(UNIT, "i")]);
        return Err(SynError::new(p.toks[0].pos, p.toks[0].len, m));
    }
    let mut body = p.expr()?;
    let ranges = p.ranges()?;
    p.family(None, &mut body)?;
    p.finish()?;
    Ok(RowAst::Complex(Box::new(ComplexRow {
        name,
        arg,
        body,
        ranges,
    })))
}

/// Lee una expresión suelta.
pub fn parse_expr(input: &str, ctx: &ParseCtx) -> R<Expr> {
    match parse_row(input, ctx)? {
        RowAst::Expr(e, r) if r.is_empty() => Ok(e),
        RowAst::Empty => Err(SynError::new(0, 1, S::EmptyExpr)),
        _ => Err(SynError::new(0, 1, S::ExpectedExpr)),
    }
}

impl Parser<'_> {
    /// Coordenada angular, que con los ángulos en grados se mide en grados.
    fn is_coordinate(&self, name: &str) -> bool {
        self.ctx.degrees && is_angle(name) && !self.plain.iter().any(|p| **p == *name)
    }

    /// Intervalo de una variable, en radianes si es un ángulo.
    fn ends(&self, var: &str, lo: Expr, hi: Expr) -> (Expr, Expr) {
        if self.is_coordinate(var) {
            (to_radians(lo), to_radians(hi))
        } else {
            (lo, hi)
        }
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.tok)
    }

    fn pos(&self) -> usize {
        self.toks.get(self.i).map_or(self.end, |t| t.pos)
    }

    fn err(&self, m: impl Into<Msg>) -> SynError {
        match self.toks.get(self.i) {
            Some(t) => SynError::new(t.pos, t.len, m),
            None => SynError::new(self.end, 1, m),
        }
    }

    fn unexpected(&self) -> SynError {
        match self.toks.get(self.i) {
            None => self.err(S::UnexpectedEnd),
            Some(t) => match t.tok {
                Tok::RParen => self.err(S::ExtraParen),
                Tok::RBracket | Tok::RBrace => self.err(S::ExtraBracket),
                Tok::Bar => self.err(S::EmptyAbs),
                _ => self.err(S::MissingOperand),
            },
        }
    }

    fn eat(&mut self, t: &Tok) -> bool {
        let hit = self.peek() == Some(t);
        self.i += hit as usize;
        hit
    }

    fn expect(&mut self, t: &Tok, name: &str) -> R<()> {
        if self.eat(t) {
            Ok(())
        } else {
            Err(self.err(Msg::with(S::Expected, [name.to_owned()])))
        }
    }

    fn finish(&self) -> R<()> {
        match self.peek() {
            None => Ok(()),
            Some(Tok::DotDot) => Err(self.err(S::RangeMisplaced)),
            Some(_) => Err(self.unexpected()),
        }
    }

    /// `, t = 0..2pi` tras una expresión.
    fn ranges(&mut self) -> R<Vec<Range>> {
        self.ranges_upto(2)
    }

    fn ranges_upto(&mut self, most: usize) -> R<Vec<Range>> {
        let mut out: Vec<Range> = Vec::new();
        while self.eat(&Tok::Comma) {
            let Some(Tok::Ident(var, 0)) = self.peek().cloned() else {
                return Err(self.err(S::ExpectedRange));
            };
            if out.iter().any(|r| r.var == var) {
                return Err(self.err(Msg::with(S::RepeatedRange, [var.to_string()])));
            }
            self.i += 1;
            self.expect(&Tok::Cmp(CmpOp::Eq), "=")?;
            let lo = self.sum()?;
            self.expect(&Tok::DotDot, "..")?;
            let hi = self.sum()?;
            let (lo, hi) = self.ends(&var, lo, hi);
            out.push(Range { var, lo, hi });
        }
        if out.len() > most {
            return Err(self.err(S::TooManyRanges));
        }
        Ok(out)
    }

    /// Hay una función a trozos (con `:`) y no una restricción en la llave actual.
    fn brace_is_piecewise(&self) -> bool {
        let mut depth = 0;
        for t in &self.toks[self.i..] {
            match t.tok {
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        return false;
                    }
                }
                Tok::Colon if depth == 1 => return true,
                _ => {}
            }
        }
        false
    }

    /// Suma seguida de restricciones opcionales.
    fn expr(&mut self) -> R<Expr> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err(S::TooDeep));
        }
        let mut e = self.sum()?;
        while self.peek() == Some(&Tok::LBrace) && !self.brace_is_piecewise() {
            self.i += 1;
            let conds = self.conds()?;
            self.expect(&Tok::RBrace, "}")?;
            e = Expr::Piecewise(vec![Branch { conds, value: e }], None);
        }
        self.depth -= 1;
        Ok(e)
    }

    /// `a < x < b, y > 0`
    fn conds(&mut self) -> R<Vec<Cond>> {
        let mut out = Vec::new();
        loop {
            self.chain(&mut out)?;
            if !self.eat(&Tok::Comma) {
                return Ok(out);
            }
        }
    }

    fn chain(&mut self, out: &mut Vec<Cond>) -> R<()> {
        let mut lhs = self.sum()?;
        let mut any = false;
        while let Some(Tok::Cmp(op)) = self.peek().cloned() {
            self.i += 1;
            let rhs = self.sum()?;
            out.push(Cond {
                lhs: std::mem::replace(&mut lhs, rhs.clone()),
                op,
                rhs,
            });
            any = true;
        }
        if any {
            Ok(())
        } else {
            Err(self.err(S::ExpectedCondition))
        }
    }

    fn piecewise(&mut self) -> R<Expr> {
        self.expect(&Tok::LBrace, "{")?;
        let mut branches = Vec::new();
        let mut other = None;
        let in_abs = std::mem::take(&mut self.in_abs);
        loop {
            let start = self.i;
            let first = self.sum()?;
            if matches!(self.peek(), Some(Tok::Cmp(_))) {
                self.i = start;
                let mut conds = Vec::new();
                self.chain(&mut conds)?;
                self.expect(&Tok::Colon, ":")?;
                let value = self.sum()?;
                branches.push(Branch { conds, value });
                if self.eat(&Tok::Comma) {
                    continue;
                }
            } else {
                other = Some(Box::new(first));
            }
            self.expect(&Tok::RBrace, "}")?;
            break;
        }
        self.in_abs = in_abs;
        Ok(Expr::Piecewise(branches, other))
    }

    fn sum(&mut self) -> R<Expr> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err(S::TooDeep));
        }
        let mut terms = vec![self.product()?];
        loop {
            if self.eat(&Tok::Plus) {
                terms.push(self.product()?);
            } else if self.eat(&Tok::Minus) {
                terms.push(self.product()?.neg());
            } else {
                break;
            }
        }
        self.depth -= 1;
        Ok(if terms.len() == 1 {
            terms.remove(0)
        } else {
            Expr::Add(terms)
        })
    }

    fn starts_factor(&self) -> bool {
        match self.peek() {
            Some(
                Tok::Num(_)
                | Tok::Ident(..)
                | Tok::Const(_)
                | Tok::Func(_)
                | Tok::Recip(_)
                | Tok::LParen
                | Tok::LBracket,
            ) => true,
            // `for` separa el elemento de una lista de los valores que toma.
            Some(Tok::Op(o)) => *o != OpKind::Each,
            Some(Tok::Bar) => !self.in_abs,
            Some(Tok::LBrace) => self.brace_is_piecewise(),
            _ => false,
        }
    }

    fn product(&mut self) -> R<Expr> {
        let mut factors = vec![self.unary()?];
        loop {
            if self.eat(&Tok::Star) {
                factors.push(self.unary()?);
            } else if self.eat(&Tok::Slash) {
                factors.push(self.unary()?.recip());
            } else if self.starts_factor() {
                factors.push(self.power()?);
            } else {
                break;
            }
        }
        Ok(if factors.len() == 1 {
            factors.remove(0)
        } else {
            Expr::Mul(factors)
        })
    }

    fn unary(&mut self) -> R<Expr> {
        let mut neg = false;
        loop {
            if self.eat(&Tok::Minus) {
                neg = !neg;
            } else if !self.eat(&Tok::Plus) {
                break;
            }
        }
        let e = self.power()?;
        Ok(match e {
            e if !neg => e,
            // El signo de un literal se incorpora al propio número.
            Expr::Num(n) => Expr::Num(n.neg()),
            e => e.neg(),
        })
    }

    fn power(&mut self) -> R<Expr> {
        let base = self.postfix()?;
        if !self.eat(&Tok::Caret) {
            return Ok(base);
        }
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err(S::TooDeep));
        }
        let e = self.unary()?;
        self.depth -= 1;
        Ok(base.pow(e))
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        loop {
            if self.eat(&Tok::Bang) {
                e = Expr::func(Func::Factorial, e);
                continue;
            }
            // `L[3]`, sin espacio, es un elemento; `A [1, 2]`, un producto.
            let glued = self.i > 0
                && self.peek() == Some(&Tok::LBracket)
                && matches!(
                    self.toks[self.i - 1].tok,
                    Tok::Ident(..) | Tok::RBracket | Tok::RParen
                )
                && self.toks[self.i - 1].pos + self.toks[self.i - 1].len == self.pos();
            if !glued {
                return Ok(e);
            }
            let back = self.i;
            let at = match self.matrix()? {
                Expr::Matrix(mut m) if m.len() == 1 && m[0].len() == 1 => m[0].remove(0),
                // `L[[3, 1]]`: varios elementos.
                Expr::Matrix(m) if m.len() == 1 => {
                    Expr::Matrix(m.into_iter().flatten().map(|e| vec![e]).collect())
                }
                Expr::Matrix(_) => {
                    self.i = back;
                    return Ok(e);
                }
                e => e,
            };
            e = Expr::Op(OpKind::Element, vec![e, at]);
        }
    }

    /// `a = b` o `t = 0..1` como argumento de una orden.
    fn relation(&mut self, lhs: Expr) -> R<Expr> {
        self.expect(&Tok::Cmp(CmpOp::Eq), "=")?;
        let rhs = self.expr()?;
        if !self.eat(&Tok::DotDot) {
            return Ok(Expr::Op(OpKind::Equation, vec![lhs, rhs]));
        }
        let hi = self.expr()?;
        let lhs = match lhs {
            Expr::Var(_) => lhs,
            e => match ["θ", "φ"]
                .into_iter()
                .find(|a| self.is_coordinate(a) && e == to_degrees(Expr::var(a)))
            {
                Some(a) => Expr::var(a),
                None => return Err(self.err(S::ExpectedRange)),
            },
        };
        let Expr::Var(var) = &lhs else {
            return Err(self.err(S::ExpectedRange));
        };
        let (rhs, hi) = self.ends(&var.clone(), rhs, hi);
        Ok(Expr::Op(OpKind::Interval, vec![lhs, rhs, hi]))
    }

    fn args(&mut self) -> R<Vec<Expr>> {
        self.arguments(false)
    }

    /// Argumentos entre paréntesis.
    fn arguments(&mut self, equations: bool) -> R<Vec<Expr>> {
        self.expect(&Tok::LParen, "(")?;
        let in_abs = std::mem::take(&mut self.in_abs);
        let mut v = Vec::new();
        if !self.eat(&Tok::RParen) {
            loop {
                let mut e = self.expr()?;
                if equations && self.peek() == Some(&Tok::Cmp(CmpOp::Eq)) {
                    e = self.relation(e)?;
                }
                v.push(e);
                if self.eat(&Tok::Comma) {
                    continue;
                }
                self.expect(&Tok::RParen, ")")?;
                break;
            }
        }
        self.in_abs = in_abs;
        Ok(v)
    }

    fn primary(&mut self) -> R<Expr> {
        let at = self.i;
        let Some(tok) = self.peek().cloned() else {
            return Err(self.unexpected());
        };
        match tok {
            Tok::Num(n) => {
                self.i += 1;
                Ok(Expr::Num(n))
            }
            Tok::Const(c) => {
                self.i += 1;
                Ok(Expr::Const(c))
            }
            Tok::Ident(name, primes) => {
                self.i += 1;
                if self.ctx.functions.contains(&name) && self.peek() == Some(&Tok::LParen) {
                    let v = self.args()?;
                    return Ok(if primes == 0 {
                        Expr::Call(name, v)
                    } else {
                        Expr::Prime(name, primes, v)
                    });
                }
                if primes == 0 {
                    Ok(if self.is_coordinate(&name) {
                        to_degrees(Expr::Var(name))
                    } else {
                        Expr::Var(name)
                    })
                } else {
                    let p = "'".repeat(primes as usize);
                    Ok(Expr::var(&format!("{name}{p}")))
                }
            }
            Tok::Func(f) => {
                self.i += 1;
                self.function(f, false, at)
            }
            Tok::Recip(f) => {
                self.i += 1;
                self.function(f, true, at)
            }
            Tok::Op(OpKind::Each) => Err(self.unexpected()),
            Tok::Op(o) => {
                self.i += 1;
                if self.peek() != Some(&Tok::LParen) {
                    return Err(self.err(Msg::with(S::NeedsParens, [o.name().to_owned()])));
                }
                let mut v = self.arguments(o.takes_equations())?;
                let arity = match o {
                    // El fractal: `newton(z^3 - 1)`.
                    OpKind::Newton if self.complex => (1, 2),
                    o => o.arity(),
                };
                self.check_arity(at, o.name(), arity, v.len())?;
                if matches!(o, OpKind::Random | OpKind::Randn) && v.len() == 1 {
                    // Cada muestra sin semilla es distinta, pero siempre la misma.
                    let before: String = self.src.chars().take(self.toks[at].pos).collect();
                    let salt = crate::lexer::stable_hash(before.trim()) >> 12;
                    v.extend([Expr::int(0), Expr::int(salt as i64)]);
                }
                Ok(Expr::Op(o, v))
            }
            Tok::LParen => {
                let mut v = self.args()?;
                match v.len() {
                    0 => Err(self.err(S::EmptyParens)),
                    1 => Ok(v.remove(0)),
                    _ => Ok(Expr::Tuple(v)),
                }
            }
            Tok::Bar if !self.in_abs => {
                self.i += 1;
                self.in_abs = true;
                let e = self.sum()?;
                if !self.eat(&Tok::Bar) {
                    return Err(self.err(S::OpenAbs));
                }
                self.in_abs = false;
                Ok(Expr::func(Func::Abs, e))
            }
            Tok::LBracket => self.matrix(),
            Tok::LBrace => self.piecewise(),
            _ => Err(self.unexpected()),
        }
    }

    fn check_arity(&self, at: usize, name: &str, (lo, hi): (usize, usize), n: usize) -> R<()> {
        if (lo..=hi).contains(&n) {
            return Ok(());
        }
        let t = &self.toks[at];
        let want = if lo == hi {
            lo.to_string()
        } else {
            format!("{lo}–{hi}")
        };
        Err(SynError::new(
            t.pos,
            t.len,
            Msg::with(S::Arity, [name.to_owned(), want, n.to_string()]),
        ))
    }

    fn function(&mut self, f: Func, recip: bool, at: usize) -> R<Expr> {
        // sin^2(x)
        let mut exponent = None;
        if self.peek() == Some(&Tok::Caret) {
            self.i += 1;
            let e = match self.peek() {
                Some(Tok::LParen) => {
                    self.i += 1;
                    let e = self.expr()?;
                    self.expect(&Tok::RParen, ")")?;
                    e
                }
                Some(Tok::Minus) => {
                    self.i += 1;
                    self.primary()?.neg()
                }
                _ => self.primary()?,
            };
            if e == Expr::int(-1).neg() || e == Expr::int(-1) || e == Expr::int(1).neg() {
                return Err(SynError::new(
                    self.toks[at].pos,
                    self.toks[at].len,
                    Msg::with(S::InverseNotation, [f.name().to_owned()]),
                ));
            }
            exponent = Some(e);
        }
        let v = if self.peek() == Some(&Tok::LParen) {
            self.args()?
        } else {
            vec![self.bare_argument(f)?]
        };
        self.check_arity(at, f.name(), f.arity(), v.len())?;
        let e = self.unit_function(f, v, recip);
        Ok(match exponent {
            Some(x) => e.pow(x),
            None => e,
        })
    }

    /// Función en la unidad de ángulos del proyecto.
    fn unit_function(&self, f: Func, mut v: Vec<Expr>, recip: bool) -> Expr {
        use Func::*;
        if self.ctx.degrees && matches!(f, Sin | Cos | Tan) {
            v = v.into_iter().map(to_radians).collect();
        }
        if recip {
            let over = |f, v| Expr::Pow(Box::new(Expr::Fn(f, v)), Box::new(Expr::int(-1)));
            return if f == Tan {
                // `cot(π/2)` es 0 aunque la tangente no exista.
                Expr::Mul(vec![Expr::Fn(Cos, v.clone()), over(Sin, v)])
            } else {
                over(f, v)
            };
        }
        let e = Expr::Fn(f, v);
        if self.ctx.degrees && matches!(f, Asin | Acos | Atan | Atan2) {
            to_degrees(e)
        } else {
            e
        }
    }

    /// `sin 2x`: el argumento llega hasta el siguiente operador o función.
    fn bare_argument(&mut self, f: Func) -> R<Expr> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err(S::TooDeep));
        }
        let mut neg = false;
        while self.eat(&Tok::Minus) {
            neg = !neg;
        }
        if !self.starts_factor() {
            return Err(self.err(Msg::with(S::MissingArgument, [f.name().to_owned()])));
        }
        let mut v = vec![self.power()?];
        while self.starts_factor()
            && !matches!(self.peek(), Some(Tok::Func(_) | Tok::Recip(_) | Tok::Op(_)))
        {
            v.push(self.power()?);
        }
        self.depth -= 1;
        let e = if v.len() == 1 {
            v.remove(0)
        } else {
            Expr::Mul(v)
        };
        Ok(if neg { e.neg() } else { e })
    }

    /// Final de `[1...10]`, `[0, 2...10]` o `[n^2 for n = 1...10]`.
    fn list_tail(&mut self, r: &mut Vec<Expr>) -> R<Option<Expr>> {
        if r.len() <= 2 && self.eat(&Tok::DotDot) {
            r.push(self.expr()?);
            self.expect(&Tok::RBracket, "]")?;
            return Ok(Some(Expr::Op(OpKind::Steps, std::mem::take(r))));
        }
        if r.len() != 1 || !self.eat(&Tok::Op(OpKind::Each)) {
            return Ok(None);
        }
        r.extend(self.values()?);
        self.expect(&Tok::RBracket, "]")?;
        Ok(Some(Expr::Op(OpKind::Each, std::mem::take(r))))
    }

    /// `k = 1...3, n = [2, 5]` tras `for`.
    fn values(&mut self) -> R<Vec<Expr>> {
        let mut r = Vec::new();
        loop {
            let v = match self.peek() {
                Some(Tok::Ident(v, 0)) => v.clone(),
                _ => return Err(self.err(S::ExpectedVariable)),
            };
            self.i += 1;
            r.push(self.relation(Expr::Var(v))?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        if r.len() >= OpKind::Each.arity().1 {
            return Err(self.err(S::TooManyRanges));
        }
        Ok(r)
    }

    /// Final de una familia escrita sin corchetes: `y = k x for k = 1...3`.
    fn family(&mut self, left: Option<&mut Expr>, body: &mut Expr) -> R<()> {
        if !self.eat(&Tok::Op(OpKind::Each)) {
            return Ok(());
        }
        let v = self.values()?;
        let mut target = body;
        // En `k x^2 + y^2 = 1` la variable está también a la izquierda.
        let named = |v: &Expr| match v {
            Expr::Op(OpKind::Equation | OpKind::Interval, a) => match &a[..] {
                [Expr::Var(n), ..] => Some(n.clone()),
                _ => None,
            },
            _ => None,
        };
        let names: Vec<Sym> = v.iter().filter_map(named).collect();
        if let Some(l) = left.filter(|l| names.iter().any(|n| l.has_var(n))) {
            let rhs = std::mem::replace(target, Expr::int(0));
            let lhs = std::mem::replace(l, Expr::int(0));
            *l = Expr::Add(vec![lhs, rhs.neg()]);
            target = l;
        }
        let mut all = vec![std::mem::replace(target, Expr::int(0))];
        all.extend(v);
        *target = Expr::Op(OpKind::Each, all);
        Ok(())
    }
    /// `[[a,b],[c,d]]`, `[a,b;c,d]` o vector columna `[a,b]`.
    fn matrix(&mut self) -> R<Expr> {
        let at = self.i;
        self.expect(&Tok::LBracket, "[")?;
        let in_abs = std::mem::take(&mut self.in_abs);
        let nested = self.peek() == Some(&Tok::LBracket);
        let mut rows: Vec<Vec<Expr>> = Vec::new();
        if nested {
            loop {
                self.expect(&Tok::LBracket, "[")?;
                let mut r = Vec::new();
                loop {
                    r.push(self.expr()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(&Tok::RBracket, "]")?;
                rows.push(r);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
        } else {
            let mut r = Vec::new();
            let mut semicolons = false;
            loop {
                r.push(self.expr()?);
                if !semicolons {
                    if let Some(e) = self.list_tail(&mut r)? {
                        self.in_abs = in_abs;
                        return Ok(e);
                    }
                }
                if self.eat(&Tok::Comma) {
                    continue;
                }
                if self.eat(&Tok::Semicolon) {
                    semicolons = true;
                    rows.push(std::mem::take(&mut r));
                    continue;
                }
                break;
            }
            if semicolons {
                rows.push(r);
            } else {
                rows = r.into_iter().map(|e| vec![e]).collect();
            }
        }
        self.expect(&Tok::RBracket, "]")?;
        self.in_abs = in_abs;
        let fail = |m: S| {
            let t = &self.toks[at];
            Err(SynError::new(t.pos, t.len, m))
        };
        if rows.iter().any(|r| r.len() != rows[0].len()) {
            return fail(S::RaggedMatrix);
        }
        if rows.len() > MAX_MATRIX || rows[0].len() > MAX_MATRIX {
            return fail(S::MatrixTooBig);
        }
        Ok(Expr::Matrix(rows))
    }
}

/// Tamaño máximo de una matriz escrita en una fila.
pub const MAX_MATRIX: usize = 32;

/// El número es un literal, con signo opcional.
pub fn literal(e: &Expr) -> Option<f64> {
    match e {
        Expr::Num(n) => Some(n.to_f64()),
        Expr::Mul(v) if v.len() == 2 && v[0] == Expr::Num(Num::int(-1)) => {
            literal(&v[1]).map(|x| -x)
        }
        _ => None,
    }
}

/// Valor de una expresión sin variables ni funciones propias.
pub fn is_inf(e: &Expr) -> bool {
    match e {
        Expr::Const(Const::Inf) => true,
        Expr::Mul(v) => v.iter().any(is_inf),
        _ => false,
    }
}
