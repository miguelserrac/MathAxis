//! Sucesiones definidas por recurrencia: `a_{n+1} = 2 a_n + n`, con sus primeros
//! términos en otras filas.

use super::*;

/// Sucesión en la que cada término depende de los anteriores o de su lugar.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    /// `a`, sin subíndice.
    pub name: Sym,
    /// Lugar del primer término.
    pub first: i64,
    /// Variable que hace de lugar del término.
    pub letter: Sym,
    /// Términos anteriores que usa, del más cercano al más lejano.
    pub back: Vec<Sym>,
    pub rhs: Expr,
    /// Primeros términos, tantos como `back`.
    pub start: Vec<Expr>,
}

/// Recurrencia tal como se escribe, con el término nuevo en el lugar `letter`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Recurrence {
    first: i64,
    letter: Sym,
    back: Vec<Sym>,
    rhs: Expr,
}

/// Subíndice de un término.
enum Place {
    At(i64),
    /// `n + 1`, `n − 2`.
    From(char, i64),
}

fn split(name: &str) -> Option<(&str, Place)> {
    let (base, sub) = name.split_once("_{")?;
    let sub = sub.strip_suffix('}')?;
    if let Ok(k) = sub.parse() {
        return Some((base, Place::At(k)));
    }
    let mut c = sub.chars();
    let letter = c.next().filter(|c| c.is_alphabetic())?;
    let rest = c.as_str();
    let k = if rest.is_empty() {
        0
    } else {
        rest.parse().ok()?
    };
    // `x_{n2}` es un nombre y no un lugar.
    (rest.is_empty() || rest.starts_with(['+', '-'])).then_some((base, Place::From(letter, k)))
}

fn term(base: &str, sub: &str) -> Sym {
    sym(&format!("{base}_{{{sub}}}"))
}

/// Anteriores que puede usar una recurrencia.
const MAX_BACK: i64 = 8;
/// Términos que se calculan para usar uno en otra fórmula.
const MAX_TERM: i64 = 2000;

/// Recurrencia que escribe la fila, si lo es. `known` dice qué términos están
/// definidos aparte.
pub(super) fn read(
    lhs: &Expr,
    rhs: &Expr,
    known: &dyn Fn(&str) -> bool,
) -> Option<Res<(Sym, Recurrence)>> {
    let Expr::Var(name) = lhs else { return None };
    let (base, Place::From(letter, to)) = split(name)? else {
        return None;
    };
    let mut used = Vec::new();
    for v in rhs.vars() {
        if let Some((b, Place::From(l, k))) = split(&v) {
            if b == base && l == letter {
                used.push(k);
            }
        }
    }
    // `a_n = 1/n` sigue siendo una definición corriente.
    if to == 0 && used.is_empty() {
        return None;
    }
    let deep = used.iter().map(|k| to - k).max().unwrap_or(0);
    if used.iter().any(|k| *k >= to) || deep > MAX_BACK {
        let n = MAX_BACK.to_string();
        return Some(Err(Msg::with(S::SequenceOrder, [name.to_string(), n])));
    }
    let l = sym(&letter.to_string());
    let back: Vec<Sym> = (1..=deep)
        .map(|k| term(base, &format!("{letter}-{k}")))
        .collect();
    let rhs = rhs.subst(&|v| {
        if v == &*l {
            return (to != 0).then(|| Expr::Var(l.clone()).sub(Expr::int(to)));
        }
        match split(v) {
            Some((b, Place::From(c, k))) if b == base && c == letter => {
                Some(Expr::Var(back[(to - k) as usize - 1].clone()))
            }
            _ => None,
        }
    });
    let first = (-20..=200)
        .find(|k| known(&term(base, &k.to_string())))
        .unwrap_or(if deep == 0 { to } else { 0 });
    let r = Recurrence {
        first,
        letter: l,
        back,
        rhs,
    };
    Some(Ok((sym(base), r)))
}

impl Resolver<'_> {
    /// Recurrencia con sus fórmulas resueltas.
    pub(super) fn sequence(&mut self, name: &Sym) -> Res<Sequence> {
        let env = self.env;
        let r = &env.sequences[name];
        let mut bound = r.back.clone();
        bound.push(r.letter.clone());
        let rhs = self.enter(name, |s| s.resolve(&r.rhs, &bound))?;
        scalar(&rhs)?;
        let start = (0..r.back.len() as i64)
            .map(|k| {
                // Sin escribir, el término inicial queda como parámetro.
                let v = term(name, &(r.first + k).to_string());
                let e = self.resolve(&Expr::Var(v), &[])?;
                scalar(&e).map(|()| e)
            })
            .collect::<Res<_>>()?;
        Ok(Sequence {
            name: name.clone(),
            first: r.first,
            letter: r.letter.clone(),
            back: r.back.clone(),
            rhs,
            start,
        })
    }

    /// `a_{10}` de una sucesión: se calcula desde los primeros términos.
    pub(super) fn sequence_term(&mut self, name: &Sym) -> Res<Option<Expr>> {
        let Some((base, Place::At(k))) = split(name) else {
            return Ok(None);
        };
        let base = sym(base);
        let Some(r) = self.env.sequences.get(&base) else {
            return Ok(None);
        };
        // Los primeros términos se miran antes: la sucesión también los usa.
        let n = k - r.first;
        if n < r.back.len() as i64 || self.env.params.contains(name) {
            return Ok(None);
        }
        let s = self.sequence(&base)?;
        let long = || Msg::with(S::SequenceTerm, [name.to_string()]);
        if n > MAX_TERM {
            return Err(long());
        }
        let mut last: Vec<Expr> = s.start.iter().rev().cloned().collect();
        let mut out = Expr::int(0);
        let from = if s.back.is_empty() {
            n
        } else {
            s.back.len() as i64
        };
        for j in from..=n {
            let place = Expr::int(s.first + j);
            let e = s.rhs.subst(&|v| {
                if *v == *s.letter {
                    return Some(place.clone());
                }
                s.back
                    .iter()
                    .position(|b| **b == *v)
                    .map(|i| last[i].clone())
            });
            out = canonical(&e);
            if out.size() > 300 {
                return Err(long());
            }
            last.insert(0, out.clone());
            last.truncate(s.back.len().max(1));
        }
        Ok(Some(out))
    }

    /// Lo que dibuja la sucesión: si solo depende del término anterior es un
    /// mapa, con su telaraña y su diagrama de bifurcación.
    pub(super) fn sequence_kind(&mut self, name: &Sym) -> Res<Kind> {
        let s = self.sequence(name)?;
        if s.back.len() == 1 && !s.rhs.has_var(&s.letter) {
            let var = term(&s.name, &s.letter);
            let rhs = s.rhs.subst1(&s.back[0], &Expr::Var(var.clone()));
            return Ok(Kind::Map {
                var,
                rhs,
                start: s.start.into_iter().next(),
                first: s.first,
            });
        }
        Ok(Kind::Sequence(Box::new(s)))
    }
}
