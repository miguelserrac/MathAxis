//! Campos vectoriales: flechas, líneas de corriente y partículas.

use mathaxis_core::program::Evaluator;

pub type P3 = [f64; 3];

/// Campo evaluable: `prog` tiene las coordenadas espaciales y, al final, `t`.
pub struct Field<'a> {
    pub ev: Evaluator<'a>,
    pub dim: usize,
    pub t: f64,
}

impl Field<'_> {
    pub fn at(&mut self, p: &P3) -> P3 {
        let mut c = [0.0; 4];
        c[..self.dim].copy_from_slice(&p[..self.dim]);
        c[self.dim] = self.t;
        let mut o = [0.0; 3];
        let n = self.dim;
        self.ev.eval(&c[..n + 1], &mut o[..n]);
        o
    }

    /// Un paso de RK4 de longitud `h`; `unit` recorre la línea a velocidad 1.
    pub fn step(&mut self, p: &P3, h: f64, unit: bool) -> Option<P3> {
        let mut f = |p: &P3| {
            let mut v = self.at(p);
            if unit {
                let n = norm(&v);
                if n < 1e-12 {
                    return None;
                }
                v = v.map(|x| x / n);
            }
            v.iter().all(|x| x.is_finite()).then_some(v)
        };
        let add = |a: &P3, b: &P3, k: f64| -> P3 { std::array::from_fn(|i| a[i] + k * b[i]) };
        let k1 = f(p)?;
        let k2 = f(&add(p, &k1, h / 2.0))?;
        let k3 = f(&add(p, &k2, h / 2.0))?;
        let k4 = f(&add(p, &k3, h))?;
        Some(std::array::from_fn(|i| {
            p[i] + h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i])
        }))
    }
}

pub fn norm(v: &P3) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn inside(p: &P3, b: &[[f64; 2]; 3], dim: usize) -> bool {
    (0..dim).all(|k| p[k] >= b[k][0] && p[k] <= b[k][1])
}

/// Flecha de un campo: origen, vector dibujado y módulo real relativo (0 a 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    pub at: P3,
    pub dir: P3,
    pub strength: f64,
}

/// Flechas en una malla de `n` por lado. La longitud crece con el módulo sin
/// pasar del tamaño de la celda.
pub fn arrows(f: &mut Field, b: &[[f64; 2]; 3], n: usize) -> Vec<Arrow> {
    let dim = f.dim;
    let n = if dim == 3 {
        n.clamp(2, 14)
    } else {
        n.clamp(2, 60)
    };
    let total = n.pow(dim as u32);
    let cell: P3 = std::array::from_fn(|k| (b[k][1] - b[k][0]) / n as f64);
    let mut raw = Vec::with_capacity(total);
    for i in 0..total {
        let mut p = [0.0; 3];
        for (k, p) in p.iter_mut().enumerate().take(dim) {
            let c = i / n.pow(k as u32) % n;
            *p = b[k][0] + cell[k] * (c as f64 + 0.5);
        }
        let v = f.at(&p);
        // Módulo medido en celdas, para que ejes distintos sean comparables.
        let m = (0..dim)
            .map(|k| (v[k] / cell[k]).powi(2))
            .sum::<f64>()
            .sqrt();
        if m.is_finite() {
            raw.push((p, v, m));
        }
    }
    let mut sizes: Vec<f64> = raw.iter().map(|r| r.2).collect();
    sizes.sort_by(f64::total_cmp);
    // El percentil 95 evita que un polo encoja todas las demás.
    let top = sizes
        .get(sizes.len().saturating_sub(1) * 95 / 100)
        .copied()
        .unwrap_or(1.0)
        .max(1e-300);
    raw.into_iter()
        .filter(|r| r.2 > 0.0)
        .map(|(p, v, m)| {
            let s = (m / top).min(1.0);
            let len = 0.88 * (0.25 + 0.75 * s) / m;
            let dir = v.map(|x| x * len);
            Arrow {
                at: std::array::from_fn(|k| p[k] - dir[k] / 2.0),
                dir,
                strength: s,
            }
        })
        .collect()
}

/// Líneas de corriente repartidas por la caja.
pub fn streamlines(f: &mut Field, b: &[[f64; 2]; 3], count: usize) -> Vec<Vec<P3>> {
    let dim = f.dim;
    let size = (0..dim)
        .map(|k| b[k][1] - b[k][0])
        .fold(f64::INFINITY, f64::min);
    // Una celda ya visitada no se vuelve a usar como origen: reparte las líneas.
    let n = if dim == 3 { 10usize } else { 28 };
    let mut busy = vec![false; n.pow(dim as u32)];
    let slot = |p: &P3| -> usize {
        (0..dim).rev().fold(0, |acc, k| {
            let u = (p[k] - b[k][0]) / (b[k][1] - b[k][0]);
            acc * n + ((u * n as f64) as usize).min(n - 1)
        })
    };
    let h = size / 220.0;
    let mut out = Vec::new();
    let total = busy.len();
    for q in 0..total {
        // Orden disperso para no empezar siempre por una esquina.
        let i = (q * 7919 + total / 2) % total;
        if busy[i] || out.len() >= count {
            continue;
        }
        let mut seed = [0.0; 3];
        for (k, s) in seed.iter_mut().enumerate().take(dim) {
            let c = i / n.pow(k as u32) % n;
            *s = b[k][0] + (b[k][1] - b[k][0]) * (c as f64 + 0.5) / n as f64;
        }
        let mut run = |sign: f64, busy: &mut Vec<bool>| {
            let mut line = vec![seed];
            let mut p = seed;
            for s in 0..1400 {
                let Some(q) = f.step(&p, sign * h, true) else {
                    break;
                };
                if !inside(&q, b, dim) {
                    break;
                }
                let k = slot(&q);
                busy[k] = true;
                p = q;
                if s % 4 == 3 {
                    line.push(p);
                    // Órbita cerrada: se vuelve al origen.
                    let d: P3 = std::array::from_fn(|i| p[i] - seed[i]);
                    if s > 30 && norm(&d) < 2.0 * h {
                        line.push(seed);
                        return (line, true);
                    }
                }
            }
            (line, false)
        };
        let (mut line, closed) = run(1.0, &mut busy);
        if !closed {
            let (mut back, _) = run(-1.0, &mut busy);
            back.reverse();
            back.pop();
            back.append(&mut line);
            line = back;
        }
        if line.len() > 5 {
            out.push(line);
        }
    }
    out
}

/// Partículas que recorren el campo y renacen al salir o agotar su vida.
#[derive(Clone, Debug, Default)]
pub struct Flow {
    pub at: Vec<P3>,
    pub prev: Vec<P3>,
    /// Vida restante, de 1 a 0.
    pub life: Vec<f32>,
    seed: u64,
}

impl Flow {
    pub fn new(n: usize) -> Flow {
        Flow {
            at: vec![[f64::NAN; 3]; n],
            prev: vec![[f64::NAN; 3]; n],
            life: vec![0.0; n],
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }

    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Avanza `dt` segundos de animación. `speed` es la velocidad típica del
    /// campo: las partículas cruzan la caja en unos segundos.
    pub fn advance(&mut self, f: &mut Field, b: &[[f64; 2]; 3], dt: f64, speed: f64) {
        let dim = f.dim;
        let size = (0..dim).map(|k| b[k][1] - b[k][0]).fold(0.0, f64::max);
        let h = dt * size / 6.0 / speed.max(1e-300);
        for i in 0..self.at.len() {
            self.life[i] -= dt as f32 * 0.35;
            let p = self.at[i];
            let next = if self.life[i] > 0.0 {
                f.step(&p, h, false)
            } else {
                None
            };
            match next.filter(|q| inside(q, b, dim)) {
                Some(q) => {
                    self.prev[i] = p;
                    self.at[i] = q;
                }
                None => {
                    let mut q = [0.0; 3];
                    for (k, q) in q.iter_mut().enumerate().take(dim) {
                        *q = b[k][0] + (b[k][1] - b[k][0]) * self.random();
                    }
                    self.at[i] = q;
                    self.prev[i] = q;
                    self.life[i] = 0.3 + 0.7 * self.random() as f32;
                }
            }
        }
    }
}

/// Módulo típico (mediana) del campo en la caja.
pub fn typical_speed(f: &mut Field, b: &[[f64; 2]; 3]) -> f64 {
    let dim = f.dim;
    let n = 7usize;
    let mut v: Vec<f64> = (0..n.pow(dim as u32))
        .map(|i| {
            let mut p = [0.0; 3];
            for (k, p) in p.iter_mut().enumerate().take(dim) {
                let c = i / n.pow(k as u32) % n;
                *p = b[k][0] + (b[k][1] - b[k][0]) * (c as f64 + 0.5) / n as f64;
            }
            norm(&f.at(&p))
        })
        .filter(|x| x.is_finite())
        .collect();
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2)
        .copied()
        .filter(|x| *x > 0.0)
        .unwrap_or(1.0)
}
