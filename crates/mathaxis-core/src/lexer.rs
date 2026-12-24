//! Análisis léxico de una fila.

use crate::{
    expr::{sym, CmpOp, Const, Func, OpKind, Sym},
    num::{parse_decimal, Num},
    strings::{Msg, S},
};

/// Error con su posición, contada en caracteres.
#[derive(Clone, Debug, PartialEq)]
pub struct SynError {
    pub pos: usize,
    pub len: usize,
    pub msg: Msg,
}

impl SynError {
    pub fn new(pos: usize, len: usize, msg: impl Into<Msg>) -> Self {
        Self {
            pos,
            len: len.max(1),
            msg: msg.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Num(Num),
    /// Identificador y número de primas.
    Ident(Sym, u32),
    Const(Const),
    Func(Func),
    Op(OpKind),
    Map,
    Tilde,
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Bang,
    Bar,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Semicolon,
    Colon,
    DotDot,
    Arrow,
    Cmp(CmpOp),
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub pos: usize,
    pub len: usize,
}

/// Nombre latino de cada letra griega.
pub const GREEK: &[(&str, char)] = &[
    ("alpha", 'α'),
    ("beta", 'β'),
    ("gamma", 'γ'),
    ("delta", 'δ'),
    ("epsilon", 'ε'),
    ("zeta", 'ζ'),
    ("eta", 'η'),
    ("theta", 'θ'),
    ("kappa", 'κ'),
    ("lambda", 'λ'),
    ("mu", 'μ'),
    ("nu", 'ν'),
    ("xi", 'ξ'),
    ("rho", 'ρ'),
    ("sigma", 'σ'),
    ("phi", 'φ'),
    ("chi", 'χ'),
    ("psi", 'ψ'),
    ("omega", 'ω'),
    ("Gamma", 'Γ'),
    ("Delta", 'Δ'),
    ("Theta", 'Θ'),
    ("Lambda", 'Λ'),
    ("Sigma", 'Σ'),
    ("Phi", 'Φ'),
    ("Psi", 'Ψ'),
    ("Omega", 'Ω'),
];

pub fn is_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || ('α'..='ω').contains(&c) || ('Α'..='Ω').contains(&c) || c == 'ϕ'
}

/// Variantes de una orden: el lado de un límite, la regla de una suma de
/// Riemann, la escala de un histograma.
pub const MODES: [&str; 5] = ["left", "right", "mid", "trapezoid", "density"];

/// Palabras que no existían en los proyectos de la versión 1 del formato.
fn is_recent(name: &str) -> bool {
    OpKind::from_name(name).is_some_and(OpKind::is_recent) || MODES.contains(&name)
}

fn known(s: &[char]) -> Option<(Tok, usize)> {
    vocabulary(s, false)
}

/// Palabra conocida más larga al principio de `s`. Con `old` solo cuentan las
/// de los proyectos antiguos.
fn vocabulary(s: &[char], old: bool) -> Option<(Tok, usize)> {
    let mut best: Option<(Tok, usize)> = None;
    let mut check = |name: &str, tok: &dyn Fn() -> Tok| {
        let n = name.chars().count();
        // Una palabra reciente tiene que estar suelta: `areas` sigue siendo un
        // producto de letras.
        if is_recent(name) && (old || s.get(n).is_some_and(|c| is_letter(*c))) {
            return;
        }
        if best.as_ref().is_none_or(|b| b.1 < n)
            && s.len() >= n
            && name.chars().zip(s).all(|(a, b)| a == *b)
        {
            best = Some((tok(), n));
        }
    };
    for f in Func::ALL {
        check(f.name(), &|| Tok::Func(*f));
    }
    for o in OpKind::ALL {
        check(o.name(), &|| Tok::Op(*o));
    }
    // `gamma` es la función salvo que no le sigan argumentos.
    for (n, c) in GREEK {
        if *n != "gamma" {
            check(n, &|| Tok::Ident(sym(&c.to_string()), 0));
        }
    }
    check("pi", &|| Tok::Const(Const::Pi));
    check("tau", &|| Tok::Const(Const::Tau));
    check("inf", &|| Tok::Const(Const::Inf));
    check("map", &|| Tok::Map);
    for m in MODES {
        check(m, &|| Tok::Ident(sym(m), 0));
    }
    if let Some((Tok::Func(Func::Gamma), n)) = &best {
        let next = s[*n..].iter().find(|c| !c.is_whitespace());
        if next != Some(&'(') {
            best = Some((Tok::Ident(sym("γ"), 0), *n));
        }
    }
    best
}

/// Conserva el significado de una fila antigua: separa las letras que hoy
/// formarían una palabra y entonces eran un producto.
pub fn protect(input: &str) -> String {
    let c: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let mut n = 1;
        if is_letter(c[i]) {
            let (now, old) = (known(&c[i..]), vocabulary(&c[i..], true));
            n = old.as_ref().map_or(1, |k| k.1);
            if now != old {
                out.extend(&c[i..i + n]);
                out.push(' ');
                i += n;
                continue;
            }
        }
        out.extend(&c[i..i + n]);
        i += n;
    }
    out
}

/// Palabras reservadas que no pueden escribirse como producto de letras.
pub fn is_reserved_word(s: &str) -> bool {
    let c: Vec<char> = s.chars().collect();
    known(&c).is_some_and(|(_, n)| n == c.len())
}

pub fn lex(input: &str) -> Result<Vec<Token>, SynError> {
    let c: Vec<char> = input.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let start = i;
        let ch = c[i];
        let next = c.get(i + 1).copied();
        let mut push = |tok: Tok, len: usize| {
            out.push(Token {
                tok,
                pos: start,
                len,
            });
            len
        };
        if ch.is_whitespace() || ch == '\u{200b}' {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && next.is_some_and(|d| d.is_ascii_digit())) {
            let mut j = i;
            while j < c.len() && c[j].is_ascii_digit() {
                j += 1;
            }
            // `0..5` es un intervalo, no un decimal.
            if j < c.len() && c[j] == '.' && c.get(j + 1) != Some(&'.') {
                j += 1;
                while j < c.len() && c[j].is_ascii_digit() {
                    j += 1;
                }
            }
            if j < c.len() && matches!(c[j], 'e' | 'E') {
                let mut k = j + 1;
                if k < c.len() && matches!(c[k], '+' | '-') {
                    k += 1;
                }
                if k < c.len() && c[k].is_ascii_digit() {
                    while k < c.len() && c[k].is_ascii_digit() {
                        k += 1;
                    }
                    j = k;
                }
            }
            let s: String = c[i..j].iter().collect();
            let n = parse_decimal(&s)
                .ok_or_else(|| SynError::new(i, j - i, Msg::with(S::BadNumber, [s.clone()])))?;
            i += push(Tok::Num(n), j - i);
            continue;
        }
        if is_letter(ch) {
            let (mut tok, mut n) = known(&c[i..]).unwrap_or_else(|| {
                let k = match ch {
                    'e' => Tok::Const(Const::E),
                    'π' => Tok::Const(Const::Pi),
                    'τ' => Tok::Const(Const::Tau),
                    'ϕ' => Tok::Ident(sym("φ"), 0),
                    _ => Tok::Ident(sym(&ch.to_string()), 0),
                };
                (k, 1)
            });
            // Subíndice: también distingue `e_1` de la constante.
            if c.get(i + n) == Some(&'_') && matches!(tok, Tok::Ident(..) | Tok::Const(_)) {
                let base = match &tok {
                    Tok::Ident(s, _) => s.to_string(),
                    Tok::Const(k) => k.name().to_owned(),
                    _ => String::new(),
                };
                let at = i + n + 1;
                let (sub, used) = subscript(&c, at)?;
                tok = Tok::Ident(sym(&format!("{base}_{{{sub}}}")), 0);
                n += 1 + used;
            }
            if let Tok::Ident(name, _) = &tok {
                let mut primes = 0;
                while matches!(c.get(i + n), Some('\'' | '′' | '’')) {
                    primes += 1;
                    n += 1;
                }
                if c.get(i + n) == Some(&'″') {
                    primes += 2;
                    n += 1;
                }
                tok = Tok::Ident(name.clone(), primes);
            }
            i += push(tok, n);
            continue;
        }
        let (tok, n) = match (ch, next) {
            ('-', Some('>')) => (Tok::Arrow, 2),
            ('<', Some('=')) => (Tok::Cmp(CmpOp::Le), 2),
            ('>', Some('=')) => (Tok::Cmp(CmpOp::Ge), 2),
            ('!', Some('=')) => (Tok::Cmp(CmpOp::Ne), 2),
            ('.', Some('.')) => (Tok::DotDot, if c.get(i + 2) == Some(&'.') { 3 } else { 2 }),
            ('*', Some('*')) => (Tok::Caret, 2),
            ('+', _) => (Tok::Plus, 1),
            ('-' | '−' | '–', _) => (Tok::Minus, 1),
            ('*' | '·' | '×' | '⋅', _) => (Tok::Star, 1),
            ('/' | '÷', _) => (Tok::Slash, 1),
            ('^', _) => (Tok::Caret, 1),
            ('~' | '∼', _) => (Tok::Tilde, 1),
            ('!', _) => (Tok::Bang, 1),
            ('|', _) => (Tok::Bar, 1),
            ('(', _) => (Tok::LParen, 1),
            (')', _) => (Tok::RParen, 1),
            ('[', _) => (Tok::LBracket, 1),
            (']', _) => (Tok::RBracket, 1),
            ('{', _) => (Tok::LBrace, 1),
            ('}', _) => (Tok::RBrace, 1),
            (',', _) => (Tok::Comma, 1),
            (';', _) => (Tok::Semicolon, 1),
            (':', _) => (Tok::Colon, 1),
            ('→' | '↦', _) => (Tok::Arrow, 1),
            ('=', _) => (Tok::Cmp(CmpOp::Eq), 1),
            ('<', _) => (Tok::Cmp(CmpOp::Lt), 1),
            ('>', _) => (Tok::Cmp(CmpOp::Gt), 1),
            ('≤', _) => (Tok::Cmp(CmpOp::Le), 1),
            ('≥', _) => (Tok::Cmp(CmpOp::Ge), 1),
            ('≠', _) => (Tok::Cmp(CmpOp::Ne), 1),
            ('∞', _) => (Tok::Const(Const::Inf), 1),
            ('²', _) => {
                push(Tok::Caret, 1);
                (Tok::Num(Num::int(2)), 1)
            }
            ('³', _) => {
                push(Tok::Caret, 1);
                (Tok::Num(Num::int(3)), 1)
            }
            ('√', _) => (Tok::Func(Func::Sqrt), 1),
            _ => return Err(SynError::new(i, 1, Msg::with(S::BadChar, [ch.to_string()]))),
        };
        out.push(Token {
            tok,
            pos: start,
            len: n,
        });
        i += n;
    }
    Ok(out)
}

/// Contenido de un subíndice y caracteres consumidos.
fn subscript(c: &[char], at: usize) -> Result<(String, usize), SynError> {
    if c.get(at) == Some(&'{') {
        let end = c[at..].iter().position(|&x| x == '}');
        let end = end.ok_or_else(|| SynError::new(at, 1, S::OpenSubscript))?;
        let s: String = c[at + 1..at + end]
            .iter()
            .filter(|x| !x.is_whitespace())
            .collect();
        if s.is_empty() || !s.chars().all(|x| x.is_alphanumeric()) {
            return Err(SynError::new(at, end + 1, S::BadSubscript));
        }
        return Ok((s, end + 1));
    }
    match c.get(at) {
        Some(x) if x.is_alphanumeric() => Ok((x.to_string(), 1)),
        _ => Err(SynError::new(
            at.saturating_sub(1).min(c.len().saturating_sub(1)),
            1,
            S::BadSubscript,
        )),
    }
}
