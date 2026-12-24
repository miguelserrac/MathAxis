//! Herramientas del servidor: catálogo, argumentos y ejecución.
//!
//! Las descripciones y los errores que ve el cliente están en inglés.

mod batch;
mod calc;
mod data;
mod dynamics;
mod export;
mod geometry;
mod project;
mod scene;
mod view;

use crate::{host::Host, hub::Hub, hub::LogEntry, hub::Request};
use mathaxis_core::{
    document::{Document, Session},
    geo::{Geo, Span, What},
    model::{Curve, Kind, SurfaceForm},
    parser::{parse_row, RowAst},
    Expr, Lang, Model, Msg,
};
use mathaxis_numeric::Control;
use schemars::{generate::SchemaSettings, JsonSchema};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{Map, Value};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

/// Tiempo de cálculo por defecto y el máximo que puede pedir un cliente.
pub const TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_TIMEOUT_MS: u64 = 120_000;

/// Lo que tiene a mano una herramienta.
pub struct Ctx {
    pub hub: Arc<Hub>,
    pub host: Arc<dyn Host>,
    /// Carpetas permitidas; vacío admite cualquier ruta local.
    pub folders: Vec<PathBuf>,
    pub ctl: Control,
}

/// Resultado de una llamada.
#[derive(Debug, Default)]
pub struct Out {
    pub value: Value,
    /// Resumen para el registro de la ventana.
    pub detail: String,
    /// Imagen PNG adjunta.
    pub image: Option<Vec<u8>>,
}

impl Out {
    fn new(value: Value, detail: impl Into<String>) -> Out {
        Out {
            value,
            detail: detail.into(),
            image: None,
        }
    }
}

pub type Res = Result<Out, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// No cambia nada.
    Read,
    /// Cambia el documento; se puede deshacer.
    Edit,
    /// Escribe archivos o sustituye el proyecto.
    Files,
}

type Run = Box<dyn Fn(&Ctx, Value) -> Res + Send + Sync>;

pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub effect: Effect,
    pub schema: Arc<Map<String, Value>>,
    run: Run,
}

fn tool<A: DeserializeOwned + JsonSchema + 'static>(
    name: &'static str,
    title: &'static str,
    effect: Effect,
    description: &'static str,
    f: fn(&Ctx, A) -> Res,
) -> Tool {
    let g = SchemaSettings::draft2020_12()
        .with(|s| {
            s.inline_subschemas = true;
            s.meta_schema = None;
        })
        .into_generator();
    let mut schema = match serde_json::to_value(g.into_root_schema_for::<A>()) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    schema.remove("title");
    schema.remove("description");
    schema
        .entry("properties")
        .or_insert_with(|| Value::Object(Map::new()));
    let known: Vec<String> = schema["properties"]
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    Tool {
        name,
        title,
        description,
        effect,
        schema: Arc::new(schema),
        run: Box::new(move |c, v| {
            // Un nombre mal escrito no debe pasar inadvertido.
            if let Some(k) = v
                .as_object()
                .and_then(|m| m.keys().find(|k| !known.contains(k)))
            {
                return Err(format!(
                    "Unknown argument \"{k}\". Valid arguments: {}.",
                    known.join(", ")
                ));
            }
            let a = serde_json::from_value(v).map_err(|e| format!("Invalid arguments: {e}"))?;
            f(c, a)
        }),
    }
}

/// Herramientas en el orden en que se anuncian.
pub fn catalog() -> &'static [Tool] {
    static ALL: OnceLock<Vec<Tool>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut v = scene::tools();
        v.extend(geometry::tools());
        v.extend(calc::tools());
        v.extend(data::tools());
        v.extend(dynamics::tools());
        v.extend(view::tools());
        v.extend(project::tools());
        v.extend(export::tools());
        v.extend(batch::tools());
        v
    })
}

/// Ejecuta una herramienta y la anota en el registro de la ventana.
pub fn call(c: &Ctx, t: &Tool, args: Value) -> Res {
    let start = Instant::now();
    let before = c.hub.session.lock().revision();
    // Un fallo interno no debe cerrar el servidor ni la ventana.
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (t.run)(c, args)))
        .unwrap_or_else(|_| Err("Internal error while running the tool.".into()));
    let detail = match &r {
        Ok(o) => o.detail.clone(),
        Err(e) => e.clone(),
    };
    if r.is_ok() && c.hub.session.lock().revision() != before {
        let sep = if detail.is_empty() { "" } else { " · " };
        let short: String = detail.chars().take(80).collect();
        c.hub
            .ask(Request::Notice(format!("{}{sep}{short}", t.name)));
    }
    c.hub.record(LogEntry {
        time: utc(),
        tool: t.name.into(),
        detail,
        ok: r.is_ok(),
        ms: start.elapsed().as_millis() as u64,
    });
    (c.hub.repaint)();
    r
}

/// Hora UTC, `HH:MM:SS`.
fn utc() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{:02}:{:02}:{:02}", s / 3600 % 24, s / 60 % 60, s % 60)
}

/// Number or expression, such as `2`, `"pi/2"` or `"inf"`.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum Scalar {
    Number(f64),
    Text(String),
}

impl Scalar {
    fn text(&self) -> String {
        match self {
            Scalar::Number(x) => mathaxis_core::num::fmt_real(*x),
            Scalar::Text(s) => s.clone(),
        }
    }
}

/// Valores de los parámetros y de los que ajusta la escena.
fn known<'a>(doc: &'a Document, m: &Model, ctl: &Control) -> impl Fn(&str) -> Option<f64> + 'a {
    let fitted = mathaxis_numeric::fit::values(m, &|n| doc.value(n), ctl);
    move |n| {
        let own = || fitted.iter().find(|f| *f.0 == *n).map(|f| f.1);
        doc.value(n).or_else(own)
    }
}

/// Símbolo con valor en la escena: parámetro, resultado de un ajuste o columna.
fn has_value(m: &Model, name: &str) -> bool {
    m.is_param(name) || m.is_column(name) || m.fitted_by(name).is_some()
}

fn en(m: &Msg) -> String {
    m.text(Lang::En)
}

fn fail(m: Msg) -> String {
    en(&m)
}

/// Etiqueta de un cambio en el historial.
fn label(tool: &str) -> String {
    format!("MCP: {tool}")
}

/// Límite de tiempo pedido por el cliente.
fn control(c: &Ctx, ms: Option<u64>) -> Control {
    match ms {
        Some(ms) => c
            .ctl
            .limited(Duration::from_millis(ms.clamp(100, MAX_TIMEOUT_MS))),
        None => c.ctl.limited(TIMEOUT),
    }
}

/// Nombre de una variable o un parámetro como lo escribe el documento:
/// `m_1` equivale a `m_{1}`.
fn canonical(name: &str) -> String {
    match parse_row(name.trim(), &Default::default()) {
        Ok(RowAst::Expr(Expr::Var(n), _)) => n.to_string(),
        _ => name.trim().to_owned(),
    }
}

/// Tipo de una fila, en inglés.
fn kind_name(k: &Kind) -> &'static str {
    match k {
        Kind::Empty => "empty",
        Kind::Error => "error",
        Kind::Param(..) => "parameter",
        Kind::Value(_) => "value",
        Kind::Matrix(_) => "matrix",
        Kind::Curve(Curve::Y(_) | Curve::X(_)) => "explicit_curve",
        Kind::Curve(Curve::R(_) | Curve::Theta(_)) => "polar_curve",
        Kind::Curve(Curve::Param { .. }) => "parametric_curve",
        Kind::Surface(s) if s.form == SurfaceForm::Param => "parametric_surface",
        Kind::Surface(_) => "explicit_surface",
        Kind::Implicit { dim: 2, .. } => "implicit_curve",
        Kind::Implicit { .. } => "implicit_surface",
        Kind::Region(_) => "region",
        Kind::Point(_) => "point",
        Kind::Vector { .. } => "vector",
        Kind::Plane { .. } => "plane",
        Kind::Geo(g) => geo_name(g),
        Kind::Field(_) => "vector_field",
        Kind::Ode(_) => "differential_equation",
        Kind::Init(_) => "initial_condition",
        Kind::Pde(_) => "partial_differential_equation",
        Kind::PdeCond(_) => "pde_condition",
        Kind::Map { .. } => "discrete_map",
        Kind::Sequence(_) => "sequence",
        Kind::Complex(_) => "complex_function",
        Kind::Fractal(_) => "fractal",
        Kind::Start(_) => "map_initial_value",
        Kind::Func => "function",
        Kind::Calc(_) => "calculation",
        Kind::Table(_) => "table",
        Kind::Each(..) => "list",
    }
}

fn geo_name(g: &Geo) -> &'static str {
    match g {
        Geo::Point(_) => "point",
        Geo::Line { span, .. } => match span {
            Span::Segment => "segment",
            Span::Ray => "ray",
            Span::Line => "line",
        },
        Geo::Circle { .. } => "circle",
        Geo::Polygon(_) => "polygon",
        Geo::Plane { .. } => "plane",
        Geo::Sphere { .. } => "sphere",
        Geo::Cylinder { .. } => "cylinder",
        Geo::Cone { .. } => "cone",
        Geo::Solid { .. } => "polyhedron",
        Geo::Graph { .. } => "function",
        Geo::Skin(_) => "surface",
        Geo::Many(v) if matches!(v.first(), Some(Geo::Point(_))) => "points",
        Geo::Many(_) => "lines",
        Geo::Meet(..) => "intersection",
        Geo::Measure { what, .. } => match what {
            What::Distance => "distance",
            What::Angle => "angle",
            What::Length => "length",
            What::Perimeter => "perimeter",
            What::Area => "area",
            What::Volume => "volume",
        },
    }
}

/// Opciones al añadir filas.
#[derive(Clone, Debug, Default)]
struct Insert {
    kind: mathaxis_core::document::RowType,
    index: Option<usize>,
    folder: Option<String>,
    color: Option<String>,
    /// Crea con un deslizador los símbolos sin definir.
    parameters: bool,
}

/// Añade filas en un solo paso de deshacer. Si alguna no es válida no se
/// cambia nada. Devuelve las filas y los parámetros creados.
fn insert(
    s: &mut Session,
    rows: &[String],
    o: &Insert,
    label: String,
) -> Result<(Vec<String>, Vec<String>), String> {
    use mathaxis_core::Command;
    let list = rows
        .iter()
        .enumerate()
        .map(|(k, r)| Command::Add {
            input: r.trim().to_owned(),
            kind: o.kind,
            index: o.index.map(|i| i + k),
            folder: o.folder.clone(),
            color: o.color.clone(),
        })
        .collect();
    let c = Command::Batch(list);
    let mut trial = Session::new((**s.doc()).clone());
    let ids = trial.execute(c.clone(), "").map_err(fail)?;
    let m = Model::build(trial.doc());
    for (id, text) in ids.iter().zip(rows) {
        if let Some(e) = m.row(id).and_then(|r| r.error.as_ref()) {
            return Err(row_error(text, e));
        }
    }
    s.seal();
    let ids = s.execute(c, label).map_err(fail)?;
    let mut made = Vec::new();
    if o.parameters {
        for id in &ids {
            made.extend(s.define_missing(Some(id)));
        }
    }
    s.seal();
    Ok((ids, made))
}

fn row_error(text: &str, e: &mathaxis_core::lexer::SynError) -> String {
    format!(
        "Cannot understand \"{}\": {} (character {}).",
        text.trim(),
        en(&e.msg),
        e.pos + 1
    )
}
