//! Fórmulas en LaTeX: escritura del árbol. La lectura está en el núcleo.

use super::tree::{is_function, split_words, Delim, Node, Seq};
pub use mathaxis_core::latex::read;
use mathaxis_core::{
    latex::{RENAMED, SHARED},
    lexer::{is_letter, GREEK},
};

// ---------------------------------------------------------------- escritura

/// Fórmula en LaTeX, sin los signos de dólar.
pub fn write(s: &Seq) -> String {
    let mut out = String::new();
    seq(&mut out, s);
    out.trim().to_owned()
}

fn group(s: &Seq) -> String {
    format!("{{{}}}", write(s))
}

/// Añade una orden y la separa de una letra que venga después.
fn command(out: &mut String, c: &str) {
    out.push('\\');
    out.push_str(c);
    if c.ends_with(|c: char| c.is_ascii_alphabetic()) {
        out.push(' ');
    }
}

/// El contenido es más alto que una línea.
fn tall(s: &Seq) -> bool {
    s.iter().any(|n| match n {
        Node::Frac(..) | Node::Matrix { .. } | Node::Root(..) | Node::Sqrt(_) => true,
        Node::Group { body, .. } => tall(body),
        _ => false,
    })
}

fn around(out: &mut String, open: &str, s: &Seq, close: &str) {
    let big = tall(s);
    if big {
        out.push_str("\\left");
    }
    out.push_str(open);
    seq(out, s);
    while out.ends_with(' ') {
        out.pop();
    }
    if big {
        out.push_str("\\right");
    }
    out.push_str(close);
}

/// Argumentos separados por comas.
fn arguments(s: &Seq) -> Vec<Seq> {
    s.split(|n| *n == Node::Char(','))
        .map(<[Node]>::to_vec)
        .collect()
}

/// Una suma necesita paréntesis delante de un diferencial o tras un sumatorio.
fn operand(s: &Seq) -> String {
    let plain = s.len() <= 1
        || !s
            .iter()
            .any(|n| matches!(n.char(), Some('+' | '−' | '=' | '<' | '>')));
    if plain {
        write(s)
    } else {
        let mut o = String::new();
        around(&mut o, "(", s, ")");
        o
    }
}

/// Órdenes con notación propia. `None` si se escriben como una función.
fn special(w: &str, a: &[Seq]) -> Option<String> {
    let at = |k: usize| write(&a[k]);
    let between = |lo: usize| format!("_{{{}}}^{{{}}}", at(lo), at(lo + 1));
    Some(match (w, a.len()) {
        ("integral", 2) => format!("\\int {}\\,d{}", operand(&a[0]), at(1)),
        ("integral", 4) => format!("\\int{} {}\\,d{}", between(2), operand(&a[0]), at(1)),
        ("integral2" | "integral3", 7 | 10) => {
            let n = (a.len() - 1) / 3;
            let signs: String = (0..n)
                .map(|k| format!("\\int{}", between(3 * k + 2)))
                .collect();
            let ends: String = (0..n)
                .rev()
                .map(|k| format!("\\,d{}", at(3 * k + 1)))
                .collect();
            format!("{signs} {}{ends}", operand(&a[0]))
        }
        ("sum" | "product", 4) => {
            let sign = if w == "sum" { "sum" } else { "prod" };
            format!(
                "\\{sign}_{{{}={}}}^{{{}}} {}",
                at(1),
                at(2),
                at(3),
                operand(&a[0])
            )
        }
        ("limit", 3 | 4) => {
            let side = match a.get(3).map(write).as_deref() {
                None => "",
                Some("left") => "^{-}",
                Some("right") => "^{+}",
                Some(_) => return None,
            };
            format!(
                "\\lim_{{{} \\to {}{side}}} {}",
                at(1),
                at(2),
                operand(&a[0])
            )
        }
        ("diff", 2) => format!("\\frac{{d}}{{d{}}} {}", at(1), operand(&a[0])),
        ("diff", 3) => format!(
            "\\frac{{d^{{{n}}}}}{{d{}^{{{n}}}}} {}",
            at(1),
            operand(&a[0]),
            n = at(2)
        ),
        ("floor", 1) => format!("\\lfloor {} \\rfloor", at(0)),
        ("ceil", 1) => format!("\\lceil {} \\rceil", at(0)),
        ("conj", 1) => format!("\\overline{{{}}}", at(0)),
        _ => return None,
    })
}

/// Definición a trozos `{condición: valor, …, resto}`.
fn cases(body: &Seq) -> Option<String> {
    let mut rows = Vec::new();
    let parts = arguments(body);
    for (k, p) in parts.iter().enumerate() {
        rows.push(match p.iter().position(|n| *n == Node::Char(':')) {
            Some(c) => format!(
                "{} & {}",
                write(&p[c + 1..].to_vec()),
                write(&p[..c].to_vec())
            ),
            None if k > 0 && k + 1 == parts.len() => {
                format!("{} & \\text{{otherwise}}", write(p))
            }
            None => return None,
        });
    }
    Some(format!(
        "\\begin{{cases}} {} \\end{{cases}}",
        rows.join(" \\\\ ")
    ))
}

fn seq(out: &mut String, s: &Seq) {
    let mut i = 0;
    while i < s.len() {
        match &s[i] {
            Node::Char(c) if is_letter(*c) => {
                let n = s[i..]
                    .iter()
                    .take_while(|n| n.char().is_some_and(is_letter))
                    .count();
                let run: Vec<char> = s[i..i + n].iter().filter_map(Node::char).collect();
                for (a, b) in split_words(&run) {
                    let mut w: String = run[a..b].iter().collect();
                    // `atan2`, `log2`, `integral3`: la cifra es del nombre.
                    if let Some(Node::Char(d @ '2'..='3')) = s.get(i + n) {
                        let long = format!("{w}{d}");
                        if b == run.len() && is_function(&long) {
                            w = long;
                            i += 1;
                        }
                    }
                    // La orden y sus argumentos, si van justo detrás.
                    if let (true, Some(Node::Group { body, .. })) =
                        (b == run.len(), s.get(i + run.len()))
                    {
                        if let Some(t) = special(&w, &arguments(body)) {
                            out.push_str(&t);
                            i += 1;
                            continue;
                        }
                    }
                    word(out, &w);
                }
                i += run.len();
                continue;
            }
            Node::Char(c) => match c {
                '−' => out.push('-'),
                '·' => command(out, "cdot"),
                '≤' => command(out, "le"),
                '≥' => command(out, "ge"),
                '≠' => command(out, "ne"),
                '→' => command(out, "to"),
                '∞' => command(out, "infty"),
                '~' => command(out, "sim"),
                '′' => out.push('\''),
                '𝑖' => out.push('i'),
                '°' => out.push_str("^{\\circ}"),
                '%' | '&' | '#' => {
                    out.push('\\');
                    out.push(*c);
                }
                ' ' => {
                    if !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
                c => out.push(*c),
            },
            Node::Frac(a, b) => out.push_str(&format!("\\frac{}{}", group(a), group(b))),
            Node::Sup(e) | Node::Sub(e) => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push(if matches!(s[i], Node::Sup(_)) {
                    '^'
                } else {
                    '_'
                });
                out.push_str(&group(e));
            }
            Node::Sqrt(a) => out.push_str(&format!("\\sqrt{}", group(a))),
            Node::Root(n, a) => out.push_str(&format!("\\sqrt[{}]{}", write(n), group(a))),
            Node::Group { delim, body, .. } => {
                while out.ends_with(' ') {
                    out.pop();
                }
                match delim {
                    Delim::Paren => around(out, "(", body, ")"),
                    Delim::Bar => around(out, "|", body, "|"),
                    Delim::Bracket => around(out, "[", body, "]"),
                    Delim::Brace => match cases(body) {
                        Some(t) => out.push_str(&t),
                        None => around(out, "\\{", body, "\\}"),
                    },
                }
            }
            Node::Matrix { cells, cols, .. } => {
                let rows: Vec<String> = cells
                    .chunks((*cols).max(1))
                    .map(|r| r.iter().map(write).collect::<Vec<_>>().join(" & "))
                    .collect();
                out.push_str(&format!(
                    "\\begin{{bmatrix}} {} \\end{{bmatrix}}",
                    rows.join(" \\\\ ")
                ));
            }
        }
        i += 1;
    }
}

fn word(out: &mut String, w: &str) {
    let mut c = w.chars();
    if let (Some(c), None) = (c.next(), c.next()) {
        match c {
            'π' => command(out, "pi"),
            'τ' => command(out, "tau"),
            'ϕ' => command(out, "phi"),
            c => match GREEK.iter().find(|g| g.1 == c) {
                Some(g) => command(out, g.0),
                None => out.push(c),
            },
        }
        return;
    }
    if let Some((l, _)) = RENAMED.iter().find(|r| r.1 == w) {
        command(out, l);
    } else if SHARED.contains(&w) {
        command(out, w);
    } else {
        out.push_str(&format!("\\operatorname{{{w}}}"));
        if !is_function(w) {
            out.push(' ');
        }
    }
}
