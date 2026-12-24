//! Documento: lo que se guarda, se deshace y comparten la interfaz y el servidor MCP.

use crate::{
    colormap::Colormap,
    data::{self, DataTable},
    expr::Expr,
    model::Model,
    num::fmt_real,
    parser::{literal, parse_row, scan, RowAst, MAX_INPUT},
    strings::{Msg, S},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};

/// Colores que se asignan por turno a las filas nuevas.
pub const PALETTE: [&str; 6] = [
    "#F57C24", "#C9D1DA", "#5AA9E6", "#7BC67E", "#B48EAD", "#E5C07B",
];

pub const MAX_ROWS: usize = 500;
pub const MAX_PARAMS: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowType {
    #[default]
    Expression,
    Note,
    Folder,
    /// Tabla de datos editable.
    Table,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fill {
    #[default]
    Solid,
    Mesh,
    Translucent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// Aspecto de un objeto. En el archivo solo aparece lo que cambia.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    /// Grosor de línea en píxeles.
    pub width: f32,
    pub dash: Dash,
    pub fill: Fill,
    pub opacity: f32,
    /// Color según la altura.
    pub by_height: bool,
    /// Expresión que da el color de una superficie; vacía, el de la fila.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tint: String,
    /// Valores de los extremos de la escala; sin ellos, los que aparecen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint_range: Option<[f64; 2]>,
    /// Texto anclado al objeto; lo escrito entre `$` se compone como fórmula.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
    /// Lugar del texto a lo largo de una curva, de 0 a 1.
    #[serde(default = "half", skip_serializing_if = "is_half")]
    pub caption_at: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub colormap: Colormap,
    /// Curvas de nivel sobre la superficie.
    pub contours: bool,
    /// Curvas de nivel proyectadas en la base de la caja.
    pub projected: bool,
    pub contour_count: u32,
    /// Malla sobre la superficie sólida.
    pub grid: bool,
    /// Flechas por lado en un campo vectorial.
    pub density: u32,
    pub arrows: bool,
    pub streamlines: bool,
    /// Deja un rastro al moverse.
    #[serde(default, skip_serializing_if = "is_default")]
    pub trail: bool,
    /// Une los puntos de una tabla.
    #[serde(default, skip_serializing_if = "is_default")]
    pub join: bool,
    /// Dibuja los residuos de un ajuste.
    #[serde(default, skip_serializing_if = "is_default")]
    pub residuals: bool,
    /// Partículas que recorren el campo.
    pub flow: bool,
    pub label: bool,
    /// Avance de una transformación lineal, de la identidad (0) a la matriz (1).
    pub progress: f32,
    /// La transformación se muestra como los tres pasos de la SVD.
    pub svd: bool,
    /// Intervalo elegido para cada coordenada o parámetro del objeto. Recorta
    /// con un borde nítido; lo que falta es libre.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub domain: BTreeMap<String, [f64; 2]>,
}

impl Style {
    /// Intervalo elegido para `x`, `y` y `z`; lo libre llega a ±∞.
    pub fn limits(&self) -> [[f64; 2]; 3] {
        ["x", "y", "z"].map(|n| {
            self.domain
                .get(n)
                .copied()
                .unwrap_or([f64::NEG_INFINITY, f64::INFINITY])
        })
    }

    /// Expresión que da el color, si no es uniforme.
    pub fn paint(&self) -> Option<&str> {
        match self.tint.trim() {
            "" => self.by_height.then_some(crate::model::tint::HEIGHT),
            t => Some(t),
        }
    }

    pub fn is_limited(&self) -> bool {
        ["x", "y", "z"].iter().any(|n| self.domain.contains_key(*n))
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width: 2.5,
            dash: Dash::Solid,
            fill: Fill::Solid,
            opacity: 0.55,
            by_height: false,
            tint: String::new(),
            tint_range: None,
            caption: String::new(),
            caption_at: 0.5,
            colormap: Colormap::Ember,
            contours: false,
            projected: false,
            contour_count: 12,
            grid: true,
            density: 12,
            arrows: true,
            streamlines: false,
            trail: false,
            join: false,
            residuals: false,
            flow: false,
            label: true,
            progress: 1.0,
            svd: false,
            domain: BTreeMap::new(),
        }
    }
}

impl Style {
    /// Lleva los valores a su intervalo admitido.
    pub fn sanitize(&mut self) {
        let d = Style::default();
        let fix = |x: f32, lo: f32, hi: f32, d: f32| {
            if x.is_finite() {
                x.clamp(lo, hi)
            } else {
                d
            }
        };
        self.width = fix(self.width, 0.5, 12.0, d.width);
        self.opacity = fix(self.opacity, 0.05, 1.0, d.opacity);
        self.contour_count = self.contour_count.clamp(1, 60);
        self.density = self.density.clamp(3, 40);
        self.progress = fix(self.progress, 0.0, 1.0, 1.0);
        self.caption_at = if self.caption_at.is_finite() {
            self.caption_at.clamp(0.0, 1.0)
        } else {
            0.5
        };
        self.tint_range = self
            .tint_range
            .filter(|r| r[0].is_finite() && r[1].is_finite() && r[0] < r[1]);
        // Un intervalo vacío no significa nada.
        self.domain
            .retain(|_, r| r[0].is_finite() && r[1].is_finite() && r[0] < r[1]);
    }
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
fn half() -> f64 {
    0.5
}
fn is_half(x: &f64) -> bool {
    *x == 0.5
}
fn is_one(x: &f64) -> bool {
    *x == 1.0
}
fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub input: String,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default = "first_color")]
    pub color: String,
    #[serde(default)]
    pub style: Style,
    #[serde(default, rename = "type", skip_serializing_if = "is_default")]
    pub kind: RowType,
    /// Carpeta que contiene la fila.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub collapsed: bool,
    /// Se edita como texto lineal.
    #[serde(default, skip_serializing_if = "is_default")]
    pub text_mode: bool,
    /// Contenido de una tabla.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Arc<DataTable>>,
}

fn first_color() -> String {
    PALETTE[0].into()
}

impl Row {
    pub fn is_expression(&self) -> bool {
        self.kind == RowType::Expression
    }

    /// Color `#RRGGBB` como tres bytes.
    pub fn rgb(&self) -> [u8; 3] {
        parse_color(&self.color).unwrap_or([0xF5, 0x7C, 0x24])
    }
}

pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Animation {
    /// Vuelve al mínimo al llegar al máximo.
    #[default]
    Loop,
    /// Va y viene.
    Bounce,
    Once,
    /// Avanza sin fin, a tantas unidades por segundo como indica su velocidad.
    Clock,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub value: f64,
    #[serde(default = "minus_ten")]
    pub min: f64,
    #[serde(default = "ten")]
    pub max: f64,
    #[serde(default = "hundredth")]
    pub step: f64,
    #[serde(default)]
    pub animation: Animation,
    #[serde(default = "one")]
    pub speed: f64,
}

fn minus_ten() -> f64 {
    -10.0
}
fn ten() -> f64 {
    10.0
}
fn hundredth() -> f64 {
    0.01
}
fn one() -> f64 {
    1.0
}

impl Param {
    pub fn new(name: &str) -> Param {
        // `t` es el tiempo: empieza en cero y no retrocede.
        let time = name == "t";
        Param {
            name: name.into(),
            value: if time { 0.0 } else { 1.0 },
            min: if time { 0.0 } else { -10.0 },
            max: 10.0,
            step: 0.01,
            animation: if time {
                Animation::Clock
            } else {
                Animation::Loop
            },
            speed: 1.0,
        }
    }

    /// Ajusta el valor al paso y a los límites.
    pub fn snap(&self, x: f64) -> f64 {
        let x = if self.step > 0.0 {
            let k = ((x - self.min) / self.step).round();
            // Redondeo decimal: 0.1 + 0.2 debe quedar en 0.3.
            let v = self.min + k * self.step;
            let digits = (-self.step.abs().log10()).ceil().clamp(0.0, 12.0) as usize + 2;
            format!("{v:.digits$}").parse().unwrap_or(v)
        } else {
            x
        };
        self.bounded(x)
    }

    /// El reloj no tiene final.
    fn bounded(&self, x: f64) -> f64 {
        if self.animation == Animation::Clock {
            x.max(self.min)
        } else {
            x.clamp(self.min, self.max)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    #[serde(rename = "2d")]
    D2,
    #[default]
    #[serde(rename = "3d")]
    D3,
    #[serde(rename = "split")]
    Split,
}

/// Qué delimita lo que se dibuja en el espacio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpaceMode {
    /// Nada: los objetos finitos se ven enteros y los infinitos siguen a la vista.
    /// Los límites solo fijan la escala de referencia de la cámara.
    #[default]
    Open,
    /// Una caja con límites que recorta todo lo que sobresale.
    Box,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    /// Acimut y elevación en grados.
    pub yaw: f64,
    pub pitch: f64,
    /// Distancia relativa al tamaño de la caja.
    pub distance: f64,
    /// Punto al que mira, en coordenadas de la caja normalizada.
    pub target: [f64; 3],
    pub orthographic: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: -52.0,
            pitch: 27.0,
            distance: 6.4,
            target: [0.0; 3],
            orthographic: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bounds {
    pub x: [f64; 2],
    pub y: [f64; 2],
    pub z: [f64; 2],
}

impl Default for Bounds {
    fn default() -> Self {
        let r = [-5.0, 5.0];
        Self { x: r, y: r, z: r }
    }
}

impl Bounds {
    pub fn axes(&self) -> [[f64; 2]; 3] {
        [self.x, self.y, self.z]
    }
    pub fn set(&mut self, k: usize, r: [f64; 2]) {
        match k {
            0 => self.x = r,
            1 => self.y = r,
            _ => self.z = r,
        }
    }
    /// Radio que cubre la caja en el plano XY.
    pub fn radius(&self) -> f64 {
        let m = |r: [f64; 2]| r[0].abs().max(r[1].abs());
        m(self.x).min(m(self.y))
    }
}

/// Ventana del plano: centro y unidades por píxel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plane2 {
    pub center: [f64; 2],
    /// Unidades visibles a lo ancho.
    pub width: f64,
    /// Escala vertical respecto a la horizontal (1 = la misma en los dos ejes).
    #[serde(skip_serializing_if = "is_one")]
    pub stretch: f64,
}

impl Default for Plane2 {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            width: 16.0,
            stretch: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipPlane {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Se conserva el lado `n · p ≤ d`.
    pub normal: [f64; 3],
    pub offset: f64,
}

/// Plano `n · p = d` cuyo corte con lo que hay en el espacio se ve en el plano.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub normal: [f64; 3],
    pub offset: f64,
    /// Oculta además el lado `n · p > d`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub cut: bool,
}

/// Coordenadas con las que se leen los puntos y se dibuja la rejilla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Coords {
    #[default]
    Cartesian,
    Polar,
    Cylindrical,
    Spherical,
}

/// Punto fijado al trazar.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub at: [f64; 3],
    /// Se fijó en el plano y no en el espacio.
    #[serde(default, skip_serializing_if = "is_default")]
    pub flat: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub mode: ViewMode,
    pub space: SpaceMode,
    pub camera: Camera,
    pub bounds: Bounds,
    pub plane: Plane2,
    pub clip_planes: Vec<ClipPlane>,
    pub coords: Coords,
    #[serde(skip_serializing_if = "is_true")]
    pub grid: bool,
    #[serde(skip_serializing_if = "is_true")]
    pub axes: bool,
    #[serde(skip_serializing_if = "is_true")]
    pub show_box: bool,
    #[serde(skip_serializing_if = "is_true")]
    pub lighting: bool,
    /// Misma escala en los tres ejes.
    #[serde(skip_serializing_if = "is_default")]
    pub equal: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<Pin>,
    /// Sombras suaves donde las superficies se juntan.
    #[serde(skip_serializing_if = "is_default")]
    pub occlusion: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            mode: ViewMode::D3,
            space: SpaceMode::Open,
            camera: Camera::default(),
            bounds: Bounds::default(),
            plane: Plane2::default(),
            clip_planes: Vec::new(),
            coords: Coords::Cartesian,
            grid: true,
            axes: true,
            show_box: true,
            lighting: true,
            equal: false,
            pins: Vec::new(),
            occlusion: false,
            section: None,
        }
    }
}

/// Vista a la que se puede volver y que forma parte de una presentación.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    pub name: String,
    #[serde(default)]
    pub view: View,
    /// Filas ocultas en ella; las demás se ven.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

/// Vistas guardadas admitidas y longitud de su nombre.
pub const MAX_VIEWS: usize = 100;
const MAX_VIEW_NAME: usize = 120;

fn check_views(v: &[SavedView]) -> Result<(), Msg> {
    if v.len() > MAX_VIEWS {
        return Err(Msg::with(S::TooManyViews, [MAX_VIEWS.to_string()]));
    }
    for x in v {
        if x.name.trim().is_empty() || x.name.chars().count() > MAX_VIEW_NAME {
            return Err(Msg::with(S::BadViewName, [MAX_VIEW_NAME.to_string()]));
        }
        x.view.check()?;
    }
    Ok(())
}

/// Planos de corte admitidos.
pub const MAX_CLIPS: usize = 3;

impl View {
    /// Planos que ocultan una parte, contando el de la sección si corta.
    pub fn cuts(&self) -> Vec<ClipPlane> {
        let own = self.section.filter(|s| s.cut).map(|s| ClipPlane {
            enabled: true,
            normal: s.normal,
            offset: s.offset,
        });
        let on = self.clip_planes.iter().filter(|c| c.enabled).copied();
        on.chain(own).collect()
    }
}

impl View {
    pub fn check(&self) -> Result<(), Msg> {
        let c = &self.camera;
        let nums = [
            c.yaw,
            c.pitch,
            c.distance,
            self.plane.width,
            self.plane.stretch,
        ]
        .into_iter()
        .chain(c.target)
        .chain(self.plane.center);
        if nums.into_iter().any(|x| !x.is_finite()) {
            return Err(S::BadView.into());
        }
        let stretch = (1e-9..=1e9).contains(&self.plane.stretch);
        if c.distance <= 0.0 || !stretch || !(1e-12..=1e12).contains(&self.plane.width) {
            return Err(S::BadView.into());
        }
        for r in self.bounds.axes() {
            let ok = r[0].is_finite() && r[1].is_finite() && r[1] > r[0] && r[1] - r[0] < 1e12;
            if !ok {
                return Err(S::BadBounds.into());
            }
        }
        if self.clip_planes.len() > MAX_CLIPS {
            return Err(Msg::with(S::TooManyClips, [MAX_CLIPS.to_string()]));
        }
        let planes = self.clip_planes.iter().map(|c| (c.normal, c.offset));
        for (normal, offset) in planes.chain(self.section.map(|s| (s.normal, s.offset))) {
            let n: f64 = normal.iter().map(|x| x * x).sum();
            if !(n.is_finite() && n > 0.0 && offset.is_finite()) {
                return Err(S::BadClip.into());
            }
        }
        if self.pins.len() > 100 || self.pins.iter().flat_map(|p| p.at).any(|x| !x.is_finite()) {
            return Err(S::BadView.into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// Dormand-Prince 5(4) adaptativo.
    Dopri5,
    /// Runge-Kutta clásico de paso fijo.
    Rk4,
    /// Radau IIA de orden 5, implícito, para sistemas rígidos.
    Radau,
    /// Dormand-Prince que pasa a Radau si el sistema resulta ser rígido.
    #[default]
    Auto,
}

/// Sentido en el que una función cruza el cero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Crossing {
    #[default]
    Up,
    Down,
    Both,
}

/// Cruce por cero que se busca mientras se integra.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    /// Función de los estados y de `t`, o una igualdad.
    pub expr: String,
    pub direction: Crossing,
    /// Detiene la solución en el primer cruce.
    pub stop: bool,
}

impl Default for Event {
    fn default() -> Self {
        Self {
            expr: String::new(),
            direction: Crossing::Both,
            stop: false,
        }
    }
}

/// Sección de Poincaré: estados en los que la solución cruza una superficie.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Poincare {
    pub expr: String,
    pub direction: Crossing,
    /// Tiempo que se descarta.
    pub transient: f64,
    /// Puntos por trayectoria.
    pub keep: u32,
}

impl Default for Poincare {
    fn default() -> Self {
        Self {
            expr: String::new(),
            direction: Crossing::Up,
            transient: 50.0,
            keep: 1500,
        }
    }
}

pub const MAX_EVENTS: usize = 8;
/// Puntos de una sección de Poincaré por trayectoria.
pub const MAX_SECTION: u32 = 20_000;
const MAX_EVENT_TEXT: usize = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SimView {
    #[default]
    Trajectory,
    Phase,
    Series,
    /// Diagrama de bifurcación con los datos de [`Study`].
    Bifurcation,
    /// Una trayectoria por cada valor del parámetro.
    Sweep,
    /// Cortes con la sección de [`Poincare`].
    Poincare,
    /// A qué atractor llega cada punto del plano.
    Basins,
    /// Mayor exponente de Lyapunov según el parámetro de [`Study`].
    Lyapunov,
}

impl SimView {
    /// Recorre los valores de un parámetro.
    pub fn is_study(self) -> bool {
        matches!(
            self,
            SimView::Bifurcation | SimView::Sweep | SimView::Lyapunov
        )
    }

    /// Hay una solución que se puede recorrer en el tiempo.
    pub fn moves(self) -> bool {
        !matches!(
            self,
            SimView::Bifurcation | SimView::Sweep | SimView::Poincare | SimView::Lyapunov
        )
    }
}

/// Qué se anota de cada solución en un diagrama de bifurcación.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionKind {
    /// Máximos locales del estado observado.
    #[default]
    Maxima,
    /// Valor observado cuando otro estado cruza un nivel subiendo.
    Poincare,
}

/// Barrido de un parámetro.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Study {
    pub param: String,
    pub from: f64,
    pub to: f64,
    /// Valores del parámetro.
    pub count: u32,
    /// Estado que se representa.
    pub observe: usize,
    pub section: SectionKind,
    /// Estado y nivel de la sección de Poincaré.
    pub cross: usize,
    pub level: f64,
    /// Tiempo (o iteraciones) que se descarta.
    pub transient: f64,
    /// Puntos que se conservan por valor.
    pub keep: u32,
}

impl Default for Study {
    fn default() -> Self {
        Self {
            param: String::new(),
            from: 0.0,
            to: 1.0,
            count: 600,
            observe: 0,
            section: SectionKind::Maxima,
            cross: 0,
            level: 0.0,
            transient: 100.0,
            keep: 100,
        }
    }
}

/// Límites de un barrido: acotan la memoria y el tiempo.
pub const MAX_SWEEP: u32 = 4000;
pub const MAX_KEEP: u32 = 1000;

/// Dibujo mecánico que acompaña a una trayectoria.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mechanism {
    #[default]
    None,
    Pendulum,
    DoublePendulum,
}

/// Comienzo del nombre de los sistemas que son sucesiones.
pub const SEQUENCE: &str = "seq ";

/// Condición de los bordes en los que el usuario no escribe ninguna.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeRule {
    /// Derivada nula: nada entra ni sale.
    #[default]
    Insulated,
    Zero,
    Periodic,
}

/// Dibujo en el plano de una EDP de una dimensión.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PdeLook {
    /// `u(x)` en el instante elegido.
    #[default]
    Profile,
    /// Toda la solución con el tiempo en vertical.
    Map,
}

/// Cálculo y dibujo de una EDP.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PdeOptions {
    /// Intervalos de cada eje; 0 los elige el programa.
    pub nodes: u32,
    /// Paso de tiempo; 0 lo adapta a la tolerancia.
    pub step: f64,
    pub edges: EdgeRule,
    pub look: PdeLook,
    /// Incógnita que se dibuja.
    pub shown: usize,
}

/// Intervalos por eje en una y dos dimensiones.
pub const PDE_NODES: [std::ops::RangeInclusive<u32>; 2] = [8..=4000, 8..=512];

/// Configuración de un sistema dinámico, asociada a sus variables.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Simulation {
    pub system: String,
    pub method: Method,
    pub step: f64,
    pub rtol: f64,
    pub atol: f64,
    pub duration: f64,
    /// Estados iniciales adicionales.
    pub starts: Vec<Vec<f64>>,
    /// Estados que se dibujan en cada eje.
    pub axes: Vec<usize>,
    pub view: SimView,
    pub speed: f64,
    /// Longitud de la estela en unidades de tiempo; 0 la deja completa.
    pub trail: f64,
    pub nullclines: bool,
    pub direction_field: bool,
    pub equilibria: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub mechanism: Mechanism,
    #[serde(skip_serializing_if = "is_default")]
    pub study: Study,
    #[serde(skip_serializing_if = "is_default")]
    pub events: Vec<Event>,
    #[serde(skip_serializing_if = "is_default")]
    pub poincare: Poincare,
    #[serde(skip_serializing_if = "is_default")]
    pub pde: PdeOptions,
}

impl Default for Simulation {
    fn default() -> Self {
        Self {
            system: String::new(),
            method: Method::Auto,
            step: 0.01,
            rtol: 1e-8,
            atol: 1e-10,
            duration: 40.0,
            starts: Vec::new(),
            axes: Vec::new(),
            view: SimView::Trajectory,
            speed: 1.0,
            trail: 0.0,
            nullclines: true,
            direction_field: true,
            equilibria: true,
            mechanism: Mechanism::None,
            study: Study::default(),
            events: Vec::new(),
            poincare: Poincare::default(),
            pde: PdeOptions::default(),
        }
    }
}

/// Trayectorias simultáneas de un sistema.
pub const MAX_STARTS: usize = 24;

impl Simulation {
    pub fn check(&self) -> Result<(), Msg> {
        let pos = |x: f64| x.is_finite() && x > 0.0;
        if !(pos(self.step)
            && pos(self.rtol)
            && pos(self.atol)
            && pos(self.duration)
            && pos(self.speed)
            && self.trail >= 0.0)
            || self.duration > 1e6
            || self.rtol < 1e-13
        {
            return Err(S::BadSimulation.into());
        }
        let q = &self.pde;
        if q.nodes != 0 && !PDE_NODES[0].contains(&q.nodes) {
            let [a, b] = [PDE_NODES[0].start(), PDE_NODES[0].end()].map(u32::to_string);
            return Err(Msg::with(S::PdeNodesRange, [a, b]));
        }
        if !(q.step.is_finite() && q.step >= 0.0) {
            return Err(S::BadSimulation.into());
        }
        let y = &self.study;
        let fine = [y.from, y.to, y.level, y.transient]
            .iter()
            .all(|x| x.is_finite());
        if !fine
            || y.from == y.to
            || !(0.0..=1e6).contains(&y.transient)
            || !(2..=MAX_SWEEP).contains(&y.count)
            || !(1..=MAX_KEEP).contains(&y.keep)
        {
            return Err(S::BadStudy.into());
        }
        let p = &self.poincare;
        if !(0.0..=1e6).contains(&p.transient) || !(1..=MAX_SECTION).contains(&p.keep) {
            return Err(Msg::with(S::BadSection, [MAX_SECTION.to_string()]));
        }
        if self.events.len() > MAX_EVENTS {
            return Err(Msg::with(S::TooManyEvents, [MAX_EVENTS.to_string()]));
        }
        let texts = self.events.iter().map(|e| &e.expr).chain([&p.expr]);
        if texts.into_iter().any(|t| t.len() > MAX_EVENT_TEXT) {
            return Err(S::TooLong.into());
        }
        if self.starts.len() > MAX_STARTS {
            return Err(Msg::with(S::TooManyStarts, [MAX_STARTS.to_string()]));
        }
        if self.starts.iter().flatten().any(|x| !x.is_finite()) {
            return Err(S::BadSimulation.into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub expressions: Vec<Row>,
    #[serde(default)]
    pub parameters: Vec<Param>,
    #[serde(default)]
    pub view: View,
    #[serde(default)]
    pub simulations: Vec<Simulation>,
    /// Vistas guardadas, en el orden en que se presentan.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<SavedView>,
    /// Semilla de las muestras aleatorias que no fijan la suya.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seed: u64,
    /// Unidad de los ángulos en las funciones trigonométricas.
    #[serde(default, skip_serializing_if = "AngleUnit::is_radians")]
    pub angles: AngleUnit,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AngleUnit {
    #[default]
    Radians,
    Degrees,
}

impl AngleUnit {
    pub fn is_radians(&self) -> bool {
        *self == AngleUnit::Radians
    }
}

impl Document {
    pub fn row(&self, id: &str) -> Result<&Row, Msg> {
        self.expressions
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| Msg::with(S::NoSuchRow, [id.to_owned()]))
    }

    /// Tablas del documento con la fila que las contiene.
    pub fn tables(&self) -> impl Iterator<Item = (&Row, &Arc<DataTable>)> {
        self.expressions
            .iter()
            .filter_map(|r| Some((r, r.data.as_ref()?)))
    }

    /// El nombre ya lo usa una columna, un parámetro o una fila.
    pub fn is_taken(&self, name: &str) -> bool {
        self.tables()
            .flat_map(|(_, t)| t.columns())
            .any(|c| data::canonical_name(&c.name).as_deref() == Some(name))
            || self.param(name).is_some()
            || Model::build(self).is_defined(name)
    }

    /// Copia de una tabla con nombres que no estén en uso.
    fn renamed(&self, t: &DataTable) -> Result<DataTable, Msg> {
        let names = data::default_names(t.columns().len(), &|n| self.is_taken(n));
        let pairs: Vec<(Option<String>, String)> = t
            .columns()
            .iter()
            .map(|c| data::canonical_name(&c.name))
            .zip(names.iter().cloned())
            .collect();
        t.with(|cols| {
            for (c, (_, n)) in cols.iter_mut().zip(&pairs) {
                c.name = n.clone();
                if let Ok(RowAst::Expr(e, _)) = parse_row(&c.formula, &Default::default()) {
                    let new = |v: &str| {
                        pairs
                            .iter()
                            .find(|(old, _)| old.as_deref() == Some(v))
                            .map(|(_, n)| Expr::var(&data::canonical_name(n).unwrap_or_default()))
                    };
                    c.formula = crate::print::to_text(&e.subst(&new), true);
                }
            }
        })
    }

    pub fn index(&self, id: &str) -> Result<usize, Msg> {
        self.expressions
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| Msg::with(S::NoSuchRow, [id.to_owned()]))
    }

    pub fn param(&self, name: &str) -> Option<&Param> {
        self.parameters.iter().find(|p| p.name == name)
    }

    pub fn value(&self, name: &str) -> Option<f64> {
        self.param(name).map(|p| p.value)
    }

    fn fresh_id(&self) -> String {
        let max = self
            .expressions
            .iter()
            .filter_map(|r| r.id.strip_prefix('e')?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        format!("e{}", max.saturating_add(1))
    }

    /// Color de la siguiente fila dibujable.
    fn next_color(&self) -> String {
        let n = self
            .expressions
            .iter()
            .filter(|r| r.data.is_some() || r.is_expression() && !r.input.trim().is_empty())
            .count();
        PALETTE[n % PALETTE.len()].into()
    }

    pub fn simulation(&self, system: &str) -> Simulation {
        let mut plain = Simulation::default();
        if system.starts_with(SEQUENCE) {
            plain.view = SimView::Series;
        }
        self.simulations
            .iter()
            .find(|s| s.system == system)
            .cloned()
            .unwrap_or_else(|| Simulation {
                system: system.into(),
                ..plain
            })
    }

    /// Sincroniza los parámetros con las filas `a = 1.5`.
    fn sync_literals(&mut self) {
        let ctx = scan(
            self.expressions
                .iter()
                .filter(|r| r.is_expression())
                .map(|r| r.input.as_str()),
        );
        let mut found: Vec<(String, f64)> = Vec::new();
        for r in self.expressions.iter().filter(|r| r.is_expression()) {
            if let Ok(RowAst::Eq(Expr::Var(n), rhs, _)) = parse_row(&r.input, &ctx) {
                if let Some(x) = literal(&rhs) {
                    found.push((n.to_string(), x));
                }
            }
        }
        // Una coordenada solo es parámetro si algún sistema la usa así.
        let model = found
            .iter()
            .any(|(n, _)| crate::parser::RESERVED.contains(&n.as_str()) && n != "t")
            .then(|| Model::build(self));
        for (name, x) in found {
            let coord = crate::parser::RESERVED.contains(&name.as_str()) && name != "t";
            if coord && !model.as_ref().is_some_and(|m| m.is_param(&name)) {
                continue;
            }
            let room = self.parameters.len() < MAX_PARAMS;
            match self.parameters.iter_mut().find(|p| p.name == name) {
                Some(p) => {
                    p.value = x;
                    p.min = p.min.min(x);
                    p.max = p.max.max(x);
                }
                None if room => {
                    let mut p = Param::new(&name);
                    p.value = x;
                    let reach = |x: f64| 10f64.powf(x.abs().max(1.0).log10().ceil()).max(10.0);
                    if x.abs() > 10.0 {
                        p.max = reach(x);
                        p.min = -p.max;
                    }
                    self.parameters.push(p);
                }
                None => {}
            }
        }
    }

    /// Reescribe la fila que define el parámetro, si existe.
    fn write_literal(&mut self, name: &str, x: f64) {
        for r in &mut self.expressions {
            if !r.is_expression() {
                continue;
            }
            let Some((head, rhs)) = r.input.split_once('=') else {
                continue;
            };
            let same = matches!(
                parse_row(head, &Default::default()),
                Ok(RowAst::Expr(Expr::Var(n), _)) if *n == *name
            );
            let lit = matches!(
                parse_row(rhs, &Default::default()),
                Ok(RowAst::Expr(e, ref g)) if g.is_empty() && literal(&e).is_some()
            );
            if same && lit {
                r.input = format!("{} = {}", head.trim(), fmt_real(x));
            }
        }
    }

    /// La vista actual y las filas que oculta, con un nombre.
    pub fn save_view(&self, name: impl Into<String>) -> SavedView {
        SavedView {
            name: name.into(),
            view: self.view.clone(),
            hidden: self
                .expressions
                .iter()
                .filter(|r| !r.visible)
                .map(|r| r.id.clone())
                .collect(),
        }
    }

    /// Cambios que llevan a una vista guardada.
    pub fn recall(&self, v: &SavedView) -> Command {
        let (off, on): (Vec<String>, Vec<String>) = self
            .expressions
            .iter()
            .map(|r| r.id.clone())
            .partition(|id| v.hidden.contains(id));
        Command::Batch(vec![
            Command::SetView(Box::new(v.view.clone())),
            Command::SetVisible {
                ids: on,
                visible: true,
            },
            Command::SetVisible {
                ids: off,
                visible: false,
            },
        ])
    }

    pub fn validate(&mut self) -> Result<(), Msg> {
        if self.expressions.len() > MAX_ROWS {
            return Err(Msg::with(S::TooManyRows, [MAX_ROWS.to_string()]));
        }
        if self.parameters.len() > MAX_PARAMS {
            return Err(Msg::with(S::TooManyParams, [MAX_PARAMS.to_string()]));
        }
        let mut ids = std::collections::HashSet::new();
        for r in &mut self.expressions {
            if r.id.is_empty() || !ids.insert(r.id.clone()) {
                return Err(Msg::with(S::DuplicateId, [r.id.clone()]));
            }
            if parse_color(&r.color).is_none() {
                return Err(Msg::with(S::BadColor, [r.color.clone()]));
            }
            if r.input.chars().count() > MAX_INPUT {
                return Err(S::TooLong.into());
            }
            r.style.sanitize();
            if r.kind == RowType::Table {
                r.data.get_or_insert_with(Arc::default);
            } else {
                r.data = None;
            }
        }
        // Una fila no puede pertenecer a una carpeta que no existe.
        let folders: Vec<String> = self
            .expressions
            .iter()
            .filter(|r| r.kind == RowType::Folder)
            .map(|r| r.id.clone())
            .collect();
        for r in &mut self.expressions {
            if r.folder.as_ref().is_some_and(|f| !folders.contains(f)) || r.kind == RowType::Folder
            {
                r.folder = None;
            }
        }
        let mut names = std::collections::HashSet::new();
        for p in &self.parameters {
            check_param(p)?;
            if !names.insert(p.name.clone()) {
                return Err(Msg::with(S::Repeated, [p.name.clone()]));
            }
        }
        self.view.check()?;
        check_views(&self.views)?;
        self.simulations.iter().try_for_each(Simulation::check)
    }
}

fn check_param(p: &Param) -> Result<(), Msg> {
    let ident = matches!(
        parse_row(&p.name, &Default::default()),
        Ok(RowAst::Expr(Expr::Var(n), _)) if *n == *p.name
    );
    if !ident {
        return Err(Msg::with(S::BadParamName, [p.name.clone()]));
    }
    let ok = [p.value, p.min, p.max, p.step, p.speed]
        .iter()
        .all(|x| x.is_finite())
        && p.min < p.max
        && p.step >= 0.0
        && p.speed > 0.0;
    if ok {
        Ok(())
    } else {
        Err(Msg::with(S::BadParamRange, [p.name.clone()]))
    }
}

/// Cambio parcial de un parámetro.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParamPatch {
    pub value: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub animation: Option<Animation>,
    pub speed: Option<f64>,
}

/// Todo cambio del documento, venga de la interfaz o del servidor MCP.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Add {
        input: String,
        kind: RowType,
        index: Option<usize>,
        folder: Option<String>,
        color: Option<String>,
    },
    AddTable {
        data: Arc<DataTable>,
        index: Option<usize>,
        folder: Option<String>,
    },
    SetTable {
        id: String,
        data: Arc<DataTable>,
    },
    Edit {
        id: String,
        input: String,
    },
    SetVisible {
        ids: Vec<String>,
        visible: bool,
    },
    SetColor {
        id: String,
        color: String,
    },
    SetStyle {
        id: String,
        style: Style,
    },
    /// Mapa de color de la fila que se acaba de añadir, aún sin `id` conocido.
    PaintLast(Colormap),
    SetTextMode {
        id: String,
        on: bool,
    },
    SetCollapsed {
        id: String,
        on: bool,
    },
    Remove {
        ids: Vec<String>,
    },
    Duplicate {
        id: String,
    },
    /// Mueve la fila (o la carpeta con su contenido) delante de `before`.
    Move {
        id: String,
        before: Option<String>,
        folder: Option<String>,
    },
    AddParams(Vec<String>),
    SetParam {
        name: String,
        patch: ParamPatch,
    },
    RemoveParam(String),
    SetView(Box<View>),
    /// Sustituye las vistas guardadas.
    SetViews(Vec<SavedView>),
    SetSimulation(Box<Simulation>),
    SetTitle(String),
    SetAngles(AngleUnit),
    SetSeed(u64),
    Replace(Box<Document>),
    Batch(Vec<Command>),
}

impl Command {
    pub fn add(input: impl Into<String>) -> Command {
        Command::Add {
            input: input.into(),
            kind: RowType::Expression,
            index: None,
            folder: None,
            color: None,
        }
    }

    /// Clave de los cambios que se agrupan en un solo paso de deshacer.
    fn merge_key(&self) -> Option<String> {
        match self {
            Command::Edit { id, .. } => Some(format!("edit {id}")),
            Command::SetParam { name, .. } => Some(format!("param {name}")),
            Command::SetView(_) => Some("view".into()),
            Command::SetStyle { id, .. } => Some(format!("style {id}")),
            Command::SetColor { id, .. } => Some(format!("color {id}")),
            Command::SetSimulation(s) => Some(format!("sim {}", s.system)),
            // Al arrastrar un punto cambian a la vez varios de sus números.
            Command::Batch(v)
                if v.iter()
                    .all(|c| matches!(c, Command::Edit { .. } | Command::SetParam { .. })) =>
            {
                v.iter()
                    .map(Command::merge_key)
                    .collect::<Option<Vec<_>>>()
                    .map(|v| v.join("|"))
            }
            _ => None,
        }
    }
}

/// Aplica un cambio; devuelve los identificadores de las filas creadas.
fn apply(doc: &mut Document, c: Command) -> Result<Vec<String>, Msg> {
    let mut created = Vec::new();
    match c {
        Command::Add {
            input,
            kind,
            index,
            folder,
            color,
        } => {
            if doc.expressions.len() >= MAX_ROWS {
                return Err(Msg::with(S::TooManyRows, [MAX_ROWS.to_string()]));
            }
            if input.chars().count() > MAX_INPUT {
                return Err(S::TooLong.into());
            }
            if let Some(c) = &color {
                parse_color(c).ok_or_else(|| Msg::with(S::BadColor, [c.clone()]))?;
            }
            let id = doc.fresh_id();
            let row = Row {
                id: id.clone(),
                input,
                visible: true,
                color: color.unwrap_or_else(|| doc.next_color()),
                style: Style::default(),
                kind,
                folder: folder.filter(|_| kind != RowType::Folder),
                collapsed: false,
                text_mode: false,
                data: (kind == RowType::Table).then(Arc::default),
            };
            let at = index.unwrap_or(doc.expressions.len());
            doc.expressions.insert(at.min(doc.expressions.len()), row);
            doc.sync_literals();
            created.push(id);
        }
        Command::AddTable {
            data,
            index,
            folder,
        } => {
            let add = Command::Add {
                input: String::new(),
                kind: RowType::Table,
                index,
                folder,
                color: None,
            };
            created = apply(doc, add)?;
            let i = doc.index(&created[0])?;
            doc.expressions[i].data = Some(data);
        }
        Command::SetTable { id, data } => {
            let i = doc.index(&id)?;
            if doc.expressions[i].kind != RowType::Table {
                return Err(Msg::with(S::NotATable, [id]));
            }
            doc.expressions[i].data = Some(data);
        }
        Command::Edit { id, input } => {
            if input.chars().count() > MAX_INPUT {
                return Err(S::TooLong.into());
            }
            let i = doc.index(&id)?;
            doc.expressions[i].input = input;
            if doc.expressions[i].is_expression() {
                doc.sync_literals();
            }
        }
        Command::SetVisible { ids, visible } => {
            for id in ids {
                let i = doc.index(&id)?;
                doc.expressions[i].visible = visible;
                if doc.expressions[i].kind == RowType::Folder {
                    for r in &mut doc.expressions {
                        if r.folder.as_deref() == Some(&id) {
                            r.visible = visible;
                        }
                    }
                }
            }
        }
        Command::SetColor { id, color } => {
            parse_color(&color).ok_or_else(|| Msg::with(S::BadColor, [color.clone()]))?;
            let i = doc.index(&id)?;
            doc.expressions[i].color = color;
        }
        Command::PaintLast(m) => {
            if let Some(r) = doc.expressions.last_mut() {
                r.style.colormap = m;
            }
        }
        Command::SetStyle { id, mut style } => {
            style.sanitize();
            let i = doc.index(&id)?;
            doc.expressions[i].style = style;
        }
        Command::SetTextMode { id, on } => {
            let i = doc.index(&id)?;
            doc.expressions[i].text_mode = on;
        }
        Command::SetCollapsed { id, on } => {
            let i = doc.index(&id)?;
            doc.expressions[i].collapsed = on;
        }
        Command::Remove { ids } => {
            for id in ids {
                let i = doc.index(&id)?;
                doc.expressions.remove(i);
                // El contenido de una carpeta queda suelto.
                for r in &mut doc.expressions {
                    if r.folder.as_deref() == Some(&id) {
                        r.folder = None;
                    }
                }
            }
            drop_orphans(doc);
        }
        Command::Duplicate { id } => {
            let i = doc.index(&id)?;
            if doc.expressions.len() >= MAX_ROWS {
                return Err(Msg::with(S::TooManyRows, [MAX_ROWS.to_string()]));
            }
            let mut r = doc.expressions[i].clone();
            r.id = doc.fresh_id();
            if let Some(t) = &r.data {
                r.data = Some(Arc::new(doc.renamed(t)?));
            }
            r.color = doc.next_color();
            created.push(r.id.clone());
            doc.expressions.insert(i + 1, r);
        }
        Command::Move { id, before, folder } => {
            let i = doc.index(&id)?;
            let is_folder = doc.expressions[i].kind == RowType::Folder;
            if before.as_deref() == Some(&id) {
                return Ok(created);
            }
            let (moved, rest): (Vec<Row>, Vec<Row>) = std::mem::take(&mut doc.expressions)
                .into_iter()
                .partition(|r| r.id == id || (is_folder && r.folder.as_deref() == Some(&id)));
            let mut moved = moved;
            if !is_folder {
                let ok = |f: &String| rest.iter().any(|r| r.id == *f && r.kind == RowType::Folder);
                moved[0].folder = folder.filter(ok);
            }
            let at = before
                .and_then(|b| rest.iter().position(|r| r.id == b))
                .unwrap_or(rest.len());
            doc.expressions = rest;
            doc.expressions.splice(at..at, moved);
        }
        Command::AddParams(names) => {
            for n in names {
                if doc.param(&n).is_some() {
                    continue;
                }
                if doc.parameters.len() >= MAX_PARAMS {
                    return Err(Msg::with(S::TooManyParams, [MAX_PARAMS.to_string()]));
                }
                let p = Param::new(&n);
                check_param(&p)?;
                doc.parameters.push(p);
            }
        }
        Command::SetParam { name, patch } => {
            let i = doc
                .parameters
                .iter()
                .position(|p| p.name == name)
                .ok_or_else(|| Msg::with(S::NoSuchParam, [name.clone()]))?;
            let mut p = doc.parameters[i].clone();
            p.min = patch.min.unwrap_or(p.min);
            p.max = patch.max.unwrap_or(p.max);
            p.step = patch.step.unwrap_or(p.step);
            p.animation = patch.animation.unwrap_or(p.animation);
            p.speed = patch.speed.unwrap_or(p.speed);
            if let Some(v) = patch.value {
                p.value = v;
                // Un valor escrito a mano amplía el intervalo si hace falta.
                if v.is_finite() {
                    if patch.min.is_none() {
                        p.min = p.min.min(v);
                    }
                    if patch.max.is_none() && p.animation != Animation::Clock {
                        p.max = p.max.max(v);
                    }
                }
            }
            check_param(&p)?;
            p.value = p.bounded(p.value);
            let changed = p.value != doc.parameters[i].value;
            let v = p.value;
            doc.parameters[i] = p;
            if changed {
                doc.write_literal(&name, v);
            }
        }
        Command::RemoveParam(name) => {
            let n = doc.parameters.len();
            doc.parameters.retain(|p| p.name != name);
            if doc.parameters.len() == n {
                return Err(Msg::with(S::NoSuchParam, [name]));
            }
        }
        Command::SetView(v) => {
            v.check()?;
            doc.view = *v;
        }
        Command::SetViews(v) => {
            check_views(&v)?;
            doc.views = v;
        }
        Command::SetSimulation(s) => {
            s.check()?;
            match doc.simulations.iter_mut().find(|x| x.system == s.system) {
                Some(x) => *x = *s,
                None => doc.simulations.push(*s),
            }
        }
        Command::SetAngles(a) => doc.angles = a,
        Command::SetSeed(n) => doc.seed = n,
        Command::SetTitle(t) => doc.title = t.chars().take(200).collect(),
        Command::Replace(mut d) => {
            d.validate()?;
            *doc = *d;
        }
        Command::Batch(list) => {
            for c in list {
                created.extend(apply(doc, c)?);
            }
        }
    }
    Ok(created)
}

/// Quita los parámetros que ya no usa ninguna fila.
fn drop_orphans(doc: &mut Document) {
    let m = Model::build(doc);
    let used: std::collections::HashSet<String> = m
        .rows
        .iter()
        .flat_map(|r| {
            let own = r.name.iter().map(|n| n.to_string());
            r.uses
                .iter()
                .map(|u| u.to_string())
                .chain(own)
                .collect::<Vec<_>>()
        })
        .collect();
    // Una fila con error puede volver a necesitar el suyo.
    if m.rows.iter().any(|r| r.error.is_some()) {
        return;
    }
    doc.parameters.retain(|p| used.contains(&p.name));
}

#[derive(Clone, Debug)]
struct Entry {
    doc: Arc<Document>,
    label: String,
    origin: Arc<Origin>,
}

/// Archivo del que procede un documento y cómo se guardó por última vez. Lo
/// comparten todos los pasos del historial de un mismo proyecto.
#[derive(Debug)]
struct Origin {
    id: u64,
    disk: Mutex<(Option<PathBuf>, Arc<Document>)>,
}

impl Origin {
    fn new(file: Option<PathBuf>, saved: Arc<Document>) -> Arc<Origin> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Arc::new(Origin {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            disk: Mutex::new((file, saved)),
        })
    }
}

/// Pasos de deshacer que se conservan.
const MAX_HISTORY: usize = 200;

/// Documento abierto con su historial. Es la única fuente de verdad.
#[derive(Clone, Debug)]
pub struct Session {
    doc: Arc<Document>,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// Clave del último cambio, mientras pueda agruparse con el siguiente.
    merging: Option<String>,
    revision: u64,
    origin: Arc<Origin>,
}

impl Default for Session {
    fn default() -> Self {
        Session::new(Document::default())
    }
}

impl Session {
    pub fn new(doc: Document) -> Session {
        let doc = Arc::new(doc);
        Session {
            origin: Origin::new(None, doc.clone()),
            doc,
            undo: Vec::new(),
            redo: Vec::new(),
            merging: None,
            revision: 0,
        }
    }

    pub fn doc(&self) -> &Arc<Document> {
        &self.doc
    }

    /// Aumenta con cada cambio.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_dirty(&self) -> bool {
        // La navegación con el ratón no cuenta como cambio sin guardar.
        let same = |a: &Document, b: &Document| {
            a.title == b.title
                && a.expressions == b.expressions
                && a.parameters == b.parameters
                && a.simulations == b.simulations
                && a.views == b.views
                && a.view.space == b.view.space
                && a.view.bounds == b.view.bounds
                && a.view.clip_planes == b.view.clip_planes
                && a.view.mode == b.view.mode
                && a.view.pins == b.view.pins
        };
        let saved = self.saved();
        !Arc::ptr_eq(&self.doc, &saved) && !same(&self.doc, &saved)
    }

    fn lock(&self) -> MutexGuard<'_, (Option<PathBuf>, Arc<Document>)> {
        self.origin
            .disk
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn saved(&self) -> Arc<Document> {
        self.lock().1.clone()
    }

    /// Nombre del archivo o, si no tiene, título del proyecto.
    pub fn name(&self) -> Option<String> {
        let file = self.file();
        let stem = file.as_deref().and_then(std::path::Path::file_stem);
        let title = || Some(self.doc.title.clone()).filter(|t| !t.is_empty());
        stem.map(|s| s.to_string_lossy().into_owned())
            .or_else(title)
    }

    /// Archivo del proyecto abierto.
    pub fn file(&self) -> Option<PathBuf> {
        self.lock().0.clone()
    }

    pub fn set_file(&mut self, file: Option<PathBuf>) {
        self.lock().0 = file;
    }

    /// Cambia cuando se pasa a otro proyecto, también al deshacer.
    pub fn project(&self) -> u64 {
        self.origin.id
    }

    /// Sustituye el proyecto por otro en un paso que se puede deshacer.
    pub fn switch(
        &mut self,
        doc: Document,
        file: Option<PathBuf>,
        label: impl Into<String>,
    ) -> Result<(), Msg> {
        let mut doc = doc;
        doc.validate()?;
        self.undo.push(Entry {
            doc: self.doc.clone(),
            label: label.into(),
            origin: self.origin.clone(),
        });
        if self.undo.len() > MAX_HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.doc = Arc::new(doc);
        self.origin = Origin::new(file, self.doc.clone());
        self.revision += 1;
        self.seal();
        Ok(())
    }

    pub fn mark_saved(&mut self) {
        self.mark_saved_as(self.doc.clone());
    }

    /// `doc` es lo que se acaba de escribir en el disco; puede haber cambios
    /// posteriores.
    pub fn mark_saved_as(&mut self, doc: Arc<Document>) {
        self.lock().1 = doc;
        self.seal();
    }

    /// Obliga a volver a guardar, como tras recuperar un cierre inesperado.
    pub fn mark_unsaved(&mut self) {
        self.lock().1 = Arc::new(Document {
            title: "\u{0}".into(),
            ..Default::default()
        });
    }

    /// El siguiente cambio empieza un paso de deshacer nuevo.
    pub fn seal(&mut self) {
        self.merging = None;
    }

    pub fn execute(&mut self, c: Command, label: impl Into<String>) -> Result<Vec<String>, Msg> {
        let key = c.merge_key();
        let mut next = (*self.doc).clone();
        let created = apply(&mut next, c)?;
        if next == *self.doc {
            return Ok(created);
        }
        if key.is_none() || key != self.merging {
            self.undo.push(Entry {
                doc: self.doc.clone(),
                label: label.into(),
                origin: self.origin.clone(),
            });
            if self.undo.len() > MAX_HISTORY {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.merging = key;
        self.doc = Arc::new(next);
        self.revision += 1;
        Ok(created)
    }

    /// Sustituye el contenido en un solo paso de deshacer, como resultado de
    /// varios cambios hechos aparte.
    pub fn replace(&mut self, doc: Document, label: impl Into<String>) -> Result<(), Msg> {
        let mut doc = doc;
        doc.validate()?;
        if doc == *self.doc {
            return Ok(());
        }
        self.undo.push(Entry {
            doc: self.doc.clone(),
            label: label.into(),
            origin: self.origin.clone(),
        });
        if self.undo.len() > MAX_HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.doc = Arc::new(doc);
        self.revision += 1;
        self.seal();
        Ok(())
    }

    /// Retoca el último cambio sin añadir otro paso de deshacer.
    pub fn amend(&mut self, f: impl FnOnce(&mut Document)) {
        self.transient(f);
    }

    /// Cambio que no forma parte del historial: navegar o animar.
    pub fn transient(&mut self, f: impl FnOnce(&mut Document)) {
        let d = Arc::make_mut(&mut self.doc);
        f(d);
        self.revision += 1;
    }

    /// Mueve parámetros durante una animación.
    pub fn animate(&mut self, values: &[(String, f64)]) {
        self.transient(|d| {
            for (n, v) in values {
                if let Some(p) = d.parameters.iter_mut().find(|p| p.name == *n) {
                    p.value = *v;
                    d.write_literal(n, *v);
                }
            }
        });
    }

    pub fn undo(&mut self) -> Option<String> {
        let e = self.undo.pop()?;
        let now = std::mem::replace(&mut self.doc, e.doc);
        self.redo.push(Entry {
            doc: now,
            label: e.label.clone(),
            origin: std::mem::replace(&mut self.origin, e.origin),
        });
        self.revision += 1;
        self.seal();
        Some(e.label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let e = self.redo.pop()?;
        let now = std::mem::replace(&mut self.doc, e.doc);
        self.undo.push(Entry {
            doc: now,
            label: e.label.clone(),
            origin: std::mem::replace(&mut self.origin, e.origin),
        });
        self.revision += 1;
        self.seal();
        Some(e.label)
    }

    pub fn can_undo(&self) -> Option<&str> {
        self.undo.last().map(|e| e.label.as_str())
    }
    pub fn can_redo(&self) -> Option<&str> {
        self.redo.last().map(|e| e.label.as_str())
    }

    /// Abre otro documento y olvida el historial.
    pub fn open(&mut self, doc: Document, file: Option<PathBuf>) {
        let revision = self.revision + 1;
        *self = Session::new(doc);
        self.set_file(file);
        self.revision = revision;
    }

    /// Crea los parámetros que falten en la fila; se une al cambio anterior.
    pub fn define_missing(&mut self, id: Option<&str>) -> Vec<String> {
        let m = Model::build(&self.doc);
        let names: Vec<String> = match id {
            Some(id) => m
                .row(id)
                .map(|r| r.missing.iter().map(|s| s.to_string()).collect())
                .unwrap_or_default(),
            None => m.missing().iter().map(|s| s.to_string()).collect(),
        };
        if names.is_empty() {
            return names;
        }
        let mut next = (*self.doc).clone();
        if apply(&mut next, Command::AddParams(names.clone())).is_err() {
            return Vec::new();
        }
        if self.undo.is_empty() {
            self.undo.push(Entry {
                doc: self.doc.clone(),
                label: String::new(),
                origin: self.origin.clone(),
            });
        }
        self.redo.clear();
        self.doc = Arc::new(next);
        self.revision += 1;
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undoing_a_project_switch_brings_back_its_file() {
        let file = |s: &str| Some(PathBuf::from(s));
        let mut s = Session::default();
        s.execute(Command::add("y = x"), "").unwrap();
        s.set_file(file("a"));
        s.mark_saved();
        let first = s.project();
        let mut other = Document::default();
        apply(&mut other, Command::add("y = 2")).unwrap();
        s.switch(other, file("b"), "abrir").unwrap();
        assert!(!s.is_dirty());
        assert_ne!(s.project(), first);
        s.execute(Command::add("y = 3"), "").unwrap();
        assert!(s.is_dirty());
        s.undo().unwrap();
        assert_eq!((s.file(), s.is_dirty()), (file("b"), false));
        s.undo().unwrap();
        assert_eq!((s.file(), s.is_dirty()), (file("a"), false));
        assert_eq!(s.project(), first);
        assert_eq!(s.doc().expressions[0].input, "y = x");
        s.redo().unwrap();
        assert_eq!(s.file(), file("b"));
    }
}
