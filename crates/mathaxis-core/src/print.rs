//! Escritura lineal de expresiones con la misma gramática que se lee.

use crate::{
    expr::{Cond, Const, Expr, Func, OpKind},
    num::{fmt_real, Num},
};

/// Texto lineal. Con `decimals`, los racionales finitos se escriben como decimales.
pub fn to_text(e: &Expr, decimals: bool) -> String {
    let mut p = Printer {
        out: String::new(),
        decimals,
    };
    p.expr(e, 0);
    p.out
}

impl std::fmt::Display for Expr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&to_text(self, false))
    }
}

pub fn conds_text(c: &[Cond], decimals: bool) -> String {
    let mut p = Printer {
        out: String::new(),
        decimals,
    };
    p.conds(c);
    p.out
}

/// El racional tiene una escritura decimal corta.
fn terminating(n: i64, d: i64) -> Option<String> {
    let mut q = d;
    while q % 2 == 0 {
        q /= 2;
    }
    while q % 5 == 0 {
        q /= 5;
    }
    if q != 1 || d > 100_000_000 || n.abs() > 1_000_000_000_000 {
        return None;
    }
    Some(fmt_real(n as f64 / d as f64))
}

struct Printer {
    out: String,
    decimals: bool,
}

// Precedencias: 0 suma, 1 producto, 2 potencia (operando), 3 átomo.
impl Printer {
    fn paren(&mut self, on: bool, f: impl FnOnce(&mut Self)) {
        if on {
            self.out.push('(');
        }
        f(self);
        if on {
            self.out.push(')');
        }
    }

    fn num(&mut self, n: Num, prec: u8) {
        match n {
            Num::Rat(a, 1) => self.paren(a < 0 && prec > 0, |p| p.out += &a.to_string()),
            Num::Rat(a, b) => {
                if self.decimals {
                    if let Some(s) = terminating(a, b) {
                        self.paren(a < 0 && prec > 0, |p| p.out += &s);
                        return;
                    }
                }
                let paren = prec > 1 || (a < 0 && prec > 0);
                self.paren(paren, |p| p.out += &format!("{a}/{b}"));
            }
            Num::Real(x) => {
                let s = fmt_real(x);
                self.paren(x < 0.0 && prec > 0 || s.contains("inf"), |p| p.out += &s);
            }
        }
    }

    fn list(&mut self, v: &[Expr]) {
        for (i, e) in v.iter().enumerate() {
            if i > 0 {
                self.out += ", ";
            }
            self.expr(e, 0);
        }
    }

    fn call(&mut self, name: &str, v: &[Expr]) {
        self.out += name;
        self.out.push('(');
        self.list(v);
        self.out.push(')');
    }

    fn conds(&mut self, c: &[Cond]) {
        let mut i = 0;
        while i < c.len() {
            if i > 0 {
                self.out += ", ";
            }
            self.expr(&c[i].lhs, 1);
            loop {
                self.out += &format!(" {} ", c[i].op.text());
                self.expr(&c[i].rhs, 1);
                i += 1;
                // Cadena `a < x < b`: comparten el término central.
                if i < c.len() && c[i].lhs == c[i - 1].rhs {
                    continue;
                }
                break;
            }
        }
    }

    fn expr(&mut self, e: &Expr, prec: u8) {
        match e {
            Expr::Num(n) => self.num(*n, prec),
            Expr::Const(Const::Inf) => self.out += "inf",
            Expr::Const(c) => self.out += c.name(),
            Expr::Var(v) => self.out += v,
            Expr::Add(v) => self.paren(prec > 0, |p| {
                for (i, t) in v.iter().enumerate() {
                    let (neg, t) = strip_sign(t);
                    if i > 0 {
                        p.out += if neg { " - " } else { " + " };
                    } else if neg {
                        p.out.push('-');
                    }
                    p.expr(&t, 1);
                }
            }),
            Expr::Mul(v) => self.product(v, prec),
            Expr::Pow(b, x) => {
                if let Expr::Num(n) = &**x {
                    if n.is_neg() {
                        return self.product(std::slice::from_ref(e), prec);
                    }
                }
                self.power(b, x);
            }
            Expr::Fn(Func::Factorial, v) => {
                self.paren(prec > 2, |p| {
                    p.expr(&v[0], 3);
                    p.out.push('!');
                });
            }
            Expr::Fn(f, v) => self.call(f.name(), v),
            Expr::Call(f, v) => self.call(f, v),
            Expr::Prime(f, n, v) => self.call(&format!("{f}{}", "'".repeat(*n as usize)), v),
            Expr::Op(OpKind::Equation, v) => {
                self.expr(&v[0], 0);
                self.out += " = ";
                self.expr(&v[1], 0);
            }
            Expr::Op(OpKind::Interval, v) => {
                self.expr(&v[0], 0);
                self.out += " = ";
                self.expr(&v[1], 0);
                self.out += "..";
                self.expr(&v[2], 0);
            }
            Expr::Op(OpKind::Steps, v) => {
                self.out.push('[');
                self.list(&v[..v.len() - 1]);
                self.out += "...";
                self.expr(&v[v.len() - 1], 0);
                self.out.push(']');
            }
            Expr::Op(OpKind::Each, v) => {
                self.out.push('[');
                self.expr(&v[0], 0);
                self.out += " for ";
                self.list(&v[1..]);
                self.out.push(']');
            }
            Expr::Op(OpKind::Element, v) => {
                self.expr(&v[0], 3);
                // Un rango ya trae sus corchetes.
                let open = !matches!(v[1], Expr::Op(OpKind::Steps | OpKind::Each, _));
                if open {
                    self.out.push('[');
                }
                self.expr(&v[1], 0);
                if open {
                    self.out.push(']');
                }
            }
            // El resto identifica el lugar donde está escrita.
            Expr::Op(o @ (OpKind::Random | OpKind::Randn), v) if v.len() == 3 => {
                self.call(o.name(), &v[..1]);
            }
            Expr::Op(o, v) => self.call(o.name(), v),
            Expr::Piecewise(br, None) if br.len() == 1 => self.paren(prec > 0, |p| {
                p.expr(&br[0].value, 0);
                p.out += " {";
                p.conds(&br[0].conds);
                p.out.push('}');
            }),
            Expr::Piecewise(br, other) => {
                self.out.push('{');
                for (i, b) in br.iter().enumerate() {
                    if i > 0 {
                        self.out += ", ";
                    }
                    self.conds(&b.conds);
                    self.out += ": ";
                    self.expr(&b.value, 1);
                }
                if let Some(o) = other {
                    self.out += ", ";
                    self.expr(o, 1);
                }
                self.out.push('}');
            }
            Expr::Tuple(v) => {
                self.out.push('(');
                self.list(v);
                self.out.push(')');
            }
            Expr::Matrix(rows) => {
                self.out.push('[');
                if rows.iter().all(|r| r.len() == 1) {
                    for (i, r) in rows.iter().enumerate() {
                        if i > 0 {
                            self.out += ", ";
                        }
                        self.expr(&r[0], 0);
                    }
                } else {
                    for (i, r) in rows.iter().enumerate() {
                        if i > 0 {
                            self.out += ", ";
                        }
                        self.out.push('[');
                        self.list(r);
                        self.out.push(']');
                    }
                }
                self.out.push(']');
            }
        }
    }

    fn power(&mut self, b: &Expr, x: &Expr) {
        match x.as_num() {
            Some(Num::Rat(1, 2)) => return self.call("sqrt", std::slice::from_ref(b)),
            Some(Num::Rat(1, 3)) => return self.call("cbrt", std::slice::from_ref(b)),
            _ => {}
        }
        // La base necesita paréntesis salvo que sea un átomo.
        let atom = matches!(
            b,
            Expr::Var(_) | Expr::Const(_) | Expr::Fn(..) | Expr::Call(..) | Expr::Matrix(_)
        ) && !matches!(b, Expr::Fn(Func::Factorial, _))
            || matches!(b, Expr::Num(n) if !n.is_neg() && matches!(n, Num::Rat(_, 1)));
        self.paren(!atom, |p| p.expr(b, 0));
        self.out.push('^');
        let simple = matches!(x, Expr::Var(_)) || x.as_int().is_some_and(|n| n >= 0);
        self.paren(!simple, |p| p.expr(x, 0));
    }

    fn product(&mut self, v: &[Expr], prec: u8) {
        let mut num: Vec<Expr> = Vec::new();
        let mut den: Vec<Expr> = Vec::new();
        let mut neg = false;
        for f in v {
            match f {
                Expr::Num(n) => {
                    let n = if n.is_neg() {
                        neg = !neg;
                        n.neg()
                    } else {
                        *n
                    };
                    match n {
                        Num::Rat(a, b) if b != 1 => {
                            if self.decimals && terminating(a, b).is_some() {
                                num.push(Expr::Num(n));
                                continue;
                            }
                            if a != 1 {
                                num.push(Expr::int(a));
                            }
                            den.push(Expr::int(b));
                        }
                        n if n.is_one() && v.len() > 1 => {}
                        n => num.push(Expr::Num(n)),
                    }
                }
                Expr::Pow(b, x) if x.as_num().is_some_and(Num::is_neg) => {
                    let n = x.as_num().unwrap_or(Num::ONE).neg();
                    den.push(if n.is_one() {
                        (**b).clone()
                    } else {
                        Expr::Pow(b.clone(), Box::new(Expr::Num(n)))
                    });
                }
                f => num.push(f.clone()),
            }
        }
        let paren = neg && prec > 0 || prec > 1 || (!den.is_empty() && prec > 1);
        self.paren(paren, |p| {
            if neg {
                p.out.push('-');
            }
            if num.is_empty() {
                p.out.push('1');
            } else {
                p.factors(&num);
            }
            if !den.is_empty() {
                p.out.push('/');
                let single = den.len() == 1
                    && !matches!(den[0], Expr::Add(_) | Expr::Mul(_) | Expr::Piecewise(..));
                if single {
                    p.expr(&den[0], 2);
                } else {
                    p.out.push('(');
                    if den.len() == 1 {
                        p.expr(&den[0], 0);
                    } else {
                        p.factors(&den);
                    }
                    p.out.push(')');
                }
            }
        });
    }

    fn factors(&mut self, v: &[Expr]) {
        for (i, f) in v.iter().enumerate() {
            let from = self.out.len();
            self.expr(f, 2);
            if i == 0 {
                continue;
            }
            let next = self.out[from..].chars().next().unwrap_or(' ');
            let prev = &v[i - 1];
            let sep = if next.is_ascii_digit()
                || next == '.'
                || matches!(prev, Expr::Tuple(_))
                || (i > 1 || !matches!(prev, Expr::Num(_))) && matches!(next, '|' | '{' | '[')
                || (next == '(' && matches!(prev, Expr::Var(_)))
            {
                "*"
            } else if matches!(prev, Expr::Num(_)) && i == 1 {
                // `2x`, pero `2 e` para no confundirlo con un exponente.
                if next == 'e' {
                    " "
                } else {
                    ""
                }
            } else {
                " "
            };
            self.out.insert_str(from, sep);
        }
    }
}

/// Separa el signo de un término.
fn strip_sign(e: &Expr) -> (bool, Expr) {
    match e {
        Expr::Num(n) if n.is_neg() => (true, Expr::Num(n.neg())),
        Expr::Mul(v) => {
            if let Some(Expr::Num(n)) = v.first() {
                if n.is_neg() {
                    let mut w = v.clone();
                    let m = n.neg();
                    if m.is_one() {
                        w.remove(0);
                        if w.len() == 1 {
                            return (true, w.remove(0));
                        }
                    } else {
                        w[0] = Expr::Num(m);
                    }
                    return (true, Expr::Mul(w));
                }
            }
            (false, e.clone())
        }
        _ => (false, e.clone()),
    }
}
