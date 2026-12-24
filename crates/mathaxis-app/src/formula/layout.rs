//! Maquetación de una fórmula: cajas, signos y posiciones del cursor.
//!
//! No depende de egui: las medidas salen de la fuente incrustada. `y` crece
//! hacia abajo y la línea base está en `y = 0`.

use super::{
    metrics::{constants, glyph, italic},
    tree::{complex_words, is_complex, is_function, split_words, Cursor, Delim, Node, Seq},
};
use mathaxis_core::lexer::is_letter;

#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    /// Signo con su cuerpo; `x, y` es el origen en la línea base.
    Glyph { c: char, x: f32, y: f32, size: f32 },
    /// Trazo de grosor constante.
    Stroke { points: Vec<[f32; 2]>, width: f32 },
    /// Hueco vacío.
    Hole { x: f32, y: f32, w: f32, h: f32 },
}

/// Trozo dibujable, con el nodo al que pertenece.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub draw: Draw,
    /// Signo atenuado, como un cierre que aún no se ha escrito.
    pub ghost: bool,
}

/// Lugar donde puede ponerse el cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Caret {
    pub at: Cursor,
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
}

/// Caja maquetada.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub items: Vec<Item>,
    pub carets: Vec<Caret>,
}

impl Layout {
    pub fn height(&self) -> f32 {
        self.ascent + self.descent
    }

    fn shift(&mut self, dx: f32, dy: f32) {
        for i in &mut self.items {
            match &mut i.draw {
                Draw::Glyph { x, y, .. } | Draw::Hole { x, y, .. } => {
                    *x += dx;
                    *y += dy;
                }
                Draw::Stroke { points, .. } => {
                    for p in points {
                        p[0] += dx;
                        p[1] += dy;
                    }
                }
            }
        }
        for c in &mut self.carets {
            c.x += dx;
            c.top += dy;
            c.bottom += dy;
        }
    }

    /// Añade otra caja con su origen en `(x, y)`.
    fn add(&mut self, mut o: Layout, x: f32, y: f32) {
        o.shift(x, y);
        self.ascent = self.ascent.max(o.ascent - y);
        self.descent = self.descent.max(o.descent + y);
        self.width = self.width.max(x + o.width);
        self.items.append(&mut o.items);
        self.carets.append(&mut o.carets);
    }

    fn push(&mut self, draw: Draw) {
        self.items.push(Item { draw, ghost: false });
    }

    /// Cursor más cercano a un punto.
    pub fn hit(&self, x: f32, y: f32) -> Option<&Caret> {
        let d = |c: &Caret| {
            let dy = (c.top - y).max(y - c.bottom).max(0.0);
            // Entre iguales gana el hueco más interior.
            (x - c.x).abs() + 2.5 * dy - 0.01 * c.at.path.len() as f32
        };
        self.carets.iter().min_by(|a, b| d(a).total_cmp(&d(b)))
    }

    pub fn caret(&self, at: &Cursor) -> Option<&Caret> {
        self.carets.iter().find(|c| c.at == *at)
    }

    /// Cursor de la línea de arriba o de abajo dentro de la misma fórmula.
    pub fn vertical(&self, at: &Cursor, down: bool) -> Option<&Caret> {
        let c = self.caret(at)?;
        let mid = |c: &Caret| 0.5 * (c.top + c.bottom);
        let m = mid(c);
        let best = |ok: &dyn Fn(&Cursor) -> bool| {
            self.carets
                .iter()
                .filter(|o| {
                    let d = mid(o) - m;
                    ok(&o.at) && if down { d > 1.0 } else { d < -1.0 }
                })
                .min_by(|a, b| {
                    let d = |o: &Caret| (mid(o) - m).abs() + 1.5 * (o.x - c.x).abs();
                    d(a).total_cmp(&d(b))
                })
        };
        // Primero otro hueco de la misma estructura: del numerador al denominador.
        (0..at.path.len())
            .rev()
            .find_map(|k| {
                best(&|o| {
                    o.path.len() > k
                        && o.path[..k] == at.path[..k]
                        && o.path[k].0 == at.path[k].0
                        && o.path[k].1 != at.path[k].1
                })
            })
            .or_else(|| best(&|o| o.path != at.path))
    }
}

/// Maqueta una fórmula con el cuerpo `size`.
/// Trozo de un texto con fórmulas.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(String),
    Formula(Seq),
}

/// Texto y fórmulas en una misma línea.
pub fn row(parts: &[Piece], size: f32) -> Layout {
    let mut out = Layout {
        ascent: 0.75 * size,
        descent: 0.25 * size,
        ..Default::default()
    };
    for p in parts {
        let x = out.width;
        match p {
            Piece::Formula(s) => out.add(layout(s, size), x, 0.0),
            Piece::Text(s) => {
                let mut x = x;
                for c in s.chars() {
                    if !c.is_whitespace() {
                        out.push(Draw::Glyph { c, x, y: 0.0, size });
                    }
                    x += size * glyph(if c.is_whitespace() { ' ' } else { c }).advance;
                }
                out.width = x;
            }
        }
    }
    // El cursor solo hace falta al editar.
    out.carets.clear();
    out
}

pub fn layout(s: &Seq, size: f32) -> Layout {
    let mut b = Builder {
        path: Vec::new(),
        complex: is_complex(s),
    };
    b.seq(s, size, false)
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Ord,
    Bin,
    Rel,
    Punct,
    Word,
    /// Última letra de una palabra: la separa de lo que sigue.
    Tail,
    Open,
}

/// Sitio de una letra dentro de una palabra.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    None,
    First,
    Middle,
    Last,
}

struct Builder {
    path: Vec<(usize, usize)>,
    /// Fila `complex:`.
    complex: bool,
}

const MIN: f32 = 8.5;

fn script(size: f32) -> f32 {
    (size * 0.72).max(MIN.min(size))
}

impl Builder {
    fn child(&mut self, i: usize, k: usize, s: &Seq, size: f32, tight: bool) -> Layout {
        self.path.push((i, k));
        let l = self.seq(s, size, tight);
        self.path.pop();
        l
    }

    fn seq(&mut self, s: &Seq, size: f32, tight: bool) -> Layout {
        let mut out = Layout {
            // Altura mínima de una línea.
            ascent: 0.72 * size,
            descent: 0.22 * size,
            ..Default::default()
        };
        if s.is_empty() {
            let w = 0.5 * size;
            out.width = w + 0.1 * size;
            out.push(Draw::Hole {
                x: 0.05 * size,
                y: -0.66 * size,
                w,
                h: 0.78 * size,
            });
            out.carets.push(Caret {
                at: Cursor {
                    path: self.path.clone(),
                    pos: 0,
                },
                x: 0.05 * size + 0.5 * w,
                top: -0.74 * size,
                bottom: 0.2 * size,
            });
            return out;
        }
        let words = upright(s, self.complex);
        let mut x = 0.0;
        let mut prev: Option<Class> = None;
        // Altura de lo que lleva el exponente o el subíndice.
        let (mut base_top, mut base_bottom) = (0.0f32, 0.0f32);
        // Un subíndice y un exponente seguidos van uno sobre otro.
        let mut script_from: Option<(f32, bool)> = None;
        for (i, n) in s.iter().enumerate() {
            let class = class_of(s, i, &words);
            let class = match (class, prev) {
                // Un signo al principio o tras otro es unario.
                (Class::Bin, None | Some(Class::Bin | Class::Rel | Class::Punct)) => Class::Ord,
                (c, _) => c,
            };
            let gap = match (prev, class) {
                _ if tight => 0.0,
                (None, _) => 0.0,
                (_, Class::Rel) | (Some(Class::Rel), _) => 0.27,
                (_, Class::Bin) | (Some(Class::Bin), _) => 0.21,
                (Some(Class::Punct), _) => 0.18,
                (Some(Class::Tail), Class::Ord | Class::Word) => 0.15,
                (Some(Class::Ord | Class::Open), Class::Word) => 0.14,
                _ => 0.0,
            } * size;
            let is_script = matches!(n, Node::Sup(_) | Node::Sub(_));
            // El cursor va en medio del espacio, no pegado al signo siguiente.
            out.carets.push(Caret {
                at: Cursor {
                    path: self.path.clone(),
                    pos: i,
                },
                x: x + 0.5 * gap,
                top: -0.76 * size,
                bottom: 0.22 * size,
            });
            x += gap;
            if !is_script {
                script_from = None;
            }
            let mut b = match n {
                Node::Sup(e) | Node::Sub(e) => {
                    let sup = matches!(n, Node::Sup(_));
                    let c = constants();
                    let small = script(size);
                    let l = self.child(i, 0, e, small, true);
                    let y = if sup {
                        let up = (c.sup_up * size).max(base_top - 0.32 * size);
                        -(up.max(l.descent + 0.22 * size))
                    } else {
                        (c.sub_down * size)
                            .max(base_bottom + 0.12 * size)
                            .max(l.ascent - 0.48 * size)
                    };
                    let from = match script_from {
                        Some((at, was)) if was != sup => at,
                        _ => x,
                    };
                    script_from = Some((from, sup));
                    let w = l.width;
                    let end = (from + w + 0.04 * size).max(x);
                    out.add(l, from + 0.02 * size, y);
                    x = end;
                    // Tras `sin²` sigue siendo el nombre de una función.
                    if !(i > 0 && words[i - 1] != Part::None) {
                        prev = Some(Class::Ord);
                    }
                    continue;
                }
                n => self.node(i, n, size, tight, words[i] != Part::None),
            };
            if let (Node::Char(' '), false) = (n, tight) {
                b.width = 0.22 * size;
            }
            (base_top, base_bottom) = (0.0, 0.0);
            if !matches!(n, Node::Char(_)) {
                (base_top, base_bottom) = (b.ascent, b.descent);
            }
            let w = b.width;
            out.add(b, x, 0.0);
            x += w;
            prev = Some(class);
        }
        out.carets.push(Caret {
            at: Cursor {
                path: self.path.clone(),
                pos: s.len(),
            },
            x,
            top: -0.76 * size,
            bottom: 0.22 * size,
        });
        out.width = out.width.max(x);
        out
    }

    fn node(&mut self, i: usize, n: &Node, size: f32, tight: bool, word: bool) -> Layout {
        let c = constants();
        let mut out = Layout::default();
        match n {
            Node::Char(ch) => {
                let shown = match ch {
                    ch if word => *ch,
                    '.' | ',' => *ch,
                    ch => italic(*ch),
                };
                let g = glyph(shown);
                // Las cursivas inclinadas invaden el espacio siguiente.
                let lean = (g.right - g.advance).clamp(0.0, 0.12);
                out.width = (g.advance + lean) * size;
                out.ascent = g.top * size;
                out.descent = -g.bottom * size;
                out.push(Draw::Glyph {
                    c: shown,
                    x: 0.0,
                    y: 0.0,
                    size,
                });
            }
            Node::Frac(a, b) => {
                let inner = (size * if tight { 0.9 } else { 0.88 }).max(MIN.min(size));
                let (a, b) = (
                    self.child(i, 0, a, inner, tight),
                    self.child(i, 1, b, inner, tight),
                );
                let pad = 0.12 * size;
                let w = a.width.max(b.width) + 2.0 * pad;
                let axis = c.axis * size;
                let gap = (c.num_gap * size).max(1.5);
                let (ax, bx) = (0.5 * (w - a.width), 0.5 * (w - b.width));
                let (ay, by) = (-axis - gap - a.descent, -axis + gap + b.ascent);
                out.add(a, ax, ay);
                out.add(b, bx, by);
                out.push(Draw::Stroke {
                    points: vec![[0.04 * size, -axis], [w - 0.04 * size, -axis]],
                    width: (c.rule * size).max(1.0),
                });
                out.width = w;
            }
            Node::Sqrt(a) => {
                let a = self.child(i, 0, a, size, tight);
                out = radical(a, None, size);
            }
            Node::Root(k, a) => {
                let k = self.child(i, 0, k, script(size) * 0.85, true);
                let a = self.child(i, 1, a, size, tight);
                out = radical(a, Some(k), size);
            }
            Node::Group {
                delim,
                body,
                closed,
            } => {
                let a = self.child(i, 0, body, size, tight);
                let (up, down) = (a.ascent, a.descent);
                let (l, lw) = delimiter(*delim, true, up, down, size);
                let (r, rw) = delimiter(*delim, false, up, down, size);
                let w = a.width;
                out.add(l, 0.0, 0.0);
                out.add(a, lw, 0.0);
                let from = out.items.len();
                out.add(r, lw + w, 0.0);
                if !closed {
                    out.items[from..].iter_mut().for_each(|x| x.ghost = true);
                }
                out.width = lw + w + rw;
            }
            Node::Matrix { cells, cols, .. } => {
                let inner = size * if cells.len() > 1 { 0.94 } else { 1.0 };
                let cells: Vec<Layout> = cells
                    .iter()
                    .enumerate()
                    .map(|(k, s)| self.child(i, k, s, inner, tight))
                    .collect();
                let rows = cells.len() / cols;
                let widths: Vec<f32> = (0..*cols)
                    .map(|c| {
                        let col = cells.iter().skip(c).step_by(*cols);
                        col.map(|l| l.width).fold(0.0, f32::max)
                    })
                    .collect();
                let gap = 0.75 * size;
                let lead = 0.18 * size;
                let heights: Vec<(f32, f32)> = (0..rows)
                    .map(|r| {
                        let row = &cells[r * cols..(r + 1) * cols];
                        row.iter().fold((0.0f32, 0.0f32), |h, l| {
                            (h.0.max(l.ascent), h.1.max(l.descent))
                        })
                    })
                    .collect();
                let total: f32 = heights.iter().map(|h| h.0 + h.1).sum::<f32>()
                    + lead * (rows.max(1) - 1) as f32;
                let axis = c.axis * size;
                let pad = 0.3 * size;
                let mut y = -axis - 0.5 * total;
                let mut it = cells.into_iter();
                for h in &heights {
                    y += h.0;
                    let mut x = pad;
                    for w in &widths {
                        if let Some(l) = it.next() {
                            let dx = 0.5 * (w - l.width);
                            out.add(l, x + dx, y);
                        }
                        x += w + gap;
                    }
                    y += h.1 + lead;
                }
                let w = widths.iter().sum::<f32>() + gap * (cols - 1) as f32 + 2.0 * pad;
                let (t, b) = (
                    -axis - 0.5 * total - 0.06 * size,
                    -axis + 0.5 * total + 0.06 * size,
                );
                let lip = 0.14 * size;
                let edge = 0.08 * size;
                for (x, d) in [(edge, lip), (w - edge, -lip)] {
                    out.push(Draw::Stroke {
                        points: vec![[x + d, t], [x, t], [x, b], [x + d, b]],
                        width: (0.055 * size).max(1.0),
                    });
                }
                out.width = w;
                out.ascent = out.ascent.max(-t);
                out.descent = out.descent.max(b);
            }
            Node::Sup(_) | Node::Sub(_) => {}
        }
        out
    }
}

/// Letras que forman parte del nombre de una función: van rectas.
fn upright(s: &Seq, complex: bool) -> Vec<Part> {
    let mut out = vec![Part::None; s.len()];
    let mut i = 0;
    while i < s.len() {
        let mut j = i;
        while j < s.len() && s[j].char().is_some_and(is_letter) {
            j += 1;
        }
        if j == i {
            i += 1;
            continue;
        }
        let run: Vec<char> = s[i..j].iter().filter_map(Node::char).collect();
        let mut mark = |a: usize, b: usize| {
            out[i + a..i + b].fill(Part::Middle);
            out[i + a] = Part::First;
            out[i + b - 1] = Part::Last;
        };
        let w: String = run.iter().collect();
        if complex && complex_words().any(|c| c == w) {
            mark(0, run.len());
            i = j;
            continue;
        }
        for (a, b) in split_words(&run) {
            let w: String = run[a..b].iter().collect();
            let head = matches!(w.as_str(), "map" | "complex" | "pde" | "for");
            if b - a > 1 && (is_function(&w) || head) {
                mark(a, b);
            }
        }
        i = j;
    }
    out
}

fn class_of(s: &Seq, i: usize, words: &[Part]) -> Class {
    match &s[i] {
        Node::Char(c) => match c {
            '+' | '−' | '·' => Class::Bin,
            '=' | '~' | '<' | '>' | '≤' | '≥' | '≠' | '→' => Class::Rel,
            ',' | ';' | ':' => Class::Punct,
            _ if words[i] != Part::None => match words[i] {
                Part::First => Class::Word,
                Part::Last => Class::Tail,
                _ => Class::Open,
            },
            _ => Class::Ord,
        },
        Node::Group {
            delim: Delim::Paren,
            ..
        } => Class::Open,
        _ => Class::Ord,
    }
}

/// Paréntesis, llave o barra con la altura del contenido.
fn delimiter(d: Delim, left: bool, up: f32, down: f32, size: f32) -> (Layout, f32) {
    let mut out = Layout::default();
    let c = constants();
    let axis = c.axis * size;
    // Simétrico respecto al eje, como en una fórmula impresa.
    let half = (up - axis).max(down + axis).max(0.5 * size) + 0.02 * size;
    let ch = match (d, left) {
        (Delim::Paren, true) => '(',
        (Delim::Paren, false) => ')',
        (Delim::Brace, true) => '{',
        (Delim::Brace, false) => '}',
        (Delim::Bar, _) => '|',
        (Delim::Bracket, true) => '[',
        (Delim::Bracket, false) => ']',
    };
    if half <= 0.62 * size && d != Delim::Bar {
        let g = glyph(ch);
        let pad = if d == Delim::Brace { 0.05 * size } else { 0.0 };
        out.push(Draw::Glyph {
            c: ch,
            x: pad,
            y: 0.0,
            size,
        });
        out.ascent = g.top * size;
        out.descent = -g.bottom * size;
        out.width = g.advance * size + 2.0 * pad;
        let w = out.width;
        return (out, w);
    }
    let (t, b) = (-axis - half, -axis + half);
    let width = (0.06 * size).max(1.0);
    let flip = |x: f32, w: f32| if left { x } else { w - x };
    let w;
    let points: Vec<[f32; 2]> = match d {
        Delim::Bar => {
            w = 0.3 * size;
            vec![[0.5 * w, t], [0.5 * w, b]]
        }
        Delim::Bracket => {
            w = 0.36 * size;
            let (x, e) = (0.12 * size, 0.3 * size);
            [[e, t], [x, t], [x, b], [e, b]]
                .map(|p| [flip(p[0], w), p[1]])
                .to_vec()
        }
        Delim::Paren => {
            let sag = (0.2 * size + 0.05 * half).min(0.4 * size);
            w = sag + 0.16 * size;
            (0..=20)
                .map(|k| {
                    let u = k as f32 / 10.0 - 1.0;
                    [flip(0.1 * size + sag * u * u, w), -axis + half * u]
                })
                .collect()
        }
        Delim::Brace => {
            w = 0.5 * size;
            // Media llave: dos cuartos de vuelta unidos por una recta.
            let r = 0.18 * size;
            let arc = |cx: f32, cy: f32, from: f32| {
                (0..=6).map(move |k| {
                    let a = from + k as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
                    [cx + r * a.cos(), cy + r * a.sin()]
                })
            };
            use std::f32::consts::{FRAC_PI_2, PI};
            let (x, m) = (0.08 * size, -axis);
            let mut v: Vec<[f32; 2]> = arc(x + 2.0 * r, t + r, PI).collect();
            v.reverse();
            v.extend(arc(x, m - r, 0.0));
            let mut low: Vec<[f32; 2]> = arc(x, m + r, 3.0 * FRAC_PI_2).collect();
            v.append(&mut low);
            let mut end: Vec<[f32; 2]> = arc(x + 2.0 * r, b - r, FRAC_PI_2).collect();
            end.reverse();
            v.extend(end);
            v.into_iter().map(|p| [flip(p[0], w), p[1]]).collect()
        }
    };
    out.push(Draw::Stroke { points, width });
    out.width = w;
    out.ascent = -t;
    out.descent = b;
    (out, w)
}

/// Signo radical con el índice opcional.
fn radical(a: Layout, index: Option<Layout>, size: f32) -> Layout {
    let c = constants();
    let mut out = Layout::default();
    let rule = (c.radical_rule * size).max(1.0);
    let gap = c.radical_gap * size + 0.04 * size;
    let top = -a.ascent - gap - 0.5 * rule;
    let bottom = a.descent.max(0.1 * size);
    let h = bottom - top;
    // El índice empuja el radical hacia la derecha.
    let mut x = 0.05 * size;
    if let Some(k) = index {
        let y = bottom - 0.52 * h - k.descent;
        let w = k.width;
        out.add(k, x, y);
        x += (w - 0.22 * size).max(0.0);
    }
    let hook = bottom - (0.42 * h).min(0.55 * size);
    let (x1, x2, x3) = (x + 0.12 * size, x + 0.3 * size, x + 0.52 * size);
    let w = a.width;
    out.push(Draw::Stroke {
        points: vec![[x, hook + 0.05 * size], [x1, hook]],
        width: rule,
    });
    out.push(Draw::Stroke {
        points: vec![[x1, hook], [x2, bottom]],
        width: rule * 1.9,
    });
    out.push(Draw::Stroke {
        points: vec![[x2, bottom], [x3, top], [x3 + w + 0.1 * size, top]],
        width: rule,
    });
    out.add(a, x3 + 0.05 * size, 0.0);
    out.ascent = out.ascent.max(-top + rule);
    out.descent = out.descent.max(bottom);
    out.width = x3 + w + 0.14 * size;
    out
}
