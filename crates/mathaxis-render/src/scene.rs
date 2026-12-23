//! Lo que se dibuja en el espacio, sin depender de cómo se dibuja.

use crate::wgsl;
use bytemuck::{Pod, Zeroable};
use mathaxis_core::{
    calculus,
    document::{Bounds, Camera, ClipPlane, Dash, Fill},
    expr::{Branch, Cond, Expr},
    program::Program,
    strings::{Msg, S},
};
use mathaxis_geometry::{mesh::Mesh, surface::SurfaceProgram};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// Instrucciones que admite un sombreador; las expresiones mayores se dibujan
/// con una malla calculada en la CPU.
pub const MAX_SURFACE_OPS: usize = 1200;
pub const MAX_IMPLICIT_OPS: usize = 600;

/// Segmento con extremos redondeados, en coordenadas normalizadas.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct Seg {
    pub a: [f32; 3],
    pub width: f32,
    pub b: [f32; 3],
    pub along: f32,
    pub color: [u8; 4],
    pub kind: u32,
}

pub mod kind {
    pub const DASHED: u32 = 1;
    pub const DOTTED: u32 = 2;
    /// Punto sombreado como una esfera.
    pub const BALL: u32 = 4;
    /// Se recorta con la caja y los planos de corte.
    pub const CLIP: u32 = 8;
}

pub fn dash_kind(d: Dash) -> u32 {
    match d {
        Dash::Solid => 0,
        Dash::Dashed => kind::DASHED,
        Dash::Dotted => kind::DOTTED,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct Vertex {
    pub q: [f32; 3],
    /// 1: se recorta; 2: se ilumina.
    pub flags: u32,
    pub normal: [f32; 3],
    pub color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct Cone {
    pub base: [f32; 3],
    pub radius: f32,
    pub tip: [f32; 3],
    pub color: [u8; 4],
}

/// Aspecto común de superficies explícitas, paramétricas e implícitas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: [u8; 3],
    pub fill: Fill,
    pub opacity: f32,
    pub by_height: bool,
    /// Paso de la malla visible en cada variable; 0 la oculta.
    pub mesh: [f32; 2],
    /// Paso y origen de las curvas de nivel; paso 0 las oculta.
    pub levels: [f32; 2],
}

/// Sombreador generado para una expresión.
#[derive(Clone, Debug)]
pub struct Shader {
    pub source: String,
    pub key: u64,
    pub ops: usize,
    pub implicit: bool,
    /// Parámetros en el orden en que se escriben en el bloque de uniformes.
    pub params: Vec<mathaxis_core::expr::Sym>,
}

fn outputs(n: usize) -> String {
    format!("var<private> o: array<f32, {n}>;\n")
}

impl Shader {
    fn finish(source: String, ops: usize, implicit: bool, p: &Program) -> Shader {
        let mut h = DefaultHasher::new();
        source.hash(&mut h);
        Shader {
            key: h.finish(),
            source,
            ops,
            implicit,
            params: p.params.clone(),
        }
    }

    pub fn surface(s: &SurfaceProgram) -> Result<Shader, Msg> {
        let p = &s.prog;
        if p.ops.len() > MAX_SURFACE_OPS {
            return Err(S::TooComplex.into());
        }
        let mut src = String::from(include_str!("shaders/common.wgsl"));
        src += include_str!("shaders/item.wgsl");
        src += &outputs(if s.derivatives { 9 } else { 3 });
        src += wgsl::HELPERS;
        src += &wgsl::function(p, "position", 3)?;
        if s.derivatives {
            src += &wgsl::function(p, "full", 9)?;
            src += include_str!("shaders/tangents_exact.wgsl");
        } else {
            src += include_str!("shaders/tangents_numeric.wgsl");
        }
        src += include_str!("shaders/surface.wgsl");
        Ok(Shader::finish(src, p.ops.len(), false, p))
    }

    /// `f` y su gradiente con las coordenadas `x`, `y`, `z`.
    pub fn implicit(f: &Expr, only: &[Cond]) -> Result<Shader, Msg> {
        let xyz = ["x", "y", "z"];
        let grad: Option<Vec<Expr>> = xyz.iter().map(|v| calculus::diff(f, v, 1).ok()).collect();
        let f = restricted(f, only);
        let exact = grad.and_then(|d| {
            let e: Vec<&Expr> = std::iter::once(&f).chain(&d).collect();
            Program::new(&e, &xyz)
                .ok()
                .filter(|p| p.ops.len() <= MAX_IMPLICIT_OPS)
        });
        let has_grad = exact.is_some();
        let p = match exact {
            Some(p) => p,
            None => Program::one(&f, &xyz)?,
        };
        if p.ops.len() > MAX_IMPLICIT_OPS {
            return Err(S::TooComplex.into());
        }
        let mut src = String::from(include_str!("shaders/common.wgsl"));
        src += include_str!("shaders/item.wgsl");
        src += &outputs(4);
        src += wgsl::HELPERS;
        src += &wgsl::function(&p, "value", 1)?;
        if has_grad {
            src += &wgsl::function(&p, "gradient", 4)?;
        } else {
            src += "fn gradient(c: vec4f) -> bool {
    let h = 2e-3 * (g.hi.xyz - g.lo.xyz);
    var d: vec3f;
    for (var k = 0; k < 3; k++) {
        var e = vec4f(0.0);
        e[k] = h[k];
        var ok = value(c + e);
        let a = o[0];
        ok = value(c - e);
        d[k] = (a - o[0]) / (2.0 * h[k]);
    }
    let ok = value(c);
    o[1] = d.x; o[2] = d.y; o[3] = d.z;
    return ok;
}
";
        }
        src += include_str!("shaders/implicit.wgsl");
        // Instrucciones de una sola evaluación de `f`, que es lo que se repite.
        let one = Program::one(&f, &xyz).map_or(p.ops.len(), |p| p.ops.len());
        Ok(Shader::finish(src, one, true, &p))
    }
}

/// `f` limitada a donde se cumplen las condiciones.
pub fn restricted(f: &Expr, only: &[Cond]) -> Expr {
    if only.is_empty() {
        return f.clone();
    }
    Expr::Piecewise(
        vec![Branch {
            conds: only.to_vec(),
            value: f.clone(),
        }],
        None,
    )
}

#[derive(Clone, Debug)]
pub enum Shape {
    Surface {
        shader: Arc<Shader>,
        params: Vec<f32>,
        dom: [[f64; 2]; 2],
        look: Look,
    },
    Implicit {
        shader: Arc<Shader>,
        params: Vec<f32>,
        look: Look,
    },
    Lines(Arc<Vec<Seg>>),
    Mesh {
        vertices: Arc<Vec<Vertex>>,
        indices: Arc<Vec<u32>>,
        translucent: bool,
    },
    Cones(Arc<Vec<Cone>>),
}

/// Objeto de la escena. `id` identifica la fila: mientras se compila su nuevo
/// sombreador se sigue dibujando la versión anterior.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub shape: Shape,
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub camera: Camera,
    pub bounds: Bounds,
    pub equal: bool,
    pub lighting: bool,
    pub dark: bool,
    pub clips: Vec<ClipPlane>,
    pub items: Vec<Item>,
}

impl Scene {
    /// Resumen del contenido: si no cambia, la imagen anterior sigue valiendo.
    pub fn key(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        let head = (&self.camera, &self.bounds, &self.clips);
        format!("{head:?}{}{}{}", self.equal, self.lighting, self.dark).hash(&mut h);
        for i in &self.items {
            i.id.hash(&mut h);
            match &i.shape {
                Shape::Surface {
                    shader,
                    params,
                    dom,
                    look,
                } => {
                    shader.key.hash(&mut h);
                    h.write(bytemuck::cast_slice(params));
                    format!("{dom:?}{look:?}").hash(&mut h);
                }
                Shape::Implicit {
                    shader,
                    params,
                    look,
                } => {
                    shader.key.hash(&mut h);
                    h.write(bytemuck::cast_slice(params));
                    format!("{look:?}").hash(&mut h);
                }
                Shape::Lines(l) => h.write(bytemuck::cast_slice(l)),
                // Las mallas y los conos se guardan y se comparten.
                Shape::Mesh { vertices, .. } => Arc::as_ptr(vertices).hash(&mut h),
                Shape::Cones(c) => h.write(bytemuck::cast_slice(c)),
            }
        }
        h.finish()
    }
}

/// Prepara una malla de la CPU para dibujarla.
pub fn mesh_shape(
    m: &Mesh,
    to_norm: &dyn Fn([f64; 3]) -> [f64; 3],
    color: [u8; 4],
    flags: u32,
) -> Shape {
    let points = m.points.iter().map(|p| to_norm(*p)).collect();
    let n = Mesh {
        points,
        triangles: m.triangles.clone(),
    };
    let f = |p: [f64; 3]| p.map(|x| x as f32);
    let vertices = n
        .points
        .iter()
        .zip(n.normals())
        .map(|(p, n)| Vertex {
            q: f(*p),
            flags,
            normal: f(n),
            color,
        })
        .collect();
    Shape::Mesh {
        vertices: Arc::new(vertices),
        indices: Arc::new(m.triangles.iter().flatten().copied().collect()),
        translucent: color[3] < 255,
    }
}

/// Segmentos de una polilínea ya normalizada.
pub fn polyline(out: &mut Vec<Seg>, line: &[[f32; 3]], width: f32, color: [u8; 4], kind: u32) {
    let mut along = 0.0;
    for w in line.windows(2) {
        out.push(Seg {
            a: w[0],
            width,
            b: w[1],
            along,
            color,
            kind,
        });
        let d: f32 = (0..3).map(|k| (w[1][k] - w[0][k]).powi(2)).sum();
        along += d.sqrt();
    }
}

pub fn point(at: [f32; 3], width: f32, color: [u8; 4], kind: u32) -> Seg {
    Seg {
        a: at,
        width,
        b: at,
        along: 0.0,
        color,
        kind,
    }
}
