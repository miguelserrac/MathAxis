//! Red de triángulos del dominio de una superficie, más fina donde se curva.

use crate::mesh::P3;
use mathaxis_core::program::Bound;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// Vértices de 0 a 1 en cada variable y sus triángulos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Net {
    /// `u`, `v` y lado de la mayor celda que toca el vértice.
    pub at: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// Celda de la división: nivel y posición entre las de su nivel.
type Cell = (u8, u32, u32);

impl Net {
    pub fn uniform(nu: usize, nv: usize) -> Net {
        let mut n = Net::default();
        let size = 1.0 / nu.min(nv) as f32;
        for j in 0..=nv {
            for i in 0..=nu {
                n.at.push([i as f32 / nu as f32, j as f32 / nv as f32, size]);
            }
        }
        let w = nu as u32 + 1;
        for j in 0..nv as u32 {
            for i in 0..nu as u32 {
                let a = j * w + i;
                n.triangles
                    .extend([[a, a + 1, a + w + 1], [a, a + w + 1, a + w]]);
            }
        }
        n
    }

    /// Divide las celdas en las que la superficie se separa más de `tol` de sus
    /// cuerdas. `unit` son las unidades de cada eje que valen uno en la medida.
    /// Empieza con `base × base` celdas, las parte `levels` veces como mucho y
    /// no pasa de unas `most`.
    pub fn adapt(
        b: &Bound,
        dom: [[f64; 2]; 2],
        unit: P3,
        base: u32,
        levels: u8,
        tol: f64,
        most: usize,
    ) -> Net {
        let side = base << levels;
        let step = |l: u8| 1u32 << (levels - l);
        let mut leaves: HashSet<Cell> = HashSet::new();
        for j in 0..base {
            for i in 0..base {
                leaves.insert((0, i, j));
            }
        }
        let mut known: HashMap<(u32, u32), P3> = HashMap::new();
        let n = b.prog.outs.len();
        let mut fresh: Vec<Cell> = leaves.iter().copied().collect();
        for level in 0..levels {
            // Posición en los nueve puntos de cada celda por examinar.
            let s = step(level);
            let nine = |c: &Cell| {
                let (x, y) = (c.1 * s, c.2 * s);
                let h = s / 2;
                std::array::from_fn::<_, 9, _>(|k| (x + k as u32 % 3 * h, y + k as u32 / 3 * h))
            };
            fresh.sort_unstable();
            let mut want: Vec<(u32, u32)> = fresh.iter().flat_map(nine).collect();
            want.sort_unstable();
            want.dedup();
            want.retain(|p| !known.contains_key(p));
            let part = |d: [f64; 2], k: u32| d[0] + (d[1] - d[0]) * f64::from(k) / f64::from(side);
            let found: Vec<P3> = want
                .par_iter()
                .map_init(
                    || (b.evaluator(), vec![0.0; n]),
                    |(ev, out), p| {
                        ev.eval(&[part(dom[0], p.0), part(dom[1], p.1)], out);
                        std::array::from_fn(|k| out[k] / unit[k])
                    },
                )
                .collect();
            known.extend(want.into_iter().zip(found));
            let mut worst: Vec<(f64, Cell)> = fresh
                .iter()
                .filter_map(|c| {
                    let e = bend(&nine(c).map(|p| known[&p]));
                    (e > tol).then_some((e, *c))
                })
                .collect();
            worst.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            fresh.clear();
            for (_, c) in worst {
                if leaves.len() >= most {
                    break;
                }
                if leaves.contains(&c) {
                    split(&mut leaves, c, base, &mut fresh);
                }
            }
            fresh.retain(|c| c.0 == level + 1);
            if fresh.is_empty() {
                break;
            }
        }
        stitch(leaves, levels, side)
    }
}

/// Distancia máxima entre los puntos medios y las cuerdas de una celda.
fn bend(p: &[P3; 9]) -> f64 {
    let good = p.iter().filter(|p| p.iter().all(|x| x.is_finite())).count();
    if good < 9 {
        // El borde donde la función deja de existir también merece detalle.
        return if good == 0 { 0.0 } else { 1.0 };
    }
    let gap = |m: usize, a: usize, b: usize| {
        let d = |k: usize| p[m][k] - 0.5 * (p[a][k] + p[b][k]);
        (0..3).map(|k| d(k) * d(k)).sum::<f64>().sqrt()
    };
    [
        (1, 0, 2),
        (7, 6, 8),
        (3, 0, 6),
        (5, 2, 8),
        (4, 0, 8),
        (4, 2, 6),
    ]
    .iter()
    .map(|t| gap(t.0, t.1, t.2))
    .fold(0.0, f64::max)
    .min(1.0)
}

/// Parte una celda; sus vecinas nunca quedan dos niveles por encima.
fn split(leaves: &mut HashSet<Cell>, c: Cell, base: u32, made: &mut Vec<Cell>) {
    let (l, i, j) = c;
    if !leaves.remove(&c) {
        return;
    }
    let kids = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| (l + 1, 2 * i + a, 2 * j + b));
    leaves.extend(kids);
    made.extend(kids);
    let n = base << l;
    // Los bordes opuestos se parten igual: una superficie cerrada encaja.
    if i == 0 || i == n - 1 {
        split(leaves, (l, n - 1 - i, j), base, made);
    }
    if j == 0 || j == n - 1 {
        split(leaves, (l, i, n - 1 - j), base, made);
    }
    if l == 0 {
        return;
    }
    let near = [
        (i.wrapping_sub(1), j),
        (i + 1, j),
        (i, j.wrapping_sub(1)),
        (i, j + 1),
    ];
    for (a, b) in near {
        if a < n && b < n && leaves.contains(&(l - 1, a / 2, b / 2)) {
            split(leaves, (l - 1, a / 2, b / 2), base, made);
        }
    }
}

/// Triángulos sin grietas entre celdas de distinto tamaño.
fn stitch(leaves: HashSet<Cell>, levels: u8, side: u32) -> Net {
    let mut cells: Vec<Cell> = leaves.into_iter().collect();
    cells.sort_unstable();
    let size = |c: &Cell| 1u32 << (levels - c.0);
    let mut corners: HashSet<(u32, u32)> = HashSet::with_capacity(cells.len());
    for c in &cells {
        let (s, x, y) = (size(c), c.1 * size(c), c.2 * size(c));
        corners.extend([(x, y), (x + s, y), (x, y + s), (x + s, y + s)]);
    }
    let mut net = Net::default();
    let mut ids: HashMap<(u32, u32), u32> = HashMap::with_capacity(corners.len());
    let unit = 1.0 / side as f32;
    for c in &cells {
        let s = size(c);
        let (x, y) = (c.1 * s, c.2 * s);
        let mut id = |p: (u32, u32)| {
            let k = *ids.entry(p).or_insert_with(|| {
                net.at.push([p.0 as f32 * unit, p.1 as f32 * unit, 0.0]);
                net.at.len() as u32 - 1
            });
            let w = &mut net.at[k as usize][2];
            *w = w.max(s as f32 * unit);
            k
        };
        let h = s / 2;
        let ring = [
            (x, y),
            (x + h, y),
            (x + s, y),
            (x + s, y + h),
            (x + s, y + s),
            (x + h, y + s),
            (x, y + s),
            (x, y + h),
        ];
        // Puntos medios que ya usa una vecina más fina.
        let rim: Vec<(u32, u32)> = ring
            .iter()
            .enumerate()
            .filter(|(k, p)| k % 2 == 0 || h > 0 && corners.contains(p))
            .map(|(_, p)| *p)
            .collect();
        if rim.len() == 4 {
            let q = rim.iter().map(|p| id(*p)).collect::<Vec<_>>();
            net.triangles
                .extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            continue;
        }
        let m = id((x + h, y + h));
        for k in 0..rim.len() {
            let (a, b) = (id(rim[k]), id(rim[(k + 1) % rim.len()]));
            net.triangles.push([m, a, b]);
        }
    }
    net
}
