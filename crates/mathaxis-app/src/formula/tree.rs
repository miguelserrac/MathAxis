//! Árbol de una fórmula y su conversión desde y hacia el texto lineal.
//!
//! El árbol admite cualquier contenido, también a medio escribir; decidir si
//! tiene sentido es cosa del analizador de `mathaxis-core`.

use mathaxis_core::{
    expr::{Func, OpKind},
    lexer::{is_letter, GREEK, RECIPROCALS},
    parser::ParseCtx,
};

pub type Seq = Vec<Node>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delim {
    Paren,
    Bar,
    Brace,
    /// Rango, comprensión o índice de una lista. Una matriz tiene su propio nodo.
    Bracket,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// Letra, cifra u operador.
    Char(char),
    Frac(Seq, Seq),
    /// Exponente y subíndice de lo que haya delante.
    Sup(Seq),
    Sub(Seq),
    Sqrt(Seq),
    /// Índice y radicando.
    Root(Seq, Seq),
    /// `closed` es falso mientras no se escribe el cierre.
    Group {
        delim: Delim,
        body: Seq,
        closed: bool,
    },
    Matrix {
        cells: Vec<Seq>,
        cols: usize,
        entry: Entry,
    },
}

/// Cómo se está tecleando una matriz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Terminada, o editada celda a celda.
    Done,
    /// Lista `[1, 2]` en una sola fila; al salir será un vector columna.
    List,
    /// Fila a fila: `[[1, 2], [3, 4]]`.
    Rows,
}

impl Node {
    pub fn group(delim: Delim, body: Seq) -> Node {
        Node::Group {
            delim,
            body,
            closed: true,
        }
    }

    /// Número de huecos editables.
    pub fn children(&self) -> usize {
        match self {
            Node::Char(_) => 0,
            Node::Frac(..) | Node::Root(..) => 2,
            Node::Matrix { cells, .. } => cells.len(),
            _ => 1,
        }
    }

    pub fn child(&self, i: usize) -> &Seq {
        match self {
            Node::Char(_) => unreachable!("un carácter no tiene huecos"),
            Node::Frac(a, b) | Node::Root(a, b) => [a, b][i],
            Node::Matrix { cells, .. } => &cells[i],
            Node::Sup(a) | Node::Sub(a) | Node::Sqrt(a) | Node::Group { body: a, .. } => a,
        }
    }

    pub fn child_mut(&mut self, i: usize) -> &mut Seq {
        match self {
            Node::Char(_) => unreachable!("un carácter no tiene huecos"),
            Node::Frac(a, b) | Node::Root(a, b) => [a, b][i],
            Node::Matrix { cells, .. } => &mut cells[i],
            Node::Sup(a) | Node::Sub(a) | Node::Sqrt(a) | Node::Group { body: a, .. } => a,
        }
    }

    pub fn char(&self) -> Option<char> {
        match self {
            Node::Char(c) => Some(*c),
            _ => None,
        }
    }
}

/// Posición del cursor: huecos por los que se baja y lugar en el último.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cursor {
    pub path: Vec<(usize, usize)>,
    pub pos: usize,
}

pub fn seq_at<'a>(root: &'a Seq, path: &[(usize, usize)]) -> &'a Seq {
    path.iter().fold(root, |s, (i, k)| s[*i].child(*k))
}

pub fn seq_at_mut<'a>(root: &'a mut Seq, path: &[(usize, usize)]) -> &'a mut Seq {
    path.iter().fold(root, |s, (i, k)| s[*i].child_mut(*k))
}

/// Signos que separan términos: hasta ellos llega el numerador de una fracción.
pub fn is_separator(s: &[Node], i: usize) -> bool {
    match s[i].char() {
        Some('+' | '−') => !in_number(s, i),
        Some('·' | '=' | '~' | '<' | '>' | '≤' | '≥' | '≠' | '→' | ',' | ':' | ';') => {
            true
        }
        // Los dos puntos de un intervalo `0..5`.
        Some('.') => {
            let dot = |k: Option<&Node>| k.and_then(Node::char) == Some('.');
            dot(s.get(i + 1)) || i > 0 && dot(s.get(i - 1))
        }
        _ => false,
    }
}

/// Lo que hay delante de unos corchetes puede ser una lista.
pub fn names(before: &[Node]) -> bool {
    match before.last() {
        Some(Node::Char(c)) => is_letter(*c),
        Some(
            Node::Sub(_)
            | Node::Matrix { .. }
            | Node::Group {
                delim: Delim::Paren | Delim::Bracket,
                ..
            },
        ) => true,
        _ => false,
    }
}

/// Rango `1...10` o comprensión `n^2 for n = 1...10`.
pub fn is_range(s: &[Node]) -> bool {
    let dots = s
        .windows(2)
        .any(|w| w == [Node::Char('.'), Node::Char('.')]);
    dots || (0..=s.len()).any(|k| {
        let ends = s.get(k).and_then(Node::char).is_none_or(|c| !is_letter(c));
        ends && k >= 3 && {
            let run: Vec<char> = s[run_start(s, k)..k]
                .iter()
                .filter_map(Node::char)
                .collect();
            split_words(&run)
                .iter()
                .any(|(a, b)| run[*a..*b] == ['f', 'o', 'r'])
        }
    })
}

/// Celdas de una fila escritas seguidas.
pub fn joined(cells: Vec<Seq>) -> Seq {
    let mut out = Vec::new();
    for (k, c) in cells.into_iter().enumerate() {
        if k > 0 {
            out.push(Node::Char(','));
        }
        out.extend(c);
    }
    out
}

/// El signo es del exponente de un número como `1e-5`.
fn in_number(s: &[Node], i: usize) -> bool {
    let digit = |k: Option<&Node>| k.and_then(Node::char).is_some_and(|c| c.is_ascii_digit());
    i >= 2
        && matches!(s[i - 1].char(), Some('e' | 'E'))
        && (digit(s.get(i - 2)) || s[i - 2].char() == Some('.'))
        && digit(s.get(i + 1))
}

// ---------------------------------------------------------------- escritura

/// Texto lineal con la gramática de MathAxis.
pub fn to_text(s: &Seq) -> String {
    to_text_map(s).0
}

/// Texto y, por cada carácter, el lugar del árbol del que sale.
pub fn to_text_map(s: &Seq) -> (String, Vec<Cursor>) {
    let mut w = Writer::default();
    w.seq(s);
    (w.out, w.map)
}

#[derive(Default)]
struct Writer {
    out: String,
    map: Vec<Cursor>,
    path: Vec<(usize, usize)>,
    pos: usize,
}

impl Writer {
    fn put(&mut self, s: &str) {
        self.out.push_str(s);
        let c = Cursor {
            path: self.path.clone(),
            pos: self.pos,
        };
        self.map.extend(s.chars().map(|_| c.clone()));
    }

    fn child(&mut self, node: usize, k: usize, s: &Seq) {
        self.path.push((node, k));
        self.seq(s);
        self.path.pop();
        self.pos = node;
    }

    /// Contenido entre paréntesis, sin repetir los que ya tenga.
    fn wrapped(&mut self, node: usize, k: usize, s: &Seq) {
        let own = matches!(
            s.as_slice(),
            [Node::Group {
                delim: Delim::Paren,
                ..
            }]
        );
        if !own {
            self.put("(");
        }
        self.child(node, k, s);
        if !own {
            self.put(")");
        }
    }

    /// Separa dos palabras que no deben leerse juntas.
    fn space(&mut self, s: &Seq, i: usize) {
        if i > 0 && s[i - 1].char().is_some_and(is_letter) {
            self.put(" ");
        }
    }

    fn seq(&mut self, s: &Seq) {
        for (i, n) in s.iter().enumerate() {
            self.pos = i;
            match n {
                Node::Char(c) => match c {
                    '−' => self.put("-"),
                    '·' => self.put("*"),
                    '′' => self.put("'"),
                    '≤' => self.put(" <= "),
                    '≥' => self.put(" >= "),
                    '≠' => self.put(" != "),
                    '→' => self.put(" -> "),
                    '=' | '~' | '<' | '>' => self.put(&format!(" {c} ")),
                    ',' => self.put(", "),
                    ':' => self.put(": "),
                    '∞' => {
                        self.space(s, i);
                        self.put("inf");
                    }
                    c => self.put(c.encode_utf8(&mut [0; 4])),
                },
                Node::Frac(a, b) => {
                    let word = i > 0 && word_before(s, i).is_some_and(|w| is_function(&w));
                    let after = match s.get(i + 1) {
                        Some(Node::Sup(_)) => true,
                        Some(Node::Char(c)) => matches!(c, '!' | '′'),
                        _ => false,
                    };
                    let name = i > 0
                        && match &s[i - 1] {
                            Node::Char(c) => is_letter(*c) || *c == '′',
                            Node::Sub(_) => true,
                            _ => false,
                        };
                    // `sin` de una fracción, o una fracción elevada.
                    let wrap = word || after;
                    if name && !word {
                        self.put("*");
                    }
                    if wrap {
                        self.put("(");
                    }
                    self.wrapped(i, 0, a);
                    self.put("/");
                    self.wrapped(i, 1, b);
                    if wrap {
                        self.put(")");
                    }
                }
                Node::Sup(a) => {
                    self.put("^");
                    self.wrapped(i, 0, a);
                }
                Node::Sub(a) => {
                    self.put("_{");
                    self.child(i, 0, a);
                    self.put("}");
                }
                Node::Sqrt(a) => {
                    self.space(s, i);
                    self.put("sqrt");
                    self.wrapped(i, 0, a);
                }
                Node::Root(k, a) => {
                    self.space(s, i);
                    if matches!(k.as_slice(), [Node::Char('3')]) {
                        self.put("cbrt");
                        self.wrapped(i, 1, a);
                    } else {
                        self.put("nthroot(");
                        self.child(i, 0, k);
                        self.put(", ");
                        self.child(i, 1, a);
                        self.put(")");
                    }
                }
                Node::Group { delim, body, .. } => {
                    let (a, b) = match delim {
                        Delim::Paren => ("(", ")"),
                        Delim::Bar => ("abs(", ")"),
                        Delim::Brace => ("{", "}"),
                        Delim::Bracket => ("[", "]"),
                    };
                    if *delim == Delim::Bar {
                        self.space(s, i);
                    }
                    self.put(a);
                    self.child(i, 0, body);
                    self.put(b);
                }
                Node::Matrix { cells, cols, .. } => {
                    // `a[3]` sería un elemento de `a`, y esto es un producto.
                    if cells.len() == 1 && names(&s[..i]) {
                        self.put(" ");
                    }
                    self.matrix(i, cells, *cols, n);
                }
            }
        }
        self.pos = s.len();
    }

    fn matrix(&mut self, i: usize, cells: &[Seq], cols: usize, n: &Node) {
        let flat = matches!(
            n,
            Node::Matrix {
                entry: Entry::List,
                ..
            }
        );
        self.put("[");
        if flat || cols == 1 {
            for (k, c) in cells.iter().enumerate() {
                if k > 0 {
                    self.put(", ");
                }
                self.child(i, k, c);
            }
        } else {
            for (r, row) in cells.chunks(cols).enumerate() {
                self.put(if r > 0 { ", [" } else { "[" });
                for (c, x) in row.iter().enumerate() {
                    if c > 0 {
                        self.put(", ");
                    }
                    self.child(i, r * cols + c, x);
                }
                self.put("]");
            }
        }
        self.put("]");
    }
}

// ----------------------------------------------------------------- palabras

/// Todas las palabras que reconoce el analizador.
pub fn words() -> &'static [String] {
    static W: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    W.get_or_init(|| {
        let mut v: Vec<String> = Func::ALL.iter().map(|f| f.name().to_owned()).collect();
        let ops = OpKind::ALL.iter().filter(|o| !o.is_complex());
        v.extend(ops.map(|o| o.name().to_owned()));
        v.extend(GREEK.iter().map(|g| g.0.to_owned()));
        v.extend(["pi", "tau", "inf", "map", "complex", "pde"].map(String::from));
        v.extend(RECIPROCALS.map(|r| r.0.to_owned()));
        v.retain(|w| w.starts_with(is_letter));
        v.sort_by_key(|w| std::cmp::Reverse(w.len()));
        v.dedup();
        v
    })
}

/// Función u orden que se aplica a lo que sigue.
pub fn is_function(w: &str) -> bool {
    Func::ALL.iter().any(|f| f.name() == w)
        || w != "for" && OpKind::ALL.iter().any(|o| !o.is_complex() && o.name() == w)
        || RECIPROCALS.iter().any(|r| r.0 == w)
}

/// Símbolo que sustituye a una palabra: `alpha` → α.
pub fn symbol(w: &str) -> Option<char> {
    match w {
        "pi" => Some('π'),
        "tau" => Some('τ'),
        "inf" => Some('∞'),
        // `gamma` es también una función; se decide por lo que sigue.
        "gamma" => None,
        _ => GREEK.iter().find(|g| g.0 == w).map(|g| g.1),
    }
}

/// La fila es de números complejos, con sus propias funciones.
pub fn is_complex(root: &Seq) -> bool {
    let w: String = root.iter().map_while(Node::char).take(8).collect();
    w == "complex:"
}

/// Funciones que solo existen en las filas `complex:`.
pub fn complex_words() -> impl Iterator<Item = &'static str> {
    let ops = OpKind::ALL.iter().filter(|o| o.is_complex());
    ops.map(|o| o.name())
}

/// Divide letras seguidas en palabras conocidas y letras sueltas.
pub fn split_words(run: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < run.len() {
        let n = words()
            .iter()
            .find(|w| {
                let mut c = w.chars();
                w.chars().count() <= run.len() - i
                    && run[i..].iter().zip(&mut c).all(|(a, b)| *a == b)
            })
            .map_or(1, |w| w.chars().count());
        out.push((i, i + n));
        i += n;
    }
    out
}

/// Principio de las letras seguidas que terminan en `end`.
pub fn run_start(s: &[Node], end: usize) -> usize {
    let mut a = end;
    while a > 0 && s[a - 1].char().is_some_and(is_letter) {
        a -= 1;
    }
    a
}

/// Palabra que termina justo en `end`; salta un exponente, como en `sin²`.
pub fn word_before(s: &[Node], end: usize) -> Option<String> {
    let end = match s.get(end.wrapping_sub(1)) {
        Some(Node::Sup(_)) => end - 1,
        _ => end,
    };
    let a = run_start(s, end);
    let run: Vec<char> = s[a..end].iter().filter_map(Node::char).collect();
    let (i, j) = *split_words(&run).last()?;
    Some(run[i..j].iter().collect())
}

// ------------------------------------------------------------------ lectura

/// Lee texto lineal. Nunca falla: lo que no se entiende queda como caracteres.
pub fn parse(text: &str, ctx: &ParseCtx) -> Seq {
    let c: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
    let mut r = Reader {
        c,
        i: 0,
        ctx,
        depth: 0,
    };
    let mut out = Vec::new();
    while r.i < r.c.len() {
        r.seq(&mut out, &[], false);
        // Un cierre suelto se conserva como carácter.
        if let Some(ch) = r.next() {
            out.push(Node::Char(ch));
        }
    }
    out
}

struct Reader<'a> {
    c: Vec<char>,
    i: usize,
    ctx: &'a ParseCtx,
    depth: u32,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        Some(c)
    }
    fn blanks(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }

    /// Añade nodos hasta un cierre o uno de `stop`. No consume el final.
    fn seq(&mut self, out: &mut Seq, stop: &[char], in_bar: bool) {
        loop {
            let from = self.i;
            self.blanks();
            let Some(ch) = self.peek() else { return };
            // `a tan` no es `atan`.
            if self.i > from
                && is_letter(ch)
                && out.last().and_then(Node::char).is_some_and(is_letter)
            {
                out.push(Node::Char(' '));
            }
            if matches!(ch, ')' | ']' | '}') || stop.contains(&ch) || (ch == '|' && in_bar) {
                return;
            }
            if ch == '/' || ch == '÷' {
                self.i += 1;
                let mut a = out.len();
                while a > 0 && !is_separator(out, a - 1) {
                    a -= 1;
                }
                let num = out.split_off(a);
                let den = self.operand(in_bar);
                out.push(Node::Frac(unwrap(num), unwrap(den)));
                continue;
            }
            if ch == '^' || (ch == '*' && self.c.get(self.i + 1) == Some(&'*')) {
                self.i += if ch == '^' { 1 } else { 2 };
                let e = self.operand(in_bar);
                out.push(Node::Sup(unwrap(e)));
                continue;
            }
            self.atom(out, in_bar);
        }
    }

    /// Exponente o denominador: signo, átomo, llamada y potencia.
    fn operand(&mut self, in_bar: bool) -> Seq {
        let mut out = Vec::new();
        self.blanks();
        while let Some(c @ ('-' | '−' | '+')) = self.peek() {
            out.push(Node::Char(if c == '+' { '+' } else { '−' }));
            self.i += 1;
            self.blanks();
        }
        match self.peek() {
            None | Some(')' | ']' | '}' | ',' | ';' | ':' | '=' | '~' | '<' | '>' | '/' | '^') => {
                return out
            }
            Some('|') if in_bar => return out,
            _ => {}
        }
        self.atom(&mut out, in_bar);
        loop {
            match self.peek() {
                Some('^') => {
                    self.i += 1;
                    let e = self.operand(in_bar);
                    out.push(Node::Sup(unwrap(e)));
                }
                Some('²' | '³' | '!') => self.atom(&mut out, in_bar),
                _ => return out,
            }
        }
    }

    /// Un número, un nombre con su llamada, un grupo o un signo.
    fn atom(&mut self, out: &mut Seq, in_bar: bool) {
        let Some(ch) = self.peek() else { return };
        if ch.is_ascii_digit() || (ch == '.' && self.digit(1)) {
            return self.number(out);
        }
        if is_letter(ch) {
            return self.name(out, in_bar);
        }
        self.i += 1;
        match ch {
            '(' => {
                let (body, closed) = self.group(')', false);
                out.push(Node::Group {
                    delim: Delim::Paren,
                    body,
                    closed,
                });
            }
            '{' => {
                let (body, closed) = self.group('}', false);
                out.push(Node::Group {
                    delim: Delim::Brace,
                    body,
                    closed,
                });
            }
            '|' => {
                let (body, closed) = self.group('|', true);
                out.push(Node::Group {
                    delim: Delim::Bar,
                    body,
                    closed,
                });
            }
            '[' => self.matrix(out),
            '_' => out.push(Node::Sub(self.subscript())),
            '²' => out.push(Node::Sup(vec![Node::Char('2')])),
            '³' => out.push(Node::Sup(vec![Node::Char('3')])),
            '-' if self.peek() == Some('>') => {
                self.i += 1;
                out.push(Node::Char('→'));
            }
            '<' | '>' | '!' if self.peek() == Some('=') => {
                self.i += 1;
                out.push(Node::Char(match ch {
                    '<' => '≤',
                    '>' => '≥',
                    _ => '≠',
                }));
            }
            '-' | '–' => out.push(Node::Char('−')),
            '*' | '×' | '⋅' => out.push(Node::Char('·')),
            '\'' | '’' => out.push(Node::Char('′')),
            '″' => out.extend([Node::Char('′'), Node::Char('′')]),
            '↦' => out.push(Node::Char('→')),
            c => out.push(Node::Char(c)),
        }
    }

    fn digit(&self, k: usize) -> bool {
        self.c.get(self.i + k).is_some_and(char::is_ascii_digit)
    }

    fn number(&mut self, out: &mut Seq) {
        let mut take = |r: &mut Self| {
            while r.digit(0) {
                out.push(Node::Char(r.c[r.i]));
                r.i += 1;
            }
        };
        take(self);
        if self.peek() == Some('.') && self.c.get(self.i + 1) != Some(&'.') {
            self.i += 1;
            out.push(Node::Char('.'));
            while self.digit(0) {
                out.push(Node::Char(self.c[self.i]));
                self.i += 1;
            }
        }
        if let Some(e @ ('e' | 'E')) = self.peek() {
            let sign = matches!(self.c.get(self.i + 1), Some('+' | '-'));
            if self.digit(1 + usize::from(sign)) {
                out.push(Node::Char(e));
                self.i += 1;
                if sign {
                    let s = self.c[self.i];
                    out.push(Node::Char(if s == '-' { '−' } else { '+' }));
                    self.i += 1;
                }
                while self.digit(0) {
                    out.push(Node::Char(self.c[self.i]));
                    self.i += 1;
                }
            }
        }
    }

    /// Una palabra conocida o una letra, con subíndice, primas y argumentos.
    fn name(&mut self, out: &mut Seq, in_bar: bool) {
        let mut j = self.i;
        while j < self.c.len() && is_letter(self.c[j]) {
            j += 1;
        }
        let (_, n) = split_words(&self.c[self.i..j])[0];
        let w: String = self.c[self.i..self.i + n].iter().collect();
        self.i += n;
        let open = self.c[self.i..].iter().find(|c| !c.is_whitespace()) == Some(&'(');
        if open && matches!(w.as_str(), "sqrt" | "cbrt" | "abs" | "nthroot") {
            let back = self.i;
            self.blanks();
            self.i += 1;
            let (body, closed) = self.group(')', false);
            match w.as_str() {
                "sqrt" => return out.push(Node::Sqrt(body)),
                "cbrt" => return out.push(Node::Root(vec![Node::Char('3')], body)),
                "abs" => {
                    return out.push(Node::Group {
                        delim: Delim::Bar,
                        body,
                        closed,
                    })
                }
                _ => {
                    let cut: Vec<usize> = (0..body.len())
                        .filter(|k| body[*k] == Node::Char(','))
                        .collect();
                    if let [k] = cut[..] {
                        let mut a = body;
                        let b = a.split_off(k + 1);
                        a.pop();
                        return out.push(Node::Root(a, b));
                    }
                    self.i = back;
                }
            }
        }
        let sym = match w.as_str() {
            "gamma" if !open => Some('γ'),
            w => symbol(w),
        };
        match sym {
            Some(c) => out.push(Node::Char(c)),
            None => out.extend(w.chars().map(Node::Char)),
        }
        if is_function(&w) && sym.is_none() {
            // `sin^2(x)`: el exponente va con el nombre.
            if self.peek() == Some('^') {
                self.i += 1;
                let e = self.operand(in_bar);
                out.push(Node::Sup(unwrap(e)));
            }
            return self.call(out);
        }
        let mut name = sym.map_or(w, |c| c.to_string());
        if self.peek() == Some('_') {
            self.i += 1;
            let s = self.derivatives(&name).unwrap_or_else(|| self.subscript());
            name = format!("{name}_{{{}}}", to_text(&s));
            out.push(Node::Sub(s));
        }
        while matches!(self.peek(), Some('\'' | '′' | '’')) {
            self.i += 1;
            out.push(Node::Char('′'));
        }
        if self.ctx.functions.iter().any(|f| **f == *name)
            || self.ctx.states.iter().any(|f| **f == *name)
            || self.unknown(&name)
        {
            self.call(out);
        }
    }

    /// Incógnita de una EDP o una de sus derivadas, que se evalúan en un punto.
    fn unknown(&self, name: &str) -> bool {
        let base = name.split('_').next().unwrap_or(name);
        self.ctx
            .unknowns
            .iter()
            .any(|u| **u == *name || **u == *base)
    }

    fn call(&mut self, out: &mut Seq) {
        let back = self.i;
        self.blanks();
        if self.peek() == Some('(') {
            self.i += 1;
            let (body, closed) = self.group(')', false);
            out.push(Node::Group {
                delim: Delim::Paren,
                body,
                closed,
            });
        } else {
            self.i = back;
        }
    }

    /// Las letras seguidas de `u_xx` son una sola derivada de la incógnita.
    fn derivatives(&mut self, name: &str) -> Option<Seq> {
        let head: String = self.c.iter().take(4).collect();
        if head != "pde:" && !self.unknown(name) {
            return None;
        }
        let all: Seq = self.c[self.i..]
            .iter()
            .take_while(|c| c.is_alphanumeric())
            .map(|c| Node::Char(*c))
            .collect();
        let own = |n: &Node| matches!(n, Node::Char('x' | 'y' | 't'));
        if all.is_empty() || !all.iter().all(own) {
            return None;
        }
        self.i += all.len();
        Some(all)
    }

    fn subscript(&mut self) -> Seq {
        if self.peek() != Some('{') {
            let c = self.peek().filter(|c| c.is_alphanumeric());
            self.i += usize::from(c.is_some());
            return c.map(Node::Char).into_iter().collect();
        }
        self.i += 1;
        let mut out = Vec::new();
        while let Some(c) = self.next() {
            if c == '}' {
                break;
            }
            if !c.is_whitespace() {
                out.push(Node::Char(c));
            }
        }
        out
    }

    fn group(&mut self, close: char, bar: bool) -> (Seq, bool) {
        let mut body = Vec::new();
        if self.depth > 60 {
            return (body, false);
        }
        self.depth += 1;
        self.seq(&mut body, &[], bar);
        self.depth -= 1;
        let closed = self.peek() == Some(close);
        self.i += usize::from(closed);
        (body, closed)
    }

    fn matrix(&mut self, out: &mut Seq) {
        let mut rows: Vec<Vec<Seq>> = Vec::new();
        let mut flat: Vec<Seq> = Vec::new();
        let mut semicolons = false;
        // `L[3]`, sin espacio, es un elemento de una lista.
        let glued =
            names(out) && self.i >= 2 && self.c.get(self.i - 2).is_some_and(|c| !c.is_whitespace());
        if self.depth > 60 {
            return;
        }
        self.depth += 1;
        loop {
            self.blanks();
            if !semicolons && flat.is_empty() && self.peek() == Some('[') {
                self.i += 1;
                rows.push(self.cells());
            } else {
                let mut s = Vec::new();
                self.seq(&mut s, &[',', ';'], false);
                flat.push(s);
            }
            self.blanks();
            match self.peek() {
                Some(',') => self.i += 1,
                // `[1, 2; 3, 4]`: el punto y coma cierra la fila.
                Some(';') => {
                    self.i += 1;
                    semicolons = true;
                    rows.push(std::mem::take(&mut flat));
                }
                Some(']') => {
                    self.i += 1;
                    break;
                }
                // Falta el cierre, o sobra otro distinto.
                _ => break,
            }
        }
        self.depth -= 1;
        let whole = flat.iter().any(|c| is_range(c));
        if rows.is_empty() && (whole || glued && flat.len() == 1) {
            if !glued && names(out) {
                out.push(Node::Char('·'));
            }
            out.push(Node::group(Delim::Bracket, joined(flat)));
            return;
        }
        if rows.is_empty() {
            out.push(Node::Matrix {
                cells: flat,
                cols: 1,
                entry: Entry::Done,
            });
            return;
        }
        if semicolons {
            rows.push(flat);
        } else {
            rows.extend(flat.into_iter().filter(|s| !s.is_empty()).map(|s| vec![s]));
        }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1);
        for r in &mut rows {
            r.resize(cols, Vec::new());
        }
        out.push(Node::Matrix {
            cells: rows.into_iter().flatten().collect(),
            cols,
            entry: Entry::Done,
        });
    }

    fn cells(&mut self) -> Vec<Seq> {
        let mut v = Vec::new();
        loop {
            let mut s = Vec::new();
            self.seq(&mut s, &[',', ';'], false);
            v.push(s);
            match self.peek() {
                Some(',' | ';') => self.i += 1,
                Some(']') => {
                    self.i += 1;
                    return v;
                }
                _ => return v,
            }
        }
    }
}

/// Quita el paréntesis que solo agrupa: la barra o el exponente ya lo hacen.
fn unwrap(mut s: Seq) -> Seq {
    if let [Node::Group {
        delim: Delim::Paren,
        body,
        closed: true,
    }] = s.as_mut_slice()
    {
        // Una tupla necesita los suyos.
        if !body.contains(&Node::Char(',')) {
            return std::mem::take(body);
        }
    }
    s
}
