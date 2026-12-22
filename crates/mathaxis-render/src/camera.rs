//! Cámara orbital sobre la caja normalizada.

use mathaxis_core::document::{Bounds, Camera};
use mathaxis_geometry::{
    mesh::{cross, dot, sub, unit, P3},
    pick::Ray,
};

/// Media apertura vertical de la cámara en perspectiva.
pub const HALF_FOV: f64 = 0.3;

/// Cámara resuelta para un tamaño de imagen.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub from: P3,
    pub right: P3,
    pub up: P3,
    pub forward: P3,
    pub orthographic: bool,
    /// Semiejes de la caja normalizada.
    pub half: P3,
    pub lo: P3,
    pub hi: P3,
    pub size: [f64; 2],
    dist: f64,
    tan: f64,
    near: f64,
    far: f64,
}

/// Semiejes de la caja: iguales, o proporcionales a los límites.
pub fn half_axes(b: &Bounds, equal: bool) -> P3 {
    if !equal {
        return [1.0; 3];
    }
    let s = b.axes().map(|r| r[1] - r[0]);
    let m = s.into_iter().fold(0.0, f64::max);
    // Una caja muy plana seguiría siendo visible.
    s.map(|x| (x / m).max(0.02))
}

/// Dirección hacia la cámara desde el punto al que mira.
pub fn direction(c: &Camera) -> P3 {
    let (y, p) = (c.yaw.to_radians(), c.pitch.clamp(-90.0, 90.0).to_radians());
    [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
}

impl Eye {
    pub fn new(c: &Camera, b: &Bounds, equal: bool, size: [f64; 2]) -> Eye {
        let back = direction(c);
        let y = c.yaw.to_radians();
        let right = [-y.sin(), y.cos(), 0.0];
        let up = unit(cross(back, right));
        let dist = c.distance.clamp(0.05, 200.0);
        let axes = b.axes();
        // En una vista estrecha manda la anchura.
        let aspect = (size[0] / size[1].max(1.0)).max(1e-3);
        let tan = HALF_FOV.tan() / aspect.min(1.0);
        let reach = 2.0 + dot(c.target, c.target).sqrt();
        let (near, far) = if c.orthographic {
            (dist - 40.0, dist + 40.0)
        } else {
            (
                (dist - reach).max(0.02 * dist).max(0.005),
                dist + reach + 2.0,
            )
        };
        Eye {
            from: std::array::from_fn(|k| c.target[k] + back[k] * dist),
            right,
            up,
            forward: back.map(|x| -x),
            orthographic: c.orthographic,
            half: half_axes(b, equal),
            lo: axes.map(|r| r[0]),
            hi: axes.map(|r| r[1]),
            size,
            dist,
            tan,
            near,
            far,
        }
    }

    pub fn to_norm(&self, p: P3) -> P3 {
        std::array::from_fn(|k| {
            (2.0 * p[k] - self.lo[k] - self.hi[k]) / (self.hi[k] - self.lo[k]) * self.half[k]
        })
    }

    pub fn to_world(&self, q: P3) -> P3 {
        std::array::from_fn(|k| {
            0.5 * (self.lo[k] + self.hi[k]) + 0.5 * (self.hi[k] - self.lo[k]) * q[k] / self.half[k]
        })
    }

    fn scales(&self) -> (f64, f64) {
        let aspect = self.size[0] / self.size[1].max(1.0);
        let y = if self.orthographic {
            1.0 / (self.tan * self.dist)
        } else {
            1.0 / self.tan
        };
        (y / aspect, y)
    }

    /// Escala vertical de la proyección.
    pub fn scale_y(&self) -> f64 {
        self.scales().1
    }

    /// Matriz de vista y proyección por columnas, con profundidad de 0 a 1.
    pub fn matrix(&self) -> [[f32; 4]; 4] {
        let (sx, sy) = self.scales();
        let t = |a: P3| -dot(a, self.from);
        let (r, u, f) = (self.right, self.up, self.forward);
        let (n, z) = (self.near, self.far);
        // Filas de la matriz.
        let x = [r[0] * sx, r[1] * sx, r[2] * sx, t(r) * sx];
        let y = [u[0] * sy, u[1] * sy, u[2] * sy, t(u) * sy];
        let depth = [f[0], f[1], f[2], t(f)];
        let (zr, w) = if self.orthographic {
            let k = 1.0 / (z - n);
            (
                [depth[0] * k, depth[1] * k, depth[2] * k, (depth[3] - n) * k],
                [0.0, 0.0, 0.0, 1.0],
            )
        } else {
            let k = z / (z - n);
            (
                [depth[0] * k, depth[1] * k, depth[2] * k, (depth[3] - n) * k],
                depth,
            )
        };
        let rows = [x, y, zr, w];
        std::array::from_fn(|c| std::array::from_fn(|r| rows[r][c] as f32))
    }

    /// Píxel de un punto normalizado, si queda delante de la cámara.
    pub fn project_norm(&self, q: P3) -> Option<[f64; 2]> {
        let d = sub(q, self.from);
        let (sx, sy) = self.scales();
        let w = if self.orthographic {
            1.0
        } else {
            dot(d, self.forward)
        };
        (w > 1e-6).then(|| {
            [
                (0.5 + 0.5 * dot(d, self.right) * sx / w) * self.size[0],
                (0.5 - 0.5 * dot(d, self.up) * sy / w) * self.size[1],
            ]
        })
    }

    pub fn project(&self, p: P3) -> Option<[f64; 2]> {
        self.project_norm(self.to_norm(p))
    }

    /// Rayo del píxel en unidades del usuario.
    pub fn ray(&self, px: [f64; 2]) -> Ray {
        let (sx, sy) = self.scales();
        let x = (2.0 * px[0] / self.size[0] - 1.0) / sx;
        let y = (1.0 - 2.0 * px[1] / self.size[1]) / sy;
        let along = |a: f64, b: f64, c: f64| -> P3 {
            std::array::from_fn(|k| self.right[k] * a + self.up[k] * b + self.forward[k] * c)
        };
        let (from, dir) = if self.orthographic {
            let o = along(x, y, -40.0);
            (std::array::from_fn(|k| self.from[k] + o[k]), self.forward)
        } else {
            (self.from, along(x, y, 1.0))
        };
        let a = self.to_world(from);
        let b = self.to_world(std::array::from_fn(|k| from[k] + dir[k]));
        Ray {
            from: a,
            dir: sub(b, a),
        }
    }

    /// Tamaño de un píxel a la distancia de `q`, en el espacio normalizado.
    pub fn pixel_at(&self, q: P3) -> f64 {
        let (_, sy) = self.scales();
        let w = if self.orthographic {
            1.0
        } else {
            dot(sub(q, self.from), self.forward).max(1e-3)
        };
        2.0 * w / sy / self.size[1].max(1.0)
    }

    /// Caras de la caja que dan la espalda a la cámara: `[eje] = extremo`.
    pub fn back_faces(&self) -> [usize; 3] {
        std::array::from_fn(|k| {
            let toward = if self.orthographic {
                -self.forward[k]
            } else {
                self.from[k]
            };
            (toward < 0.0) as usize
        })
    }
}
