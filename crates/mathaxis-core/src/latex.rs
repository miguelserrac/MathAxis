//! Lectura de fórmulas en LaTeX: se convierten a la gramática de MathAxis.

use crate::lexer::{is_letter, GREEK};

/// Funciones que LaTeX conoce con el mismo nombre.
pub const SHARED: [&str; 15] = [
    "sin", "cos", "tan", "sec", "csc", "cot", "sinh", "cosh", "tanh", "exp", "ln", "log", "min",
    "max", "det",
];
/// Nombre en LaTeX y en MathAxis.
pub const RENAMED: [(&str, &str); 6] = [
    ("arcsin", "asin"),
    ("arccos", "acos"),
    ("arctan", "atan"),
    ("Re", "re"),
    ("Im", "im"),
    ("arg", "arg"),
];
/// Entornos que solo colocan ecuaciones, una por fila.
const LAYOUTS: [&str; 9] = [
    "equation",
    "align",
    "aligned",
    "gather",
    "gathered",
    "split",
    "eqnarray",
    "multline",
    "displaymath",
];

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Cmd(String),
    Begin(String),
    End(String),
    Ch(char),
    Open,
    Close,
    Sup,
    Sub,
    Amp,
    /// `\\`.
    Row,
    /// Salto de línea.
    Line,
}

/// Filas de un texto en LaTeX escritas con la gramática de MathAxis. `None` si
/// el texto no es LaTeX.
pub fn read(text: &str) -> Option<Vec<String>> {
    let c: Vec<char> = text.chars().collect();
    let command = c
        .windows(2)
        .any(|w| w[0] == '\\' && (w[1].is_ascii_alphabetic() || matches!(w[1], '[' | '(')));
    let dollars = text.matches('$').count();
    if !(command || dollars >= 2) {
        return None;
    }
    let mut r = Reader {
        t: tokens(&c),
        i: 0,
        depth: 0,
        after: 0,
        wants: Vec::new(),
        inner: None,
    };
    let mut out = Vec::new();
    while r.i < r.t.len() {
        let s = r.seq(&|t| matches!(t, Tok::Row | Tok::Line));
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        let s = s.trim_end_matches(['.', ',']).to_owned();
        if !s.is_empty() {
            out.push(s);
        }
        // El final de fila, o un cierre sin pareja.
        r.i += 1;
    }
    (!out.is_empty()).then_some(out)
}

fn tokens(c: &[char]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    let name = |i: &mut usize| {
        // `{nombre}` tras `\begin` o `\end`.
        let a = c[*i..].iter().position(|c| *c == '{').map(|k| *i + k + 1)?;
        let b = c[a..].iter().position(|c| *c == '}').map(|k| a + k)?;
        *i = b + 1;
        let s: String = c[a..b].iter().collect();
        Some(s.trim_end_matches('*').to_owned())
    };
    while i < c.len() {
        let ch = c[i];
        i += 1;
        out.push(match ch {
            '\\' => {
                let Some(&n) = c.get(i) else { break };
                if n.is_ascii_alphabetic() {
                    let a = i;
                    while c.get(i).is_some_and(char::is_ascii_alphabetic) {
                        i += 1;
                    }
                    let w: String = c[a..i].iter().collect();
                    match w.as_str() {
                        "begin" | "end" => {
                            let Some(n) = name(&mut i) else { continue };
                            if LAYOUTS.contains(&n.as_str()) {
                                Tok::Line
                            } else if w == "begin" {
                                Tok::Begin(n)
                            } else {
                                Tok::End(n)
                            }
                        }
                        _ => Tok::Cmd(w),
                    }
                } else {
                    i += 1;
                    match n {
                        '\\' => {
                            // Separación opcional: `\\[4pt]`.
                            if c.get(i) == Some(&'[') {
                                let end = c[i..].iter().take(12).position(|c| *c == ']');
                                i += end.map_or(0, |k| k + 1);
                            }
                            Tok::Row
                        }
                        '{' | '}' | '|' => Tok::Cmd(n.into()),
                        // `\[ … \]` y `\( … \)`; `\,` y otros espacios.
                        '[' | ']' => Tok::Line,
                        '%' | '&' | '#' | '_' => Tok::Ch(n),
                        _ => continue,
                    }
                }
            }
            '{' => Tok::Open,
            '}' => Tok::Close,
            '^' => Tok::Sup,
            '_' => Tok::Sub,
            '&' => Tok::Amp,
            '\n' => Tok::Line,
            '$' | '~' | '\r' => continue,
            c if c.is_whitespace() => continue,
            c => Tok::Ch(c),
        });
    }
    out
}

/// Cuerpo e intervalos de la última integral leída, con su texto.
struct Inner {
    text: String,
    body: String,
    over: Vec<[String; 3]>,
}

struct Reader {
    t: Vec<Tok>,
    i: usize,
    depth: usize,
    /// Longitud del texto tras una palabra: lo que siga se separa.
    after: usize,
    /// Integrales abiertas y la variable de su diferencial, si ya apareció.
    wants: Vec<Option<String>>,
    inner: Option<Inner>,
}

const DEPTH: usize = 60;

impl Reader {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn skip_lines(&mut self) {
        while self.peek() == Some(&Tok::Line) {
            self.i += 1;
        }
    }

    fn eat(&mut self, t: &Tok) -> bool {
        let ok = self.peek() == Some(t);
        self.i += usize::from(ok);
        ok
    }

    /// Escribe hasta un cierre o hasta lo que diga `stop`, sin consumirlo.
    fn seq(&mut self, stop: &dyn Fn(&Tok) -> bool) -> String {
        let mut out = String::new();
        while let Some(t) = self.peek() {
            let right = matches!(t, Tok::Cmd(c) if c == "right");
            if stop(t) || right || matches!(t, Tok::Close | Tok::End(_)) {
                break;
            }
            self.atom(&mut out);
        }
        out
    }

    /// Un grupo entre llaves o un solo símbolo.
    fn arg(&mut self) -> String {
        self.skip_lines();
        if self.eat(&Tok::Open) {
            let s = self.seq(&|_| false);
            self.eat(&Tok::Close);
            return s.trim().to_owned();
        }
        let mut out = String::new();
        if self.peek().is_some_and(|t| *t != Tok::Close) {
            self.atom(&mut out);
        }
        out.trim().to_owned()
    }

    /// Operando de una suma, un límite o una derivada: hasta el siguiente
    /// signo.
    fn term(&mut self) -> String {
        self.skip_lines();
        let mut out = String::new();
        // Paréntesis abiertos: dentro, los signos no cortan.
        let mut open = 0;
        while let Some(t) = self.peek() {
            match t {
                Tok::Ch('(' | '[') => open += 1,
                Tok::Ch(')' | ']') if open > 0 => {
                    open -= 1;
                    self.atom(&mut out);
                    continue;
                }
                _ => {}
            }
            let end = match t {
                Tok::Ch(_) | Tok::Cmd(_) if open > 0 => false,
                Tok::Ch(c) => {
                    !out.trim().is_empty() && matches!(c, '+' | '-' | '−')
                        || matches!(c, '=' | '<' | '>' | ',' | ';' | ')' | ']')
                }
                Tok::Cmd(c) => matches!(
                    c.as_str(),
                    "right" | "le" | "leq" | "ge" | "geq" | "ne" | "neq" | "to" | "qquad"
                ),
                Tok::Close | Tok::End(_) | Tok::Amp | Tok::Row | Tok::Line => true,
                _ => false,
            };
            if end || self.wants.last().is_some_and(Option::is_some) {
                break;
            }
            self.atom(&mut out);
        }
        out.trim().to_owned()
    }

    /// Añade texto y lo separa de una palabra anterior.
    fn put(&mut self, out: &mut String, s: &str) {
        let starts = s.starts_with(|c: char| c.is_alphanumeric());
        if starts && self.after == out.len() && !out.is_empty() {
            out.push(' ');
        }
        out.push_str(s);
        self.after = usize::MAX;
    }

    fn word(&mut self, out: &mut String, w: &str) {
        if out.ends_with(is_letter) {
            out.push(' ');
        }
        out.push_str(w);
        self.after = out.len();
    }

    /// `d` seguida de una letra, dentro de una integral.
    fn differential(&mut self) -> bool {
        if !matches!(self.wants.last(), Some(None)) {
            return false;
        }
        let at = |k: usize| self.t.get(self.i + k);
        let d = Tok::Ch('d');
        let upright = matches!(at(0), Some(Tok::Cmd(c)) if c == "mathrm" || c == "text");
        let n = if at(0) == Some(&d) {
            1
        } else if upright && at(1) == Some(&Tok::Open) && at(2) == Some(&d) {
            4
        } else {
            return false;
        };
        let var = match at(n) {
            Some(Tok::Ch(c)) if is_letter(*c) => c.to_string(),
            Some(Tok::Cmd(c)) => match greek(c) {
                Some(g) => g.to_string(),
                None => return false,
            },
            _ => return false,
        };
        self.i += n + 1;
        if let Some(w) = self.wants.last_mut() {
            *w = Some(var);
        }
        true
    }

    fn atom(&mut self, out: &mut String) {
        if self.depth >= DEPTH || self.differential() {
            self.i += usize::from(self.depth >= DEPTH);
            return;
        }
        let Some(t) = self.t.get(self.i).cloned() else {
            return;
        };
        self.i += 1;
        self.depth += 1;
        match t {
            Tok::Ch(c) => self.put(out, c.encode_utf8(&mut [0; 4])),
            Tok::Sup => self.power(out),
            Tok::Sub => {
                let s = self.arg();
                if s.chars().count() == 1 {
                    self.put(out, &format!("_{s}"));
                } else {
                    self.put(out, &format!("_{{{s}}}"));
                }
            }
            Tok::Open => {
                let argument = self.after == out.len();
                let s = self.seq(&|_| false);
                self.eat(&Tok::Close);
                if argument || self.peek() == Some(&Tok::Sup) && s.len() > 1 {
                    self.put(out, &format!("({s})"));
                } else {
                    self.put(out, &s);
                }
            }
            Tok::Begin(n) => {
                let s = self.table(&n);
                self.put(out, &s);
            }
            Tok::Cmd(c) => self.command(out, &c),
            _ => {}
        }
        self.depth -= 1;
    }

    fn power(&mut self, out: &mut String) {
        let e = self.arg();
        match e.as_str() {
            "°" => {
                // `30°` es una cantidad: el número va con su unidad.
                let number = |c: char| c.is_ascii_digit() || c == '.';
                out.truncate(out.trim_end().len());
                let number = out.split_off(out.trim_end_matches(number).len());
                self.put(out, &format!("({number}*π/180)"));
            }
            "'" | "''" => self.put(out, &e),
            _ if e.chars().count() == 1 => self.put(out, &format!("^{e}")),
            _ => self.put(out, &format!("^({e})")),
        }
    }

    /// Límites `_{…}^{…}` en cualquier orden.
    fn limits(&mut self) -> (Option<String>, Option<String>) {
        let (mut lo, mut hi) = (None, None);
        loop {
            self.skip_lines();
            if self.eat(&Tok::Sub) {
                lo = Some(self.arg());
            } else if self.eat(&Tok::Sup) {
                hi = Some(self.arg());
            } else if matches!(self.peek(), Some(Tok::Cmd(c)) if c == "limits" || c == "nolimits") {
                self.i += 1;
            } else {
                return (lo, hi);
            }
        }
    }

    fn command(&mut self, out: &mut String, c: &str) {
        if let Some(g) = greek(c) {
            return self.put(out, g.encode_utf8(&mut [0; 4]));
        }
        let renamed = RENAMED.iter().find(|r| r.0 == c).map(|r| r.1);
        if let Some(w) = SHARED.iter().find(|w| **w == c).copied().or(renamed) {
            return self.function(out, w);
        }
        let plain = match c {
            "cdot" | "times" | "ast" => "*",
            "div" => "/",
            "le" | "leq" | "leqslant" => " <= ",
            "ge" | "geq" | "geqslant" => " >= ",
            "ne" | "neq" => " != ",
            "lt" => " < ",
            "gt" => " > ",
            "to" | "rightarrow" | "mapsto" | "longrightarrow" => " -> ",
            "sim" => " ~ ",
            "ldots" | "dots" | "cdots" => "...",
            "prime" => "'",
            "circ" => "°",
            "partial" => "∂",
            "mid" | "vert" | "lvert" | "rvert" | "|" => "|",
            "{" => "{",
            "}" => "}",
            "lbrace" => "{",
            "rbrace" => "}",
            "colon" => ":",
            _ => "",
        };
        if !plain.is_empty() {
            return self.put(out, plain);
        }
        match c {
            "infty" => self.word(out, "inf"),
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let (a, b) = (self.arg(), self.arg());
                let s = match derivative(&a, &b) {
                    Some((n, f, x)) => {
                        let f = if f.is_empty() { self.term() } else { f };
                        let f = unwrapped(&f);
                        if n == "1" {
                            format!("diff({f}, {x})")
                        } else {
                            format!("diff({f}, {x}, {n})")
                        }
                    }
                    None => {
                        // `dx` en el numerador es el de la integral.
                        let a = if a.is_empty() { "1".to_owned() } else { a };
                        format!("(({a})/({b}))")
                    }
                };
                self.name(out, &s);
            }
            "binom" | "dbinom" | "tbinom" => {
                let (n, k) = (self.arg(), self.arg());
                self.put(out, &format!("(({n})!/(({k})!(({n})-({k}))!))"));
            }
            "sqrt" => {
                let index = (self.peek() == Some(&Tok::Ch('['))).then(|| {
                    self.i += 1;
                    let s = self.seq(&|t| *t == Tok::Ch(']'));
                    self.i += 1;
                    s
                });
                let x = self.arg();
                let s = match index {
                    Some(n) => format!("nthroot({n}, {x})"),
                    None => format!("sqrt({x})"),
                };
                self.name(out, &s);
            }
            "overline" | "bar" => {
                let z = self.arg();
                self.name(out, &format!("conj({z})"));
            }
            "lfloor" | "lceil" => {
                let end = if c == "lfloor" { "rfloor" } else { "rceil" };
                let s = self.seq(&|t| matches!(t, Tok::Cmd(c) if c == end));
                self.i += 1;
                let f = if c == "lfloor" { "floor" } else { "ceil" };
                self.name(out, &format!("{f}({s})"));
            }
            "int" => {
                let s = self.integral();
                self.name(out, &s);
            }
            "sum" | "prod" => {
                let (lo, hi) = self.limits();
                let f = self.term();
                let lo = lo.unwrap_or_default();
                let (n, a) = lo.split_once('=').unwrap_or(("n", "1"));
                let w = if c == "sum" { "sum" } else { "product" };
                let hi = hi.unwrap_or_else(|| "inf".into());
                let s = format!("{w}({}, {}, {}, {hi})", unwrapped(&f), n.trim(), a.trim());
                self.name(out, &s);
            }
            "lim" => {
                let (lo, _) = self.limits();
                let f = self.term();
                let lo = lo.unwrap_or_default();
                let (x, a) = lo.split_once("->").unwrap_or(("x", "0"));
                let a = a.trim();
                let (a, side) = if let Some(a) = a.strip_suffix("^+") {
                    (a, ", right")
                } else if let Some(a) = a.strip_suffix("^-") {
                    (a, ", left")
                } else {
                    (a, "")
                };
                let s = format!("limit({}, {}, {a}{side})", unwrapped(&f), x.trim());
                self.name(out, &s);
            }
            "left" => {
                let open = self.t.get(self.i).cloned();
                self.i += 1;
                let s = self.seq(&|_| false);
                // `\right` y su delimitador.
                self.i = (self.i + 2).min(self.t.len());
                let s = match open {
                    Some(Tok::Ch('|')) => format!("abs({s})"),
                    Some(Tok::Cmd(c)) if c == "lvert" || c == "vert" => format!("abs({s})"),
                    Some(Tok::Cmd(c)) if c == "{" || c == "lbrace" => format!("{{{s}}}"),
                    Some(Tok::Ch('[')) if s.contains([',', ';']) || s.contains("...") => {
                        format!("[{s}]")
                    }
                    Some(Tok::Ch('.')) => s,
                    _ => format!("({s})"),
                };
                if s.starts_with("abs") {
                    self.name(out, &s);
                } else {
                    self.put(out, &s);
                }
            }
            "operatorname" | "mathrm" | "text" | "textrm" | "mathit" | "mathop" => {
                let s: String = self.arg().split_whitespace().collect();
                if s.chars().count() > 1 {
                    self.word(out, &s);
                } else {
                    self.put(out, &s);
                }
            }
            "mathbf" | "boldsymbol" | "vec" | "hat" | "mathcal" | "mathbb" | "displaystyle"
            | "textstyle" | "quad" | "qquad" | "big" | "Big" | "bigg" | "Bigg" | "bigl"
            | "bigr" | "Bigl" | "Bigr" | "limits" | "nonumber" | "notag" => {}
            // Una orden desconocida se lee por su nombre.
            c => self.word(out, c),
        }
    }

    /// Texto que empieza por el nombre de una función.
    fn name(&mut self, out: &mut String, s: &str) {
        if out.ends_with(is_letter) && s.starts_with(is_letter) {
            out.push(' ');
        }
        out.push_str(s);
        self.after = usize::MAX;
    }

    fn function(&mut self, out: &mut String, w: &str) {
        if w == "log" && self.eat(&Tok::Sub) {
            let b = self.arg();
            let x = match self.peek() {
                Some(Tok::Open) => self.arg(),
                _ => unwrapped(&self.term()).to_owned(),
            };
            let s = match b.as_str() {
                "2" => format!("log2({x})"),
                "10" => format!("log({x})"),
                _ => format!("(ln({x})/ln({b}))"),
            };
            return self.name(out, &s);
        }
        let inverse = self.peek() == Some(&Tok::Sup) && {
            let at = self.i;
            self.i += 1;
            let same = self.arg() == "-1";
            if !same {
                self.i = at;
            }
            same
        };
        if inverse && !matches!(w, "sin" | "cos" | "tan" | "sinh" | "cosh" | "tanh") {
            self.word(out, w);
            out.push_str("^(-1)");
        } else if inverse {
            self.word(out, &format!("a{w}"));
        } else {
            self.word(out, w);
        }
    }

    fn integral(&mut self) -> String {
        let (lo, hi) = self.limits();
        self.wants.push(None);
        let mut body = String::new();
        while let Some(t) = self.peek() {
            let end = matches!(t, Tok::Close | Tok::End(_) | Tok::Row | Tok::Amp);
            if end || self.wants.last().is_some_and(Option::is_some) {
                break;
            }
            self.atom(&mut body);
        }
        let var = self.wants.pop().flatten().unwrap_or_else(|| "x".into());
        let body = body.trim().to_owned();
        let mut over = vec![[
            var,
            lo.clone().unwrap_or_default(),
            hi.clone().unwrap_or_default(),
        ]];
        let mut f = unwrapped(&body).to_owned();
        if f.is_empty() {
            f = "1".into();
        }
        if lo.is_none() || hi.is_none() {
            self.inner = None;
            return format!("integral({f}, {})", over[0][0]);
        }
        // Integrales una dentro de otra: una sola orden, con la exterior antes.
        if let Some(i) = self.inner.take() {
            if i.text == body && i.over.len() < 3 {
                f = i.body;
                over.extend(i.over);
            }
        }
        let name = ["integral", "integral2", "integral3"][over.len() - 1];
        let list: Vec<String> = over.iter().map(|r| r.join(", ")).collect();
        let text = format!("{name}({f}, {})", list.join(", "));
        self.inner = Some(Inner {
            text: text.clone(),
            body: f,
            over,
        });
        text
    }

    /// Matriz o definición a trozos.
    fn table(&mut self, env: &str) -> String {
        if env == "array" {
            self.arg();
        }
        let mut rows: Vec<Vec<String>> = vec![Vec::new()];
        while self.i < self.t.len() {
            let cell = self.seq(&|t| matches!(t, Tok::Amp | Tok::Row));
            if let Some(r) = rows.last_mut() {
                r.push(cell.trim().to_owned());
            }
            match self.peek() {
                Some(Tok::Row) => rows.push(Vec::new()),
                Some(Tok::Amp) => {}
                _ => {
                    self.i += 1;
                    break;
                }
            }
            self.i += 1;
        }
        // Un `\\` al final no abre otra fila.
        rows.retain(|r| r.iter().any(|c| !c.is_empty()));
        if env.ends_with("cases") {
            let part = |r: &Vec<String>| {
                let value = r[0].trim_end_matches([',', ';']).to_owned();
                let c = r.get(1).cloned().unwrap_or_default();
                let c = ["if", "si", "para", "for", "when", "cuando"]
                    .iter()
                    .find_map(|w| c.strip_prefix(w))
                    .unwrap_or(&c)
                    .trim();
                let rest = ["otherwise", "otro", "enotro", "else", "resto"];
                if c.is_empty() || rest.iter().any(|w| c.starts_with(w)) {
                    value
                } else {
                    format!("{c}: {value}")
                }
            };
            let list: Vec<String> = rows.iter().map(part).collect();
            return format!("{{{}}}", list.join(", "));
        }
        let wide = rows.iter().map(Vec::len).max().unwrap_or(1);
        let body: Vec<String> = rows.iter().map(|r| r.join(", ")).collect();
        let m = if rows.len() == 1 && wide > 1 {
            // `[a, b]` sería un vector columna.
            format!("[[{}]]", body[0])
        } else {
            format!("[{}]", body.join("; "))
        };
        if env == "vmatrix" {
            format!("det({m})")
        } else {
            m
        }
    }
}

fn greek(c: &str) -> Option<char> {
    let c = match c {
        "pi" => return Some('π'),
        "tau" => return Some('τ'),
        "varepsilon" => "epsilon",
        "vartheta" => "theta",
        "varphi" => "phi",
        "varrho" => "rho",
        "varsigma" => "sigma",
        c => c,
    };
    GREEK.iter().find(|g| g.0 == c).map(|g| g.1)
}

/// `\frac{d^n f}{dx^n}`: orden, función escrita en el numerador y variable.
fn derivative(a: &str, b: &str) -> Option<(String, String, String)> {
    let split = |s: &str| -> Option<(String, String)> {
        let s = s.trim().strip_prefix(['d', '∂'])?;
        Some(match s.strip_prefix('^') {
            Some(r) if r.starts_with('(') => {
                let k = r.find(')')?;
                (r[1..k].to_owned(), r[k + 1..].trim().to_owned())
            }
            Some(r) => {
                let k = r.chars().next()?.len_utf8();
                (r[..k].to_owned(), r[k..].trim().to_owned())
            }
            None => ("1".to_owned(), s.trim().to_owned()),
        })
    };
    let (n, f) = split(a)?;
    let v = b.trim().strip_prefix(['d', '∂'])?.trim();
    let x = v.chars().next().filter(|c| is_letter(*c))?;
    let m = match v[x.len_utf8()..].strip_prefix('^') {
        Some(m) => m.trim_matches(['(', ')']),
        None if v.len() == x.len_utf8() => "1",
        None => return None,
    };
    (n == m).then(|| (n, f, x.to_string()))
}

/// Sin los paréntesis que lo envuelven por completo.
fn unwrapped(s: &str) -> &str {
    let s = s.trim();
    let Some(t) = s.strip_prefix('(').and_then(|t| t.strip_suffix(')')) else {
        return s;
    };
    let mut depth = 0i32;
    for c in t.chars() {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if depth < 0 {
            return s;
        }
    }
    t
}
