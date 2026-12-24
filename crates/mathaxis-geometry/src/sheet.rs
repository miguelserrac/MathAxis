//! Cortes de una superficie paramétrica con rectas y con otras superficies.
//! Se buscan en las variables de la superficie y se afinan hasta la precisión
//! de los números.

use crate::{
    figure::is_finite,
    mesh::{cross, dot, sub},
    surface::SurfaceProgram,
};
use mathaxis_core::{
    program::{Bound, Evaluator},
    Msg,
};
use std::collections::{BTreeMap, HashMap};

type P2 = [f64; 2];
type P3 = [f64; 3];
type Range3 = [[f64; 2]; 3];

/// Celdas por lado con las que se busca.
const CELLS: usize = 160;
const COARSE: usize = 72;

pub struct Sheet<'a> {
    bound: Bound<'a>,
    outs: usize,
    dom: [P2; 2],
}

fn len(a: P3) -> f64 {
    dot(a, a).sqrt()
}

fn along(p: P2, q: P2, t: f64) -> P2 {
    [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]
}

impl<'a> Sheet<'a> {
    pub fn new(
        p: &'a SurfaceProgram,
        zone: &Range3,
        own: &BTreeMap<String, P2>,
        value: &dyn Fn(&str) -> Option<f64>,
    ) -> Result<Sheet<'a>, Msg> {
        Ok(Sheet {
            dom: p.domain(zone, own, value)?,
            outs: p.prog.outs.len(),
            bound: p.prog.bind(value),
        })
    }

    fn at(&self, ev: &mut Evaluator, q: P2) -> P3 {
        let mut o = [f64::NAN; 16];
        ev.eval(&q, &mut o[..self.outs]);
        [o[0], o[1], o[2]]
    }

    /// Vectores tangentes, por diferencias.
    fn tangents(&self, ev: &mut Evaluator, q: P2) -> [P3; 2] {
        [0, 1].map(|k| {
            let h = 1e-6 * (self.dom[k][1] - self.dom[k][0]);
            let (mut a, mut b) = (q, q);
            a[k] += h;
            b[k] -= h;
            let d = sub(self.at(ev, a), self.at(ev, b));
            d.map(|x| x / (2.0 * h))
        })
    }

    /// Nudos de `n × n` celdas y su lugar en el espacio.
    fn nodes(&self, n: usize) -> (Vec<P2>, Vec<P3>) {
        let mut ev = self.bound.evaluator();
        let w = |k: usize, i: usize| {
            let [a, b] = self.dom[k];
            a + (b - a) * i as f64 / n as f64
        };
        let q: Vec<P2> = (0..=n)
            .flat_map(|j| (0..=n).map(move |i| [i, j]))
            .map(|[i, j]| [w(0, i), w(1, j)])
            .collect();
        let p = q.iter().map(|q| self.at(&mut ev, *q)).collect();
        (q, p)
    }

    /// Zona que ocupa.
    pub fn extent(&self) -> Option<Range3> {
        if self.dom.iter().flatten().any(|x| !x.is_finite()) {
            return None;
        }
        let mut r = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
        for p in self.nodes(48).1.iter().filter(|p| is_finite(p)) {
            for k in 0..3 {
                r[k] = [r[k][0].min(p[k]), r[k][1].max(p[k])];
            }
        }
        (r[0][0] <= r[0][1]).then_some(r)
    }

    /// Tramos donde se anula `level`, una distancia con signo.
    pub fn cut(
        &self,
        level: &mut dyn FnMut(P3) -> f64,
        margin: &dyn Fn(P3) -> f64,
        size: f64,
        out: &mut Vec<[P3; 2]>,
    ) {
        let mut ev = self.bound.evaluator();
        let (q, p) = self.nodes(CELLS);
        // El corte puede caer justo en el borde del dominio, donde el nivel es
        // cero sin cambiar de signo: un desplazamiento ínfimo lo mete dentro.
        let shift = 1e-11 * size;
        let mut level = |p: P3| level(p) - shift;
        let y: Vec<f64> = p.iter().map(|p| level(*p)).collect();
        let mut done: HashMap<(u32, u32), Option<P2>> = HashMap::new();
        for t in triangles(CELLS) {
            let v = t.map(|i| y[i as usize]);
            let up = v.map(|x| x >= 0.0);
            if v.iter().any(|x| !x.is_finite()) || up[0] == up[1] && up[1] == up[2] {
                continue;
            }
            let mut ends = Vec::new();
            for k in 0..3 {
                let (i, j) = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]));
                if (y[i as usize] >= 0.0) == (y[j as usize] >= 0.0) {
                    continue;
                }
                let root = done.entry((i, j)).or_insert_with(|| {
                    let (a, b) = (q[i as usize], q[j as usize]);
                    let (mut lo, mut hi) = (0.0, 1.0);
                    let up = y[i as usize] >= 0.0;
                    for _ in 0..52 {
                        let m = 0.5 * (lo + hi);
                        if (level(self.at(&mut ev, along(a, b, m))) >= 0.0) == up {
                            lo = m;
                        } else {
                            hi = m;
                        }
                    }
                    let x = along(a, b, 0.5 * (lo + hi));
                    // Un salto cambia de signo sin pasar por el cero.
                    (level(self.at(&mut ev, x)).abs() < 1e-7 * size).then_some(x)
                });
                ends.extend(*root);
            }
            if let [a, b] = ends[..] {
                self.keep(&mut ev, a, b, margin, size, out);
            }
        }
    }

    /// Parte de un tramo donde vale la otra superficie.
    fn keep(
        &self,
        ev: &mut Evaluator,
        a: P2,
        b: P2,
        margin: &dyn Fn(P3) -> f64,
        size: f64,
        out: &mut Vec<[P3; 2]>,
    ) {
        const N: usize = 6;
        let mut at = |t: f64| self.at(ev, along(a, b, t));
        let ok = |p: P3| margin(p) >= -1e-9 * size;
        let mut from = ok(at(0.0)).then_some(0.0);
        for i in 1..=N {
            let (s, t) = ((i - 1) as f64 / N as f64, i as f64 / N as f64);
            let inside = ok(at(t));
            if inside == from.is_some() {
                continue;
            }
            let (mut yes, mut no) = if inside { (t, s) } else { (s, t) };
            for _ in 0..50 {
                let m = 0.5 * (yes + no);
                if ok(at(m)) {
                    yes = m;
                } else {
                    no = m;
                }
            }
            match from {
                Some(f) => {
                    out.push([at(f), at(yes)]);
                    from = None;
                }
                None => from = Some(yes),
            }
        }
        if let Some(f) = from {
            out.push([at(f), at(1.0)]);
        }
    }

    /// Cortes con la recta `p + t d`, como valores de `t`.
    pub fn pierce(&self, p: P3, d: P3, [lo, hi]: [f64; 2]) -> Vec<f64> {
        let mut ev = self.bound.evaluator();
        let (q, x) = self.nodes(COARSE);
        let mut out = Vec::new();
        for t in triangles(COARSE) {
            let v = t.map(|i| x[i as usize]);
            let Some((mut s, w)) = meet(p, d, &v, 1e-6) else {
                continue;
            };
            let mut uv = blend(&t.map(|i| q[i as usize]), w);
            for _ in 0..20 {
                let f = sub(
                    self.at(&mut ev, uv),
                    std::array::from_fn(|k| p[k] + s * d[k]),
                );
                let [a, b] = self.tangents(&mut ev, uv);
                let c = d.map(|x| -x);
                let det = dot(a, cross(b, c));
                if det == 0.0 || !det.is_finite() {
                    break;
                }
                uv[0] -= dot(f, cross(b, c)) / det;
                uv[1] -= dot(a, cross(f, c)) / det;
                let step = dot(a, cross(b, f)) / det;
                s -= step;
                if step.abs() <= 1e-15 * (1.0 + s.abs()) {
                    break;
                }
            }
            let miss = sub(
                self.at(&mut ev, uv),
                std::array::from_fn(|k| p[k] + s * d[k]),
            );
            let e = 1e-9 * (1.0 + len(p));
            let inside = (0..2).all(|k| {
                let [a, b] = self.dom[k];
                let e = 1e-9 * (b - a);
                uv[k] >= a - e && uv[k] <= b + e
            });
            if len(miss) < e && inside && s >= lo - 1e-12 && s <= hi + 1e-12 {
                out.push(s);
            }
        }
        out
    }

    /// Tramos comunes con otra superficie paramétrica.
    pub fn common(&self, o: &Sheet, size: f64, out: &mut Vec<[P3; 2]>) {
        // Con otro número de celdas no coinciden los nudos de las dos mallas.
        const OTHER: usize = COARSE + 5;
        let ((qa, pa), (qb, pb)) = (self.nodes(COARSE), o.nodes(OTHER));
        let (ta, tb) = (triangles(COARSE), triangles(OTHER));
        let finite = |t: &[u32; 3], p: &[P3]| t.iter().all(|i| is_finite(&p[*i as usize]));
        let ta: Vec<[u32; 3]> = ta.filter(|t| finite(t, &pa)).collect();
        let tb: Vec<[u32; 3]> = tb.filter(|t| finite(t, &pb)).collect();
        let boxed = |t: &[u32; 3], p: &[P3]| -> Range3 {
            std::array::from_fn(|k| {
                let v = t.map(|i| p[i as usize][k]);
                [v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2])]
            })
        };
        let cell = size / 48.0;
        let key = |x: f64| (x / cell).floor() as i32;
        // Un triángulo enorme, junto a un polo, no puede ocupar toda la tabla.
        let span = |r: &Range3| {
            let n = r.map(|r| [key(r[0]), key(r[1])]);
            let total: i64 = n
                .iter()
                .map(|n| i64::from(n[1]) - i64::from(n[0]) + 1)
                .product();
            (total <= 4096).then_some(n)
        };
        let each = |n: [[i32; 2]; 3]| {
            let [x, y, z] = n.map(|n| n[0]..=n[1]);
            x.flat_map(move |i| {
                let z = z.clone();
                y.clone()
                    .flat_map(move |j| z.clone().map(move |k| [i, j, k]))
            })
        };
        let mut table: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (i, t) in tb.iter().enumerate() {
            for c in span(&boxed(t, &pb)).into_iter().flat_map(each) {
                table.entry(c).or_default().push(i as u32);
            }
        }
        let (mut ea, mut eb) = (self.bound.evaluator(), o.bound.evaluator());
        // Raíz de cada lado de una malla con cada triángulo de la otra.
        let mut done: HashMap<(bool, u32, u32, u32), Option<P3>> = HashMap::new();
        for (i, t) in ta.iter().enumerate() {
            let r = boxed(t, &pa);
            let mut near: Vec<u32> = span(&r)
                .into_iter()
                .flat_map(each)
                .filter_map(|c| table.get(&c))
                .flatten()
                .copied()
                .collect();
            near.sort_unstable();
            near.dedup();
            for j in near {
                let s = &tb[j as usize];
                let w = boxed(s, &pb);
                if (0..3).any(|k| r[k][1] < w[k][0] || w[k][1] < r[k][0]) {
                    continue;
                }
                let mut ends: Vec<P3> = Vec::new();
                for (first, edge, face, k) in [(true, t, s, j), (false, s, t, i as u32)] {
                    let (pe, qe) = if first { (&pa, &qa) } else { (&pb, &qb) };
                    let (pf, qf) = if first { (&pb, &qb) } else { (&pa, &qa) };
                    for n in 0..3 {
                        let (a, b) = (edge[n], edge[(n + 1) % 3]);
                        let (a, b) = (a.min(b), a.max(b));
                        let root = done.entry((first, a, b, k)).or_insert_with(|| {
                            let (p, q) = (pe[a as usize], pe[b as usize]);
                            let v = face.map(|i| pf[i as usize]);
                            let (t, w) = meet(p, sub(q, p), &v, 1e-9)?;
                            if !(-1e-9..=1.0 + 1e-9).contains(&t) {
                                return None;
                            }
                            let x = along(qe[a as usize], qe[b as usize], t);
                            let y = blend(&face.map(|i| qf[i as usize]), w);
                            let (x, y) = if first { (x, y) } else { (y, x) };
                            self.polish(o, &mut ea, &mut eb, x, y, size)
                        });
                        ends.extend(*root);
                    }
                }
                // Los dos puntos más separados, si alguno se repite.
                let mut best = (1e-12 * size, None);
                for (k, p) in ends.iter().enumerate() {
                    for q in &ends[..k] {
                        let l = len(sub(*p, *q));
                        if l > best.0 {
                            best = (l, Some([*q, *p]));
                        }
                    }
                }
                out.extend(best.1);
            }
        }
    }

    /// Punto común a las dos superficies más próximo a dos lugares de ellas.
    fn polish(
        &self,
        o: &Sheet,
        ea: &mut Evaluator,
        eb: &mut Evaluator,
        mut x: P2,
        mut y: P2,
        size: f64,
    ) -> Option<P3> {
        let start = self.at(ea, x);
        let wide = |s: &Sheet, k: usize| s.dom[k][1] - s.dom[k][0];
        for _ in 0..12 {
            let f = sub(self.at(ea, x), o.at(eb, y));
            if len(f) < 1e-14 * size {
                break;
            }
            // Columnas de la jacobiana, con cada variable medida en su intervalo.
            let [a, b] = self.tangents(ea, x);
            let [c, d] = o.tangents(eb, y);
            let j = [
                a.map(|v| v * wide(self, 0)),
                b.map(|v| v * wide(self, 1)),
                c.map(|v| -v * wide(o, 0)),
                d.map(|v| -v * wide(o, 1)),
            ];
            // El paso más corto: d = -Jᵀ (J Jᵀ)⁻¹ f.
            let m: [P3; 3] = std::array::from_fn(|r| {
                std::array::from_fn(|c| j.iter().map(|v| v[r] * v[c]).sum())
            });
            let det = dot(m[0], cross(m[1], m[2]));
            if !(det.abs() > 1e-300) {
                break;
            }
            let l = [
                dot(f, cross(m[1], m[2])) / det,
                dot(m[0], cross(f, m[2])) / det,
                dot(m[0], cross(m[1], f)) / det,
            ];
            let s = j.map(|v| -dot(v, l));
            x = [x[0] + s[0] * wide(self, 0), x[1] + s[1] * wide(self, 1)];
            y = [y[0] + s[2] * wide(o, 0), y[1] + s[3] * wide(o, 1)];
        }
        let p = self.at(ea, x);
        let ok = is_finite(&p)
            && len(sub(p, o.at(eb, y))) < 1e-7 * size
            && len(sub(p, start)) < 0.05 * size;
        ok.then_some(p)
    }
}

/// Triángulos de una red de `n × n` celdas.
fn triangles(n: usize) -> impl Iterator<Item = [u32; 3]> {
    let id = move |i: usize, j: usize| (j * (n + 1) + i) as u32;
    (0..n * n).flat_map(move |k| {
        let (i, j) = (k % n, k / n);
        let [a, b, c, d] = [id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)];
        [[a, b, c], [a, c, d]]
    })
}

fn blend(q: &[P2; 3], w: P3) -> P2 {
    std::array::from_fn(|k| (0..3).map(|i| w[i] * q[i][k]).sum())
}

/// Corte de `p + t d` con un triángulo: `t` y los pesos de sus vértices.
fn meet(p: P3, d: P3, v: &[P3; 3], slack: f64) -> Option<(f64, P3)> {
    let (a, b) = (sub(v[1], v[0]), sub(v[2], v[0]));
    let n = cross(d, b);
    let det = dot(a, n);
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let w = sub(p, v[0]);
    let s = dot(w, n) / det;
    let m = cross(w, a);
    let r = dot(d, m) / det;
    let in_ = s >= -slack && r >= -slack && s + r <= 1.0 + slack;
    in_.then(|| (dot(b, m) / det, [1.0 - s - r, s, r]))
}
