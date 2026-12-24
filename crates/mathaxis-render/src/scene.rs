//! Lo que se dibuja en el espacio, sin depender de cómo se dibuja.

use crate::{wgsl, Eye};
use bytemuck::{Pod, Zeroable};
use mathaxis_core::{
    calculus,
    colormap::Colormap,
    document::{Bounds, Camera, ClipPlane, Dash, Fill},
    expr::{Branch, Cond, Expr},
    program::Program,
    strings::{Msg, S},
};
use mathaxis_geometry::{mesh::Mesh, net::Net, surface::SurfaceProgram};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// Instrucciones que admite un sombreador; las expresiones mayores se dibujan
/// con una malla calculada en la CPU.
pub const MAX_SURFACE_OPS: usize = 1200;
pub const MAX_IMPLICIT_OPS: usize = 600;

/// Segmento con extremos redondeados, en las coordenadas de su objeto.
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
    /// Asta de una flecha: se acorta lo que ocupa la punta.
    pub const ARROW: u32 = 16;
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
/// Punta de una flecha que va de `from` a `tip`.
pub struct Cone {
    pub from: [f32; 3],
    /// Longitud en el espacio normalizado; se reduce en flechas cortas.
    pub head: f32,
    pub tip: [f32; 3],
    pub color: [u8; 4],
}

/// Aspecto común de superficies explícitas, paramétricas e implícitas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: [u8; 3],
    pub fill: Fill,
    pub opacity: f32,
    /// Mapa del color que depende del punto, si no es uniforme.
    pub map: Option<Colormap>,
    /// Paso de la malla visible en cada variable; 0 la oculta.
    pub mesh: [f32; 2],
    /// Paso y origen de las curvas de nivel; paso 0 las oculta.
    pub levels: [f32; 2],
    /// Valores de los extremos de la escala de color.
    pub scale: [f32; 2],
}

/// Longitud de la punta de una flecha de grosor `w`.
pub fn arrow_head(w: f32) -> f32 {
    0.045 + 0.018 * w
}

/// Coordenadas propias de un objeto: `usuario = origin + unit · propias`. Mover
/// la cámara solo cambia dos vectores, no la geometría.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub origin: [f64; 3],
    pub unit: [f64; 3],
}

impl Place {
    pub fn of(eye: &Eye) -> Place {
        Place {
            origin: eye.center,
            unit: eye.unit,
        }
    }

    pub fn local(&self, p: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|k| (p[k] - self.origin[k]) / self.unit[k])
    }

    /// Sigue siendo precisa para lo que se ve con esta cámara.
    pub fn suits(&self, eye: &Eye) -> bool {
        (0..3).all(|k| {
            let z = eye.unit[k] / self.unit[k];
            // La forma no debe cambiar: las normales dependen de ella.
            let shape = z / (eye.unit[0] / self.unit[0]);
            (0.06..16.0).contains(&z)
                && (shape - 1.0).abs() < 1e-9
                && ((eye.center[k] - self.origin[k]) / self.unit[k]).abs() < 16.0
        })
    }
}

/// Rejilla infinita sobre el plano de coordenadas perpendicular a `axis`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floor {
    pub axis: usize,
    pub color: [u8; 3],
    /// Posición del plano y del origen del usuario, normalizadas.
    pub at: f32,
    pub origin: [f32; 2],
    /// Separación de las líneas menores en cada dirección y cuántas hay por mayor.
    pub step: [f32; 2],
    pub ratio: f32,
    /// Posición de una línea mayor cercana al centro.
    pub phase: [f32; 2],
    pub polar: bool,
    pub radius: f32,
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

/// Color de la superficie: el de la fila o el de la salida `tint`.
fn paint(p: &Program, tint: Option<usize>) -> Result<String, Msg> {
    let Some(k) = tint else {
        return Ok(include_str!("shaders/paint_flat.wgsl").into());
    };
    Ok(wgsl::function_of(p, "tint", k..k + 1)?
        + &Colormap::wgsl()
        + include_str!("shaders/paint_tint.wgsl"))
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
        src += &paint(p, s.tint)?;
        src += include_str!("shaders/peel.wgsl");
        src += include_str!("shaders/surface.wgsl");
        Ok(Shader::finish(src, p.ops.len(), false, p))
    }

    /// `f` y su gradiente con las coordenadas `x`, `y`, `z`.
    /// `tint` es la expresión de esas coordenadas que da el color.
    pub fn implicit(f: &Expr, only: &[Cond], tint: Option<&Expr>) -> Result<Shader, Msg> {
        let xyz = ["x", "y", "z"];
        let grad: Option<Vec<Expr>> = xyz.iter().map(|v| calculus::diff(f, v, 1).ok()).collect();
        let f = restricted(f, only);
        let exact = grad.and_then(|d| {
            let e: Vec<&Expr> = std::iter::once(&f).chain(&d).chain(tint).collect();
            Program::new(&e, &xyz)
                .ok()
                .filter(|p| p.ops.len() <= MAX_IMPLICIT_OPS)
        });
        let has_grad = exact.is_some();
        let p = match exact {
            Some(p) => p,
            None => {
                let e: Vec<&Expr> = std::iter::once(&f).chain(tint).collect();
                Program::new(&e, &xyz)?
            }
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
    let h = 4e-3 * g.unit.xyz * g.size.xyz;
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
        src += &paint(&p, tint.map(|_| p.outs.len() - 1))?;
        src += include_str!("shaders/peel.wgsl");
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

/// Red del dominio de una superficie, lista para la GPU.
#[derive(Clone, Debug)]
pub struct Grid {
    pub at: Arc<Vec<[f32; 3]>>,
    pub index: Arc<Vec<u32>>,
}

impl From<Net> for Grid {
    fn from(n: Net) -> Grid {
        Grid {
            at: Arc::new(n.at),
            index: Arc::new(n.triangles.into_flattened()),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Shape {
    Surface {
        shader: Arc<Shader>,
        params: Vec<f32>,
        dom: [[f64; 2]; 2],
        /// Límites del usuario en cada eje; lo libre llega a ±∞.
        volume: [[f64; 2]; 3],
        look: Look,
        /// Red del dominio adaptada a la curvatura; sin ella, celdas iguales.
        net: Option<Grid>,
    },
    Implicit {
        shader: Arc<Shader>,
        params: Vec<f32>,
        /// Caja, en unidades del usuario, donde se busca la superficie.
        volume: [[f64; 2]; 3],
        look: Look,
    },
    Floor(Floor),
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
    /// Coordenadas de las líneas, mallas y flechas.
    pub place: Place,
    /// Se desvanece hacia el borde de la zona calculada: es infinito.
    pub fade: bool,
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub camera: Camera,
    pub bounds: Bounds,
    pub equal: bool,
    /// Sin caja.
    pub open: bool,
    pub lighting: bool,
    /// Sombras suaves donde las superficies se juntan.
    pub occlusion: bool,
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
        format!("{head:?}{}{}", self.equal, self.open).hash(&mut h);
        (self.lighting, self.occlusion, self.dark).hash(&mut h);
        for i in &self.items {
            i.id.hash(&mut h);
            format!("{:?}{}", i.place, i.fade).hash(&mut h);
            match &i.shape {
                Shape::Surface {
                    shader,
                    params,
                    dom,
                    volume,
                    look,
                    net,
                } => {
                    shader.key.hash(&mut h);
                    net.as_ref().map(|n| Arc::as_ptr(&n.at)).hash(&mut h);
                    h.write(bytemuck::cast_slice(params));
                    format!("{dom:?}{volume:?}{look:?}").hash(&mut h);
                }
                Shape::Implicit {
                    shader,
                    params,
                    volume,
                    look,
                } => {
                    shader.key.hash(&mut h);
                    h.write(bytemuck::cast_slice(params));
                    format!("{volume:?}{look:?}").hash(&mut h);
                }
                Shape::Floor(f) => format!("{f:?}").hash(&mut h),
                Shape::Lines(l) => h.write(bytemuck::cast_slice(l)),
                // Las mallas y los conos se guardan y se comparten.
                Shape::Mesh { vertices, .. } => Arc::as_ptr(vertices).hash(&mut h),
                Shape::Cones(c) => h.write(bytemuck::cast_slice(c)),
            }
        }
        h.finish()
    }
}

/// Prepara una malla de la CPU para dibujarla. `to_local` pasa a las
/// coordenadas del objeto, donde también se calculan las normales.
pub fn mesh_shape(
    m: &Mesh,
    to_local: &dyn Fn([f64; 3]) -> [f64; 3],
    color: [u8; 4],
    flags: u32,
) -> Shape {
    mesh_painted(m, to_local, &|_| color, flags)
}

/// Como [`mesh_shape`], con un color para cada vértice.
pub fn mesh_painted(
    m: &Mesh,
    to_local: &dyn Fn([f64; 3]) -> [f64; 3],
    color: &dyn Fn(usize) -> [u8; 4],
    flags: u32,
) -> Shape {
    let points = m.points.iter().map(|p| to_local(*p)).collect();
    let n = Mesh {
        points,
        triangles: m.triangles.clone(),
        ..Default::default()
    };
    let f = |p: [f64; 3]| p.map(|x| x as f32);
    let vertices = n
        .points
        .iter()
        .zip(n.normals())
        .enumerate()
        .map(|(k, (p, n))| Vertex {
            q: f(*p),
            flags,
            normal: f(n),
            color: color(k),
        })
        .collect();
    let translucent = (0..m.points.len()).any(|k| color(k)[3] < 255);
    Shape::Mesh {
        vertices: Arc::new(vertices),
        indices: Arc::new(m.triangles.iter().flatten().copied().collect()),
        translucent,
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
