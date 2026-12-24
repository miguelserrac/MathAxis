//! Análisis sintáctico: de una fila de texto a su estructura.

use crate::{
    expr::{Branch, CmpOp, Cond, Const, Expr, Func, OpKind, Sym},
    lexer::{lex, SynError, Tok, Token},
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
    /// `y_1 ~ m x_1 + b`: ajuste de un modelo a unos datos.
    Fit(Expr, Expr),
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
}

type R<T> = Result<T, SynError>;

/// Función definida por la fila, si lo es: `f(x, y) = …`.
fn func_head(t: &[Token], ctx: &ParseCtx) -> Option<(Sym, Vec<Sym>, usize)> {
    let Tok::Ident(name, 0) = &t.first()?.tok else {
        return None;
    };
    if ctx.states.contains(name) || t.get(1)?.tok != Tok::LParen {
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
    }
    for r in rows {
        let Ok(t) = lex(r) else { continue };
        if let Some((name, ..)) = func_head(&t, &ctx) {
            if !RESERVED.contains(&&*name) {
                ctx.functions.insert(name);
            }
        }
    }
    ctx
}

/// Coordenadas que no pueden nombrar una función.
pub const RESERVED: [&str; 8] = ["x", "y", "z", "t", "r", "θ", "φ", "ρ"];

pub fn parse_row(input: &str, ctx: &ParseCtx) -> R<RowAst> {
    let n = input.chars().count();
    if n > MAX_INPUT {
        return Err(SynError::new(MAX_INPUT, 1, S::TooLong));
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
        let body = p.expr()?;
        let ranges = p.ranges()?;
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
    let lhs = p.expr()?;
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
    // Restricción escrita tras la relación: ya la recoge `expr` en el último lado.
    p.finish()?;
    if rels.is_empty() {
        return Ok(RowAst::Expr(lhs, ranges));
    }
    if rels.len() == 1 && rels[0].0 == CmpOp::Eq {
        let (_, rhs, _) = rels.remove(0);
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

/// Lee una expresión suelta.
pub fn parse_expr(input: &str, ctx: &ParseCtx) -> R<Expr> {
    match parse_row(input, ctx)? {
        RowAst::Expr(e, r) if r.is_empty() => Ok(e),
        RowAst::Empty => Err(SynError::new(0, 1, S::EmptyExpr)),
        _ => Err(SynError::new(0, 1, S::ExpectedExpr)),
    }
}

impl Parser<'_> {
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
            out.push(Range { var, lo, hi });
        }
        if out.len() > 2 {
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
                | Tok::Op(_)
                | Tok::LParen
                | Tok::LBracket,
            ) => true,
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
        while self.eat(&Tok::Bang) {
            e = Expr::func(Func::Factorial, e);
        }
        Ok(e)
    }

    /// `a = b` o `t = 0..1` como argumento de una orden.
    fn relation(&mut self, lhs: Expr) -> R<Expr> {
        self.expect(&Tok::Cmp(CmpOp::Eq), "=")?;
        let rhs = self.expr()?;
        if !self.eat(&Tok::DotDot) {
            return Ok(Expr::Op(OpKind::Equation, vec![lhs, rhs]));
        }
        if !matches!(lhs, Expr::Var(_)) {
            return Err(self.err(S::ExpectedRange));
        }
        let hi = self.expr()?;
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
                    Ok(Expr::Var(name))
                } else {
                    let p = "'".repeat(primes as usize);
                    Ok(Expr::var(&format!("{name}{p}")))
                }
            }
            Tok::Func(f) => {
                self.i += 1;
                self.function(f, at)
            }
            Tok::Op(o) => {
                self.i += 1;
                if self.peek() != Some(&Tok::LParen) {
                    return Err(self.err(Msg::with(S::NeedsParens, [o.name().to_owned()])));
                }
                let v = self.arguments(o.takes_equations())?;
                self.check_arity(at, o.name(), o.arity(), v.len())?;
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

    fn function(&mut self, f: Func, at: usize) -> R<Expr> {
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
        let e = Expr::Fn(f, v);
        Ok(match exponent {
            Some(x) => e.pow(x),
            None => e,
        })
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
        while self.starts_factor() && !matches!(self.peek(), Some(Tok::Func(_) | Tok::Op(_))) {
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
