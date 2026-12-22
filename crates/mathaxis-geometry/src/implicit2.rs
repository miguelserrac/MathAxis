//! Curvas implícitas, curvas de nivel y regiones del plano.
//!
//! Un árbol cuaternario descarta con intervalos las zonas sin frontera y
//! solo evalúa las celdas que pueden contenerla.

use mathaxis_core::{interval::Interval, program::Bound};
use std::collections::HashMap;

pub type P2 = [f64; 2];

/// Rectángulo `[x₀, x₁] × [y₀, y₁]` dividido en `2^level` celdas por lado.
#[derive(Clone, Copy, Debug)]
pub struct Lattice {
    pub x: [f64; 2],
    pub y: [f64; 2],
    pub level: u32,
}

impl Lattice {
    /// Celdas de unos `size` píxeles en una ventana de `w × h` píxeles.
    pub fn new(x: [f64; 2], y: [f64; 2], pixels: f64, size: f64) -> Lattice {
        let level = (pixels / size).max(1.0).log2().ceil().clamp(4.0, 10.0) as u32;
        Lattice { x, y, level }
    }
    fn n(&self) -> u32 {
        1 << self.level
    }
    fn px(&self, i: u32) -> f64 {
        self.x[0] + (self.x[1] - self.x[0]) * i as f64 / self.n() as f64
    }
    fn py(&self, j: u32) -> f64 {
        self.y[0] + (self.y[1] - self.y[0]) * j as f64 / self.n() as f64
    }
    fn region(&self, i: u32, j: u32, s: u32) -> [Interval; 2] {
        [
            Interval::new(self.px(i), self.px(i + s)),
            Interval::new(self.py(j), self.py(j + s)),
        ]
    }

    /// Celdas mínimas que `keep` no descarta. `keep` recibe la región y
    /// devuelve `false` para eliminarla.
    fn leaves(
        &self,
        keep: &mut dyn FnMut(&[Interval; 2], (u32, u32, u32)) -> bool,
    ) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        let mut stack = vec![(0u32, 0u32, self.n())];
        while let Some((i, j, s)) = stack.pop() {
            if !keep(&self.region(i, j, s), (i, j, s)) {
                continue;
            }
            if s == 1 {
                out.push((i, j));
                continue;
            }
            let h = s / 2;
            stack.extend([(i, j, h), (i + h, j, h), (i, j + h, h), (i + h, j + h, h)]);
        }
        out.sort_unstable();
        out
    }
}

/// Lado de una celda: `(i, j, vertical)`.
type Edge = (u32, u32, bool);

/// Líneas `f = c` para cada nivel. `f` tiene las coordenadas `x` e `y`.
pub fn contours(f: &Bound, lat: &Lattice, levels: &[f64]) -> Vec<Vec<Vec<P2>>> {
    if levels.is_empty() {
        return Vec::new();
    }
    let (lo, hi) = levels
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |a, l| {
            (a.0.min(*l), a.1.max(*l))
        });
    let cells = lat.leaves(&mut |r, _| {
        let v = f.interval(r)[0];
        !v.is_empty()
            && v.lo <= hi
            && v.hi >= lo
            && (levels.len() > 40 || levels.iter().any(|l| v.contains(*l)))
    });
    if cells.is_empty() {
        return vec![Vec::new(); levels.len()];
    }
    // Valores en las esquinas, sin repetir.
    let mut ids: HashMap<(u32, u32), u32> = HashMap::with_capacity(cells.len() * 2);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for &(i, j) in &cells {
        for c in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)] {
            ids.entry(c).or_insert_with(|| {
                xs.push(lat.px(c.0));
                ys.push(lat.py(c.1));
                xs.len() as u32 - 1
            });
        }
    }
    let mut ev = f.evaluator();
    let mut vals = [Vec::new()];
    ev.batch(&[&xs, &ys], &mut vals);
    let vals = &vals[0];
    let at = |c: (u32, u32)| vals[ids[&c] as usize];
    let mut out = Vec::with_capacity(levels.len());
    for &level in levels {
        let mut points: HashMap<Edge, Option<P2>> = HashMap::new();
        let mut links: Vec<(Edge, Edge)> = Vec::new();
        for &(i, j) in &cells {
            let v = [
                at((i, j)) - level,
                at((i + 1, j)) - level,
                at((i + 1, j + 1)) - level,
                at((i, j + 1)) - level,
            ];
            if v.iter().any(|x| x.is_nan()) {
                continue;
            }
            let s = v.map(|x| x >= 0.0);
            // Lados en orden: abajo, derecha, arriba, izquierda.
            let edges: [Edge; 4] = [
                (i, j, false),
                (i + 1, j, true),
                (i, j + 1, false),
                (i, j, true),
            ];
            let cut: Vec<usize> = (0..4).filter(|k| s[*k] != s[(*k + 1) % 4]).collect();
            // Con cuatro cortes decide el centro de la celda.
            let center = (cut.len() == 4).then(|| {
                let mid = |a: f64, b: f64| 0.5 * (a + b);
                let c = ev.at(&[mid(lat.px(i), lat.px(i + 1)), mid(lat.py(j), lat.py(j + 1))]);
                (c - level >= 0.0) == s[0]
            });
            let mut link = |a: usize, b: usize| {
                let mut ok = true;
                for k in [a, b] {
                    let e = edges[k];
                    let p = points
                        .entry(e)
                        .or_insert_with(|| edge_root(&mut ev, lat, e, level));
                    ok &= p.is_some();
                }
                if ok {
                    links.push((edges[a], edges[b]));
                }
            };
            match cut.len() {
                2 => link(cut[0], cut[1]),
                4 => {
                    if center == Some(true) {
                        link(0, 1);
                        link(2, 3);
                    } else {
                        link(3, 0);
                        link(1, 2);
                    }
                }
                _ => {}
            }
        }
        out.push(stitch(&points, &links));
    }
    out
}

/// Cruce de `f = level` en un lado; `None` si es un polo o un salto.
fn edge_root(
    ev: &mut mathaxis_core::program::Evaluator,
    lat: &Lattice,
    (i, j, vertical): Edge,
    level: f64,
) -> Option<P2> {
    let a = [lat.px(i), lat.py(j)];
    let b = if vertical {
        [a[0], lat.py(j + 1)]
    } else {
        [lat.px(i + 1), a[1]]
    };
    let at = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let mut f = |t: f64| ev.at(&at(t)) - level;
    let (mut l, mut r) = (0.0, 1.0);
    let (mut fl, mut fr) = (f(l), f(r));
    let start = fl.abs().max(fr.abs());
    let mut best = (f64::INFINITY, 0.5);
    for k in 0..24 {
        // Alterna secante y bisección.
        let m = if k % 3 == 2 {
            0.5 * (l + r)
        } else {
            (l + (r - l) * fl / (fl - fr)).clamp(l + (r - l) * 0.01, r - (r - l) * 0.01)
        };
        let v = f(m);
        if v.is_nan() {
            return None;
        }
        if v.abs() < best.0 {
            best = (v.abs(), m);
        }
        if (v >= 0.0) == (fl >= 0.0) {
            l = m;
            fl = v;
        } else {
            r = m;
            fr = v;
        }
        if v == 0.0 || r - l < 1e-6 || v.abs() < 1e-9 * start {
            break;
        }
    }
    // En una raíz el valor disminuye mucho; en un polo crece y en un salto no baja.
    (best.0 <= 0.05 * start || start == 0.0).then(|| at(best.1))
}

/// Une los segmentos en polilíneas.
fn stitch(points: &HashMap<Edge, Option<P2>>, links: &[(Edge, Edge)]) -> Vec<Vec<P2>> {
    let mut near: HashMap<Edge, Vec<usize>> = HashMap::with_capacity(links.len());
    for (k, (a, b)) in links.iter().enumerate() {
        near.entry(*a).or_default().push(k);
        near.entry(*b).or_default().push(k);
    }
    let mut used = vec![false; links.len()];
    let mut out = Vec::new();
    let walk = |start: Edge, used: &mut Vec<bool>| {
        let mut chain = vec![start];
        let mut at = start;
        while let Some(&k) = near[&at].iter().find(|k| !used[**k]) {
            used[k] = true;
            let (a, b) = links[k];
            at = if a == at { b } else { a };
            chain.push(at);
        }
        chain
    };
    // Primero las líneas abiertas, desde uno de sus extremos.
    let ends = links
        .iter()
        .flat_map(|(a, b)| [*a, *b])
        .filter(|e| near[e].len() == 1);
    let order: Vec<Edge> = ends.chain(links.iter().map(|l| l.0)).collect();
    for e in order {
        let c = walk(e, &mut used);
        if c.len() > 1 {
            out.push(c.iter().filter_map(|e| points[e]).collect());
        }
    }
    out
}

/// Conserva la parte de las líneas donde `keep` (1 dentro, NaN fuera) existe.
pub fn clip(lines: Vec<Vec<P2>>, keep: &Bound) -> Vec<Vec<P2>> {
    let mut ev = keep.evaluator();
    let mut inside = move |p: &P2| !ev.at(p).is_nan();
    let mut out = Vec::new();
    for l in lines {
        let mut cur: Vec<P2> = Vec::new();
        let mut prev: Option<(P2, bool)> = None;
        for p in l {
            let ok = inside(&p);
            if let Some((q, was)) = prev {
                if was != ok {
                    let (mut a, mut b) = (q, p);
                    for _ in 0..30 {
                        let m = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
                        if inside(&m) == was {
                            a = m;
                        } else {
                            b = m;
                        }
                    }
                    cur.push(a);
                    if was && cur.len() > 1 {
                        out.push(std::mem::take(&mut cur));
                    }
                }
            }
            if ok {
                cur.push(p);
            } else {
                cur.clear();
            }
            prev = Some((p, ok));
        }
        if cur.len() > 1 {
            out.push(cur);
        }
    }
    out
}

/// Triángulos de una región.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Area {
    pub points: Vec<P2>,
    pub triangles: Vec<[u32; 3]>,
}

impl Area {
    fn fan(&mut self, poly: &[P2]) {
        let k = self.points.len() as u32;
        self.points.extend_from_slice(poly);
        for i in 2..poly.len() as u32 {
            self.triangles.push([k, k + i - 1, k + i]);
        }
    }

    pub fn area(&self) -> f64 {
        self.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.points[i as usize]);
                0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs()
            })
            .sum()
    }
}

/// Región donde todas las salidas de `g` son positivas.
pub fn region(g: &Bound, lat: &Lattice) -> Area {
    let mut out = Area::default();
    let mut full: Vec<(u32, u32, u32)> = Vec::new();
    let cells = lat.leaves(&mut |r, cell| {
        let v = g.interval(r);
        if v.iter().any(|v| v.is_empty() || v.hi <= 0.0) {
            return false;
        }
        if v.iter().all(|v| v.cont && v.lo > 0.0) {
            full.push(cell);
            return false;
        }
        true
    });
    for (i, j, s) in full {
        let (x, y) = ([lat.px(i), lat.px(i + s)], [lat.py(j), lat.py(j + s)]);
        out.fan(&[[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]]);
    }
    let n = g.prog.outs.len();
    let mut ev = g.evaluator();
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for &(i, j) in &cells {
        for (a, b) in [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)] {
            xs.push(lat.px(a));
            ys.push(lat.py(b));
        }
    }
    let mut vals = vec![Vec::new(); n];
    if !xs.is_empty() {
        ev.batch(&[&xs, &ys], &mut vals);
    }
    for c in 0..cells.len() {
        let mut poly: Vec<(P2, Vec<f64>)> = (4 * c..4 * c + 4)
            .map(|k| {
                let v = vals
                    .iter()
                    .map(|v| if v[k].is_nan() { -1e-9 } else { v[k] })
                    .collect();
                ([xs[k], ys[k]], v)
            })
            .collect();
        // Recorte sucesivo por cada condición, interpolando dentro de la celda.
        for q in 0..n {
            let mut next = Vec::with_capacity(poly.len() + 2);
            for k in 0..poly.len() {
                let (a, b) = (&poly[k], &poly[(k + 1) % poly.len()]);
                let (u, v) = (a.1[q], b.1[q]);
                if u > 0.0 {
                    next.push(a.clone());
                }
                if (u > 0.0) != (v > 0.0) {
                    let t = if u.is_finite() && v.is_finite() {
                        (u / (u - v)).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let mix = |x: f64, y: f64| x + (y - x) * t;
                    next.push((
                        [mix(a.0[0], b.0[0]), mix(a.0[1], b.0[1])],
                        a.1.iter().zip(&b.1).map(|(x, y)| mix(*x, *y)).collect(),
                    ));
                }
            }
            poly = next;
        }
        if poly.len() > 2 {
            let p: Vec<P2> = poly.iter().map(|p| p.0).collect();
            out.fan(&p);
        }
    }
    out
}
