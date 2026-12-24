//! Distribución de la ventana, barra superior, cinta, avisos y barra de estado.

use crate::{
    actions::{keys_text, BottomTab, Cmd, DataFormat, MeshFormat},
    app::{App, RibbonTab},
    geometry::Make,
    icons::{self, Icon},
    list::item,
    theme::{self, Tokens, ALERT},
    tools::Tool,
    widgets::{elide, field, Btn, Kind},
};
use egui::{
    pos2, vec2, Align, Align2, CentralPanel, Color32, CornerRadius, DragValue, FontId, Frame, Id,
    Layout, Margin, Panel, Popup, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
};
use mathaxis_core::{
    document::{Coords, SimView, ViewMode},
    examples,
    model::FractalSet,
    presets, S,
};

/// Ancho de un botón de la cinta para que quepa su texto.
fn label_width(ui: &Ui, text: &str) -> f32 {
    let font = FontId::proportional(11.0);
    let g = ui
        .painter()
        .layout_no_wrap(text.into(), font, Color32::PLACEHOLDER);
    g.size().x + 14.0
}

/// Nombre de un archivo sin su extensión.
pub fn stem(p: &std::path::Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Alto de la barra superior.
pub const TOP: f32 = 44.0;
const RIBBON: f32 = 74.0;

/// Elemento de la cinta.
#[derive(Clone, Debug, PartialEq)]
enum Slot {
    Do(Cmd),
    Presets,
    /// Vistas guardadas, en un desplegable.
    Views,
    Method,
    Tolerance,
    Speed,
    /// Herramientas de geometría en un desplegable.
    Makes(Icon, S, &'static [Make]),
    /// Operaciones de cálculo o álgebra en un desplegable.
    Tools(Icon, S, &'static [Tool]),
    /// Otros objetos que se pueden añadir.
    More(Icon, S, &'static [Cmd]),
}

const OBJECTS: &[Cmd] = &[
    Cmd::Family,
    Cmd::Sequence,
    Cmd::Complex,
    Cmd::Matrix,
    Cmd::Ode,
    Cmd::Pde,
    Cmd::Fractal(FractalSet::Mandelbrot),
    Cmd::Fractal(FractalSet::Julia),
    Cmd::Fractal(FractalSet::Newton),
];

fn ribbon(tab: RibbonTab) -> Vec<(S, Vec<Slot>)> {
    use Slot::*;
    let tool = |t| Do(Cmd::Tool(t));
    let coords = |c| Do(Cmd::Coords(c));
    let view = |v| Do(Cmd::SimView(v));
    match tab {
        RibbonTab::Graph => vec![
            (
                S::GroupInsert,
                vec![
                    Do(Cmd::NewRow),
                    Do(Cmd::Point),
                    Do(Cmd::Vector),
                    Do(Cmd::Plane),
                    Do(Cmd::Field),
                    More(Icon::More, S::MoreDerivatives, OBJECTS),
                ],
            ),
            (
                S::Coordinates,
                vec![
                    coords(Coords::Cartesian),
                    coords(Coords::Polar),
                    coords(Coords::Cylindrical),
                    coords(Coords::Spherical),
                ],
            ),
            (
                S::ViewerTab,
                [Cmd::Fit, Cmd::Levels, Cmd::Slice, Cmd::Cut3, Cmd::Animate]
                    .map(Do)
                    .into(),
            ),
            (
                S::GroupOutput,
                vec![Do(Cmd::Mesh(MeshFormat::StlBinary)), Do(Cmd::Image)],
            ),
            (
                S::Views,
                vec![Do(Cmd::SaveView), Slot::Views, Do(Cmd::Present)],
            ),
        ],
        RibbonTab::Geometry => {
            use crate::geometry::Make::*;
            let make = |m| Do(Cmd::Make(m));
            vec![
                (
                    S::GroupPoints,
                    [Point, Midpoint, Intersect].map(make).into(),
                ),
                (
                    S::Lines,
                    vec![
                        make(Segment),
                        make(Line),
                        Makes(
                            Icon::Perpendicular,
                            S::OtherLines,
                            &[Ray, Perpendicular, Parallel, Mediator, Bisector, Tangents],
                        ),
                    ],
                ),
                (
                    S::GroupShapes,
                    vec![
                        make(Circle),
                        make(Polygon),
                        Makes(Icon::Circle3, S::MoreShapes, &[Circle3, Center]),
                    ],
                ),
                (
                    S::GroupSpace,
                    vec![
                        make(Plane),
                        make(Sphere),
                        Makes(
                            Icon::Prism,
                            S::Bodies,
                            &[
                                Cylinder,
                                Cone,
                                Prism,
                                Pyramid,
                                Tetrahedron,
                                Cube,
                                Octahedron,
                                Dodecahedron,
                                Icosahedron,
                            ],
                        ),
                    ],
                ),
                (
                    S::GroupMeasure,
                    vec![
                        make(Distance),
                        make(Angle),
                        Makes(
                            Icon::Area,
                            S::MoreMeasures,
                            &[Length, Perimeter, Area, Volume],
                        ),
                    ],
                ),
                (
                    S::GroupMove,
                    vec![
                        Do(Cmd::Snap),
                        Do(Cmd::Trail),
                        Do(Cmd::ClearTrails),
                        make(Locus),
                    ],
                ),
            ]
        }
        RibbonTab::Calculus => {
            use Tool::*;
            let more = |i, s, list| Tools(i, s, list);
            let with = |a: &[Tool], b: Slot| {
                let mut v: Vec<Slot> = a.iter().map(|t| tool(*t)).collect();
                v.push(b);
                v
            };
            vec![
                (
                    S::GroupDerive,
                    with(
                        &[Partials, Gradient, Jacobian],
                        more(
                            Icon::More,
                            S::MoreDerivatives,
                            &[Hessian, Divergence, Curl, Laplacian, ImplicitDiff],
                        ),
                    ),
                ),
                (
                    S::GroupIntegrate,
                    with(
                        &[Primitive, Integral],
                        more(
                            Icon::Glyph("∮"),
                            S::MoreDerivatives,
                            &[
                                Double,
                                Triple,
                                Riemann,
                                LineIntegral,
                                SurfaceIntegral,
                                Flux,
                                Length,
                                SurfaceArea,
                            ],
                        ),
                    ),
                ),
                (
                    S::GroupAnalyze,
                    with(
                        &[Equations, Roots, Extrema, Intersect],
                        more(
                            Icon::Extrema,
                            S::OptimizeMenu,
                            &[Critical, Lagrange, Descent, Newton, PolyRoots],
                        ),
                    ),
                ),
                (
                    S::GroupApprox,
                    with(
                        &[Tangent, TangentPlane, Taylor],
                        more(
                            Icon::Glyph("∑"),
                            S::SeriesMenu,
                            &[Limit, Sum, Product, Fourier],
                        ),
                    ),
                ),
                (
                    S::CurvesMenu,
                    vec![
                        tool(Frenet),
                        more(
                            Icon::More,
                            S::MoreDerivatives,
                            &[Curvature, Torsion, Contour],
                        ),
                        tool(Revolve),
                    ],
                ),
                (
                    S::RewriteMenu,
                    vec![tool(Expand), tool(Factor), tool(Apart)],
                ),
            ]
        }
        RibbonTab::Algebra => vec![
            (S::GroupNew, vec![Do(Cmd::Matrix), Do(Cmd::Column)]),
            (
                S::GroupOperate,
                [
                    Tool::Det,
                    Tool::Inv,
                    Tool::Transpose,
                    Tool::Rank,
                    Tool::Rref,
                ]
                .map(tool)
                .into(),
            ),
            (S::GroupSystems, vec![tool(Tool::Solve)]),
            (
                S::SpacesMenu,
                [Tool::Null, Tool::Col, Tool::GramSchmidt, Tool::ChangeBasis]
                    .map(tool)
                    .into(),
            ),
            (
                S::GroupDecompose,
                vec![
                    tool(Tool::Eig),
                    tool(Tool::Diagonalize),
                    Tools(
                        Icon::More,
                        S::MoreDerivatives,
                        &[
                            Tool::Lu,
                            Tool::Qr,
                            Tool::Svd,
                            Tool::Expm,
                            Tool::Trace,
                            Tool::Pca,
                        ],
                    ),
                ],
            ),
            (S::GroupSee, vec![tool(Tool::Transform)]),
        ],
        RibbonTab::Dynamics => vec![
            (
                S::GroupSystem,
                vec![Do(Cmd::Ode), Do(Cmd::Pde), Do(Cmd::Map), Presets],
            ),
            (S::Integrator, vec![Method, Tolerance]),
            (
                S::GroupSimulate,
                vec![Do(Cmd::Play), Do(Cmd::Restart), Speed, Do(Cmd::Clock)],
            ),
            (
                S::GroupViews,
                vec![
                    view(SimView::Trajectory),
                    view(SimView::Phase),
                    view(SimView::Series),
                ],
            ),
            (
                S::GroupStudy,
                vec![
                    view(SimView::Sweep),
                    view(SimView::Bifurcation),
                    view(SimView::Poincare),
                    view(SimView::Basins),
                    view(SimView::Lyapunov),
                ],
            ),
        ],
        RibbonTab::Data => {
            use mathaxis_core::data::FitShape::*;
            vec![
                (
                    S::GroupTable,
                    [Cmd::Table, Cmd::ImportData, Cmd::PasteData].map(Do).into(),
                ),
                (
                    S::GroupFit,
                    vec![
                        tool(Tool::Fit(Line)),
                        tool(Tool::Fit(Quadratic)),
                        tool(Tool::Fit(Exponential)),
                        Tools(
                            Icon::Sigmoid,
                            S::MoreModels,
                            &[
                                Tool::Fit(Cubic),
                                Tool::Fit(Logarithmic),
                                Tool::Fit(Power),
                                Tool::Fit(Sine),
                                Tool::Fit(Logistic),
                                Tool::Fit(Plane),
                            ],
                        ),
                    ],
                ),
                (
                    S::GroupInterpolate,
                    vec![tool(Tool::Spline), tool(Tool::Interpolate)],
                ),
                (
                    S::GroupStatistics,
                    vec![
                        tool(Tool::Histogram),
                        Tools(
                            Icon::Glyph("𝜎"),
                            S::Measures,
                            &[Tool::Mean, Tool::Median, Tool::Stdev],
                        ),
                    ],
                ),
                (
                    S::GroupDistributions,
                    vec![
                        tool(Tool::Normal),
                        Tools(
                            Icon::Bars,
                            S::MoreDistributions,
                            &[
                                Tool::Binomial,
                                Tool::Poisson,
                                Tool::Student,
                                Tool::ChiSquare,
                            ],
                        ),
                    ],
                ),
                (S::GroupSee, vec![Do(Cmd::Join), Do(Cmd::Residuals)]),
            ]
        }
        RibbonTab::Export => vec![
            (
                S::GroupMesh,
                vec![
                    Do(Cmd::Mesh(MeshFormat::StlBinary)),
                    Do(Cmd::Mesh(MeshFormat::Obj)),
                    Do(Cmd::Mesh(MeshFormat::ThreeMf)),
                    Do(Cmd::Mesh(MeshFormat::Glb)),
                ],
            ),
            (
                S::GroupImage,
                vec![
                    Do(Cmd::Image),
                    Do(Cmd::Svg),
                    Do(Cmd::CopyImage),
                    Do(Cmd::Movie),
                ],
            ),
            (
                S::GroupData,
                vec![
                    Do(Cmd::Data(DataFormat::Csv)),
                    Do(Cmd::Data(DataFormat::Json)),
                    Do(Cmd::CopyTable),
                ],
            ),
            (
                S::GroupProject,
                vec![Do(Cmd::Report), Do(Cmd::Save), Do(Cmd::SaveAs)],
            ),
        ],
    }
}

/// Contenido que no cambia el tamaño de su panel. egui recuerda lo que ocupó lo
/// de dentro: un control unos píxeles más ancho lo ensancharía en cada fotograma.
fn pinned(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let r = ui.max_rect();
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r));
    c.set_clip_rect(r.intersect(ui.clip_rect()));
    add(&mut c);
    ui.allocate_rect(r, Sense::hover());
}

impl App {
    pub fn panels(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let frame = |x, y| {
            Frame::new()
                .fill(t.panel)
                .inner_margin(Margin::symmetric(x, y))
        };
        Panel::top("top")
            .exact_size(TOP)
            .resizable(false)
            .frame(frame(10, 0))
            .show(ui, |ui| self.top_bar(ui));
        let inside = self.home.open;
        let mut open = self.settings.ribbon && !inside;
        Panel::top("ribbon")
            .exact_size(RIBBON)
            .resizable(false)
            .frame(frame(8, 0))
            .show_collapsible(ui, &mut open, |ui| self.ribbon_bar(ui));
        if !inside {
            self.settings.ribbon = open;
        }
        if !self.hub.is_alone() {
            Panel::top("tabs")
                .exact_size(crate::tabs::TABS)
                .resizable(false)
                .frame(frame(8, 0))
                .show(ui, |ui| self.tab_strip(ui));
        }
        if self.home.open {
            CentralPanel::no_frame()
                .frame(Frame::new().fill(t.canvas))
                .show(ui, |ui| self.home_screen(ui));
            return;
        }
        Panel::bottom("status")
            .exact_size(26.0)
            .resizable(false)
            .frame(frame(10, 0))
            .show(ui, |ui| self.status_bar(ui));
        // En ventanas estrechas el visor conserva al menos la mitad.
        let room = ui.available_width();
        let mut open = self.settings.rows;
        Panel::left("rows")
            .default_size(360.0)
            .size_range(260.0..=(room * 0.5).max(280.0))
            .resizable(true)
            .frame(frame(0, 0))
            .show_collapsible(ui, &mut open, |ui| pinned(ui, |ui| self.rows_panel(ui)));
        self.settings.rows = open;
        let mut open = self.settings.inspector;
        Panel::right("inspector")
            .default_size(300.0)
            .size_range(250.0..=(room * 0.4).max(270.0))
            .resizable(true)
            .frame(frame(0, 0))
            .show_collapsible(ui, &mut open, |ui| {
                pinned(ui, |ui| self.inspector_panel(ui))
            });
        self.settings.inspector = open;
        let mut open = self.settings.bottom;
        Panel::bottom("bottom")
            .default_size(220.0)
            .size_range(120.0..=(ui.available_height() * 0.7).max(140.0))
            .resizable(true)
            .frame(frame(0, 0))
            .show_collapsible(ui, &mut open, |ui| pinned(ui, |ui| self.bottom_panel(ui)));
        self.settings.bottom = open;
        CentralPanel::no_frame()
            .frame(Frame::new().fill(t.canvas))
            .show(ui, |ui| self.viewer(ui));
    }

    /// Entrada de menú de una acción, con su atajo y su motivo si no se puede.
    pub fn menu_item(&mut self, ui: &mut Ui, c: Cmd) {
        let text = self.t(c.label());
        self.menu_entry(ui, c, text);
    }

    fn menu_entry(&mut self, ui: &mut Ui, c: Cmd, text: &str) {
        let keys = c
            .shortcut()
            .map(|k| keys_text(&k, self.lang()))
            .unwrap_or_default();
        let why = self.why(&c);
        let r = ui
            .add_enabled_ui(why.is_none(), |ui| item(ui, c.icon(), text, &keys))
            .inner;
        let r = match why {
            Some(w) => r.on_disabled_hover_text(self.t(w)),
            None => r,
        };
        if r.clicked() {
            ui.close();
            self.exec(c);
        }
    }

    /// Entrada con marca de activada.
    fn menu_check(&mut self, ui: &mut Ui, c: Cmd, on: bool) {
        let keys = c
            .shortcut()
            .map(|k| keys_text(&k, self.lang()))
            .unwrap_or_default();
        let text = self.t(c.label());
        let r = item(ui, if on { Icon::Check } else { c.icon() }, text, &keys);
        if r.clicked() {
            ui.close();
            self.exec(c);
        }
    }

    fn submenu(ui: &mut Ui, icon: Icon, text: &str, add: impl FnOnce(&mut Ui)) {
        let r = item(ui, icon, text, "▸");
        egui::containers::menu::SubMenu::new().show(ui, &r, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            add(ui);
        });
    }

    /// Aviso mientras se arrastran archivos sobre la ventana.
    pub fn drop_hint(&mut self) {
        if self.ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let screen = self.ctx.content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("drop"));
        let p = self.ctx.layer_painter(layer);
        let t = Tokens::get(self.settings.dark);
        p.rect_filled(screen, 0, t.canvas.gamma_multiply(0.8));
        let r = screen.shrink(18.0);
        let line = Stroke::new(2.0, t.accent);
        p.rect_stroke(r, theme::RADIUS, line, StrokeKind::Inside);
        let c = screen.center();
        let i = Rect::from_center_size(c - vec2(0.0, 26.0), vec2(28.0, 28.0));
        icons::paint(&p, i, Icon::Open, t.accent);
        let text = self.t(S::DropHere);
        p.text(
            c + vec2(0.0, 12.0),
            Align2::CENTER_CENTER,
            text,
            theme::strong(15.0),
            t.text,
        );
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        let width = full.width();
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add(egui::Image::new(&self.icon).fit_to_exact_size(vec2(22.0, 22.0)));
            ui.add_space(2.0);
            if width > 1000.0 {
                ui.label(RichText::new("MathAxis").font(theme::strong(15.0)));
            }
            let dirty = self.is_dirty();
            let name = format!("{}{}", self.name(), if dirty { " *" } else { "" });
            let g = elide(
                ui,
                &name,
                FontId::proportional(12.5),
                t.text2,
                if width > 1200.0 { 170.0 } else { 90.0 },
            );
            ui.add_space(4.0);
            let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, t.text2);
            resp.on_hover_text(match (self.path(), dirty) {
                (Some(p), _) => p.display().to_string(),
                (None, true) => self.t(S::UnsavedChanges).to_owned(),
                (None, false) => name,
            });
            ui.add_space(6.0);
            self.menus(ui);
            let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
            ui.painter()
                .vline(r.center().x, r.y_range(), Stroke::new(1.0, t.border));
            self.ribbon_tabs(ui);
            let left = ui.cursor().left();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (icon, hint) = if self.settings.dark {
                    (Icon::Sun, S::LightTheme)
                } else {
                    (Icon::Moon, S::DarkTheme)
                };
                if Btn::icon(icon).hint(self.t(hint)).show(ui).clicked() {
                    self.exec(Cmd::Theme);
                }
                self.mcp_pill(ui);
                let right = ui.cursor().right();
                self.search_box(ui, left, right, full);
            });
        });
        ui.painter().hline(
            full.x_range().expand(10.0),
            full.bottom() - 0.5,
            Stroke::new(1.0, t.border),
        );
    }

    fn menus(&mut self, ui: &mut Ui) {
        let menu = |ui: &mut Ui, text: &str| Btn::new(text).kind(Kind::Ghost).show(ui);
        // Con un menú abierto basta con pasar por encima de otro.
        let open = |ui: &Ui, r: &egui::Response| {
            let id = Popup::default_response_id(r);
            let menus: Vec<Id> = ui
                .data(|d| d.get_temp(Id::unique("menu ids")))
                .unwrap_or_default();
            let any = menus.iter().any(|m| Popup::is_id_open(ui.ctx(), *m));
            if any && r.hovered() && !Popup::is_id_open(ui.ctx(), id) {
                Popup::open_id(ui.ctx(), id);
            }
        };
        let names = [S::FileMenu, S::EditMenu, S::ViewMenu, S::HelpMenu];
        let list: Vec<egui::Response> = names
            .iter()
            .map(|s| {
                let r = menu(ui, self.t(*s));
                open(ui, &r);
                r
            })
            .collect();
        let ids: Vec<Id> = list.iter().map(Popup::default_response_id).collect();
        ui.data_mut(|d| d.insert_temp(Id::unique("menu ids"), ids));
        let prepare = |ui: &mut Ui, w: f32| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 1.0;
        };
        Popup::menu(&list[0]).show(|ui| {
            prepare(ui, 250.0);
            self.menu_item(ui, Cmd::New);
            self.menu_item(ui, Cmd::Open);
            let recent = self.settings.recent.clone();
            Self::submenu(ui, Icon::Clock, self.t(S::Recent), |ui| {
                prepare(ui, 280.0);
                if recent.is_empty() {
                    ui.label(RichText::new(self.t(S::NoRecent)).color(t_muted(ui)));
                }
                for p in recent {
                    let name = stem(&p);
                    let r = item(ui, Icon::Open, &name, "").on_hover_text(p.display().to_string());
                    if r.clicked() {
                        ui.close();
                        self.exec(Cmd::OpenPath(p));
                    }
                }
            });
            ui.separator();
            self.menu_item(ui, Cmd::Save);
            self.menu_item(ui, Cmd::SaveAs);
            ui.separator();
            Self::submenu(ui, Icon::Library, self.t(S::Examples), |ui| {
                prepare(ui, 300.0);
                for g in examples::Group::ALL {
                    Self::submenu(ui, Icon::Library, self.t(g.name()), |ui| {
                        prepare(ui, 290.0);
                        for e in examples::ALL.iter().filter(|e| e.group == g) {
                            self.menu_entry(ui, Cmd::Example(e.id), self.t(e.name));
                        }
                    });
                }
            });
            Self::submenu(ui, Icon::Export, self.t(S::Export), |ui| {
                prepare(ui, 260.0);
                for c in exports() {
                    self.menu_item(ui, c);
                }
            });
            ui.separator();
            self.menu_item(ui, Cmd::Home);
            self.menu_item(ui, Cmd::CloseTab);
            self.menu_item(ui, Cmd::Quit);
        });
        Popup::menu(&list[1]).show(|ui| {
            prepare(ui, 230.0);
            for c in [Cmd::Undo, Cmd::Redo] {
                self.menu_item(ui, c);
            }
            ui.separator();
            for c in [Cmd::Cut, Cmd::Copy, Cmd::Paste, Cmd::Duplicate, Cmd::Delete] {
                self.menu_item(ui, c);
            }
            ui.separator();
            self.menu_item(ui, Cmd::Settings);
        });
        Popup::menu(&list[2]).show(|ui| {
            prepare(ui, 250.0);
            let s = self.settings.clone();
            self.menu_check(ui, Cmd::Rows, s.rows);
            self.menu_check(ui, Cmd::Inspector, s.inspector);
            self.menu_check(ui, Cmd::Bottom, s.bottom);
            self.menu_check(ui, Cmd::Ribbon, s.ribbon);
            ui.separator();
            let m = self.doc.view.mode;
            for x in [ViewMode::D2, ViewMode::D3, ViewMode::Split] {
                self.menu_check(ui, Cmd::Mode(x), m == x);
            }
            ui.separator();
            self.menu_item(ui, Cmd::Theme);
            self.menu_item(ui, Cmd::Language);
            Self::submenu(ui, Icon::Search, self.t(S::Zoom), |ui| {
                prepare(ui, 200.0);
                for c in [Cmd::ZoomIn, Cmd::ZoomOut, Cmd::ZoomReset] {
                    self.menu_item(ui, c);
                }
            });
            self.menu_item(ui, Cmd::FullScreen);
            ui.separator();
            self.menu_item(ui, Cmd::SaveView);
            self.menu_item(ui, Cmd::Present);
        });
        Popup::menu(&list[3]).show(|ui| {
            prepare(ui, 240.0);
            for c in [Cmd::Syntax, Cmd::Shortcuts, Cmd::Mcp] {
                self.menu_item(ui, c);
            }
            ui.separator();
            self.menu_item(ui, Cmd::About);
        });
    }

    fn ribbon_tabs(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        ui.spacing_mut().item_spacing.x = 0.0;
        for (tab, s) in [
            (RibbonTab::Graph, S::TabGraph),
            (RibbonTab::Geometry, S::TabGeometry),
            (RibbonTab::Calculus, S::TabCalculus),
            (RibbonTab::Algebra, S::TabAlgebra),
            (RibbonTab::Dynamics, S::TabDynamics),
            (RibbonTab::Data, S::TabData),
            (RibbonTab::Export, S::Export),
        ] {
            let on = self.ribbon == tab && self.settings.ribbon && !self.home.open;
            let label = self.t(s);
            let font = if on {
                theme::strong(12.5)
            } else {
                FontId::proportional(12.5)
            };
            let g = ui
                .painter()
                .layout_no_wrap(label.into(), font, Color32::PLACEHOLDER);
            // El ancho no cambia al activarse.
            let w = ui
                .painter()
                .layout_no_wrap(label.into(), theme::strong(12.5), Color32::PLACEHOLDER)
                .size()
                .x;
            let (r, resp) = ui.allocate_exact_size(vec2(w + 18.0, TOP), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
            let c = if on || resp.hovered() {
                t.text
            } else {
                t.text2
            };
            ui.painter().galley(r.center() - g.size() / 2.0, g, c);
            if on {
                ui.painter().hline(
                    r.x_range().shrink(8.0),
                    r.bottom() - 1.5,
                    Stroke::new(2.0, t.accent),
                );
            }
            if resp.double_clicked() && !self.home.open {
                self.settings.ribbon ^= true;
            } else if resp.clicked() {
                self.ribbon = tab;
                self.settings.ribbon = true;
                self.home.open = false;
            }
        }
        ui.spacing_mut().item_spacing.x = 4.0;
    }

    fn search_box(&mut self, ui: &mut Ui, left: f32, right: f32, full: Rect) {
        let t = Tokens::of(ui);
        let room = right - left - 12.0;
        if room < 34.0 {
            return;
        }
        let w = room.min(250.0);
        let r = Rect::from_min_size(pos2(right - 6.0 - w, full.center().y - 13.0), vec2(w, 26.0));
        let resp = ui.interact(r, ui.scope_id().with("search"), Sense::click());
        let hint = self.t(S::SearchHint);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hint));
        let line = if resp.hovered() { t.muted } else { t.border };
        let p = ui.painter();
        p.rect(
            r,
            theme::RADIUS,
            t.card,
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        let i = Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), vec2(14.0, 14.0));
        icons::paint(p, i, Icon::Search, t.text2);
        if w > 90.0 {
            let keys = if w > 150.0 { 52.0 } else { 0.0 };
            let g = elide(
                ui,
                hint,
                FontId::proportional(12.0),
                t.muted,
                w - 34.0 - keys,
            );
            p.galley(
                pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0),
                g,
                t.muted,
            );
            if keys > 0.0 {
                p.text(
                    pos2(r.right() - 9.0, r.center().y),
                    Align2::RIGHT_CENTER,
                    "Ctrl+K",
                    theme::mono(10.0),
                    t.muted,
                );
            }
        }
        if resp.clicked() {
            self.exec(Cmd::Palette);
        }
    }

    /// Color y descripción del servidor.
    pub fn mcp_state(&self, t: &Tokens) -> (Color32, String) {
        match self.hub.server.lock().clone() {
            mathaxis_mcp::ServerState::Running(a) => {
                (t.accent, self.tf(S::McpRunning, &[&a.to_string()]))
            }
            mathaxis_mcp::ServerState::PortTaken(p) => {
                (ALERT, self.tf(S::McpPortTaken, &[&p.to_string()]))
            }
            mathaxis_mcp::ServerState::Failed(e) => (ALERT, self.tf(S::McpFailed, &[&e])),
            mathaxis_mcp::ServerState::Off => (t.muted, self.t(S::McpOff).to_owned()),
        }
    }

    fn mcp_pill(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let (dot, state) = self.mcp_state(&t);
        let port = match *self.hub.server.lock() {
            mathaxis_mcp::ServerState::Running(a) => a.port(),
            _ => self.mcp.port,
        };
        let g = ui
            .painter()
            .layout_no_wrap(format!("MCP :{port}"), theme::mono(11.0), t.text);
        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 30.0, 24.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "MCP"));
        let line = if resp.hovered() { t.muted } else { t.border };
        let p = ui.painter();
        p.rect(
            r,
            CornerRadius::same(12),
            t.card,
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        p.circle_filled(pos2(r.left() + 12.0, r.center().y), 3.5, dot);
        p.galley(
            pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0),
            g,
            t.text,
        );
        if resp.on_hover_text(state).clicked() {
            self.exec(Cmd::Mcp);
        }
    }

    // --- Cinta -------------------------------------------------------------

    fn slot_text(&self, s: &Slot) -> &'static str {
        self.t(match s {
            Slot::Do(Cmd::Mesh(MeshFormat::StlBinary)) if self.ribbon == RibbonTab::Graph => {
                S::MeshBoth
            }
            Slot::Do(Cmd::Image) if self.ribbon == RibbonTab::Graph => S::ImageShort,
            Slot::Do(Cmd::CopyImage) => S::Copy,
            Slot::Do(Cmd::Play) if self.is_playing() => S::Pause,
            Slot::Do(c) => c.short(),
            Slot::Presets => S::Presets,
            Slot::Views => S::GoToView,
            Slot::Method => S::MethodLabel,
            Slot::Tolerance => S::Tolerances,
            Slot::Speed => S::Speed,
            Slot::Makes(_, s, _) | Slot::Tools(_, s, _) | Slot::More(_, s, _) => *s,
        })
    }

    fn slot_width(&self, ui: &Ui, s: &Slot) -> f32 {
        label_width(ui, self.slot_text(s)).max(52.0)
    }

    fn is_playing(&self) -> bool {
        self.system()
            .and_then(|(_, s)| self.engine.play.get(&s.key()))
            .is_some_and(|p| p.playing)
    }

    fn slot_on(&self, s: &Slot) -> bool {
        let making = |m: &Make| self.viewer.draft.as_ref().is_some_and(|d| d.make == *m);
        let c = match s {
            Slot::Do(c) => c,
            Slot::Makes(_, _, list) => return list.iter().any(making),
            _ => return false,
        };
        match c {
            Cmd::Coords(k) => self.doc.view.coords == *k,
            Cmd::Levels => self
                .index()
                .is_some_and(|i| self.why(c).is_none() && self.doc.expressions[i].style.contours),
            Cmd::Animate => self
                .index()
                .is_some_and(|i| self.why(c).is_none() && self.doc.expressions[i].style.flow),
            Cmd::Play => self.is_playing(),
            Cmd::Make(m) => making(m),
            Cmd::Snap => self.settings.snap,
            Cmd::Trail => self
                .index()
                .is_some_and(|i| self.why(c).is_none() && self.doc.expressions[i].style.trail),
            Cmd::SimView(v) => self
                .system()
                .is_some_and(|(_, s)| self.doc.simulation(&s.key()).view == *v),
            _ => false,
        }
    }

    fn ribbon_bar(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        let groups = ribbon(self.ribbon);
        const GAP: f32 = 17.0;
        let mut widths: Vec<f32> = groups
            .iter()
            .map(|(_, g)| {
                g.iter().map(|s| self.slot_width(ui, s)).sum::<f32>() + 2.0 * (g.len() as f32 - 1.0)
            })
            .collect();
        // Los últimos grupos se pliegan hasta que caben todos.
        let mut folded = 0;
        while folded < groups.len()
            && widths.iter().sum::<f32>() + GAP * groups.len() as f32 > full.width()
        {
            folded += 1;
            let k = groups.len() - folded;
            widths[k] = label_width(ui, self.t(groups[k].0)).max(74.0);
        }
        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
            for (k, (name, slots)) in groups.iter().enumerate() {
                let x0 = ui.cursor().left();
                let w = widths[k];
                let label = self.t(*name);
                if k >= groups.len() - folded {
                    let r = big(ui, w, Icon::More, label, true, false);
                    Popup::menu(&r).show(|ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for s in slots {
                                self.slot(ui, s);
                            }
                        });
                    });
                } else {
                    for s in slots {
                        self.slot(ui, s);
                    }
                }
                let p = ui.painter();
                p.text(
                    pos2(x0 + w / 2.0, full.bottom() - 9.0),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(10.0),
                    t.muted,
                );
                if k + 1 < groups.len() {
                    let (r, _) = ui.allocate_exact_size(vec2(GAP - 4.0, 56.0), Sense::hover());
                    ui.painter().vline(
                        r.center().x,
                        full.top() + 8.0..=full.bottom() - 8.0,
                        Stroke::new(1.0, t.border),
                    );
                }
            }
        });
        ui.painter().hline(
            full.x_range().expand(8.0),
            full.bottom() - 0.5,
            Stroke::new(1.0, t.border),
        );
    }

    fn slot(&mut self, ui: &mut Ui, s: &Slot) {
        let w = self.slot_width(ui, s);
        let text = self.slot_text(s);
        match s {
            Slot::Do(c) => {
                let why = self.why(c);
                let icon = match c {
                    Cmd::Play if self.is_playing() => Icon::Pause,
                    c => c.icon(),
                };
                let on = self.slot_on(s);
                let r = big(ui, w, icon, text, why.is_none(), on);
                let mut hint = self.t(c.label()).to_owned();
                if let Some(k) = c.shortcut() {
                    hint = format!("{hint} ({})", keys_text(&k, self.lang()));
                }
                if let Some(w) = why {
                    hint = format!("{hint}\n{}", self.t(w));
                }
                if r.on_hover_text(hint).clicked() && why.is_none() {
                    self.exec(c.clone());
                    if ui.ctx().text_edit_focused() {
                        ui.close();
                    }
                }
            }
            Slot::Views => {
                let names: Vec<String> = self.doc.views.iter().map(|v| v.name.clone()).collect();
                let r = big(ui, w, Icon::Image, text, !names.is_empty(), false);
                if names.is_empty() {
                    r.on_hover_text(self.t(S::NoSavedViews));
                } else {
                    Popup::menu(&r).show(|ui| {
                        ui.set_width(240.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (k, n) in names.iter().enumerate() {
                            self.menu_entry(ui, Cmd::View(k), n);
                        }
                    });
                }
            }
            Slot::Presets => {
                let r = big(ui, w, Icon::Library, text, true, false);
                Popup::menu(&r).show(|ui| {
                    ui.set_width(290.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for p in presets::ALL {
                        self.menu_entry(ui, Cmd::Preset(p.id), self.t(p.name));
                    }
                });
            }
            Slot::Makes(icon, _, list) => {
                let r = big(ui, w, *icon, text, true, self.slot_on(s));
                Popup::menu(&r).show(|ui| {
                    ui.set_width(270.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for m in *list {
                        self.menu_item(ui, Cmd::Make(*m));
                    }
                });
            }
            Slot::Tools(icon, _, list) => {
                let r = big(ui, w, *icon, text, true, false);
                Popup::menu(&r).show(|ui| {
                    ui.set_width(270.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for t in *list {
                        self.menu_item(ui, Cmd::Tool(*t));
                    }
                });
            }
            Slot::More(icon, _, list) => {
                let r = big(ui, w, *icon, text, true, false);
                Popup::menu(&r).show(|ui| {
                    ui.set_width(270.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for c in *list {
                        self.menu_item(ui, c.clone());
                    }
                });
            }
            Slot::Method | Slot::Tolerance | Slot::Speed => self.sim_slot(ui, s, w, text),
        }
    }

    /// Ajustes del integrador en un desplegable de la cinta.
    fn sim_slot(&mut self, ui: &mut Ui, s: &Slot, w: f32, text: &str) {
        use mathaxis_core::document::Method;
        let system = self.system();
        let why = match (&system, s) {
            (None, _) => Some(S::WhySystem),
            (Some((_, src)), Slot::Method | Slot::Tolerance) if src.is_map() || src.is_pde() => {
                Some(S::WhyOde)
            }
            _ => None,
        };
        let icon = match s {
            Slot::Method => Icon::Method,
            Slot::Tolerance => Icon::Tolerance,
            _ => Icon::Speed,
        };
        let r = big(ui, w, icon, text, why.is_none(), false);
        let Some((_, src)) = system.filter(|_| why.is_none()) else {
            r.on_hover_text(why.map_or(text, |w| self.t(w)));
            return;
        };
        let key = src.key();
        let old = self.doc.simulation(&key);
        let mut sim = old.clone();
        Popup::menu(&r)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(270.0);
                match s {
                    Slot::Method => {
                        for (m, name) in crate::inspector::METHODS {
                            let b = Btn::new(self.t(name)).active(sim.method == m);
                            if b.full().show(ui).clicked() {
                                sim.method = m;
                            }
                        }
                        let about = match sim.method {
                            Method::Auto => S::AboutAuto,
                            Method::Dopri5 => S::AboutDopri,
                            Method::Radau => S::AboutRadau,
                            Method::Rk4 => S::AboutRk4,
                        };
                        ui.label(RichText::new(self.t(about)).size(11.0).color(t_muted(ui)));
                    }
                    Slot::Tolerance => self.integrator_form(ui, &mut sim),
                    _ => {
                        field(ui, self.t(S::Speed), |ui| {
                            ui.add_sized(
                                vec2(ui.available_width(), 22.0),
                                DragValue::new(&mut sim.speed)
                                    .range(0.01..=1000.0)
                                    .speed(0.05)
                                    .suffix("×"),
                            )
                        });
                        ui.horizontal(|ui| {
                            for v in [0.25, 0.5, 1.0, 2.0, 5.0, 10.0] {
                                if Btn::new(&format!("{v}×"))
                                    .height(22.0)
                                    .active(sim.speed == v)
                                    .show(ui)
                                    .clicked()
                                {
                                    sim.speed = v;
                                }
                            }
                        });
                    }
                }
            });
        if sim != old {
            self.simulate(&key, |x| *x = sim);
        }
    }

    // --- Estado y avisos ---------------------------------------------------

    fn status_bar(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        ui.painter().hline(
            full.x_range().expand(10.0),
            full.top() + 0.5,
            Stroke::new(1.0, t.border),
        );
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let text = |ui: &mut Ui, k: &str, v: String| {
                ui.label(RichText::new(k).size(11.0).color(t.muted));
                ui.label(RichText::new(v).font(theme::mono(11.0)).color(t.text2));
                ui.add_space(8.0);
            };
            let n = self
                .doc
                .expressions
                .iter()
                .filter(|r| r.data.is_some() || r.is_expression() && !r.input.trim().is_empty())
                .count();
            text(ui, self.t(S::Expressions), n.to_string());
            text(
                ui,
                self.t(S::Parameters),
                self.doc.parameters.len().to_string(),
            );
            for b in [BottomTab::Results, BottomTab::Table, BottomTab::Log] {
                let on = self.settings.bottom && self.bottom == b;
                let c = Cmd::BottomTab(b);
                let text = self.t(c.label());
                if Btn::new(text)
                    .kind(Kind::Ghost)
                    .active(on)
                    .height(20.0)
                    .show(ui)
                    .clicked()
                {
                    self.exec(c);
                }
            }
            ui.add_space(8.0);
            let wrong = self
                .engine
                .model
                .rows
                .iter()
                .filter(|r| r.error.is_some())
                .count();
            if wrong > 0 {
                let s = if wrong == 1 {
                    self.t(S::OneWrong).to_owned()
                } else {
                    self.tf(S::ManyWrong, &[&wrong.to_string()])
                };
                if ui
                    .link(RichText::new(s).size(11.0).color(t.alert_text()))
                    .clicked()
                {
                    let id = self
                        .engine
                        .model
                        .rows
                        .iter()
                        .find(|r| r.error.is_some())
                        .map(|r| r.id.clone());
                    if let Some(id) = id {
                        self.exec(Cmd::Go(id));
                    }
                }
            }
            if self.engine.busy() > 0 {
                ui.label(
                    RichText::new(self.t(S::Computing))
                        .size(11.0)
                        .color(t.accent_text()),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mb = self.memory.1 as f64 / 1_048_576.0;
                let fps = 1000.0 / self.frame_ms.max(0.1);
                for (k, v) in [
                    ("RAM", format!("{mb:.0} MB")),
                    ("GPU", self.backend.clone()),
                    ("FPS", format!("{fps:.0}")),
                ] {
                    ui.label(RichText::new(v).font(theme::mono(11.0)).color(t.text2));
                    ui.label(RichText::new(k).size(11.0).color(t.muted));
                    ui.add_space(8.0);
                }
            });
        });
    }

    /// Avisos breves sobre la barra de estado.
    pub fn show_notices(&mut self) {
        let running = self.exporting();
        // En una presentación solo interrumpe lo que ha fallado.
        let all = self.show.is_none();
        if self.notices.is_empty() && !running {
            return;
        }
        let ctx = self.ctx.clone();
        let mut close = None;
        egui::Area::new(Id::unique("notices"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-14.0, -40.0))
            .show(&ctx, |ui| {
                let t = Tokens::of(ui);
                ui.spacing_mut().item_spacing.y = 6.0;
                if let Some(e) = self.export.as_ref().filter(|_| running) {
                    Frame::new()
                        .fill(t.card)
                        .stroke(Stroke::new(1.0, t.border))
                        .corner_radius(theme::RADIUS)
                        .shadow(ui.visuals().popup_shadow)
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_width(280.0);
                            ui.horizontal(|ui| {
                                let name = self.tf(S::Exporting, &[&e.name]);
                                let label = egui::Label::new(RichText::new(name).size(12.5));
                                ui.add_sized([254.0, 18.0], label.truncate());
                                let stop = Btn::icon(Icon::Close).height(18.0);
                                if stop.hint(self.t(S::Cancel)).show(ui).clicked() {
                                    e.ctl.cancel();
                                }
                            });
                            crate::widgets::progress(ui, e.ctl.progress());
                        });
                }
                let list = self.notices.iter().enumerate();
                for (k, n) in list.filter(|(_, n)| all || n.error) {
                    let line = if n.error { ALERT } else { t.border };
                    Frame::new()
                        .fill(t.card)
                        .stroke(Stroke::new(1.0, line))
                        .corner_radius(theme::RADIUS)
                        .shadow(ui.visuals().popup_shadow)
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_max_width(380.0);
                            ui.horizontal(|ui| {
                                let icon = match (n.error, n.mcp) {
                                    (true, _) => Icon::Warning,
                                    (_, true) => Icon::Command,
                                    _ => Icon::Check,
                                };
                                let c = if n.error { t.alert_text() } else { t.text2 };
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                                icons::paint(ui.painter(), r, icon, c);
                                let size = ui
                                    .painter()
                                    .layout(
                                        n.text.clone(),
                                        FontId::proportional(12.5),
                                        t.text,
                                        310.0,
                                    )
                                    .size();
                                let text = RichText::new(&n.text).size(12.5);
                                ui.add_sized(size + vec2(2.0, 0.0), egui::Label::new(text).wrap());
                                if Btn::icon(Icon::Close)
                                    .height(18.0)
                                    .hint(self.t(S::Close))
                                    .show(ui)
                                    .clicked()
                                {
                                    close = Some(k);
                                }
                            });
                        });
                }
            });
        if let Some(k) = close {
            self.notices.remove(k);
        }
    }
}

fn t_muted(ui: &Ui) -> Color32 {
    Tokens::of(ui).muted
}

/// Todas las formas de exportar, para el menú y la paleta.
pub fn exports() -> Vec<Cmd> {
    vec![
        Cmd::Mesh(MeshFormat::StlBinary),
        Cmd::Mesh(MeshFormat::StlAscii),
        Cmd::Mesh(MeshFormat::Obj),
        Cmd::Mesh(MeshFormat::ThreeMf),
        Cmd::Mesh(MeshFormat::Glb),
        Cmd::Image,
        Cmd::Svg,
        Cmd::CopyImage,
        Cmd::Movie,
        Cmd::Report,
        Cmd::Data(DataFormat::Csv),
        Cmd::Data(DataFormat::Json),
        Cmd::CopyTable,
    ]
}

/// Botón de la cinta: icono sobre texto.
fn big(ui: &mut Ui, w: f32, icon: Icon, text: &str, enabled: bool, on: bool) -> egui::Response {
    let t = Tokens::of(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 54.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, text));
    let r = r.with_min_y(r.top() + 4.0);
    let p = ui.painter();
    let hot = (resp.hovered() || resp.has_focus()) && enabled;
    if on {
        p.rect(
            r,
            theme::RADIUS,
            t.selection,
            Stroke::new(1.0, t.accent),
            StrokeKind::Inside,
        );
    } else if hot {
        p.rect_filled(r, theme::RADIUS, t.hover);
    }
    let c = match (enabled, on) {
        (false, _) => t.muted.gamma_multiply(0.55),
        (_, true) => t.accent_text(),
        _ => t.text,
    };
    let i = Rect::from_center_size(pos2(r.center().x, r.top() + 17.0), vec2(20.0, 20.0));
    icons::paint(p, i, icon, c);
    p.text(
        pos2(r.center().x, r.bottom() - 10.0),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(11.0),
        if enabled && !on { t.text2 } else { c },
    );
    resp
}
