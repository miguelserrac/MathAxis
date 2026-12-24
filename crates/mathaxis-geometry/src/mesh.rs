//! Mallas de triángulos: construcción, recorte, soldadura y comprobaciones.

use crate::net::Net;
use mathaxis_core::{interval::Interval, program::Bound};
use rayon::prelude::*;
use std::collections::HashMap;

pub type P3 = [f64; 3];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub points: Vec<P3>,
    pub triangles: Vec<[u32; 3]>,
    /// Valor que colorea cada punto; vacío si el color es uniforme.
    pub paint: Vec<f64>,
}

pub fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn unit(a: P3) -> P3 {
    let n = dot(a, a).sqrt();
    if n > 0.0 {
        a.map(|x| x / n)
    } else {
        a
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub triangles: usize,
    pub size: P3,
    /// Cada arista pertenece a dos triángulos con sentidos opuestos.
    pub watertight: bool,
    /// Volumen encerrado, si es estanca.
    pub volume: f64,
}

/// Malla de una superficie paramétrica con `nu × nv` celdas iguales.
pub fn grid(b: &Bound, dom: [[f64; 2]; 2], nu: usize, nv: usize) -> Mesh {
    over(b, dom, &Net::uniform(nu, nv), None)
}

/// Malla de una superficie paramétrica sobre una red de su dominio.
///
/// `b` da la posición en sus tres primeras salidas y, en la salida `paint`, el
/// valor que la colorea. Los bordes donde la función deja de existir se
/// recortan por bisección.
pub fn over(b: &Bound, dom: [[f64; 2]; 2], net: &Net, paint: Option<usize>) -> Mesh {
    let n = b.prog.outs.len();
    let uv = |i: u32| -> [f64; 2] {
        let p = net.at[i as usize];
        std::array::from_fn(|k| dom[k][0] + (dom[k][1] - dom[k][0]) * f64::from(p[k]))
    };
    let at = |out: &[f64]| ([out[0], out[1], out[2]], paint.map_or(0.0, |k| out[k]));
    let all: Vec<u32> = (0..net.at.len() as u32).collect();
    let value: Vec<(P3, f64)> = all
        .par_chunks(1024)
        .map_init(
            || b.evaluator(),
            |ev, ids| {
                let us: Vec<f64> = ids.iter().map(|i| uv(*i)[0]).collect();
                let vs: Vec<f64> = ids.iter().map(|i| uv(*i)[1]).collect();
                let mut out = vec![Vec::new(); n];
                ev.batch(&[&us, &vs], &mut out);
                (0..ids.len())
                    .map(|i| at(&out.iter().map(|o| o[i]).collect::<Vec<_>>()))
                    .collect::<Vec<_>>()
            },
        )
        .collect::<Vec<_>>()
        .concat();
    let ok = |p: &P3| p.iter().all(|x| x.is_finite());
    let mut m = Mesh::default();
    let push = |m: &mut Mesh, v: (P3, f64)| {
        m.points.push(v.0);
        if paint.is_some() {
            m.paint.push(v.1);
        }
        m.points.len() as u32 - 1
    };
    let mut ids: HashMap<u32, u32> = HashMap::new();
    // Punto del borde del dominio en la arista entre un vértice válido y otro que no.
    let mut rim: HashMap<(u32, u32), Option<u32>> = HashMap::new();
    let mut ev = b.evaluator();
    let mut buf = vec![0.0; n];
    for t in &net.triangles {
        let good = t.map(|i| ok(&value[i as usize].0));
        if !good.iter().any(|g| *g) {
            continue;
        }
        let mut poly: Vec<u32> = Vec::with_capacity(4);
        for k in 0..3 {
            let (p, q) = (t[k], t[(k + 1) % 3]);
            let (gp, gq) = (good[k], good[(k + 1) % 3]);
            if gp {
                let id = ids.entry(p);
                poly.push(*id.or_insert_with(|| push(&mut m, value[p as usize])));
            }
            if gp != gq {
                let (a, z) = if gp { (p, q) } else { (q, p) };
                let id = *rim.entry((a, z)).or_insert_with(|| {
                    let (mut l, mut r) = (0.0, 1.0);
                    let (a, z) = (uv(a), uv(z));
                    let mut best = None;
                    for _ in 0..40 {
                        let s = 0.5 * (l + r);
                        let c = [a[0] + (z[0] - a[0]) * s, a[1] + (z[1] - a[1]) * s];
                        ev.eval(&c, &mut buf);
                        let p = at(&buf);
                        if ok(&p.0) {
                            l = s;
                            best = Some(p);
                        } else {
                            r = s;
                        }
                    }
                    best.map(|p| push(&mut m, p))
                });
                poly.extend(id);
            }
        }
        for k in 2..poly.len() {
            m.triangles.push([poly[0], poly[k - 1], poly[k]]);
        }
    }
    m
}

/// Superficie `f = 0` dentro de una caja por tetraedros. Con `cap`, el sólido
/// `f ≤ 0` se cierra en las caras de la caja.
pub fn implicit(f: &Bound, bounds: &[[f64; 2]; 3], n: usize, cap: bool) -> Mesh {
    let n = n.clamp(4, 256);
    // Una capa exterior de celdas, solo si hay que cerrar.
    let pad = cap as usize;
    let dim = n + 2 * pad;
    let coord = |k: usize, i: usize| {
        let i = i as f64 - pad as f64;
        let [lo, hi] = bounds[k];
        if i < 0.0 {
            lo - (hi - lo) * 1e-6
        } else if i > n as f64 {
            hi + (hi - lo) * 1e-6
        } else {
            // Desplazado para que un plano exacto no caiga en los nodos.
            lo + (hi - lo) * i / n as f64
        }
    };
    let side = dim + 1;
    let size = [0, 1, 2]
        .map(|k| bounds[k][1] - bounds[k][0])
        .into_iter()
        .fold(0.0, f64::max);
    let slab = |k: usize| -> Vec<f64> {
        let mut ev = f.evaluator();
        let xs: Vec<f64> = (0..side * side).map(|i| coord(0, i % side)).collect();
        let ys: Vec<f64> = (0..side * side).map(|i| coord(1, i / side)).collect();
        let zs = vec![coord(2, k); side * side];
        let mut out = [Vec::new()];
        ev.batch(&[&xs, &ys, &zs], &mut out);
        let mut v = std::mem::take(&mut out[0]);
        if cap {
            for (i, v) in v.iter_mut().enumerate() {
                let edge = |c: usize| c == 0 || c == dim;
                if edge(i % side) || edge(i / side) || edge(k) {
                    *v = f64::INFINITY;
                }
            }
        }
        v
    };
    // Bloques que con seguridad no contienen superficie.
    let block = 8usize;
    let nb = dim.div_ceil(block);
    let skip: Vec<bool> = (0..nb * nb * nb)
        .into_par_iter()
        .map(|q| {
            let c = [q % nb, q / nb % nb, q / nb / nb];
            if cap && c.iter().any(|c| *c == 0 || (*c + 1) * block >= dim) {
                return false;
            }
            let r: Vec<Interval> = (0..3)
                .map(|k| {
                    Interval::new(
                        coord(k, c[k] * block),
                        coord(k, ((c[k] + 1) * block).min(dim)),
                    )
                })
                .collect();
            let v = f.interval(&r)[0];
            v.is_empty() || !v.has_zero()
        })
        .collect();
    const CORNERS: [[usize; 3]; 8] = [
        [0, 0, 0],
        [1, 0, 0],
        [0, 1, 0],
        [1, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [0, 1, 1],
        [1, 1, 1],
    ];
    // Seis tetraedros alrededor de la diagonal 0–7, iguales en todas las celdas.
    const TETS: [[usize; 4]; 6] = [
        [0, 1, 3, 7],
        [0, 3, 2, 7],
        [0, 2, 6, 7],
        [0, 6, 4, 7],
        [0, 4, 5, 7],
        [0, 5, 1, 7],
    ];
    type Key = (u32, u32);
    let layers: Vec<Vec<[Key; 3]>> = (0..dim)
        .into_par_iter()
        .map(|k| {
            let mut tris = Vec::new();
            if (0..nb * nb).all(|q| skip[q + nb * nb * (k / block)]) {
                return tris;
            }
            let v = [slab(k), slab(k + 1)];
            for j in 0..dim {
                for i in 0..dim {
                    if skip[i / block + nb * (j / block + nb * (k / block))] {
                        continue;
                    }
                    let val = CORNERS.map(|c| v[c[2]][(j + c[1]) * side + i + c[0]]);
                    if val.iter().any(|x| x.is_nan()) {
                        continue;
                    }
                    let inside = val.map(|x| x < 0.0);
                    if inside.iter().all(|s| *s == inside[0]) {
                        continue;
                    }
                    let id =
                        CORNERS.map(|c| (((k + c[2]) * side + j + c[1]) * side + i + c[0]) as u32);
                    for t in TETS {
                        let ins: Vec<usize> = t.iter().copied().filter(|c| inside[*c]).collect();
                        let out: Vec<usize> = t.iter().copied().filter(|c| !inside[*c]).collect();
                        let e = |a: usize, b: usize| (id[a].min(id[b]), id[a].max(id[b]));
                        let mut push = |a: Key, b: Key, c: Key, from: usize, to: usize| {
                            // Orientación: la normal mira hacia fuera (f > 0).
                            let p = |k: Key| -> P3 {
                                let q = |id: u32| {
                                    let id = id as usize;
                                    [id % side, id / side % side, id / side / side]
                                        .map(|x| x as f64)
                                };
                                let (u, w) = (q(k.0), q(k.1));
                                std::array::from_fn(|i| 0.5 * (u[i] + w[i]))
                            };
                            let nrm = cross(sub(p(b), p(a)), sub(p(c), p(a)));
                            let dir: P3 = std::array::from_fn(|i| {
                                CORNERS[to][i] as f64 - CORNERS[from][i] as f64
                            });
                            tris.push(if dot(nrm, dir) >= 0.0 {
                                [a, b, c]
                            } else {
                                [a, c, b]
                            });
                        };
                        match (ins.len(), out.len()) {
                            (1, 3) => push(
                                e(ins[0], out[0]),
                                e(ins[0], out[1]),
                                e(ins[0], out[2]),
                                ins[0],
                                out[0],
                            ),
                            (3, 1) => push(
                                e(ins[0], out[0]),
                                e(ins[1], out[0]),
                                e(ins[2], out[0]),
                                ins[0],
                                out[0],
                            ),
                            (2, 2) => {
                                let q = [
                                    e(ins[0], out[0]),
                                    e(ins[0], out[1]),
                                    e(ins[1], out[1]),
                                    e(ins[1], out[0]),
                                ];
                                push(q[0], q[1], q[2], ins[0], out[0]);
                                push(q[0], q[2], q[3], ins[0], out[0]);
                            }
                            _ => {}
                        }
                    }
                }
            }
            tris
        })
        .collect();
    // Cada arista de la rejilla da un único vértice: la malla sale soldada.
    let mut ids: HashMap<Key, u32> = HashMap::new();
    let mut edges: Vec<Key> = Vec::new();
    let mut m = Mesh::default();
    for t in layers.into_iter().flatten() {
        m.triangles.push(t.map(|e| {
            *ids.entry(e).or_insert_with(|| {
                edges.push(e);
                edges.len() as u32 - 1
            })
        }));
    }
    let node = |id: u32| -> ([usize; 3], P3) {
        let id = id as usize;
        let c = [id % side, id / side % side, id / side / side];
        (c, std::array::from_fn(|k| coord(k, c[k])))
    };
    m.points = edges
        .par_iter()
        .map_init(
            || f.evaluator(),
            |ev, (a, b)| {
                let ((ca, a), (cb, b)) = (node(*a), node(*b));
                let rim = |c: [usize; 3]| cap && c.iter().any(|x| *x == 0 || *x == dim);
                if rim(ca) || rim(cb) {
                    // Tapa: el vértice se queda en la cara de la caja.
                    let p = if rim(ca) { b } else { a };
                    let q = if rim(ca) { a } else { b };
                    return std::array::from_fn(|k| {
                        let _ = p;
                        q[k].clamp(bounds[k][0], bounds[k][1])
                    });
                }
                let at = |t: f64| -> P3 { std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t) };
                let (mut l, mut r) = (0.0, 1.0);
                let (mut fl, mut fr) = (ev.at(&a), ev.at(&b));
                let mut t = 0.5;
                for k in 0..20 {
                    t = if k % 3 == 2 || !(fl.is_finite() && fr.is_finite()) {
                        0.5 * (l + r)
                    } else {
                        l + (r - l) * (fl / (fl - fr)).clamp(0.02, 0.98)
                    };
                    let v = ev.at(&at(t));
                    if v == 0.0 || r - l < 1e-9 {
                        break;
                    }
                    if (v < 0.0) == (fl < 0.0) {
                        l = t;
                        fl = v;
                    } else {
                        r = t;
                        fr = v;
                    }
                }
                at(t)
            },
        )
        .collect();
    m.weld(size * 1e-9)
}

impl Mesh {
    /// Funde vértices a menos de `tol` y quita triángulos degenerados.
    pub fn weld(self, tol: f64) -> Mesh {
        let tol = tol.max(1e-300);
        let cell = |p: &P3| p.map(|x| (x / (2.0 * tol)).floor() as i64);
        let mut slots: HashMap<[i64; 3], Vec<u32>> = HashMap::with_capacity(self.points.len());
        let mut out = Mesh::default();
        let map: Vec<u32> = self
            .points
            .iter()
            .enumerate()
            .map(|(at, p)| {
                let c = cell(p);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let k = [
                                c[0].saturating_add(dx),
                                c[1].saturating_add(dy),
                                c[2].saturating_add(dz),
                            ];
                            for &i in slots.get(&k).into_iter().flatten() {
                                let d = sub(out.points[i as usize], *p);
                                if dot(d, d) <= tol * tol {
                                    return i;
                                }
                            }
                        }
                    }
                }
                out.points.push(*p);
                out.paint.extend(self.paint.get(at));
                let i = out.points.len() as u32 - 1;
                slots.entry(c).or_default().push(i);
                i
            })
            .collect();
        out.triangles = self
            .triangles
            .iter()
            .map(|t| t.map(|i| map[i as usize]))
            .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
            .collect();
        out.compact()
    }

    /// Quita vértices sin usar.
    fn compact(self) -> Mesh {
        let mut map = vec![u32::MAX; self.points.len()];
        let (mut points, mut paint) = (Vec::new(), Vec::new());
        let triangles = self
            .triangles
            .iter()
            .map(|t| {
                t.map(|i| {
                    let m = &mut map[i as usize];
                    if *m == u32::MAX {
                        *m = points.len() as u32;
                        points.push(self.points[i as usize]);
                        paint.extend(self.paint.get(i as usize));
                    }
                    *m
                })
            })
            .collect();
        Mesh {
            points,
            triangles,
            paint,
        }
    }

    /// Conserva la parte con `n · p ≤ d`.
    pub fn clip(self, n: P3, d: f64) -> Mesh {
        let s: Vec<f64> = self.points.iter().map(|p| dot(n, *p) - d).collect();
        if s.iter().all(|v| *v <= 0.0) {
            return self;
        }
        let mut out = Mesh {
            points: self.points.clone(),
            triangles: Vec::with_capacity(self.triangles.len()),
            paint: self.paint.clone(),
        };
        let mut cut: HashMap<(u32, u32), u32> = HashMap::new();
        for t in &self.triangles {
            let mut poly: Vec<u32> = Vec::with_capacity(4);
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let (sa, sb) = (s[a as usize], s[b as usize]);
                if sa <= 0.0 {
                    poly.push(a);
                }
                if (sa <= 0.0) != (sb <= 0.0) && sa != 0.0 && sb != 0.0 {
                    let key = (a.min(b), a.max(b));
                    poly.push(*cut.entry(key).or_insert_with(|| {
                        let (p, q) = (self.points[key.0 as usize], self.points[key.1 as usize]);
                        let (u, v) = (s[key.0 as usize], s[key.1 as usize]);
                        let k = u / (u - v);
                        out.points
                            .push(std::array::from_fn(|i| p[i] + (q[i] - p[i]) * k));
                        if !self.paint.is_empty() {
                            let (p, q) = (self.paint[key.0 as usize], self.paint[key.1 as usize]);
                            out.paint.push(p + (q - p) * k);
                        }
                        out.points.len() as u32 - 1
                    }));
                }
            }
            for k in 2..poly.len() {
                out.triangles.push([poly[0], poly[k - 1], poly[k]]);
            }
        }
        out.compact()
    }

    /// Recorta a la caja.
    pub fn clip_box(self, b: &[[f64; 2]; 3]) -> Mesh {
        (0..3).fold(self, |m, k| {
            let mut n = [0.0; 3];
            n[k] = 1.0;
            let m = m.clip(n, b[k][1]);
            n[k] = -1.0;
            m.clip(n, -b[k][0])
        })
    }

    pub fn append(&mut self, o: &Mesh) {
        let k = self.points.len() as u32;
        if self.points.is_empty() || !self.paint.is_empty() {
            self.paint.extend_from_slice(&o.paint);
        }
        self.points.extend_from_slice(&o.points);
        self.triangles
            .extend(o.triangles.iter().map(|t| t.map(|i| i + k)));
    }

    pub fn extent(&self) -> [[f64; 2]; 3] {
        let mut b = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
        for p in &self.points {
            for k in 0..3 {
                b[k][0] = b[k][0].min(p[k]);
                b[k][1] = b[k][1].max(p[k]);
            }
        }
        b
    }

    /// Aristas que pertenecen a un solo triángulo, con su sentido.
    fn rim(&self) -> Vec<(u32, u32)> {
        let mut e: HashMap<(u32, u32), i32> = HashMap::with_capacity(self.triangles.len() * 3);
        for t in &self.triangles {
            for k in 0..3 {
                *e.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
            }
        }
        let mut r: Vec<(u32, u32)> = e
            .iter()
            .filter(|((a, b), _)| !e.contains_key(&(*b, *a)))
            .map(|(k, _)| *k)
            .collect();
        r.sort_unstable();
        r
    }

    pub fn is_watertight(&self) -> bool {
        let mut e: HashMap<(u32, u32), i32> = HashMap::with_capacity(self.triangles.len() * 3);
        for t in &self.triangles {
            for k in 0..3 {
                *e.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
            }
        }
        !self.triangles.is_empty() && e.iter().all(|((a, b), n)| e.get(&(*b, *a)) == Some(n))
    }

    /// Volumen con signo; solo tiene sentido si es estanca.
    pub fn volume(&self) -> f64 {
        self.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.points[i as usize]);
                dot(a, cross(b, c)) / 6.0
            })
            .sum()
    }

    pub fn flip(&mut self) {
        for t in &mut self.triangles {
            t.swap(1, 2);
        }
    }

    /// Si es estanca, deja las normales hacia fuera.
    pub fn orient(&mut self) {
        if self.is_watertight() && self.volume() < 0.0 {
            self.flip();
        }
    }

    pub fn summary(&self) -> Summary {
        let e = self.extent();
        let watertight = self.is_watertight();
        Summary {
            triangles: self.triangles.len(),
            size: if self.points.is_empty() {
                [0.0; 3]
            } else {
                [0, 1, 2].map(|k| e[k][1] - e[k][0])
            },
            watertight,
            volume: if watertight { self.volume().abs() } else { 0.0 },
        }
    }

    /// Normales de vértice ponderadas por área.
    pub fn normals(&self) -> Vec<P3> {
        let mut n = vec![[0.0; 3]; self.points.len()];
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.points[i as usize]);
            let v = cross(sub(b, a), sub(c, a));
            for i in t {
                for k in 0..3 {
                    n[*i as usize][k] += v[k];
                }
            }
        }
        n.into_iter().map(unit).collect()
    }

    /// Lámina de grosor `t` centrada en la superficie, cerrada por los bordes.
    pub fn thicken(&self, t: f64) -> Mesh {
        let n = self.normals();
        let k = self.points.len() as u32;
        let shift = |s: f64| {
            self.points
                .iter()
                .zip(&n)
                .map(move |(p, n)| std::array::from_fn(|i| p[i] + n[i] * s))
        };
        let mut m = Mesh {
            points: shift(t / 2.0).chain(shift(-t / 2.0)).collect(),
            triangles: self.triangles.clone(),
            paint: self.paint.repeat(2),
        };
        m.triangles.extend(
            self.triangles
                .iter()
                .map(|t| [t[0] + k, t[2] + k, t[1] + k]),
        );
        for (a, b) in self.rim() {
            m.triangles.push([b, a, a + k]);
            m.triangles.push([b, a + k, b + k]);
        }
        m.orient();
        m
    }

    /// Sólido entre la superficie y el plano horizontal `z = base`.
    pub fn close_with_base(&self, base: f64) -> Mesh {
        let k = self.points.len() as u32;
        let mut m = Mesh {
            points: self
                .points
                .iter()
                .copied()
                .chain(self.points.iter().map(|p| [p[0], p[1], base]))
                .collect(),
            triangles: self.triangles.clone(),
            paint: self.paint.repeat(2),
        };
        m.triangles.extend(
            self.triangles
                .iter()
                .map(|t| [t[0] + k, t[2] + k, t[1] + k]),
        );
        for (a, b) in self.rim() {
            m.triangles.push([b, a, a + k]);
            m.triangles.push([b, a + k, b + k]);
        }
        m.orient();
        m
    }

    pub fn scaled(mut self, k: f64) -> Mesh {
        for p in &mut self.points {
            *p = p.map(|x| x * k);
        }
        self
    }
}
