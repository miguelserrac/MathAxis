//! Cámara orbital sobre la caja normalizada.

use mathaxis_core::document::{Bounds, Camera};
use mathaxis_geometry::{
    mesh::{cross, dot, sub, unit, P3},
    pick::Ray,
};

/// Media apertura vertical de la cámara en perspectiva.
pub const HALF_FOV: f64 = 0.3;
/// Distancia de la cámara a lo que mira en el espacio abierto. Alejarse cambia
/// las unidades del espacio normalizado, no la cámara: así no hay límites.
pub const OPEN_DISTANCE: f64 = 6.4;

/// Fondo de la vista ortográfica en el espacio abierto.
const DEEP: f64 = 1000.0;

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
    /// Sin caja: el espacio normalizado sigue al punto que se mira.
    pub open: bool,
    /// Centro del espacio normalizado y unidades del usuario por unidad suya.
    pub center: P3,
    pub unit: P3,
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
    pub fn new(c: &Camera, b: &Bounds, equal: bool, open: bool, size: [f64; 2]) -> Eye {
        let back = direction(c);
        let y = c.yaw.to_radians();
        let right = [-y.sin(), y.cos(), 0.0];
        let up = unit(cross(back, right));
        let axes = b.axes();
        let box_half = half_axes(b, equal);
        let mid: P3 = std::array::from_fn(|k| 0.5 * (axes[k][0] + axes[k][1]));
        let base: P3 = std::array::from_fn(|k| 0.5 * (axes[k][1] - axes[k][0]) / box_half[k]);
        let (dist, target, half, center, unit) = if open {
            let zoom = c.distance.clamp(1e-12, 1e12) / OPEN_DISTANCE;
            (
                OPEN_DISTANCE,
                [0.0; 3],
                [1.0; 3],
                std::array::from_fn(|k| mid[k] + base[k] * c.target[k]),
                base.map(|x| x * zoom),
            )
        } else {
            (c.distance.clamp(0.05, 200.0), c.target, box_half, mid, base)
        };
        // En una vista estrecha manda la anchura.
        let aspect = (size[0] / size[1].max(1.0)).max(1e-3);
        let tan = HALF_FOV.tan() / aspect.min(1.0);
        let reach = 2.0 + dot(target, target).sqrt();
        let (near, far) = if open {
            // En perspectiva el plano lejano está en el infinito.
            if c.orthographic {
                (dist - DEEP, dist + DEEP)
            } else {
                (0.1, f64::INFINITY)
            }
        } else if c.orthographic {
            (dist - 40.0, dist + 40.0)
        } else {
            (
                (dist - reach).max(0.02 * dist).max(0.005),
                dist + reach + 2.0,
            )
        };
        Eye {
            from: std::array::from_fn(|k| target[k] + back[k] * dist),
            right,
            up,
            forward: back.map(|x| -x),
            orthographic: c.orthographic,
            half,
            lo: std::array::from_fn(|k| center[k] - unit[k] * half[k]),
            hi: std::array::from_fn(|k| center[k] + unit[k] * half[k]),
            size,
            open,
            center,
            unit,
            dist,
            tan,
            near,
            far,
        }
    }

    pub fn to_norm(&self, p: P3) -> P3 {
        std::array::from_fn(|k| (p[k] - self.center[k]) / self.unit[k])
    }

    pub fn to_world(&self, q: P3) -> P3 {
        std::array::from_fn(|k| self.center[k] + self.unit[k] * q[k])
    }

    /// Radio, en el espacio normalizado, de la zona que se calcula alrededor de
    /// lo que se mira para los objetos infinitos: llena la vista.
    pub fn zone(&self) -> f64 {
        let h = self.dist * self.tan;
        let aspect = self.size[0] / self.size[1].max(1.0);
        (1.05 * h.hypot(h * aspect)).clamp(2.6, 4.2)
    }

    /// Zona cúbica de `r` unidades normalizadas alrededor de lo que se mira.
    pub fn around(&self, r: f64) -> [[f64; 2]; 3] {
        std::array::from_fn(|k| {
            let h = r * self.unit[k];
            [self.center[k] - h, self.center[k] + h]
        })
    }

    /// Cambio de profundidad por unidad hacia la cámara, a distancia 1.
    pub fn depth_slope(&self) -> f64 {
        if self.orthographic {
            1.0 / (self.far - self.near)
        } else if self.far.is_infinite() {
            self.near
        } else {
            self.near * self.far / (self.far - self.near)
        }
    }

    /// Objeto que cabe en `half` alrededor de `center`: unidades por unidad
    /// normalizada con las que se ve entero, con un margen.
    pub fn frame(&self, corners: &[P3]) -> f64 {
        let (ty, m) = (self.tan, 0.86);
        let tx = ty * self.size[0] / self.size[1].max(1.0);
        corners
            .iter()
            .flat_map(|v| {
                let f = dot(*v, self.forward);
                let side = |a: f64, t: f64| {
                    if self.orthographic {
                        a.abs() / (m * t * self.dist)
                    } else {
                        // |a| ≤ m·t·(d·s + f), con el objeto delante de la cámara.
                        ((a.abs() - m * t * f) / (m * t * self.dist)).max(-f / (0.9 * self.dist))
                    }
                };
                [side(dot(*v, self.right), tx), side(dot(*v, self.up), ty)]
            })
            .fold(0.0, f64::max)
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
            let k = if z.is_infinite() { 1.0 } else { z / (z - n) };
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
            let o = along(x, y, if self.open { -DEEP } else { -40.0 });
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
