//! Catálogo de acciones: la cinta, los menús, la paleta y los atajos usan el
//! mismo nombre, el mismo icono y la misma comprobación de cada una.

use crate::{geometry::Make, icons::Icon, tools::Tool};
use egui::{Key, KeyboardShortcut, Modifiers};
use mathaxis_core::{
    data::FitShape,
    document::{Coords, Method, SimView, SpaceMode, ViewMode},
    model::FractalSet,
    S,
};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshFormat {
    StlBinary,
    StlAscii,
    Obj,
    ThreeMf,
    Glb,
}

impl MeshFormat {
    /// Extensión y nombre del tipo de archivo.
    pub fn file(self) -> (&'static str, S) {
        match self {
            MeshFormat::StlBinary | MeshFormat::StlAscii => ("stl", S::StlFile),
            MeshFormat::Obj => ("obj", S::ObjFile),
            MeshFormat::ThreeMf => ("3mf", S::ThreeMfFile),
            MeshFormat::Glb => ("glb", S::GlbFile),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataFormat {
    Csv,
    Json,
}

/// Orientaciones fijas de la cámara.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Iso,
    Xy,
    Xz,
    Yz,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Results,
    Table,
    Log,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    New,
    Open,
    OpenPath(PathBuf),
    Save,
    SaveAs,
    Example(&'static str),
    CloseTab,
    NextTab,
    PrevTab,
    Home,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    Settings,
    Rows,
    Inspector,
    Bottom,
    BottomTab(BottomTab),
    Ribbon,
    Mode(ViewMode),
    Theme,
    Language,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FullScreen,
    /// Guarda la vista actual con un nombre.
    SaveView,
    /// Va a la vista guardada con este número.
    View(usize),
    Present,
    Syntax,
    Shortcuts,
    Mcp,
    About,
    Palette,
    NewRow,
    Note,
    Folder,
    Table,
    ImportData,
    PasteData,
    /// Une los puntos de una tabla.
    Join,
    Residuals,
    Point,
    Vector,
    Plane,
    Field,
    Matrix,
    Column,
    Coords(Coords),
    Fit,
    /// Encuadra solo la fila seleccionada.
    FitRow,
    Space(SpaceMode),
    /// Amplía la caja hasta que quepa lo que ahora recorta.
    Enlarge,
    Side(Side),
    Levels,
    Cut3,
    /// Sección: el corte con un plano, visto en 2D.
    Slice,
    Animate,
    Tool(Tool),
    /// Herramienta que construye pulsando en el visor.
    Make(Make),
    Snap,
    Trail,
    ClearTrails,
    Ode,
    /// Ecuación en derivadas parciales con sus condiciones.
    Pde,
    Map,
    Fractal(FractalSet),
    /// Una curva por cada valor de una lista.
    Family,
    Sequence,
    Complex,
    Preset(&'static str),
    Method(Method),
    Play,
    Restart,
    /// Reproduce o pausa el tiempo global `t`.
    Clock,
    Rewind,
    Angles,
    Resample,
    SimView(SimView),
    Mesh(MeshFormat),
    Image,
    Svg,
    Movie,
    Report,
    CopyImage,
    Data(DataFormat),
    CopyTable,
    /// Selecciona una fila.
    Go(String),
}

pub fn key(m: Modifiers, k: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(m, k)
}

const CTRL: Modifiers = Modifiers::COMMAND;
const NONE: Modifiers = Modifiers::NONE;

/// Atajos que valen en cualquier parte de la ventana.
pub fn global() -> Vec<(KeyboardShortcut, Cmd)> {
    let shift = CTRL | Modifiers::SHIFT;
    vec![
        // Los que llevan más modificadores van primero.
        (key(shift, Key::S), Cmd::SaveAs),
        (key(shift, Key::Z), Cmd::Redo),
        (key(shift, Key::Tab), Cmd::PrevTab),
        (key(CTRL, Key::Tab), Cmd::NextTab),
        (key(CTRL, Key::W), Cmd::CloseTab),
        (key(CTRL, Key::N), Cmd::New),
        (key(CTRL, Key::O), Cmd::Open),
        (key(CTRL, Key::S), Cmd::Save),
        (key(CTRL, Key::Z), Cmd::Undo),
        (key(CTRL, Key::Y), Cmd::Redo),
        (key(CTRL, Key::K), Cmd::Palette),
        (key(CTRL, Key::D), Cmd::Duplicate),
        (key(CTRL, Key::E), Cmd::Mesh(MeshFormat::StlBinary)),
        (key(CTRL, Key::Num1), Cmd::Mode(ViewMode::D2)),
        (key(CTRL, Key::Num2), Cmd::Mode(ViewMode::D3)),
        (key(CTRL, Key::Num3), Cmd::Mode(ViewMode::Split)),
        (key(CTRL, Key::B), Cmd::Rows),
        (key(CTRL, Key::I), Cmd::Inspector),
        (key(CTRL, Key::J), Cmd::Bottom),
        (key(CTRL, Key::F1), Cmd::Ribbon),
        (key(NONE, Key::F1), Cmd::Syntax),
        (key(NONE, Key::F5), Cmd::Present),
        (key(NONE, Key::F11), Cmd::FullScreen),
    ]
}

/// Atajos del visor: solo cuando no se está escribiendo.
pub fn viewer() -> Vec<(KeyboardShortcut, Cmd)> {
    vec![
        // Primero la combinación con Mayús: la otra también la aceptaría.
        (key(Modifiers::SHIFT, Key::F), Cmd::FitRow),
        (key(NONE, Key::F), Cmd::Fit),
        (key(NONE, Key::Space), Cmd::Play),
        (key(NONE, Key::Delete), Cmd::Delete),
    ]
}

impl Cmd {
    /// No actúa sobre el proyecto a la vista: vale también desde el inicio.
    pub fn is_general(&self) -> bool {
        matches!(
            self,
            Cmd::Open
                | Cmd::OpenPath(_)
                | Cmd::Home
                | Cmd::ImportData
                | Cmd::Quit
                | Cmd::Settings
                | Cmd::Theme
                | Cmd::Language
                | Cmd::ZoomIn
                | Cmd::ZoomOut
                | Cmd::ZoomReset
                | Cmd::FullScreen
                | Cmd::Syntax
                | Cmd::Shortcuts
                | Cmd::Mcp
                | Cmd::About
                | Cmd::Palette
        )
    }

    pub fn shortcut(&self) -> Option<KeyboardShortcut> {
        let fixed = match self {
            Cmd::Cut => Some(Key::X),
            Cmd::Copy => Some(Key::C),
            Cmd::Paste => Some(Key::V),
            _ => None,
        };
        fixed.map(|k| key(CTRL, k)).or_else(|| {
            // El último: Ctrl+Y antes que Ctrl+Mayús+Z.
            global()
                .into_iter()
                .chain(viewer())
                .rfind(|(_, c)| c == self)
                .map(|(k, _)| k)
        })
    }

    pub fn icon(&self) -> Icon {
        use Icon as I;
        match self {
            Cmd::New => I::New,
            Cmd::Open | Cmd::OpenPath(_) => I::Open,
            Cmd::Save | Cmd::SaveAs => I::Save,
            Cmd::Example(_) => I::Library,
            Cmd::Quit | Cmd::CloseTab => I::Close,
            Cmd::NextTab => I::Right,
            Cmd::PrevTab => I::Left,
            Cmd::Home => I::Library,
            Cmd::SaveView => I::Pin,
            Cmd::View(_) => I::Image,
            Cmd::Present => I::Film,
            Cmd::Undo => I::Undo,
            Cmd::Redo => I::Redo,
            Cmd::Cut | Cmd::Copy | Cmd::Paste | Cmd::Duplicate | Cmd::CopyTable => I::Copy,
            Cmd::Delete => I::Trash,
            Cmd::Settings => I::Settings,
            Cmd::Rows => I::Left,
            Cmd::Inspector => I::Panel,
            Cmd::Bottom | Cmd::BottomTab(_) => I::Table,
            Cmd::Ribbon => I::Up,
            Cmd::Mode(ViewMode::D2) => I::Curve,
            Cmd::Mode(ViewMode::D3) => I::Cube,
            Cmd::Mode(ViewMode::Split) => I::Split,
            Cmd::Theme => I::Sun,
            Cmd::Language => I::Text,
            Cmd::ZoomIn => I::Plus,
            Cmd::ZoomOut => I::Minus,
            Cmd::ZoomReset | Cmd::FullScreen | Cmd::Fit | Cmd::FitRow | Cmd::Side(_) => I::Fit,
            Cmd::Enlarge | Cmd::Space(_) => I::Cube,
            Cmd::Syntax | Cmd::About => I::Help,
            Cmd::Shortcuts | Cmd::Palette | Cmd::Mcp => I::Command,
            Cmd::NewRow => I::Curve,
            Cmd::Note => I::Note,
            Cmd::Folder => I::Folder,
            Cmd::Table => I::Table,
            Cmd::ImportData => I::Open,
            Cmd::PasteData => I::Copy,
            Cmd::Join => I::Series,
            Cmd::Residuals => I::Residuals,
            Cmd::Point => I::Point,
            Cmd::Vector => I::Vector,
            Cmd::Plane => I::Plane,
            Cmd::Field => I::Field,
            Cmd::Matrix => I::Matrix,
            Cmd::Column => I::Column,
            Cmd::Coords(Coords::Cartesian) => I::Cartesian,
            Cmd::Coords(Coords::Polar) => I::Polar,
            Cmd::Coords(Coords::Cylindrical) => I::Cylinder,
            Cmd::Coords(Coords::Spherical) => I::Sphere,
            Cmd::Levels => I::Levels,
            Cmd::Cut3 => I::Cut,
            Cmd::Slice => I::Slice,
            Cmd::Animate => I::Flow,
            Cmd::Tool(t) => tool_icon(*t),
            Cmd::Make(m) => m.icon(),
            Cmd::Snap => I::Magnet,
            Cmd::Trail => I::Trail,
            Cmd::ClearTrails => I::Trash,
            Cmd::Ode => I::Ode,
            Cmd::Pde => I::Pde,
            Cmd::Fractal(_) => I::Fractal,
            Cmd::Map => I::Map,
            Cmd::Family => I::Sweep,
            Cmd::Sequence => I::Series,
            Cmd::Complex => I::Glyph("𝑧"),
            Cmd::Preset(_) => I::Library,
            Cmd::Method(_) => I::Method,
            Cmd::Play => I::Play,
            Cmd::Restart | Cmd::Rewind | Cmd::Resample => I::Restart,
            Cmd::Clock => I::Glyph("𝑡"),
            Cmd::Angles => I::Glyph("°"),
            Cmd::SimView(SimView::Trajectory) => I::Ode,
            Cmd::SimView(SimView::Phase) => I::Phase,
            Cmd::SimView(SimView::Series) => I::Series,
            Cmd::SimView(SimView::Sweep) => I::Sweep,
            Cmd::SimView(SimView::Bifurcation) => I::Bifurcation,
            Cmd::SimView(SimView::Poincare) => I::Poincare,
            Cmd::SimView(SimView::Basins) => I::Basins,
            Cmd::SimView(SimView::Lyapunov) => I::Lyapunov,
            Cmd::Mesh(_) => I::Cube,
            Cmd::Image | Cmd::CopyImage => I::Image,
            Cmd::Svg => I::Curve,
            Cmd::Movie => I::Film,
            Cmd::Report => I::Note,
            Cmd::Data(_) => I::Table,
            Cmd::Go(_) => I::Curve,
        }
    }

    pub fn label(&self) -> S {
        match self {
            Cmd::New => S::New,
            Cmd::Open | Cmd::OpenPath(_) => S::Open,
            Cmd::Save => S::Save,
            Cmd::SaveAs => S::SaveAs,
            Cmd::Example(_) => S::Examples,
            Cmd::Quit => S::Quit,
            Cmd::CloseTab => S::CloseTab,
            Cmd::NextTab => S::NextTab,
            Cmd::PrevTab => S::PrevTab,
            Cmd::Home => S::Home,
            Cmd::SaveView => S::SaveView,
            Cmd::View(_) => S::SavedViews,
            Cmd::Present => S::Present,
            Cmd::Undo => S::Undo,
            Cmd::Redo => S::Redo,
            Cmd::Cut => S::CutText,
            Cmd::Copy => S::Copy,
            Cmd::Paste => S::Paste,
            Cmd::Duplicate => S::Duplicate,
            Cmd::Delete => S::Delete,
            Cmd::Settings => S::Preferences,
            Cmd::Rows => S::RowsPanel,
            Cmd::Inspector => S::InspectorPanel,
            Cmd::Bottom => S::BottomPanel,
            Cmd::BottomTab(BottomTab::Results) => S::Results,
            Cmd::BottomTab(BottomTab::Table) => S::ValueTable,
            Cmd::BottomTab(BottomTab::Log) => S::McpLog,
            Cmd::Ribbon => S::Ribbon,
            Cmd::Mode(ViewMode::D2) => S::Mode2,
            Cmd::Mode(ViewMode::D3) => S::Mode3,
            Cmd::Mode(ViewMode::Split) => S::ModeSplit,
            Cmd::Theme => S::SwitchTheme,
            Cmd::Language => S::SwitchLanguage,
            Cmd::ZoomIn => S::ZoomIn,
            Cmd::ZoomOut => S::ZoomOut,
            Cmd::ZoomReset => S::ZoomReset,
            Cmd::FullScreen => S::FullScreen,
            Cmd::Syntax => S::SyntaxHelp,
            Cmd::Shortcuts => S::Shortcuts,
            Cmd::Mcp => S::McpServer,
            Cmd::About => S::About,
            Cmd::Palette => S::Search,
            Cmd::NewRow => S::Expression,
            Cmd::Note => S::Note,
            Cmd::Folder => S::FolderRow,
            Cmd::Table => S::TableObject,
            Cmd::ImportData => S::ImportData,
            Cmd::PasteData => S::PasteData,
            Cmd::Join => S::JoinPoints,
            Cmd::Residuals => S::ShowResiduals,
            Cmd::Point => S::Point,
            Cmd::Vector => S::Vector,
            Cmd::Plane => S::PlaneObject,
            Cmd::Field => S::Field,
            Cmd::Matrix => S::MatrixObject,
            Cmd::Column => S::Vector,
            Cmd::Coords(Coords::Cartesian) => S::Cartesian,
            Cmd::Coords(Coords::Polar) => S::Polar,
            Cmd::Coords(Coords::Cylindrical) => S::Cylindrical,
            Cmd::Coords(Coords::Spherical) => S::Spherical,
            Cmd::Fit => S::Fit,
            Cmd::FitRow => S::FitRow,
            Cmd::Space(SpaceMode::Open) => S::OpenSpace,
            Cmd::Space(SpaceMode::Box) => S::BoxSpace,
            Cmd::Enlarge => S::EnlargeBox,
            Cmd::Side(Side::Iso) => S::SideIso,
            Cmd::Side(Side::Xy) => S::SideXy,
            Cmd::Side(Side::Xz) => S::SideXz,
            Cmd::Side(Side::Yz) => S::SideYz,
            Cmd::Levels => S::LevelCurves,
            Cmd::Cut3 => S::CutPlane,
            Cmd::Slice => S::Slice,
            Cmd::Animate => S::Animate,
            Cmd::Tool(t) => tool_label(*t),
            Cmd::Make(m) => m.label(),
            Cmd::Snap => S::SnapTool,
            Cmd::Trail => S::LeaveTrail,
            Cmd::ClearTrails => S::ClearTrails,
            Cmd::Ode => S::OdeSystem,
            Cmd::Pde => S::PdeLabel,
            Cmd::Fractal(FractalSet::Mandelbrot) => S::Mandelbrot,
            Cmd::Fractal(FractalSet::Julia) => S::Julia,
            Cmd::Fractal(FractalSet::Newton) => S::NewtonFractal,
            Cmd::Map => S::MapSystem,
            Cmd::Family => S::FamilyRow,
            Cmd::Sequence => S::SequenceRow,
            Cmd::Complex => S::ComplexFunction,
            Cmd::Preset(_) => S::Presets,
            Cmd::Method(Method::Rk4) => S::MethodRk4,
            Cmd::Method(Method::Dopri5) => S::MethodDopri,
            Cmd::Method(Method::Radau) => S::MethodRadau,
            Cmd::Method(Method::Auto) => S::MethodAuto,
            Cmd::Play => S::Play,
            Cmd::Restart => S::Restart,
            Cmd::Clock => S::ClockTime,
            Cmd::Rewind => S::RewindClock,
            Cmd::Angles => S::ToggleAngles,
            Cmd::Resample => S::NewSample,
            Cmd::SimView(SimView::Trajectory) => S::Trajectory,
            Cmd::SimView(SimView::Phase) => S::Phases,
            Cmd::SimView(SimView::Series) => S::Series,
            Cmd::SimView(SimView::Sweep) => S::Sweep,
            Cmd::SimView(SimView::Bifurcation) => S::Bifurcation,
            Cmd::SimView(SimView::Poincare) => S::Poincare,
            Cmd::SimView(SimView::Basins) => S::Basins,
            Cmd::SimView(SimView::Lyapunov) => S::Lyapunov,
            Cmd::Mesh(MeshFormat::StlBinary) => S::ExportStl,
            Cmd::Mesh(MeshFormat::StlAscii) => S::ExportStlText,
            Cmd::Mesh(MeshFormat::Obj) => S::ExportObj,
            Cmd::Mesh(MeshFormat::ThreeMf) => S::ExportThreeMf,
            Cmd::Mesh(MeshFormat::Glb) => S::ExportGlb,
            Cmd::Svg => S::ExportSvg,
            Cmd::Movie => S::ExportMovie,
            Cmd::Report => S::ExportReport,
            Cmd::Image => S::ExportPng,
            Cmd::CopyImage => S::CopyImage,
            Cmd::Data(DataFormat::Csv) => S::ExportCsv,
            Cmd::Data(DataFormat::Json) => S::ExportJson,
            Cmd::CopyTable => S::CopyTable,
            Cmd::Go(_) => S::Expression,
        }
    }

    /// Texto breve de la cinta cuando difiere del nombre completo.
    pub fn short(&self) -> S {
        match self {
            Cmd::Mesh(MeshFormat::StlBinary) => S::ShortStl,
            Cmd::Mesh(MeshFormat::ThreeMf) => S::ShortThreeMf,
            Cmd::Mesh(MeshFormat::Glb) => S::ShortGlb,
            Cmd::Svg => S::ShortSvg,
            Cmd::Movie => S::ShortMovie,
            Cmd::Report => S::ShortReport,
            Cmd::Mesh(_) => S::ShortObj,
            Cmd::Image => S::ShortPng,
            Cmd::SaveView => S::SaveViewShort,
            Cmd::Make(m) => m.short(),
            Cmd::Table => S::TableShort,
            Cmd::ImportData => S::ImportShort,
            Cmd::PasteData => S::Paste,
            Cmd::Join => S::JoinShort,
            Cmd::Residuals => S::ResidualsShort,
            Cmd::Snap => S::SnapShort,
            Cmd::Clock => S::ClockShort,
            Cmd::Rewind => S::RewindShort,
            Cmd::Angles => S::AnglesShort,
            Cmd::Resample => S::SampleShort,
            Cmd::Trail => S::TrailShort,
            Cmd::ClearTrails => S::ClearShort,
            Cmd::Data(DataFormat::Csv) => S::ShortCsv,
            Cmd::Data(DataFormat::Json) => S::ShortJson,
            c => c.label(),
        }
    }
}

fn tool_icon(t: Tool) -> Icon {
    use Icon as I;
    match t {
        Tool::Partials => I::Glyph("∂"),
        Tool::Gradient => I::Glyph("∇"),
        Tool::Jacobian => I::Glyph("𝐽"),
        Tool::Tangent => I::Tangent,
        Tool::TangentPlane => I::TangentPlane,
        Tool::Taylor => I::Taylor,
        Tool::Integral => I::Glyph("∫"),
        Tool::Double => I::Glyph("∬"),
        Tool::Triple => I::Glyph("∭"),
        Tool::Roots => I::Roots,
        Tool::Extrema => I::Extrema,
        Tool::Intersect => I::Cross,
        Tool::Revolve => I::Revolve,
        Tool::Contour => I::Levels,
        Tool::Det => I::Glyph("det"),
        Tool::Inv => I::Glyph("𝐴⁻¹"),
        Tool::Transpose => I::Glyph("𝐴ᵀ"),
        Tool::Rank => I::Glyph("rg"),
        Tool::Trace => I::Glyph("tr"),
        Tool::Solve => I::Glyph("𝐴𝑥"),
        Tool::Eig => I::Glyph("𝜆"),
        Tool::Lu => I::Glyph("𝐿𝑈"),
        Tool::Qr => I::Glyph("𝑄𝑅"),
        Tool::Svd => I::Glyph("𝑈𝛴𝑉"),
        Tool::Transform => I::Transform,
        Tool::Hessian => I::Glyph("𝐻"),
        Tool::Divergence => I::Glyph("∇·"),
        Tool::Curl => I::Glyph("∇×"),
        Tool::Laplacian => I::Glyph("∇²"),
        Tool::ImplicitDiff => I::Glyph("𝑦′"),
        Tool::Limit => I::Glyph("lím"),
        Tool::Sum => I::Glyph("∑"),
        Tool::Product => I::Glyph("∏"),
        Tool::Fourier => I::Series,
        Tool::Primitive => I::Glyph("𝐹"),
        Tool::Riemann => I::Bars,
        Tool::Length => I::Ruler,
        Tool::SurfaceArea => I::Area,
        Tool::LineIntegral => I::Glyph("∮"),
        Tool::SurfaceIntegral => I::Glyph("∬"),
        Tool::Flux => I::Field,
        Tool::Curvature => I::Glyph("𝜅"),
        Tool::Torsion => I::Glyph("𝜏"),
        Tool::Frenet => I::Vector,
        Tool::Equations => I::Glyph("𝑥="),
        Tool::PolyRoots => I::Glyph("ℂ"),
        Tool::Newton => I::Tangents,
        Tool::Critical => I::Extrema,
        Tool::Lagrange => I::Glyph("𝜆"),
        Tool::Descent => I::Glyph("−∇"),
        Tool::Expand => I::Glyph("( )²"),
        Tool::Factor => I::Glyph("( )( )"),
        Tool::Apart => I::Glyph("½"),
        Tool::Rref => I::Glyph("rref"),
        Tool::Null => I::Glyph("ker"),
        Tool::Col => I::Glyph("im"),
        Tool::GramSchmidt => I::Perpendicular,
        Tool::ChangeBasis => I::Cartesian,
        Tool::Diagonalize => I::Glyph("𝑃𝐷𝑃⁻¹"),
        Tool::Expm => I::Glyph("𝑒ᴬ"),
        Tool::Pca => I::Point,
        Tool::Fit(f) => match f {
            FitShape::Line => I::FitLine,
            FitShape::Quadratic => I::FitCurve,
            FitShape::Exponential => I::Glyph("𝑒ˣ"),
            FitShape::Cubic => I::Glyph("𝑥³"),
            FitShape::Logarithmic => I::Glyph("ln"),
            FitShape::Power => I::Glyph("𝑥ᵇ"),
            FitShape::Sine => I::Series,
            FitShape::Logistic => I::Sigmoid,
            FitShape::Plane => I::Plane,
        },
        Tool::Histogram => I::Bars,
        Tool::Spline => I::Curve,
        Tool::Interpolate => I::Series,
        Tool::Mean => I::Glyph("x̄"),
        Tool::Median => I::Glyph("Me"),
        Tool::Stdev => I::Glyph("𝜎"),
        Tool::Normal => I::Bell,
        Tool::Binomial => I::Bars,
        Tool::Poisson => I::Bars,
        Tool::Student => I::Bell,
        Tool::ChiSquare => I::Glyph("𝜒²"),
    }
}

pub fn tool_label(t: Tool) -> S {
    match t {
        Tool::Partials => S::Partials,
        Tool::Gradient => S::Gradient,
        Tool::Jacobian => S::Jacobian,
        Tool::Tangent => S::Tangent,
        Tool::TangentPlane => S::TangentPlane,
        Tool::Taylor => S::Taylor,
        Tool::Integral => S::Simple,
        Tool::Double => S::Double,
        Tool::Triple => S::Triple,
        Tool::Roots => S::RootsTool,
        Tool::Extrema => S::ExtremaTool,
        Tool::Intersect => S::Intersections,
        Tool::Revolve => S::Revolution,
        Tool::Contour => S::LevelCurves,
        Tool::Det => S::Determinant,
        Tool::Inv => S::Inverse,
        Tool::Transpose => S::Transpose,
        Tool::Rank => S::Rank,
        Tool::Trace => S::Trace,
        Tool::Solve => S::SolveSystem,
        Tool::Eig => S::Eigenvalues,
        Tool::Lu => S::Lu,
        Tool::Qr => S::Qr,
        Tool::Svd => S::Svd,
        Tool::Transform => S::Transformation,
        Tool::Hessian => S::ToolHessian,
        Tool::Divergence => S::ToolDivergence,
        Tool::Curl => S::ToolCurl,
        Tool::Laplacian => S::ToolLaplacian,
        Tool::ImplicitDiff => S::ToolImplicit,
        Tool::Limit => S::ToolLimit,
        Tool::Sum => S::ToolSum,
        Tool::Product => S::ToolProduct,
        Tool::Fourier => S::ToolFourier,
        Tool::Primitive => S::ToolPrimitive,
        Tool::Riemann => S::ToolRiemann,
        Tool::Length => S::ArcLength,
        Tool::SurfaceArea => S::ToolArea,
        Tool::LineIntegral => S::ToolLineIntegral,
        Tool::SurfaceIntegral => S::ToolSurfaceIntegral,
        Tool::Flux => S::FluxValue,
        Tool::Curvature => S::CurvatureLabel,
        Tool::Torsion => S::TorsionLabel,
        Tool::Frenet => S::ToolFrenet,
        Tool::Equations => S::ToolSolve,
        Tool::PolyRoots => S::ToolPolyRoots,
        Tool::Newton => S::ToolNewton,
        Tool::Critical => S::ToolCritical,
        Tool::Lagrange => S::ToolLagrange,
        Tool::Descent => S::ToolDescent,
        Tool::Expand => S::ToolExpand,
        Tool::Factor => S::ToolFactor,
        Tool::Apart => S::ToolApart,
        Tool::Rref => S::ToolRref,
        Tool::Null => S::ToolNull,
        Tool::Col => S::ToolCol,
        Tool::GramSchmidt => S::ToolGram,
        Tool::ChangeBasis => S::ToolBasis,
        Tool::Diagonalize => S::ToolDiagonalize,
        Tool::Expm => S::ToolExpm,
        Tool::Pca => S::ToolPca,
        Tool::Fit(f) => match f {
            FitShape::Line => S::FitLine,
            FitShape::Quadratic => S::FitQuadratic,
            FitShape::Cubic => S::FitCubic,
            FitShape::Exponential => S::FitExponential,
            FitShape::Logarithmic => S::FitLogarithmic,
            FitShape::Power => S::FitPower,
            FitShape::Sine => S::FitSine,
            FitShape::Logistic => S::FitLogistic,
            FitShape::Plane => S::FitPlane,
        },
        Tool::Histogram => S::ToolHistogram,
        Tool::Spline => S::ToolSpline,
        Tool::Interpolate => S::ToolInterpolate,
        Tool::Mean => S::MeanLabel,
        Tool::Median => S::MedianLabel,
        Tool::Stdev => S::DeviationLabel,
        Tool::Normal => S::DistNormal,
        Tool::Binomial => S::DistBinomial,
        Tool::Poisson => S::DistPoisson,
        Tool::Student => S::DistStudent,
        Tool::ChiSquare => S::DistChiSquare,
    }
}

/// Texto de un atajo en el idioma de la interfaz.
pub fn keys_text(k: &KeyboardShortcut, l: mathaxis_core::Lang) -> String {
    let mut s = String::new();
    if k.modifiers.command || k.modifiers.ctrl {
        s.push_str("Ctrl+");
    }
    if k.modifiers.shift {
        s.push_str(S::ShiftKey.text(l));
        s.push('+');
    }
    s.push_str(match k.logical_key {
        Key::Space => S::SpaceKey.text(l),
        Key::Delete => S::DeleteKey.text(l),
        k => k.name(),
    });
    s
}
