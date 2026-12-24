//! Escena del espacio: caja, ejes, rejilla y piezas convertidas en geometría.

use crate::{
    pieces::{Piece, Prim},
    plane::tone_color,
    theme::Tokens,
};
use egui::Color32;
use mathaxis_core::document::{Coords, Style, View};
use mathaxis_geometry::{
    mesh::{dot, sub, Mesh},
    ticks,
};
use mathaxis_render::{
    scene::{self, dash_kind, kind, Cone, Floor, Seg},
    Eye, Shape,
};
use std::sync::Arc;

pub type P3 = [f64; 3];

/// Texto que se dibuja encima de la imagen, en unidades del usuario.
#[derive(Clone, Debug)]
pub struct Tag {
    pub at: P3,
    pub text: String,
    pub color: Color32,
    /// Desplazamiento en puntos.
    pub shift: [f32; 2],
    pub axis: bool,
    /// Marca de un eje que atraviesa la escena: una superficie puede taparla.
    pub tick: bool,
}

fn f32s(p: P3) -> [f32; 3] {
    p.map(|x| x as f32)
}

fn rgba(c: Color32, a: f32) -> [u8; 4] {
    [c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8]
}

/// Convierte las piezas de una fila. `norm` pasa a las coordenadas del objeto.
pub fn shapes(
    list: &[&Piece],
    own: Color32,
    style: &Style,
    dark: bool,
    norm: &dyn Fn(P3) -> P3,
) -> (Vec<Shape>, Vec<Tag>) {
    let (mut segs, mut cones, mut out, mut tags) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for k in list {
        let base = tone_color(k.tone, own, dark);
        let c = rgba(base, k.alpha);
        let w = (style.width * k.width).max(0.8);
        match &k.prim {
            Prim::Line(l) => {
                let q: Vec<[f32; 3]> = l.iter().map(|p| f32s(norm(*p))).collect();
                let d = dash_kind(k.dash.unwrap_or(style.dash)) | kind::CLIP;
                scene::polyline(&mut segs, &q, w, c, d);
            }
            Prim::Point(p) => segs.push(scene::point(
                f32s(norm(*p)),
                4.0 + 2.6 * w,
                rgba(base, 1.0),
                kind::BALL | kind::CLIP,
            )),
            Prim::Fill(v, t) => {
                let m = Mesh {
                    points: v.clone(),
                    triangles: t.clone(),
                    ..Default::default()
                };
                // Una pizca por encima del plano de la rejilla.
                out.push(scene::mesh_shape(&m, norm, c, 1));
            }
            Prim::Arrow(a, b) => arrow(&mut segs, &mut cones, norm(*a), norm(*b), w, c),
            Prim::Dots(_) => {}
            Prim::Cloud(v) => segs.extend(v.iter().map(|p| {
                scene::point(
                    f32s(norm(*p)),
                    1.4 + 1.6 * w,
                    rgba(base, 1.0),
                    kind::BALL | kind::CLIP,
                )
            })),
            Prim::Name(p, s) => tags.push(Tag {
                at: *p,
                text: s.clone(),
                color: base,
                shift: [14.0, -14.0],
                axis: false,
                tick: false,
            }),
            Prim::Label(p, s) => tags.push(Tag {
                at: *p,
                text: s.clone(),
                color: base,
                shift: [0.0, 0.0],
                axis: false,
                tick: false,
            }),
        }
    }
    if !cones.is_empty() {
        out.push(Shape::Cones(Arc::new(cones)));
    }
    if !segs.is_empty() {
        out.push(Shape::Lines(Arc::new(segs)));
    }
    (out, tags)
}

fn arrow(segs: &mut Vec<Seg>, cones: &mut Vec<Cone>, a: P3, b: P3, w: f32, c: [u8; 4]) {
    if a == b || !a.iter().chain(&b).all(|x| x.is_finite()) {
        return;
    }
    // La punta la forma el sombreador: su tamaño no depende del zoom.
    segs.push(Seg {
        a: f32s(a),
        width: w,
        b: f32s(b),
        along: 0.0,
        color: c,
        kind: kind::ARROW,
    });
    cones.push(Cone {
        from: f32s(a),
        head: scene::arrow_head(w),
        tip: f32s(b),
        color: c,
    });
}

/// Paso de las marcas en cada eje.
pub fn steps(eye: &Eye) -> P3 {
    std::array::from_fn(|k| ticks::nice_step(eye.hi[k] - eye.lo[k], 6.0))
}

/// Caja, rejilla del suelo y paredes, ejes y sus etiquetas.
pub fn frame(eye: &Eye, view: &View, t: &Tokens) -> (Vec<Seg>, Vec<Tag>) {
    let (mut segs, mut tags) = (Vec::new(), Vec::new());
    let (lo, hi) = (eye.lo, eye.hi);
    let back = eye.back_faces();
    let step = steps(eye);
    let line = |segs: &mut Vec<Seg>, a: P3, b: P3, w: f32, c: [u8; 4]| {
        segs.push(Seg {
            a: f32s(eye.to_norm(a)),
            width: w,
            b: f32s(eye.to_norm(b)),
            along: 0.0,
            color: c,
            kind: 0,
        });
    };
    let grid = rgba(t.border, 1.0);
    let edge = rgba(t.muted, 0.55);
    let face = |k: usize| if back[k] == 1 { hi[k] } else { lo[k] };
    if view.grid {
        for k in 0..3 {
            // Cara posterior perpendicular al eje k.
            let (u, v) = ((k + 1) % 3, (k + 2) % 3);
            let polar = k == 2 && view.coords != Coords::Cartesian;
            if polar {
                polar_grid(&mut segs, eye, face(2), step[0], grid);
                continue;
            }
            for (a, b) in [(u, v), (v, u)] {
                for x in ticks::multiples(lo[a], hi[a], step[a]) {
                    let mut p = [0.0; 3];
                    p[k] = face(k);
                    p[a] = x;
                    let mut q = p;
                    p[b] = lo[b];
                    q[b] = hi[b];
                    line(&mut segs, p, q, 1.0, grid);
                }
            }
        }
    }
    if view.show_box {
        for k in 0..3 {
            let (u, v) = ((k + 1) % 3, (k + 2) % 3);
            for (a, b) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                // Las aristas que quedan delante de todo se omiten.
                if a != back[u] && b != back[v] {
                    continue;
                }
                let mut p = [0.0; 3];
                p[u] = [lo[u], hi[u]][a];
                p[v] = [lo[v], hi[v]][b];
                let mut q = p;
                p[k] = lo[k];
                q[k] = hi[k];
                line(&mut segs, p, q, 1.1, edge);
            }
        }
    }
    if view.axes {
        for k in 0..3 {
            let inside = (0..3).all(|j| j == k || (lo[j] <= 0.0 && hi[j] >= 0.0));
            if inside {
                let mut p = [0.0; 3];
                p[k] = lo[k];
                let mut q = [0.0; 3];
                q[k] = hi[k];
                line(&mut segs, p, q, 1.5, rgba(t.text2, 0.9));
            }
        }
    }
    if view.axes || view.show_box {
        let front = |k: usize| if back[k] == 1 { lo[k] } else { hi[k] };
        // Dirección hacia fuera de la caja, en pantalla.
        let mid = |p: P3| eye.project(p);
        let center = mid(std::array::from_fn(|k| 0.5 * (lo[k] + hi[k])));
        for k in 0..3 {
            // x e y en la arista delantera del suelo visible; z en la vertical lateral.
            let mut at = [front(0), front(1), face(2)];
            if k == 2 {
                let options = [[face(0), front(1)], [front(0), face(1)]];
                let left = options
                    .iter()
                    .min_by(|a, b| {
                        let x = |o: &[f64; 2]| {
                            mid([o[0], o[1], 0.5 * (lo[2] + hi[2])]).map_or(0.0, |p| p[0])
                        };
                        x(a).total_cmp(&x(b))
                    })
                    .unwrap_or(&options[0]);
                at = [left[0], left[1], 0.0];
            }
            // Se mira de canto: las marcas caerían unas sobre otras.
            let (mut a, mut b) = (at, at);
            a[k] = lo[k];
            b[k] = hi[k];
            let (Some(pa), Some(pb), Some(c)) = (mid(a), mid(b), center) else {
                continue;
            };
            let d = [pb[0] - pa[0], pb[1] - pa[1]];
            let len = d[0].hypot(d[1]);
            if len < 60.0 {
                continue;
            }
            let mut n = [-d[1] / len, d[0] / len];
            let m = [0.5 * (pa[0] + pb[0]) - c[0], 0.5 * (pa[1] + pb[1]) - c[1]];
            if n[0] * m[0] + n[1] * m[1] < 0.0 {
                n = n.map(|x| -x);
            }
            let shift = |r: f64| [(n[0] * r) as f32, (n[1] * r) as f32];
            let marks = ticks::multiples(lo[k], hi[k], step[k]);
            // Si no caben todas, una de cada dos.
            let skip = if len / (marks.len().max(1) as f64) < 26.0 {
                2
            } else {
                1
            };
            for x in marks.into_iter().step_by(skip) {
                let mut p = at;
                p[k] = x;
                tags.push(Tag {
                    at: p,
                    text: ticks::label(x, step[k]),
                    color: t.text2,
                    shift: shift(13.0),
                    axis: false,
                    tick: false,
                });
            }
            let mut p = at;
            p[k] = 0.5 * (lo[k] + hi[k]);
            tags.push(Tag {
                at: p,
                text: ["𝑥", "𝑦", "𝑧"][k].into(),
                color: t.text,
                shift: shift(34.0),
                axis: true,
                tick: false,
            });
        }
    }
    (segs, tags)
}

fn polar_grid(segs: &mut Vec<Seg>, eye: &Eye, z: f64, step: f64, c: [u8; 4]) {
    let far = eye
        .lo
        .iter()
        .take(2)
        .zip(&eye.hi)
        .map(|(a, b)| a.abs().max(b.abs()))
        .fold(0.0, f64::hypot);
    let mut path = |pts: Vec<P3>| {
        let q: Vec<[f32; 3]> = pts.iter().map(|p| f32s(eye.to_norm(*p))).collect();
        scene::polyline(segs, &q, 1.0, c, kind::CLIP);
    };
    for r in ticks::multiples(step, far, step) {
        path(
            (0..=96)
                .map(|i| {
                    let a = f64::from(i) * std::f64::consts::TAU / 96.0;
                    [r * a.cos(), r * a.sin(), z]
                })
                .collect(),
        );
    }
    for i in 0..12 {
        let a = f64::from(i) * std::f64::consts::PI / 6.0;
        path(vec![[0.0, 0.0, z], [far * a.cos(), far * a.sin(), z]]);
    }
}

/// Paso de la rejilla más fina del suelo, y el mismo criterio en altura.
pub fn grain(eye: &Eye) -> P3 {
    let major = if eye.open {
        std::array::from_fn(|k| ticks::nice_step(2.0 * eye.unit[k], 5.0))
    } else {
        steps(eye)
    };
    major.map(|s| {
        let lead = s / 10f64.powf((s.log10() + 1e-9).floor());
        s / if (lead - 2.0).abs() < 0.1 { 4.0 } else { 5.0 }
    })
}

/// Etiquetas y rejilla del espacio abierto: ejes que cruzan toda la vista, sus
/// marcas y un suelo que se desvanece a lo lejos.
pub fn scenery(eye: &Eye, view: &View, t: &Tokens) -> (Vec<Seg>, Vec<Tag>, Option<Floor>) {
    let (mut segs, mut tags) = (Vec::new(), Vec::new());
    // Posición del origen del usuario en la vista.
    let origin = eye.to_norm([0.0; 3]);
    let major: P3 = std::array::from_fn(|k| ticks::nice_step(2.0 * eye.unit[k], 5.0));
    // Una línea del suelo cercana al centro; el resto se cuenta desde ella.
    let near = |k: usize| (eye.center[k] / major[k]).round() * major[k];
    let floor = view.grid.then(|| {
        // De canto el suelo no se ve: se usa la pared que queda de frente.
        let f = eye.forward;
        let flat = f[2].abs() < 0.05;
        let axis = (0..2).find(|k| flat && f[*k].abs() > 0.998).unwrap_or(2);
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        // Dos o cinco divisiones menores, siempre con valores redondos.
        let lead = major[u] / 10f64.powf((major[u].log10() + 1e-9).floor());
        let ratio = if (lead - 2.0).abs() < 0.1 { 4.0 } else { 5.0 };
        let place = |k: usize| ((near(k) - eye.center[k]) / eye.unit[k]) as f32;
        let c = t.border;
        Floor {
            axis,
            color: [c.r(), c.g(), c.b()],
            at: origin[axis] as f32,
            origin: [origin[u] as f32, origin[v] as f32],
            step: [
                (major[u] / ratio / eye.unit[u]) as f32,
                (major[v] / ratio / eye.unit[v]) as f32,
            ],
            ratio: ratio as f32,
            phase: [place(u), place(v)],
            polar: axis == 2
                && view.coords != Coords::Cartesian
                && origin[u].hypot(origin[v]) < 60.0,
            radius: 14.0,
        }
    });
    let floor = floor.filter(|f| f.at.abs() < 8.0);
    if !view.axes {
        return (segs, tags, floor);
    }
    const REACH: f64 = 3.4;
    let inside = |p: [f64; 2], m: f64| {
        p[0] > m && p[1] > m && p[0] < eye.size[0] - m && p[1] < eye.size[1] - m
    };
    let mut shown_zero = false;
    for k in 0..3 {
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        // Recta del eje, o una paralela junto a lo que se mira si queda lejos.
        let mut base = [0.0; 3];
        let mut own = true;
        for a in [i, j] {
            if origin[a].abs() > REACH {
                own = false;
                base[a] = near(a);
                // El suelo es mejor sitio que el aire.
                if a == 2 && origin[2].abs() < 8.0 {
                    base[a] = 0.0;
                }
            }
        }
        let at = |x: f64| {
            let mut p = base;
            p[k] = x;
            p
        };
        let far = |s: f64| at(eye.center[k] + s * 60.0 * eye.unit[k]);
        if origin[i].abs() < 40.0 && origin[j].abs() < 40.0 {
            let mut z = [[0.0; 3]; 2];
            z[0][k] = far(-1.0)[k];
            z[1][k] = far(1.0)[k];
            segs.push(Seg {
                a: f32s(eye.to_norm(z[0])),
                width: 1.4,
                b: f32s(eye.to_norm(z[1])),
                along: 0.0,
                color: rgba(t.text2, 0.85),
                kind: 0,
            });
        }
        // Separación en pantalla entre dos marcas junto a lo que se mira.
        let mid = near(k);
        let (Some(a), Some(b)) = (eye.project(at(mid)), eye.project(at(mid + major[k]))) else {
            continue;
        };
        let d = [b[0] - a[0], b[1] - a[1]];
        let gap = d[0].hypot(d[1]);
        // De canto, las marcas caerían unas sobre otras.
        if gap < 7.0 {
            continue;
        }
        let every = [1.0, 2.0, 5.0, 10.0]
            .into_iter()
            .find(|m| m * gap >= 38.0)
            .unwrap_or(10.0);
        let step = major[k] * every;
        let (lo, hi) = (
            eye.center[k] - REACH * eye.unit[k],
            eye.center[k] + REACH * eye.unit[k],
        );
        // Las etiquetas van hacia abajo o hacia la izquierda del eje.
        let mut n = [-d[1] / gap, d[0] / gap];
        if n[1] < -0.35 || (n[1].abs() <= 0.35 && n[0] > 0.0) {
            n = n.map(|x| -x);
        }
        for x in ticks::multiples(lo, hi, step) {
            let p = at(x);
            if !eye.project(p).is_some_and(|q| inside(q, 6.0)) {
                continue;
            }
            let zero = x == 0.0 && own;
            if zero && shown_zero {
                continue;
            }
            shown_zero |= zero;
            // Marca corta, de tamaño constante en la pantalla.
            let r = 0.5 * eye.pixel_at(eye.to_norm(p)) * eye.size[1] / 130.0;
            let c = eye.to_norm(p);
            let e: P3 = std::array::from_fn(|a| eye.right[a] * n[0] - eye.up[a] * n[1]);
            segs.push(Seg {
                a: f32s(std::array::from_fn(|a| c[a] - e[a] * r)),
                width: 1.2,
                b: f32s(std::array::from_fn(|a| c[a] + e[a] * r)),
                along: 0.0,
                color: rgba(t.text2, 0.85),
                kind: 0,
            });
            tags.push(Tag {
                at: p,
                text: ticks::label(x, step),
                color: t.text2,
                shift: [(n[0] * 13.0) as f32, (n[1] * 11.0) as f32],
                axis: false,
                tick: true,
            });
        }
        // El nombre va junto al extremo positivo visible.
        let name = (1..=60)
            .rev()
            .map(|s| at(eye.center[k] + f64::from(s) / 60.0 * REACH * 1.15 * eye.unit[k]))
            .find(|p| eye.project(*p).is_some_and(|q| inside(q, 30.0)));
        if let Some(p) = name {
            tags.push(Tag {
                at: p,
                text: ["𝑥", "𝑦", "𝑧"][k].into(),
                color: t.text,
                shift: [(-n[0] * 15.0) as f32, (-n[1] * 15.0) as f32],
                axis: true,
                tick: false,
            });
        }
    }
    (segs, tags, floor)
}

/// Aristas de una región elegida para exportar.
pub fn region_outline(eye: &Eye, r: &[[f64; 2]; 3], c: Color32) -> Vec<Seg> {
    let mut out = Vec::new();
    for k in 0..3 {
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        for (a, b) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let mut p = [0.0; 3];
            p[u] = r[u][a];
            p[v] = r[v][b];
            p[k] = r[k][0];
            let mut q = p;
            q[k] = r[k][1];
            let l = [f32s(eye.to_norm(p)), f32s(eye.to_norm(q))];
            scene::polyline(&mut out, &l, 1.6, rgba(c, 0.95), kind::DASHED);
        }
    }
    out
}

/// Contorno de un plano de corte dentro de la caja o de lo que se ve.
pub fn clip_outline(eye: &Eye, n: P3, d: f64, c: Color32) -> Vec<Seg> {
    let mut eye = *eye;
    if eye.open {
        let r = eye.around(2.0);
        eye.half = [2.0; 3];
        eye.lo = r.map(|r| r[0]);
        eye.hi = r.map(|r| r[1]);
    }
    let eye = &eye;
    let mut pts: Vec<P3> = Vec::new();
    for k in 0..3 {
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        for (a, b) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let mut p = [0.0; 3];
            p[u] = [eye.lo[u], eye.hi[u]][a];
            p[v] = [eye.lo[v], eye.hi[v]][b];
            p[k] = eye.lo[k];
            let s0 = dot(n, p) - d;
            p[k] = eye.hi[k];
            let s1 = dot(n, p) - d;
            if (s0 <= 0.0) != (s1 <= 0.0) {
                p[k] = eye.lo[k] + (eye.hi[k] - eye.lo[k]) * s0 / (s0 - s1);
                pts.push(p);
            }
        }
    }
    if pts.len() < 3 {
        return Vec::new();
    }
    let q: Vec<P3> = pts.iter().map(|p| eye.to_norm(*p)).collect();
    let m = q.iter().fold([0.0; 3], |a, p| {
        std::array::from_fn(|k| a[k] + p[k] / q.len() as f64)
    });
    let nn = mathaxis_geometry::mesh::unit(std::array::from_fn(|k| n[k] * eye.unit[k]));
    let e1 = mathaxis_geometry::mesh::unit(sub(q[0], m));
    let e2 = mathaxis_geometry::mesh::cross(nn, e1);
    let mut order: Vec<(f64, P3)> = q
        .iter()
        .map(|p| {
            let r = sub(*p, m);
            (dot(r, e2).atan2(dot(r, e1)), *p)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut l: Vec<[f32; 3]> = order.iter().map(|p| f32s(p.1)).collect();
    l.push(l[0]);
    let mut out = Vec::new();
    scene::polyline(&mut out, &l, 1.4, rgba(c, 0.9), kind::DASHED);
    out
}
