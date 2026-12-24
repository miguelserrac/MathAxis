//! Diálogos: guardar cambios, recuperar, ajustes, ayuda, MCP y exportaciones.

use crate::{
    actions::{self, keys_text, MeshFormat},
    app::{App, Pending, Pick},
    export::{MeshDraft, Solid},
    icons::Icon,
    movie::MovieDraft,
    recovery,
    settings::{Detail, GpuChoice},
    theme::{self, Tokens},
    widgets::{self, card, field, kv, section, segmented, Btn, Kind},
};
use egui::{vec2, Align, DragValue, Id, Label, Layout, Modal, RichText, ScrollArea, TextEdit, Ui};
use mathaxis_core::{document::ViewMode, num::fmt_sig, project, Lang, S};
use mathaxis_mcp::McpConfig;
use std::path::PathBuf;

pub enum Dialog {
    /// Acción pendiente y si se está guardando antes de continuarla.
    Unsaved(Pending, bool),
    Recover(PathBuf),
    Settings,
    /// Texto buscado en la referencia.
    Syntax(String),
    Shortcuts,
    Mcp(McpDraft),
    /// Si se muestran las licencias de terceros.
    About(bool),
    Mesh(Box<MeshDraft>),
    Image(ImageDraft),
    Movie(Box<MovieDraft>),
}

/// Opciones de una imagen.
#[derive(Clone, Copy, Debug)]
pub struct ImageDraft {
    pub svg: bool,
    pub width: Width,
    pub transparent: bool,
    pub fit: bool,
}

/// Tamaño de una imagen: un múltiplo del visor o su ancho en píxeles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Times(u32),
    Pixels(u32),
}

impl ImageDraft {
    pub fn new(svg: bool) -> Self {
        ImageDraft {
            svg,
            width: Width::Times(2),
            transparent: false,
            fit: false,
        }
    }

    /// Píxeles por punto para un visor de `size` puntos.
    pub fn scale(&self, size: [u32; 2]) -> f32 {
        let most = crate::capture::MAX_SIDE as f32 / size[0].max(size[1]) as f32;
        match self.width {
            Width::Times(k) => (k as f32).min(most),
            Width::Pixels(w) => (w as f32 / size[0] as f32).min(most),
        }
    }
}

impl Dialog {
    pub fn mcp(c: &McpConfig) -> Self {
        Self::Mcp(McpDraft {
            next: c.clone(),
            copied: None,
        })
    }
}

pub struct McpDraft {
    next: McpConfig,
    /// Fragmento copiado por última vez.
    copied: Option<usize>,
}

/// Resultado de mostrar un diálogo.
pub enum Next {
    Keep(Dialog),
    Close,
}

const LICENSES: &str = include_str!("../../../assets/licenses.txt");
const SITE: &str = "https://github.com/miguelserrac/MathAxis";

/// Referencia de sintaxis: grupo y ejemplos con su explicación.
const SYNTAX: &[(S, &[(&str, S)])] = &[
    (
        S::HelpBasics,
        &[
            ("a = 1.5", S::HelpParam),
            ("f(x) = x^2 - 1", S::HelpFunction),
            ("2(x + 1)(x - 1)/(x^2 + 1)", S::HelpProduct),
            ("v_{max} = 3", S::HelpSubscript),
            ("|x| + 5! + sqrt(2) + nthroot(3, 8)", S::HelpOperators),
            ("log(100) + ln(e) + log2(8)", S::HelpLogs),
        ],
    ),
    (
        S::HelpPlane,
        &[
            ("y = sin(x)/x", S::ExplicitCurve),
            ("x = y^2", S::HelpSideways),
            ("r = 1 + cos(θ)", S::PolarCurve),
            ("x^2 + y^2 = 4", S::ImplicitCurve),
            ("y > x^2", S::HelpInequality),
            ("y = {x < 0: -x, x}", S::HelpPiecewise),
            ("y = x^2 {x > 0}", S::HelpRestriction),
            ("(cos(t), sin(2t)), t = 0..2pi", S::ParamCurve),
        ],
    ),
    (
        S::HelpSpace,
        &[
            ("z = sin(x) cos(y)", S::ExplicitSurface),
            ("z = r^2 cos(2θ)", S::HelpCylindrical),
            ("ρ = 1 + cos(φ)/2", S::HelpSpherical),
            ("x^2 + y^2 + z^2/4 = 1", S::ImplicitSurface),
            ("(cos(t), sin(t), t/5), t = 0..6pi", S::ParamCurve),
            (
                "(cos(u) sin(v), sin(u) sin(v), cos(v)), u = 0..2pi, v = 0..pi",
                S::ParamSurface,
            ),
        ],
    ),
    (
        S::HelpObjects,
        &[
            ("P = (1, 2, 3)", S::Point),
            ("vector((0, 0, 0), (1, 0, 1))", S::HelpVector),
            ("plane((0, 0, 1), (0, 0, 1))", S::HelpPlaneObject),
            ("F(x, y) = (-y, x)", S::Field),
            ("A = [[2, 1], [1, 3]]", S::MatrixObject),
            ("b = [1, 2]", S::HelpColumn),
        ],
    ),
    (
        S::TabGeometry,
        &[
            ("segment((0, 0), (3, 2))", S::Segment),
            ("line((0, 0), (3, 2))", S::Line),
            ("ray((0, 0), (3, 2))", S::Ray),
            ("midpoint((0, 0), (3, 2))", S::MidpointTool),
            ("circle((0, 0), 2)", S::Circle),
            ("circle((0, 0), (4, 0), (1, 3))", S::HelpCircle3),
            ("polygon((0, 0), (4, 0), (1, 3))", S::Polygon),
            (
                "perpendicular(line((0, 0), (3, 2)), (1, 3))",
                S::HelpPerpendicular,
            ),
            ("parallel(line((0, 0), (3, 2)), (1, 3))", S::ParallelTool),
            ("bisector((0, 0), (4, 2))", S::HelpBisector),
            ("tangent(circle((0, 0), 2), (4, 1))", S::HelpTangents),
            ("pointon(circle((0, 0), 2), 0.3)", S::HelpPointOn),
            (
                "intersect(line((0, 0), (3, 2)), circle((0, 0), 2))",
                S::HelpMeet,
            ),
            (
                "intersect(x^2 + y^2 + z^2 = 9, z = x y / 3)",
                S::HelpMeetSurfaces,
            ),
            (
                "intersect(line((0, 0), (3, 2)), circle((0, 0), 2), 2)",
                S::HelpNth,
            ),
            ("locus((2 cos(a), sin(a)), a, 0, 2pi)", S::HelpLocus),
            ("plane((1, 0, 0), (0, 1, 0), (0, 0, 1))", S::Plane3Tool),
            ("sphere((0, 0, 0), 2)", S::Sphere),
            ("cylinder((0, 0, 0), (0, 0, 3), 1)", S::Cylinder),
            ("cone((0, 0, 0), (0, 0, 3), 1)", S::Cone),
            ("prism(polygon((0, 0), (2, 0), (0, 2)), 3)", S::Prism),
            ("pyramid(polygon((0, 0), (2, 0), (0, 2)), 3)", S::Pyramid),
            ("icosahedron((0, 0, 0), 2)", S::HelpRegular),
            ("distance((0, 0), (3, 4))", S::Distance),
            ("angle((1, 0), (0, 0), (0, 1))", S::Angle),
            ("area(polygon((0, 0), (4, 0), (1, 3)))", S::Area),
            ("volume(sphere((0, 0, 0), 2))", S::Volume),
        ],
    ),
    (
        S::TabCalculus,
        &[
            ("diff(x^2 sin(x), x)", S::Derivative),
            ("diff(x^5, x, 2)", S::HelpHigher),
            ("grad(x^2 y)", S::Gradient),
            ("jacobian((x y, x + y))", S::Jacobian),
            ("tangent(x^2, 1)", S::Tangent),
            ("tangentplane(x^2 + y^2, 1, 1)", S::TangentPlane),
            ("taylor(sin(x), x, 0, 7)", S::HelpTaylor),
            ("integral(e^(-x^2), x, 0, inf)", S::DefiniteIntegral),
            ("integral2(x y, y, 0, x, x, 0, 1)", S::HelpDouble),
            ("integral3(1, z, 0, x, y, 0, 1, x, 0, 1)", S::HelpTriple),
            ("roots(cos(x), 0, 10)", S::RootsTool),
            ("extrema(x^3 - 3x, -3, 3)", S::ExtremaTool),
            ("intersect(x^2, x + 1, -5, 5)", S::Intersections),
            ("revolve(sqrt(x), 0, 4, x)", S::HelpRevolve),
            ("contour(x^2 - y^2, 12)", S::HelpContour),
            ("integral(x cos(x), x)", S::ToolPrimitive),
            ("limit(sin(x)/x, x, 0)", S::ToolLimit),
            ("limit(1/x, x, 0, right)", S::HelpOneSided),
            ("sum(1/n^2, n, 1, inf)", S::ToolSum),
            ("product(1 + 1/n^2, n, 1, inf)", S::ToolProduct),
            ("fourier(sign(x), 5)", S::ToolFourier),
            ("riemann(x^2, 0, 2, 10, left)", S::ToolRiemann),
            ("newton(x^2 - 2, 3, 5)", S::ToolNewton),
            ("solve(cos(x) = x/3, x)", S::HelpSolve),
            ("solve(x^2 + y^2 = 9, x y = 2)", S::HelpSolveSystem),
            ("solve(sin(x) = 0.5, x = 0..20)", S::HelpSolveRange),
            ("polyroots(x^5 - 1)", S::ToolPolyRoots),
            ("expand((x + 1)^3)", S::ToolExpand),
            ("factor(x^4 - 1)", S::ToolFactor),
            ("apart(1/(x^2 - 1))", S::ToolApart),
            ("implicitdiff(x^2 + y^2 = 1, y, x)", S::ToolImplicit),
            ("critical(x^3 - 3x + y^2)", S::ToolCritical),
            ("hessian(x^2 y)", S::ToolHessian),
            ("lagrange(x y, x^2 + y^2 = 1)", S::ToolLagrange),
            ("descent(x^2 + 2y^2, (2, 1), 0.1, 20)", S::ToolDescent),
            ("div((x y, y z, z x))", S::ToolDivergence),
            ("curl((x y, y z, z x))", S::ToolCurl),
            ("laplacian(x^2 y + z^3)", S::ToolLaplacian),
            ("length(x^2, x = 0..1)", S::ArcLength),
            ("area((u, v, u^2 - v^2), u = -1..1, v = -1..1)", S::ToolArea),
            (
                "lineintegral((-y, x), (cos(t), sin(t)), t = 0..2pi)",
                S::ToolLineIntegral,
            ),
            (
                "surfaceintegral(z^2, sphere((0, 0, 0), 1))",
                S::ToolSurfaceIntegral,
            ),
            ("flux((x, y, z), sphere((0, 0, 0), 1))", S::FluxValue),
            ("curvature(x^2, 1)", S::CurvatureLabel),
            ("torsion((cos(t), sin(t), t), 0)", S::TorsionLabel),
            ("frenet((cos(t), sin(t), t/3), 1)", S::ToolFrenet),
        ],
    ),
    (
        S::TabAlgebra,
        &[
            ("[[1, 2], [3, 4]] * [[0, 1], [1, 0]]", S::HelpMatrixProduct),
            ("[[1, 2], [3, 4]]^-1", S::Inverse),
            ("transpose([[1, 2], [3, 4]])", S::Transpose),
            ("det([[1, 2], [3, 4]])", S::Determinant),
            ("rank([[1, 2], [2, 4]])", S::Rank),
            ("trace([[1, 2], [3, 4]])", S::Trace),
            ("solve([[2, 1], [1, 3]], [3, 5])", S::SolveSystem),
            ("eig([[2, 1], [1, 3]])", S::Eigenvalues),
            ("lu([[2, 1], [1, 3]])", S::Lu),
            ("qr([[2, 1], [1, 3]])", S::Qr),
            ("svd([[2, 1], [1, 3]])", S::Svd),
            ("transform([[2, 1], [1, 3]])", S::Transformation),
            ("[1, 2; 3, 4]", S::HelpSemicolon),
            ("rref([[1, 2, 3], [4, 5, 6]])", S::ToolRref),
            ("null([[1, 2, 3], [2, 4, 6]])", S::ToolNull),
            ("col([[1, 2], [2, 4]])", S::ToolCol),
            ("gramschmidt([[2, 1], [1, 2]])", S::ToolGram),
            ("changebasis([[2, 1], [1, 2]], [4, 3])", S::ToolBasis),
            ("diagonalize([[2, 1], [1, 2]])", S::ToolDiagonalize),
            ("expm([[0, -1], [1, 0]])", S::ToolExpm),
            ("pca([[1, 2], [2, 3], [3, 5]])", S::ToolPca),
        ],
    ),
    (
        S::LanguageHelp,
        &[
            ("[1...10]", S::HelpRange),
            ("[0, 0.5...3]", S::HelpRange),
            ("[n^2 for n = 1...6]", S::HelpComprehension),
            ("[2, 3, 5, 7][3]", S::HelpIndex),
            ("y = [1, 2, 3] sin(x)", S::HelpFamily),
            ("y = sin(k x) for k = 1...4", S::HelpFamily),
            ("random(50)", S::HelpRandom),
            ("randn(50, 7)", S::HelpRandn),
            ("a_{n+1} = 0.5 a_n + 1", S::HelpRecursion),
            ("F_{n+1} = F_n + F_{n-1}", S::HelpFibonacci),
            ("y = sin(x - t)", S::HelpClock),
            ("complex: w = (z^2 - 1)/(z^2 + 1)", S::HelpDomain),
            ("complex: (1 + 2i)/(3 - i)", S::HelpComplexPoint),
            (
                "complex: [e^(2 pi i k/5) for k = 1...5]",
                S::HelpComplexRoots,
            ),
            (
                "complex: e^(i t) + e^(3 i t)/3, t = 0..2pi",
                S::HelpComplexCurve,
            ),
            ("complex: mandelbrot(z^2 + c)", S::HelpMandelbrot),
            ("complex: julia(z^2 - 0.8 + 0.156i)", S::Julia),
            ("complex: newton(z^3 - 1)", S::HelpNewtonFractal),
        ],
    ),
    (
        S::TabData,
        &[
            ("mean([2, 4, 4, 5])", S::MeanLabel),
            ("stdev([2, 4, 4, 5])", S::DeviationLabel),
            ("histogram([1, 2, 2, 3, 3, 3, 5], 4)", S::ToolHistogram),
            ("spline([0, 1, 2, 3], [0, 2, 1, 3])", S::HelpSpline),
            (
                "interpolate([0, 1, 2, 3], [0, 2, 1, 3])",
                S::HelpInterpolate,
            ),
            ("[2.1, 3.9, 6.2] ~ m [1, 2, 3] + b", S::HelpFit),
            ("normal(0, 1, -1, 1)", S::HelpNormal),
            ("binomial(10, 1/2, 4, 6)", S::DistBinomial),
            ("poisson(3, 0, 2)", S::DistPoisson),
            ("student(5, -2, 2)", S::DistStudent),
            ("chisq(4, 0, 6)", S::DistChiSquare),
        ],
    ),
    (
        S::TabDynamics,
        &[
            ("x' = y", S::HelpOde),
            ("θ'' = -sin(θ) - k θ'", S::HelpSecond),
            ("x(0) = 1", S::HelpInitial),
            ("map: x -> r x (1 - x)", S::MapSystem),
            ("pde: u_t = 0.1 u_xx, x = 0..1, t = 0..2", S::HelpPde),
            ("u(x, 0) = sin(pi x)", S::HelpPdeInit),
            ("u(0, t) = 0", S::HelpPdeEdge),
            ("u_x(1, t) = 0", S::HelpPdeSlope),
            ("u(0, t) = u(1, t)", S::HelpPdeWrap),
            ("pde: u_tt = laplacian(u), t = 0..3", S::HelpPdeWave),
            ("pde: laplacian(u) = -1", S::HelpPdeSteady),
        ],
    ),
];

pub(crate) fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::strong(16.0)));
    ui.add_space(4.0);
}

pub(crate) fn note(ui: &mut Ui, text: &str) {
    let c = Tokens::of(ui).text2;
    ui.label(RichText::new(text).color(c));
}

fn row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(8.0);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 30.0),
        Layout::right_to_left(Align::Center),
        add,
    )
    .inner
}

/// Botones inferiores, con el principal a la derecha.
pub(crate) fn footer(ui: &mut Ui, cancel: &str, ok: &str, enabled: bool) -> (bool, bool) {
    row(ui, |ui| {
        let b = Btn::new(ok).kind(Kind::Primary).height(28.0);
        let ok = ui.add_enabled_ui(enabled, |ui| b.show(ui)).inner;
        let cancel = Btn::new(cancel).height(28.0).show(ui);
        (cancel.clicked(), ok.clicked())
    })
}

impl App {
    pub fn show_dialogs(&mut self) {
        self.engine.region = None;
        let Some(d) = self.dialog.take() else { return };
        let ctx = self.ctx.clone();
        let width: f32 = match &d {
            Dialog::Syntax(_) => 640.0,
            Dialog::Mcp(_) => 540.0,
            Dialog::About(true) => 640.0,
            Dialog::Settings => 500.0,
            Dialog::Shortcuts => 440.0,
            _ => 400.0,
        };
        let width = width.min(ctx.content_rect().width() - 60.0);
        let r = Modal::new(Id::unique("dialog"))
            .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20))
            .show(&ctx, |ui| {
                ui.set_width(width);
                match d {
                    Dialog::Unsaved(p, saving) => self.unsaved_dialog(ui, p, saving),
                    Dialog::Recover(p) => self.recover_dialog(ui, p),
                    Dialog::Settings => self.settings_dialog(ui),
                    Dialog::Syntax(q) => self.syntax_dialog(ui, q),
                    Dialog::Shortcuts => self.shortcuts_dialog(ui),
                    Dialog::Mcp(m) => self.mcp_dialog(ui, m),
                    Dialog::About(l) => self.about_dialog(ui, l),
                    Dialog::Mesh(m) => self.mesh_dialog(ui, m),
                    Dialog::Image(d) => self.image_dialog(ui, d),
                    Dialog::Movie(d) => self.movie_dialog(ui, d),
                }
            });
        let dismissed = r.should_close();
        if let Next::Keep(d) = r.inner {
            // Al confirmar pudo abrirse otro diálogo; la copia recuperada no se
            // descarta por pulsar fuera.
            let sticky = matches!(d, Dialog::Recover(_));
            if (!dismissed || sticky) && self.dialog.is_none() {
                self.dialog = Some(d);
            }
        }
    }

    fn unsaved_dialog(&mut self, ui: &mut Ui, p: Pending, saving: bool) -> Next {
        title(ui, self.t(S::UnsavedChanges));
        note(ui, &self.tf(S::UnsavedQuestion, &[&self.name()]));
        let (save, discard, cancel) = row(ui, |ui| {
            let b = |ui: &mut Ui, s, k| Btn::new(s).kind(k).height(28.0).show(ui).clicked();
            (
                ui.add_enabled_ui(!saving, |ui| b(ui, self.t(S::Save), Kind::Primary))
                    .inner,
                b(ui, self.t(S::Discard), Kind::Normal),
                b(ui, self.t(S::Cancel), Kind::Ghost),
            )
        });
        if save {
            self.save();
            return Next::Keep(Dialog::Unsaved(p, true));
        }
        if discard {
            self.resume(p);
            return Next::Close;
        }
        if cancel {
            return Next::Close;
        }
        Next::Keep(Dialog::Unsaved(p, saving))
    }

    fn recover_dialog(&mut self, ui: &mut Ui, p: PathBuf) -> Next {
        title(ui, self.t(S::RecoverTitle));
        note(ui, self.t(S::RecoverText));
        match footer(ui, self.t(S::Discard), self.t(S::RecoverButton), true) {
            (true, _) => {
                recovery::discard(&p);
                self.next_lost();
                Next::Close
            }
            (_, true) => {
                match project::load(&p) {
                    Ok(doc) => {
                        if self.load(doc, None) {
                            self.hub.session.lock().mark_unsaved();
                            self.notify(self.t(S::Recovered));
                        }
                    }
                    Err(e) => self.error(e.text(self.lang())),
                }
                recovery::discard(&p);
                self.next_lost();
                Next::Close
            }
            _ => Next::Keep(Dialog::Recover(p)),
        }
    }

    /// Una ventana con varios proyectos deja varias copias.
    fn next_lost(&mut self) {
        let next = self.safety.as_mut().and_then(recovery::Safety::take_lost);
        self.dialog = next.map(Dialog::Recover);
    }

    fn settings_dialog(&mut self, ui: &mut Ui) -> Next {
        let t = Tokens::of(ui);
        title(ui, self.t(S::Preferences));
        let mut s = self.settings.clone();
        let small = |ui: &mut Ui, s: S| {
            ui.label(RichText::new(self.t(s)).size(11.0).color(t.muted));
        };
        let h = (ui.ctx().content_rect().height() - 180.0).clamp(160.0, 560.0);
        ScrollArea::vertical()
            .max_height(h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                section(ui, self.t(S::LookSection));
                field(ui, self.t(S::Language), |ui| {
                    let items = [(Lang::Es, "Español"), (Lang::En, "English")];
                    segmented(ui, &mut s.lang, &items)
                });
                field(ui, self.t(S::Theme), |ui| {
                    let items = [(true, self.t(S::Dark)), (false, self.t(S::Light))];
                    segmented(ui, &mut s.dark, &items)
                });
                field(ui, self.t(S::UiScale), |ui| {
                    let items = [
                        (0.9, "90 %"),
                        (1.0, "100 %"),
                        (1.15, "115 %"),
                        (1.3, "130 %"),
                        (1.5, "150 %"),
                    ];
                    segmented(ui, &mut s.scale, &items)
                });
                ui.checkbox(&mut s.contrast, self.t(S::HighContrast));
                ui.checkbox(&mut s.accessible, self.t(S::AccessibleColors));
                section(ui, self.t(S::ResultsSection));
                field(ui, self.t(S::DigitsShown), |ui| {
                    let items = [(4, "4"), (5, "5"), (7, "7"), (10, "10"), (14, "14")];
                    segmented(ui, &mut s.digits, &items)
                });
                small(ui, S::DigitsNote);
                field(ui, self.t(S::ExactAs), |ui| {
                    let items = [
                        (false, self.t(S::AsFractions)),
                        (true, self.t(S::AsDecimals)),
                    ];
                    segmented(ui, &mut s.decimals, &items)
                });
                small(ui, S::ExactNote);
                section(ui, self.t(S::GraphicsSection));
                field(ui, self.t(S::QualityLabel), |ui| {
                    let items = [
                        (Detail::Low, self.t(S::QualityLow)),
                        (Detail::Medium, self.t(S::QualityMedium)),
                        (Detail::High, self.t(S::QualityHigh)),
                    ];
                    segmented(ui, &mut s.detail, &items)
                });
                field(ui, self.t(S::GpuPreference), |ui| {
                    let items = [
                        (GpuChoice::High, self.t(S::GpuHigh)),
                        (GpuChoice::Low, self.t(S::GpuLow)),
                    ];
                    segmented(ui, &mut s.gpu, &items)
                });
                small(ui, S::GpuRestart);
                section(ui, self.t(S::StartSection));
                ui.checkbox(&mut s.welcome, self.t(S::ShowHome));
                ui.checkbox(&mut s.autosave, self.t(S::Autosave));
                small(ui, S::AutosaveNote);
            });
        if s != self.settings {
            self.settings = s;
            self.apply_look();
            self.ctx.set_zoom_factor(self.settings.scale);
        }
        self.close_row(ui, Dialog::Settings)
    }

    /// Pie con un solo botón de cerrar.
    fn close_row(&self, ui: &mut Ui, d: Dialog) -> Next {
        let close = row(ui, |ui| {
            Btn::new(self.t(S::Close))
                .kind(Kind::Primary)
                .height(28.0)
                .show(ui)
                .clicked()
        });
        if close {
            Next::Close
        } else {
            Next::Keep(d)
        }
    }

    fn syntax_dialog(&mut self, ui: &mut Ui, mut query: String) -> Next {
        let t = Tokens::of(ui);
        title(ui, self.t(S::SyntaxHelp));
        note(ui, self.t(S::SyntaxIntro));
        ui.add(
            TextEdit::singleline(&mut query)
                .hint_text(self.t(S::Search))
                .margin(egui::Margin::symmetric(8, 5))
                .desired_width(f32::INFINITY),
        );
        let q = crate::palette::fold(query.trim());
        let mut add = None;
        let h = (ui.ctx().content_rect().height() - 260.0).clamp(160.0, 520.0);
        ScrollArea::vertical()
            .max_height(h)
            .min_scrolled_height(h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut any = false;
                for (group, list) in SYNTAX {
                    let hits: Vec<_> = list
                        .iter()
                        .filter(|(e, s)| {
                            crate::palette::fold(e).contains(&q)
                                || crate::palette::fold(self.t(*s)).contains(&q)
                        })
                        .collect();
                    if hits.is_empty() {
                        continue;
                    }
                    any = true;
                    section(ui, self.t(*group));
                    for (e, s) in hits {
                        ui.horizontal(|ui| {
                            let w = ui.available_width() - 34.0;
                            ui.allocate_ui(vec2(w * 0.6, 22.0), |ui| {
                                ui.set_width(w * 0.6);
                                let l = Label::new(RichText::new(*e).font(theme::mono(11.5)));
                                ui.add(l.truncate());
                            });
                            ui.allocate_ui(vec2(w * 0.4 - 10.0, 22.0), |ui| {
                                ui.set_width(w * 0.4 - 10.0);
                                let l = Label::new(RichText::new(self.t(*s)).color(t.text2));
                                ui.add(l.truncate());
                            });
                            if Btn::icon(Icon::Plus)
                                .height(20.0)
                                .hint(self.t(S::AddToList))
                                .show(ui)
                                .clicked()
                            {
                                add = Some((*e).to_owned());
                            }
                        });
                    }
                }
                if !any {
                    widgets::empty(ui, self.t(S::NothingFound));
                }
                if q.is_empty() {
                    section(ui, self.t(S::HelpConventions));
                    for s in [
                        S::HelpCoordinates,
                        S::HelpReserved,
                        S::HelpFree,
                        S::HelpPrecedence,
                        S::HelpLimits,
                    ] {
                        note(ui, self.t(s));
                    }
                }
            });
        if let Some(e) = add {
            let ids = self.insert(vec![e], S::AddRow);
            self.selected = ids.first().cloned().or(self.selected.take());
        }
        self.close_row(ui, Dialog::Syntax(query))
    }

    fn shortcuts_dialog(&mut self, ui: &mut Ui) -> Next {
        title(ui, self.t(S::Shortcuts));
        let l = self.lang();
        let h = (ui.ctx().content_rect().height() - 200.0).clamp(160.0, 520.0);
        ScrollArea::vertical()
            .max_height(h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (k, c) in actions::global() {
                    kv(ui, self.t(c.label()), &keys_text(&k, l));
                }
                section(ui, self.t(S::ViewerFocused));
                for (k, c) in actions::viewer() {
                    kv(ui, self.t(c.label()), &keys_text(&k, l));
                }
                section(ui, self.t(S::ShowSection));
                for (a, b) in [
                    (S::ShowKeyNext, S::ShowDoesNext),
                    (S::ShowKeyPrev, S::ShowDoesPrev),
                    (S::ShowKeyPlay, S::ShowDoesPlay),
                    (S::ShowKeyEnd, S::ShowDoesEnd),
                ] {
                    kv(ui, self.t(a), self.t(b));
                }
                section(ui, self.t(S::MouseSection));
                for (a, b) in [
                    (S::MouseDrag, S::MouseDragDoes),
                    (S::MousePoint, S::MousePointDoes),
                    (S::MouseRight, S::MouseRightDoes),
                    (S::MouseWheel, S::MouseWheelDoes),
                    (S::MouseClick, S::MouseClickDoes),
                    (S::MouseDouble, S::MouseDoubleDoes),
                ] {
                    kv(ui, self.t(a), self.t(b));
                }
                section(ui, self.t(S::TouchSection));
                for (a, b) in [
                    (S::TouchPinch, S::TouchPinchDoes),
                    (S::TouchPan, S::TouchPanDoes),
                    (S::TouchTurn, S::TouchTurnDoes),
                ] {
                    kv(ui, self.t(a), self.t(b));
                }
            });
        self.close_row(ui, Dialog::Shortcuts)
    }

    fn mcp_dialog(&mut self, ui: &mut Ui, mut m: McpDraft) -> Next {
        let t = Tokens::of(ui);
        title(ui, self.t(S::McpServer));
        note(ui, self.t(S::McpIntro));
        let (color, state) = self.mcp_state(&t);
        let n = &mut m.next;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::swatch(ui, color);
                ui.label(RichText::new(state).font(theme::mono(11.5)));
            });
            ui.checkbox(&mut n.enabled, self.t(S::McpEnabled));
            field(ui, self.t(S::McpPort), |ui| {
                ui.add(DragValue::new(&mut n.port).range(1024..=65535))
            });
            field(ui, self.t(S::McpToken), |ui| {
                let w = ui.available_width() - 92.0;
                ui.add(
                    TextEdit::singleline(&mut n.token)
                        .font(theme::mono(11.5))
                        .desired_width(w),
                );
                if Btn::new(self.t(S::Generate)).show(ui).clicked() {
                    n.token = random_token();
                }
            });
        });
        section(ui, self.t(S::McpFolders));
        card(ui, |ui| {
            if n.folders.is_empty() {
                note(ui, self.t(S::McpAnyFolder));
            }
            let mut del = None;
            for (k, f) in n.folders.iter().enumerate() {
                ui.horizontal(|ui| {
                    if Btn::icon(Icon::Close)
                        .height(18.0)
                        .hint(self.t(S::Delete))
                        .show(ui)
                        .clicked()
                    {
                        del = Some(k);
                    }
                    let text = RichText::new(f.display().to_string()).font(theme::mono(11.0));
                    ui.add(Label::new(text).truncate());
                });
            }
            if let Some(k) = del {
                n.folders.remove(k);
            }
            if crate::list::wide(ui, Icon::Plus, self.t(S::AddFolder)) {
                self.pick(Pick::Folder);
            }
        });
        section(ui, self.t(S::McpClientConfig));
        let bridge = bridge_path();
        let mut clean = n.clone();
        clean.token = clean.token.trim().to_owned();
        let snippets = [
            ("Streamable HTTP", clean.http_snippet()),
            ("stdio (mathaxis-mcp)", clean.stdio_snippet(&bridge)),
        ];
        for (i, (name, text)) in snippets.into_iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).font(theme::strong(12.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let done = m.copied == Some(i);
                    let (icon, label) = if done {
                        (Icon::Check, S::Copied)
                    } else {
                        (Icon::Copy, S::CopyConfig)
                    };
                    if Btn::new(self.t(label))
                        .with(icon)
                        .active(done)
                        .height(24.0)
                        .show(ui)
                        .clicked()
                    {
                        ui.copy_text(text.clone());
                        m.copied = Some(i);
                    }
                });
            });
        }
        let changed = clean != self.mcp;
        match footer(ui, self.t(S::Close), self.t(S::Apply), changed) {
            (true, _) => return Next::Close,
            (_, true) => {
                self.mcp = clean;
                if let Err(e) = self.mcp.save() {
                    let t = self.tf(S::SettingsNotSaved, &[&e.to_string()]);
                    self.error(t);
                }
                self.restart_server();
            }
            _ => {}
        }
        Next::Keep(Dialog::Mcp(m))
    }

    /// Carpeta elegida para el diálogo MCP abierto.
    pub fn allow_folder(&mut self, p: PathBuf) {
        if let Some(Dialog::Mcp(m)) = &mut self.dialog {
            if !m.next.folders.contains(&p) {
                m.next.folders.push(p);
            }
        }
    }

    fn about_dialog(&mut self, ui: &mut Ui, licenses: bool) -> Next {
        let t = Tokens::of(ui);
        if licenses {
            title(ui, self.t(S::ThirdParty));
            let h = (ui.ctx().content_rect().height() - 200.0).clamp(160.0, 520.0);
            let lines: Vec<&str> = LICENSES.lines().collect();
            ScrollArea::both()
                .max_height(h)
                .auto_shrink([false, false])
                .show_rows(ui, 14.0, lines.len(), |ui, r| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for l in &lines[r] {
                        ui.add(
                            Label::new(RichText::new(*l).font(theme::mono(10.5)).color(t.text2))
                                .extend(),
                        );
                    }
                });
            return self.close_row(ui, Dialog::About(true));
        }
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.icon).fit_to_exact_size(vec2(48.0, 48.0)));
            ui.vertical(|ui| {
                ui.label(RichText::new("MathAxis").font(theme::strong(18.0)));
                note(ui, self.t(S::AboutText));
            });
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            kv(ui, self.t(S::Version), env!("CARGO_PKG_VERSION"));
            kv(ui, self.t(S::Author), "Miguel Serra Cortés");
            kv(ui, self.t(S::License), "MIT");
            kv(ui, "GPU", &self.gpu.adapter.get_info().name);
        });
        ui.hyperlink_to(SITE.trim_start_matches("https://"), SITE);
        let (close, more) = row(ui, |ui| {
            let c = Btn::new(self.t(S::Close)).kind(Kind::Primary).height(28.0);
            let c = c.show(ui).clicked();
            let m = Btn::new(self.t(S::ThirdParty)).height(28.0).show(ui);
            (c, m.clicked())
        });
        if close {
            Next::Close
        } else {
            Next::Keep(Dialog::About(more))
        }
    }

    fn mesh_dialog(&mut self, ui: &mut Ui, mut d: Box<MeshDraft>) -> Next {
        let t = Tokens::of(ui);
        title(ui, self.t(S::ExportMesh));
        if let Ok(i) = self.doc.index(&d.row) {
            let text = RichText::new(&self.doc.expressions[i].input)
                .font(theme::mono(11.5))
                .color(t.text2);
            ui.add(Label::new(text).truncate());
        }
        field(ui, self.t(S::Format), |ui| {
            let items = [
                (MeshFormat::StlBinary, "STL"),
                (MeshFormat::StlAscii, self.t(S::StlAscii)),
                (MeshFormat::Obj, "OBJ"),
                (MeshFormat::ThreeMf, "3MF"),
                (MeshFormat::Glb, "GLB"),
            ];
            segmented(ui, &mut d.format, &items)
        });
        // Un archivo puede llevar todo lo que se ve.
        if d.all.len() > 1 {
            field(ui, self.t(S::MeshWhat), |ui| {
                let items = [(false, self.t(S::MeshOne)), (true, self.t(S::MeshAll))];
                segmented(ui, &mut d.every, &items)
            });
        }
        let o = &mut d.options;
        field(ui, self.t(S::MmPerUnit), |ui| {
            let w = DragValue::new(&mut o.scale)
                .range(0.001..=10_000.0)
                .speed(0.1)
                .max_decimals(4)
                .suffix(" mm");
            ui.add_sized(vec2(ui.available_width(), 22.0), w)
        });
        field(ui, self.t(S::Detail), |ui| {
            let items = [(64, "64"), (128, "128"), (192, "192"), (256, "256")];
            segmented(ui, &mut o.cells, &items)
        });
        // Cerrarla solo tiene sentido si está abierta; se sabe tras calcularla.
        let open = d
            .done
            .as_ref()
            .is_none_or(|r| r.as_ref().is_ok_and(|p| p.open));
        if open || o.solid != Solid::Open {
            section(ui, self.t(S::OpenSurface));
            let items = [
                (Solid::Open, self.t(S::LeaveOpen)),
                (Solid::Thick, self.t(S::GiveThickness)),
                (Solid::Base, self.t(S::CloseWithBase)),
            ];
            segmented(ui, &mut o.solid, &items);
            if o.solid != Solid::Open {
                field(ui, self.t(S::Thickness), |ui| {
                    let w = DragValue::new(&mut o.thickness)
                        .range(0.01..=1000.0)
                        .speed(0.05)
                        .max_decimals(3)
                        .suffix(" mm");
                    ui.add_sized(vec2(ui.available_width(), 22.0), w)
                });
            }
        }
        // Una superficie que no se acaba se exporta por partes.
        let endless = d
            .done
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|p| p.region);
        if o.region.is_none() {
            o.region = endless;
            // Lo calculado ya corresponde a esa región.
            if let (Some(a), Some(_)) = (&mut d.asked, endless) {
                a.0.region = endless;
            }
        }
        if let Some(r) = &mut o.region {
            section(ui, self.t(S::ExportRegion));
            note(ui, self.t(S::ExportRegionHint));
            for (k, name) in ["𝑥", "𝑦", "𝑧"].iter().enumerate() {
                widgets::interval(ui, name, &mut r[k]);
            }
            self.engine.region = Some(*r);
        }
        // Al arrastrar un valor se espera a soltarlo para volver a calcular.
        if !ui.input(|i| i.pointer.any_down()) {
            self.prepare_mesh(&mut d);
        }
        let mut ready = None;
        card(ui, |ui| match &d.done {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    note(ui, self.t(S::Computing));
                });
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e.text(self.lang())).color(t.alert_text()));
            }
            Some(Ok(p)) => {
                let s = &p.summary;
                let size = s.size.map(|x| fmt_sig(x, 4)).join(" × ");
                kv(ui, self.t(S::Triangles), &s.triangles.to_string());
                kv(ui, self.t(S::Dimensions), &format!("{size} mm"));
                let (text, c) = if s.watertight {
                    (S::Watertight, t.text)
                } else {
                    (S::NotWatertight, t.warn_text())
                };
                widgets::kv_color(ui, self.t(S::Mesh), self.t(text), c);
                if s.watertight && p.bodies.len() == 1 {
                    kv(
                        ui,
                        self.t(S::Volume),
                        &format!("{} cm³", fmt_sig(s.volume / 1000.0, 4)),
                    );
                }
                ready = Some(p.clone());
            }
        });
        match footer(
            ui,
            self.t(S::Cancel),
            self.t(S::ChooseLocation),
            ready.is_some(),
        ) {
            (true, _) => return Next::Close,
            (_, true) => {
                if let Some(p) = ready {
                    self.write_mesh(&p, d.format);
                }
                return Next::Close;
            }
            _ => {}
        }
        Next::Keep(Dialog::Mesh(d))
    }

    fn image_dialog(&mut self, ui: &mut Ui, mut d: ImageDraft) -> Next {
        let t = Tokens::of(ui);
        let plane = self.doc.view.mode != ViewMode::D3;
        title(ui, self.t(if d.svg { S::ExportSvg } else { S::ExportPng }));
        if plane {
            field(ui, self.t(S::Format), |ui| {
                segmented(ui, &mut d.svg, &[(false, "PNG"), (true, "SVG")])
            });
        }
        let mut shot = self
            .viewer
            .shot(1.0, self.settings.dark, d.transparent, d.fit);
        if d.svg {
            // Solo la mitad del plano si la vista está dividida.
            let [w, h] = shot.size.map(|x| x as f32);
            let all = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(w, h));
            if let (Some(r), _) = crate::stage::split(all, self.doc.view.mode) {
                shot.size = [r.width() as u32, r.height() as u32];
            }
        } else {
            field(ui, self.t(S::Resolution), |ui| {
                let items = [
                    (Width::Times(1), "1×"),
                    (Width::Times(2), "2×"),
                    (Width::Times(4), "4×"),
                    (Width::Pixels(3840), "4K"),
                    (Width::Pixels(7680), "8K"),
                ];
                segmented(ui, &mut d.width, &items)
            });
            shot.scale = d.scale(shot.size);
        }
        ui.checkbox(&mut d.transparent, self.t(S::TransparentBackground));
        ui.checkbox(&mut d.fit, self.t(S::FitContent));
        if d.svg {
            note(ui, self.t(S::SvgNote));
        }
        let px = shot.size.map(|v| (v as f32 * shot.scale).round() as u32);
        ui.label(
            RichText::new(format!("{} × {} px", px[0], px[1]))
                .font(theme::mono(11.0))
                .color(t.text2),
        );
        match footer(ui, self.t(S::Cancel), self.t(S::ChooseLocation), true) {
            (true, _) => return Next::Close,
            (_, true) => {
                self.pick(if d.svg {
                    Pick::Svg(shot)
                } else {
                    Pick::Image(shot)
                });
                return Next::Close;
            }
            _ => {}
        }
        Next::Keep(Dialog::Image(d))
    }
}

/// Ruta del puente stdio, junto al ejecutable de la aplicación.
fn bridge_path() -> PathBuf {
    let name = if cfg!(windows) {
        "mathaxis-mcp.exe"
    } else {
        "mathaxis-mcp"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join(name)))
        .unwrap_or_else(|| name.into())
}

/// Token de 192 bits con la entropía del sistema que ya usa la biblioteca estándar.
fn random_token() -> String {
    use std::hash::{BuildHasher, RandomState};
    (0..3u8)
        .map(|i| format!("{:016x}", RandomState::new().hash_one(i)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mathaxis_core::{Command, Model, Session};

    #[test]
    fn tokens_are_long_and_distinct() {
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 48);
        assert_ne!(a, b);
    }

    /// Todos los ejemplos de la ayuda se pueden insertar tal cual.
    #[test]
    fn every_syntax_example_is_valid() {
        for (_, list) in SYNTAX {
            for (e, _) in *list {
                let mut s = Session::default();
                let mut add = |t: &str| s.execute(Command::add(t), "").unwrap();
                add(e);
                if *e == "x(0) = 1" {
                    add("x' = -x");
                }
                if *e == "x' = y" {
                    add("y' = -x");
                }
                // Una condición necesita su ecuación, y una ecuación, su principio.
                if e.starts_with("u(") || e.starts_with("u_x(") {
                    add("pde: u_t = u_xx");
                }
                if e.contains("u_t = ") && !e.contains("u(x") || e.contains("0, t") {
                    add("u(x, 0) = 1");
                }
                if e.contains("u_tt") {
                    add("u(x, y, 0) = x y");
                }
                s.define_missing(None);
                let m = Model::build(s.doc());
                assert!(m.rows[0].error.is_none(), "{e}: {:?}", m.rows[0].error);
            }
        }
    }
}
