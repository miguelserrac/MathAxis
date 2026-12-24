//! Mapas de color. Todos crecen en claridad de principio a fin, salvo el
//! divergente, de modo que se leen igual con daltonismo o en blanco y negro.

use crate::strings::S;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colormap {
    /// Negro, naranja y crema: los colores de la interfaz.
    #[default]
    Ember,
    Viridis,
    Cividis,
    Magma,
    Gray,
    /// Azul y naranja con el centro neutro, para cantidades con signo.
    Balance,
    /// Azul, gris y naranja quemado: el del color por altura de la versión 0.1.
    Relief,
}

const N: usize = 10;

impl Colormap {
    pub const ALL: [Colormap; 7] = [
        Colormap::Ember,
        Colormap::Viridis,
        Colormap::Cividis,
        Colormap::Magma,
        Colormap::Gray,
        Colormap::Balance,
        Colormap::Relief,
    ];

    pub fn label(self) -> S {
        match self {
            Colormap::Ember => S::MapEmber,
            Colormap::Viridis => S::MapViridis,
            Colormap::Cividis => S::MapCividis,
            Colormap::Magma => S::MapMagma,
            Colormap::Gray => S::MapGray,
            Colormap::Balance => S::MapBalance,
            Colormap::Relief => S::MapRelief,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Colormap::Ember => "ember",
            Colormap::Viridis => "viridis",
            Colormap::Cividis => "cividis",
            Colormap::Magma => "magma",
            Colormap::Gray => "gray",
            Colormap::Balance => "balance",
            Colormap::Relief => "relief",
        }
    }

    pub fn index(self) -> usize {
        Colormap::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    fn stops(self) -> [u32; N] {
        match self {
            Colormap::Ember => [
                0x12100F, 0x33201A, 0x5A3019, 0x874213, 0xB5560E, 0xE06C16, 0xF78A3A, 0xFBAA6B,
                0xFDCBA0, 0xFFEEDC,
            ],
            Colormap::Viridis => [
                0x440154, 0x482878, 0x3E4989, 0x31688E, 0x26828E, 0x1F9E89, 0x35B779, 0x6ECE58,
                0xB5DE2B, 0xFDE725,
            ],
            Colormap::Cividis => [
                0x00224E, 0x123570, 0x3B496C, 0x575D6D, 0x707173, 0x8A8678, 0xA59C74, 0xC3B369,
                0xE1CC55, 0xFEE838,
            ],
            Colormap::Magma => [
                0x000004, 0x180F3D, 0x440F76, 0x721F81, 0x9E2F7F, 0xCD4071, 0xF1605D, 0xFD9668,
                0xFECA8D, 0xFCFDBF,
            ],
            Colormap::Gray => [
                0x101113, 0x26282B, 0x3E4043, 0x57595D, 0x717478, 0x8C8F93, 0xA8ABAF, 0xC4C7CB,
                0xE1E3E6, 0xFBFCFD,
            ],
            Colormap::Balance => [
                0x1F4E8C, 0x3B73B5, 0x6A9FD0, 0xA3C7E3, 0xDDE6EC, 0xF1E4D9, 0xF5BF90, 0xEE9247,
                0xCF6412, 0x8F3F08,
            ],
            Colormap::Relief => [
                0x244179, 0x32659A, 0x408ABB, 0x71AAC9, 0xAEC8D1, 0xD5CCBA, 0xE8B584, 0xF19953,
                0xDC6E32, 0xC74311,
            ],
        }
    }

    /// Color de `t`, de 0 a 1, en sRGB de 0 a 1.
    pub fn at(self, t: f64) -> [f64; 3] {
        let s = self.stops();
        let u = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) } * (N - 1) as f64;
        let i = (u as usize).min(N - 2);
        let f = u - i as f64;
        let part = |c: u32, k: usize| f64::from(c >> (16 - 8 * k) & 255) / 255.0;
        std::array::from_fn(|k| part(s[i], k) * (1.0 - f) + part(s[i + 1], k) * f)
    }

    pub fn rgb(self, t: f64) -> [u8; 3] {
        self.at(t).map(|x| (x * 255.0).round() as u8)
    }

    /// Los mismos colores en WGSL: `colormap(mapa, t)` en sRGB.
    pub fn wgsl() -> String {
        let mut list = String::new();
        for m in Colormap::ALL {
            for c in m.stops() {
                let p = |k: u32| f64::from(c >> (16 - 8 * k) & 255) / 255.0;
                list += &format!("vec3f({:.6}, {:.6}, {:.6}),\n", p(0), p(1), p(2));
            }
        }
        format!(
            "const STOPS = array<vec3f, {}>(\n{list});\n\
             fn colormap(m: i32, t: f32) -> vec3f {{\n\
             \x20   var s = STOPS;\n\
             \x20   let u = clamp(t, 0.0, 1.0) * {:.1};\n\
             \x20   let i = min(i32(u), {});\n\
             \x20   let k = clamp(m, 0, {}) * {N} + i;\n\
             \x20   return mix(s[k], s[k + 1], u - f32(i));\n}}\n",
            Colormap::ALL.len() * N,
            (N - 1) as f64,
            N - 2,
            Colormap::ALL.len() - 1
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(c: [f64; 3]) -> f64 {
        let l = c.map(|x| {
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
    }

    #[test]
    fn sequential_maps_only_get_lighter() {
        for m in Colormap::ALL {
            if matches!(m, Colormap::Balance | Colormap::Relief) {
                continue;
            }
            let v: Vec<f64> = (0..=100)
                .map(|k| light(m.at(f64::from(k) / 100.0)))
                .collect();
            assert!(v.windows(2).all(|w| w[1] >= w[0]), "{m:?}");
            assert!(v[100] > 0.6 && v[0] < 0.03, "{m:?}");
        }
        let b = Colormap::Balance;
        let v = [0.0, 0.25, 0.5, 0.75, 1.0].map(|t| light(b.at(t)));
        assert!(v[0] < v[1] && v[1] < v[2] && v[2] > v[3] && v[3] > v[4]);
    }
}
