//! Puntos que se arrastran: qué números de una fila o qué parámetros hay que
//! cambiar para llevar un punto adonde se pide.

use crate::{
    document::{Command, Document, Param, ParamPatch, RowType},
    expr::{sym, Expr, OpKind, Sym},
    geo::Geo,
    lexer::{lex, Tok},
    model::{Kind, Model},
    num::fmt_sig,
    parser::{parse_row, RowAst},
    program::{Evaluator, Program},
};

/// Número que se puede cambiar.
#[derive(Clone, Debug, PartialEq)]
enum Slot {
    /// Escrito en la fila: caracteres que ocupa.
    Literal {
        from: usize,
        to: usize,
    },
    Param(Sym),
}

#[derive(Clone, Debug, PartialEq)]
struct Knob {
    slot: Slot,
    name: Sym,
    value: f64,
    /// Intervalo admitido, si lo hay.
    range: Option<[f64; 2]>,
    /// Da vueltas: al pasar del final vuelve al principio.
    turns: bool,
}

/// Punto con los números de los que depende.
#[derive(Clone, Debug)]
pub struct Handle {
    pub row: usize,
    pub dim: usize,
    id: String,
    input: String,
    knobs: Vec<Knob>,
    prog: Program,
    /// Valor de los parámetros que no cambian.
    fixed: Vec<f64>,
}

/// Adónde se lleva el punto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// En el plano, o a un lugar exacto del espacio.
    At([f64; 3]),
    /// Lo más cerca posible de la recta que pasa bajo el cursor.
    Ray { from: [f64; 3], dir: [f64; 3] },
}

impl Handle {
    /// La fila `i` como punto que se puede mover, si lo es.
    pub fn of(m: &Model, doc: &Document, i: usize) -> Option<Handle> {
        let (r, row) = (m.rows.get(i)?, doc.expressions.get(i)?);
        let Kind::Point(at) = &r.kind else {
            return None;
        };
        if row.kind != RowType::Expression || r.error.is_some() || !r.missing.is_empty() {
            return None;
        }
        let rhs = match parse_row(&row.input, &m.ctx).ok()? {
            RowAst::Expr(e, v) | RowAst::Eq(Expr::Var(_), e, v) if v.is_empty() => e,
            _ => return None,
        };
        // Lo que mueve el punto: sus coordenadas, o su sitio sobre el objeto.
        let driver = match &rhs {
            Expr::Op(OpKind::PointOn, a) => a[1].clone(),
            e => e.clone(),
        };
        let mut names = std::collections::BTreeSet::new();
        m.resolve(&driver).ok()?.collect_vars(&mut names);
        // El tiempo no se arrastra.
        names.retain(|n| doc.param(n).is_some() && &**n != "t");
        // Si depende de parámetros, los números escritos son fijos: `(0, 0, c)`
        // se mueve por su eje.
        let spots = if names.is_empty() {
            literals(&row.input, &rhs)?
        } else {
            vec![None; 3]
        };
        let mut knobs: Vec<Knob> = Vec::new();
        let mut hole = |k: usize, range, turns| -> Option<Expr> {
            let (from, to, value) = spots[k]?;
            let name = sym(&format!("𝑡{k}"));
            knobs.push(Knob {
                slot: Slot::Literal { from, to },
                name: name.clone(),
                value,
                range,
                turns,
            });
            Some(Expr::Var(name))
        };
        let open = match &rhs {
            Expr::Tuple(v) => {
                let v = v.iter().enumerate();
                Expr::Tuple(
                    v.map(|(k, e)| hole(k, None, false).unwrap_or_else(|| e.clone()))
                        .collect(),
                )
            }
            Expr::Op(OpKind::PointOn, a) => {
                let on = m.figure(&a[0]).ok()?;
                let r = crate::geo::run(&on).map(|x| x as f64);
                let ends = !matches!(on, Geo::Line { .. } | Geo::Graph { .. });
                let whole = match &on {
                    Geo::Line { span, .. } => Some(span.range()),
                    Geo::Graph { .. } => None,
                    _ => Some(r),
                };
                let t = hole(1, whole, ends).unwrap_or_else(|| a[1].clone());
                Expr::Op(OpKind::PointOn, vec![a[0].clone(), t])
            }
            e => e.clone(),
        };
        let comps = match m.resolve(&open).ok()? {
            Expr::Tuple(v) if v.len() == at.len() => v,
            _ => return None,
        };
        for n in names {
            let p = doc.param(&n)?;
            knobs.push(Knob {
                slot: Slot::Param(n.clone()),
                range: Some([p.min, p.max]),
                value: p.value,
                name: n,
                turns: false,
            });
        }
        if knobs.is_empty() || knobs.len() > 8 {
            return None;
        }
        let e: Vec<&Expr> = comps.iter().collect();
        let coords: Vec<&str> = knobs.iter().map(|k| &*k.name).collect();
        let prog = Program::new(&e, &coords).ok()?;
        let fixed = prog
            .params
            .iter()
            .map(|p| doc.value(p).unwrap_or(f64::NAN))
            .collect();
        Some(Handle {
            row: i,
            dim: at.len(),
            id: row.id.clone(),
            input: row.input.clone(),
            knobs,
            prog,
            fixed,
        })
    }

    fn point(&self, ev: &mut Evaluator, q: &[f64]) -> [f64; 3] {
        let mut o = [0.0; 3];
        ev.eval(q, &mut o[..self.dim]);
        o
    }

    fn start(&self) -> Vec<f64> {
        self.knobs.iter().map(|k| k.value).collect()
    }

    /// Sitio actual del punto.
    pub fn at(&self) -> [f64; 3] {
        self.point(&mut Evaluator::new(&self.prog, &self.fixed), &self.start())
    }

    /// Direcciones en las que se puede mover: de 0 a 3.
    pub fn freedom(&self) -> usize {
        let mut ev = Evaluator::new(&self.prog, &self.fixed);
        let mut j = self.slopes(&mut ev, &self.start());
        // Eliminación con pivote sobre las columnas de la jacobiana.
        let top = j.iter().flatten().fold(0.0f64, |a, b| a.max(b.abs()));
        let mut rank = 0;
        for k in 0..3 {
            let Some(p) = (rank..j.len()).max_by(|a, b| j[*a][k].abs().total_cmp(&j[*b][k].abs()))
            else {
                break;
            };
            if j[p][k].abs() <= 1e-7 * top || top == 0.0 {
                continue;
            }
            j.swap(rank, p);
            for r in rank + 1..j.len() {
                let f = j[r][k] / j[rank][k];
                for c in 0..3 {
                    j[r][c] -= f * j[rank][c];
                }
            }
            rank += 1;
        }
        rank
    }

    /// Derivada del punto respecto a cada número.
    fn slopes(&self, ev: &mut Evaluator, q: &[f64]) -> Vec<[f64; 3]> {
        (0..q.len())
            .map(|k| {
                let h = 1e-6 * (1.0 + q[k].abs());
                let mut at = |d: f64| {
                    let mut v = q.to_vec();
                    v[k] += d;
                    self.point(ev, &v)
                };
                let (a, b, c) = (at(h), at(-h), at(0.0));
                std::array::from_fn(|i| match (a[i].is_finite(), b[i].is_finite()) {
                    (true, true) => (a[i] - b[i]) / (2.0 * h),
                    // En el borde del dominio, la derivada por el lado que existe.
                    (true, false) => (a[i] - c[i]) / h,
                    (false, true) => (c[i] - b[i]) / h,
                    _ => 0.0,
                })
            })
            .collect()
    }

    fn limit(&self, k: usize, x: f64) -> f64 {
        let n = &self.knobs[k];
        match n.range {
            Some([a, b]) if n.turns && !(a..=b).contains(&x) => a + (x - a).rem_euclid(b - a),
            Some([a, b]) => x.clamp(a, b),
            None => x,
        }
    }

    /// Sitio al que llega de verdad el punto cuando se pide `goal`.
    pub fn reach(&self, goal: Goal) -> Option<[f64; 3]> {
        let q = self.solve(goal)?;
        let p = self.point(&mut Evaluator::new(&self.prog, &self.fixed), &q);
        p.iter().all(|x| x.is_finite()).then_some(p)
    }

    /// Cambios que acercan el punto a su destino. `unit` es lo que mide un
    /// píxel: los números se escriben con las cifras que se distinguen.
    pub fn drag(&self, doc: &Document, goal: Goal, unit: f64) -> Option<Command> {
        let q = self.solve(goal)?;
        let mut ev = Evaluator::new(&self.prog, &self.fixed);
        let slope = self.slopes(&mut ev, &q);
        let mut input: Vec<char> = self.input.chars().collect();
        let mut list = Vec::new();
        let (mut text, mut moved) = (false, false);
        // De atrás hacia delante para no mover lo que queda por cambiar.
        for (k, n) in self.knobs.iter().enumerate().rev() {
            let m = slope[k].iter().map(|x| x * x).sum::<f64>().sqrt();
            let step = if m > 0.0 { unit / m } else { unit };
            let x = self.limit(k, tidy(q[k], step));
            match &n.slot {
                Slot::Literal { from, to } => {
                    text = true;
                    input.splice(from..to, write(x).chars().collect::<Vec<_>>());
                }
                Slot::Param(name) => {
                    let p = doc.param(name)?;
                    // Un paso elegido por el usuario se respeta.
                    let own = p.step > 0.0 && p.step != Param::new("a").step;
                    let value = if own { p.snap(x) } else { x };
                    moved |= value != p.value;
                    // Van todos, cambien o no: así un arrastre es siempre la
                    // misma orden y se deshace de una vez.
                    list.push(Command::SetParam {
                        name: name.to_string(),
                        patch: ParamPatch {
                            value: Some(value),
                            ..Default::default()
                        },
                    });
                }
            }
        }
        if text {
            let input: String = input.into_iter().collect();
            moved |= input != self.input;
            list.push(Command::Edit {
                id: self.id.clone(),
                input,
            });
        }
        match list.len() {
            _ if !moved => None,
            1 => list.pop(),
            _ => Some(Command::Batch(list)),
        }
    }

    fn solve(&self, goal: Goal) -> Option<Vec<f64>> {
        let mut ev = Evaluator::new(&self.prog, &self.fixed);
        // Lo que falta para llegar: el vector hasta el destino o la separación
        // de la recta.
        let gap = |p: [f64; 3]| -> [f64; 3] {
            match goal {
                Goal::At(g) => std::array::from_fn(|k| p[k] - g[k]),
                Goal::Ray { from, dir } => {
                    let dd: f64 = dir.iter().map(|x| x * x).sum();
                    let t: f64 = (0..3).map(|k| (p[k] - from[k]) * dir[k]).sum::<f64>() / dd;
                    std::array::from_fn(|k| p[k] - from[k] - t * dir[k])
                }
            }
        };
        let far = |g: [f64; 3]| -> f64 {
            let s: f64 = g.iter().map(|x| x * x).sum();
            if s.is_nan() {
                f64::INFINITY
            } else {
                s
            }
        };
        let mut q = self.start();
        if let [k] = &self.knobs[..] {
            // Un solo número: se busca en todo su intervalo, no solo cerca.
            if let Some([a, b]) = k.range.filter(|r| r[0].is_finite() && r[1].is_finite()) {
                let n = 720;
                let h = (b - a) / f64::from(n);
                let mut best = (far(gap(self.point(&mut ev, &q))), q[0]);
                for i in 0..=n {
                    let x = a + h * f64::from(i);
                    let d = far(gap(self.point(&mut ev, &[x])));
                    if d < best.0 {
                        best = (d, x);
                    }
                }
                let (mut lo, mut hi) = ((best.1 - h).max(a), (best.1 + h).min(b));
                for _ in 0..60 {
                    let (u, v) = (lo + 0.382 * (hi - lo), lo + 0.618 * (hi - lo));
                    if far(gap(self.point(&mut ev, &[u]))) < far(gap(self.point(&mut ev, &[v]))) {
                        hi = v;
                    } else {
                        lo = u;
                    }
                }
                let x = 0.5 * (lo + hi);
                let ok = far(gap(self.point(&mut ev, &[x]))) <= best.0;
                return best
                    .0
                    .is_finite()
                    .then(|| vec![if ok { x } else { best.1 }]);
            }
        }
        // Mínimos cuadrados amortiguados desde donde está.
        let mut now = gap(self.point(&mut ev, &q));
        if !far(now).is_finite() {
            return None;
        }
        let mut damp = 0.0;
        for _ in 0..40 {
            let before = far(now);
            let mut j = self.slopes(&mut ev, &q);
            if let Goal::Ray { dir, .. } = goal {
                // Moverse a lo largo de la recta no acerca.
                let dd: f64 = dir.iter().map(|x| x * x).sum();
                for c in &mut j {
                    let t: f64 = (0..3).map(|k| c[k] * dir[k]).sum::<f64>() / dd;
                    for k in 0..3 {
                        c[k] -= t * dir[k];
                    }
                }
            }
            let Some(d) = step(&j, &now, damp) else { break };
            let next: Vec<f64> = q
                .iter()
                .zip(&d)
                .enumerate()
                .map(|(k, (x, d))| self.limit(k, x - d))
                .collect();
            let g = gap(self.point(&mut ev, &next));
            if far(g) < before {
                let done = before - far(g) < 1e-24 * (1.0 + before);
                (q, now) = (next, g);
                damp *= 0.1;
                if done || far(now) < 1e-26 {
                    break;
                }
            } else {
                damp = if damp == 0.0 { 1e-4 } else { damp * 10.0 };
                if damp > 1e8 {
                    break;
                }
            }
        }
        Some(q)
    }
}

/// Paso de menor longitud que reduce `r`: resuelve `(J Jᵀ + λ) y = r` y toma
/// `Jᵀ y`.
fn step(j: &[[f64; 3]], r: &[f64; 3], damp: f64) -> Option<Vec<f64>> {
    let mut a = [[0.0; 4]; 3];
    for i in 0..3 {
        for k in 0..3 {
            a[i][k] = j.iter().map(|c| c[i] * c[k]).sum();
        }
        a[i][3] = r[i];
    }
    let size = (0..3).map(|i| a[i][i]).sum::<f64>();
    if !(size > 0.0) {
        return None;
    }
    for (i, row) in a.iter_mut().enumerate() {
        row[i] += (damp + 1e-13) * size;
    }
    for i in 0..3 {
        let p = (i..3).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs()))?;
        a.swap(i, p);
        for k in 0..3 {
            if k != i {
                let f = a[k][i] / a[i][i];
                for c in i..4 {
                    a[k][c] -= f * a[i][c];
                }
            }
        }
    }
    let y: [f64; 3] = std::array::from_fn(|i| a[i][3] / a[i][i]);
    let d: Vec<f64> = j
        .iter()
        .map(|c| (0..3).map(|k| c[k] * y[k]).sum())
        .collect();
    d.iter().all(|x| x.is_finite()).then_some(d)
}

/// Redondea a la última cifra decimal que cambia algo con el paso `step`.
fn tidy(x: f64, step: f64) -> f64 {
    if !(step > 0.0) || !step.is_finite() {
        return x;
    }
    let digits = (-step.log10()).ceil().clamp(-12.0, 14.0) as i32;
    if digits >= 0 {
        format!("{x:.*}", digits as usize).parse().unwrap_or(x)
    } else {
        let k = 10f64.powi(-digits);
        (x / k).round() * k
    }
}

/// Un número redondeado a lo que se distingue con el paso `unit`.
pub fn number(x: f64, unit: f64) -> String {
    write(tidy(x, unit))
}

/// Número tal como se escribe en una fila.
fn write(x: f64) -> String {
    let s = format!("{}", if x == 0.0 { 0.0 } else { x });
    if s.len() > 15 {
        fmt_sig(x, 10).replace('−', "-")
    } else {
        s
    }
}

type Spot = Option<(usize, usize, f64)>;

/// Números sueltos de una tupla o el último dato de `pointon`: dónde están y lo
/// que valen.
fn literals(input: &str, rhs: &Expr) -> Option<Vec<Spot>> {
    let n = match rhs {
        Expr::Tuple(v) => v.len(),
        Expr::Op(OpKind::PointOn, _) => 2,
        _ => return Some(Vec::new()),
    };
    let t = lex(input).ok()?;
    let head = t
        .iter()
        .position(|t| matches!(t.tok, Tok::Cmp(_)))
        .map_or(0, |i| i + 1);
    let body = &t[head..];
    let open = body.iter().position(|t| t.tok == Tok::LParen)?;
    let mut out: Vec<Spot> = Vec::new();
    let (mut depth, mut from) = (0, open + 1);
    for (i, k) in body.iter().enumerate().skip(open) {
        match k.tok {
            Tok::LParen | Tok::LBracket | Tok::LBrace => depth += 1,
            Tok::RParen | Tok::RBracket | Tok::RBrace => depth -= 1,
            _ => {}
        }
        if (depth == 1 && k.tok == Tok::Comma) || depth == 0 {
            out.push(match &body[from..i] {
                [a] => match &a.tok {
                    Tok::Num(x) => Some((a.pos, a.pos + a.len, x.to_f64())),
                    _ => None,
                },
                [s, a] if s.tok == Tok::Minus => match &a.tok {
                    Tok::Num(x) => Some((s.pos, a.pos + a.len, -x.to_f64())),
                    _ => None,
                },
                _ => None,
            });
            from = i + 1;
        }
        if depth == 0 {
            // Con algo detrás, como `(1, 2) + v`, los números no son el punto.
            return (out.len() == n && i + 1 == body.len()).then_some(out);
        }
    }
    None
}
