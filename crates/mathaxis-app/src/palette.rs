//! Paleta de búsqueda: acciones, expresiones, ejemplos y ajustes.

use crate::{
    actions::{keys_text, BottomTab, Cmd, Side},
    app::App,
    icons::{self, Icon},
    panels::exports,
    theme::{self, Tokens},
    tools::Tool,
    widgets::elide,
};
use egui::{
    pos2, vec2, Align2, Area, Frame, Id, Key, Margin, Order, Rect, ScrollArea, Sense, Stroke,
    TextEdit,
};
use mathaxis_core::{
    document::{Coords, Method, SimView, SpaceMode, ViewMode},
    examples,
    model::FractalSet,
    presets, S,
};

#[derive(Default)]
pub struct PaletteState {
    pub open: bool,
    fresh: bool,
    pub query: String,
    index: usize,
}

impl PaletteState {
    pub fn toggle(&mut self) {
        let open = !self.open;
        *self = Self {
            open,
            fresh: open,
            ..Default::default()
        };
    }
}

/// Minúsculas sin tildes, para que «limites» encuentre «límites».
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

struct Entry {
    text: String,
    group: S,
    keys: String,
    icon: Icon,
    cmd: Cmd,
}

fn commands() -> Vec<(S, Cmd)> {
    let mut v: Vec<(S, Cmd)> = Vec::new();
    let mut add = |g: S, list: Vec<Cmd>| v.extend(list.into_iter().map(|c| (g, c)));
    add(
        S::FileMenu,
        vec![
            Cmd::New,
            Cmd::Open,
            Cmd::Save,
            Cmd::SaveAs,
            Cmd::Home,
            Cmd::CloseTab,
            Cmd::NextTab,
            Cmd::PrevTab,
        ],
    );
    add(
        S::EditMenu,
        vec![Cmd::Undo, Cmd::Redo, Cmd::Duplicate, Cmd::Delete],
    );
    add(
        S::GroupInsert,
        vec![
            Cmd::NewRow,
            Cmd::Note,
            Cmd::Folder,
            Cmd::Point,
            Cmd::Vector,
            Cmd::Plane,
            Cmd::Field,
            Cmd::Matrix,
            Cmd::Family,
            Cmd::Sequence,
            Cmd::Complex,
            Cmd::Ode,
            Cmd::Pde,
            Cmd::Map,
            Cmd::Fractal(FractalSet::Mandelbrot),
            Cmd::Fractal(FractalSet::Julia),
            Cmd::Fractal(FractalSet::Newton),
        ],
    );
    add(
        S::ViewMenu,
        vec![
            Cmd::Mode(ViewMode::D2),
            Cmd::Mode(ViewMode::D3),
            Cmd::Mode(ViewMode::Split),
            Cmd::Fit,
            Cmd::FitRow,
            Cmd::Space(SpaceMode::Open),
            Cmd::Space(SpaceMode::Box),
            Cmd::Side(Side::Iso),
            Cmd::Side(Side::Xy),
            Cmd::Side(Side::Xz),
            Cmd::Side(Side::Yz),
            Cmd::Levels,
            Cmd::Slice,
            Cmd::Cut3,
            Cmd::Animate,
            Cmd::Rows,
            Cmd::Inspector,
            Cmd::Bottom,
            Cmd::Ribbon,
            Cmd::BottomTab(BottomTab::Results),
            Cmd::BottomTab(BottomTab::Table),
            Cmd::BottomTab(BottomTab::Log),
            Cmd::ZoomIn,
            Cmd::ZoomOut,
            Cmd::ZoomReset,
            Cmd::FullScreen,
            Cmd::SaveView,
            Cmd::Present,
        ],
    );
    add(
        S::TabGeometry,
        crate::geometry::Make::ALL
            .into_iter()
            .map(Cmd::Make)
            .chain([Cmd::Snap, Cmd::Trail, Cmd::ClearTrails])
            .collect(),
    );
    add(
        S::Coordinates,
        vec![
            Cmd::Coords(Coords::Cartesian),
            Cmd::Coords(Coords::Polar),
            Cmd::Coords(Coords::Cylindrical),
            Cmd::Coords(Coords::Spherical),
        ],
    );
    use mathaxis_core::data::FitShape;
    use Tool::*;
    add(
        S::TabCalculus,
        [
            Partials,
            Gradient,
            Jacobian,
            Tangent,
            TangentPlane,
            Taylor,
            Integral,
            Double,
            Triple,
            Roots,
            Extrema,
            Intersect,
            Revolve,
            Contour,
            Hessian,
            Divergence,
            Curl,
            Laplacian,
            ImplicitDiff,
            Limit,
            Sum,
            Product,
            Fourier,
            Primitive,
            Riemann,
            Length,
            SurfaceArea,
            LineIntegral,
            SurfaceIntegral,
            Flux,
            Curvature,
            Torsion,
            Frenet,
            Equations,
            PolyRoots,
            Newton,
            Critical,
            Lagrange,
            Descent,
            Expand,
            Factor,
            Apart,
        ]
        .map(Cmd::Tool)
        .into(),
    );
    add(
        S::TabAlgebra,
        [
            Det,
            Inv,
            Transpose,
            Rank,
            Trace,
            Solve,
            Eig,
            Lu,
            Qr,
            Svd,
            Transform,
            Rref,
            Null,
            Col,
            GramSchmidt,
            ChangeBasis,
            Diagonalize,
            Expm,
            Pca,
        ]
        .map(Cmd::Tool)
        .into(),
    );
    add(
        S::TabData,
        [
            Cmd::Table,
            Cmd::ImportData,
            Cmd::PasteData,
            Cmd::Resample,
            Cmd::Join,
            Cmd::Residuals,
        ]
        .into_iter()
        .chain(
            [
                Fit(FitShape::Line),
                Fit(FitShape::Quadratic),
                Fit(FitShape::Cubic),
                Fit(FitShape::Exponential),
                Fit(FitShape::Logarithmic),
                Fit(FitShape::Power),
                Fit(FitShape::Sine),
                Fit(FitShape::Logistic),
                Fit(FitShape::Plane),
                Histogram,
                Spline,
                Interpolate,
                Mean,
                Median,
                Stdev,
                Normal,
                Binomial,
                Poisson,
                Student,
                ChiSquare,
            ]
            .map(Cmd::Tool),
        )
        .collect(),
    );
    add(
        S::TabDynamics,
        vec![
            Cmd::Play,
            Cmd::Restart,
            Cmd::Clock,
            Cmd::Rewind,
            Cmd::SimView(SimView::Trajectory),
            Cmd::SimView(SimView::Phase),
            Cmd::SimView(SimView::Series),
            Cmd::SimView(SimView::Sweep),
            Cmd::SimView(SimView::Bifurcation),
            Cmd::SimView(SimView::Poincare),
            Cmd::SimView(SimView::Basins),
            Cmd::SimView(SimView::Lyapunov),
            Cmd::Method(Method::Auto),
            Cmd::Method(Method::Dopri5),
            Cmd::Method(Method::Radau),
            Cmd::Method(Method::Rk4),
        ],
    );
    add(S::Export, exports());
    add(
        S::Preferences,
        vec![
            Cmd::Angles,
            Cmd::Settings,
            Cmd::Theme,
            Cmd::Language,
            Cmd::Mcp,
        ],
    );
    add(S::HelpMenu, vec![Cmd::Syntax, Cmd::Shortcuts, Cmd::About]);
    v
}

impl App {
    fn entries(&self, query: &str) -> Vec<Entry> {
        let l = self.lang();
        let q = fold(query);
        let mut all: Vec<Entry> = Vec::new();
        for (i, r) in self.doc.expressions.iter().enumerate() {
            let names = r.data.iter().flat_map(|d| d.columns());
            let names: Vec<String> = names.map(|c| crate::engine::italic(&c.name)).collect();
            let text = if names.is_empty() {
                r.input.clone()
            } else {
                format!("{}: {}", S::TableObject.text(l), names.join(", "))
            };
            if text.trim().is_empty() {
                continue;
            }
            all.push(Entry {
                text,
                group: S::Expression,
                keys: format!("#{}", i + 1),
                icon: match r.kind {
                    mathaxis_core::document::RowType::Note => Icon::Note,
                    mathaxis_core::document::RowType::Folder => Icon::Folder,
                    mathaxis_core::document::RowType::Table => Icon::Table,
                    _ => Icon::Curve,
                },
                cmd: Cmd::Go(r.id.clone()),
            });
        }
        // Sin consulta se ven primero las acciones; las expresiones, al buscar.
        let rows = if q.is_empty() {
            std::mem::take(&mut all)
        } else {
            Vec::new()
        };
        for (group, cmd) in commands() {
            // Solo se ofrecen las que se pueden usar ahora.
            if self.why(&cmd).is_some() {
                continue;
            }
            all.push(Entry {
                text: cmd.label().text(l).into(),
                group,
                keys: cmd.shortcut().map(|k| keys_text(&k, l)).unwrap_or_default(),
                icon: cmd.icon(),
                cmd,
            });
        }
        all.extend(rows);
        all.extend(self.doc.views.iter().enumerate().map(|(k, v)| Entry {
            text: v.name.clone(),
            group: S::SavedViews,
            keys: String::new(),
            icon: Icon::Image,
            cmd: Cmd::View(k),
        }));
        all.extend(examples::ALL.iter().map(|e| Entry {
            text: e.name.text(l).into(),
            group: S::Examples,
            keys: String::new(),
            icon: Icon::Library,
            cmd: Cmd::Example(e.id),
        }));
        all.extend(presets::ALL.iter().map(|p| Entry {
            text: p.name.text(l).into(),
            group: S::Presets,
            keys: String::new(),
            icon: Icon::Ode,
            cmd: Cmd::Preset(p.id),
        }));
        if q.is_empty() {
            return all;
        }
        let mut hits: Vec<(u8, usize, Entry)> = all
            .into_iter()
            .enumerate()
            .filter_map(|(k, e)| {
                let t = fold(&e.text);
                let g = fold(e.group.text(l));
                // Todas las palabras aparecen en el nombre o en el grupo.
                let ok = q.split_whitespace().all(|w| t.contains(w) || g.contains(w));
                let rank = if t.starts_with(&q) {
                    0
                } else if t.contains(&q) {
                    1
                } else {
                    2
                };
                ok.then_some((rank, k, e))
            })
            .collect();
        hits.sort_by_key(|h| (h.0, h.1));
        hits.into_iter().map(|h| h.2).collect()
    }

    pub fn show_palette(&mut self) {
        if !self.palette.open {
            return;
        }
        let ctx = self.ctx.clone();
        let screen = ctx.content_rect();
        let w = (screen.width() - 40.0).min(560.0);
        let list = self.entries(&self.palette.query.clone());
        let mut run = None;
        let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let (down, up, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
            )
        });
        let n = list.len().max(1);
        let s = &mut self.palette;
        if down {
            s.index = (s.index + 1) % n;
        }
        if up {
            s.index = (s.index + n - 1) % n;
        }
        s.index = s.index.min(n - 1);
        if enter {
            run = list.get(s.index).map(|e| e.cmd.clone());
        }
        let l = self.lang();
        let r = Area::new(Id::unique("palette"))
            .order(Order::Foreground)
            .fixed_pos(pos2(screen.center().x - w / 2.0, 54.0))
            .show(&ctx, |ui| {
                let t = Tokens::of(ui);
                Frame::popup(ui.style())
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(w - 18.0);
                        let s = &mut self.palette;
                        let r = ui.add(
                            TextEdit::singleline(&mut s.query)
                                .hint_text(S::SearchHint.text(l))
                                .font(egui::FontId::proportional(14.0))
                                .margin(Margin::symmetric(8, 7))
                                .desired_width(f32::INFINITY),
                        );
                        if s.fresh {
                            r.request_focus();
                            s.fresh = false;
                        }
                        if r.changed() {
                            s.index = 0;
                        }
                        ui.add_space(6.0);
                        if list.is_empty() {
                            crate::widgets::empty(ui, S::NothingFound.text(l));
                        }
                        ScrollArea::vertical()
                            .max_height((screen.height() * 0.55).min(420.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for (k, e) in list.iter().enumerate() {
                                    let (r, resp) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 28.0),
                                        Sense::click(),
                                    );
                                    let on = k == s.index;
                                    if on && (down || up) {
                                        ui.scroll_to_rect(r, None);
                                    }
                                    if !ui.is_rect_visible(r) {
                                        continue;
                                    }
                                    let p = ui.painter();
                                    if on || resp.hovered() {
                                        p.rect_filled(r, theme::RADIUS, t.hover);
                                    }
                                    if on {
                                        let b = Rect::from_min_size(r.min, vec2(2.0, 28.0));
                                        p.rect_filled(b, 0, t.accent);
                                    }
                                    let i = Rect::from_center_size(
                                        pos2(r.left() + 18.0, r.center().y),
                                        vec2(15.0, 15.0),
                                    );
                                    icons::paint(p, i, e.icon, t.text2);
                                    let k2 = p.text(
                                        pos2(r.right() - 10.0, r.center().y),
                                        Align2::RIGHT_CENTER,
                                        &e.keys,
                                        theme::mono(10.5),
                                        t.muted,
                                    );
                                    let g = p.text(
                                        pos2(k2.left() - 10.0, r.center().y),
                                        Align2::RIGHT_CENTER,
                                        e.group.text(l),
                                        egui::FontId::proportional(11.0),
                                        t.muted,
                                    );
                                    let x = r.left() + 36.0;
                                    let f = if e.group == S::Expression {
                                        theme::mono(12.0)
                                    } else {
                                        egui::FontId::proportional(13.0)
                                    };
                                    let text = elide(ui, &e.text, f, t.text, g.left() - x - 10.0);
                                    p.galley(
                                        pos2(x, r.center().y - text.size().y / 2.0),
                                        text,
                                        t.text,
                                    );
                                    if resp.clicked() {
                                        run = Some(e.cmd.clone());
                                    }
                                }
                            });
                        ui.painter().rect_stroke(
                            ui.min_rect().expand(8.0),
                            theme::RADIUS,
                            Stroke::new(1.0, t.border),
                            egui::StrokeKind::Inside,
                        );
                    });
            });
        // Un clic fuera la cierra.
        close |= ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !r.response.rect.contains(p) && p.y > crate::panels::TOP)
        });
        if close || run.is_some() {
            self.palette = PaletteState::default();
        }
        if let Some(c) = run {
            self.exec(c);
        }
    }
}
