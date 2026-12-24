//! Pantalla de inicio: proyectos recientes y galería de ejemplos.

use crate::{
    actions::Cmd,
    app::App,
    icons::{self, Icon},
    theme::{self, Tokens},
    widgets::{elide, section, Btn, Kind},
};
use egui::{
    pos2, vec2, Align, FontId, Frame, Key, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextureHandle, Ui,
};
use mathaxis_core::{
    examples::{self, Example, Group},
    S,
};
use std::collections::HashMap;

/// Estado de la pantalla de inicio.
#[derive(Default)]
pub struct Home {
    pub open: bool,
    /// Miniaturas ya subidas a la GPU; se sueltan al cerrar.
    pictures: HashMap<(&'static str, bool), TextureHandle>,
}

macro_rules! thumbs {
    ($($id:literal,)*) => {
        /// Miniatura de un ejemplo, en PNG.
        pub fn thumb(id: &str, dark: bool) -> Option<&'static [u8]> {
            Some(match (id, dark) {
                $(
                    ($id, true) => include_bytes!(concat!("../thumbs/", $id, "-dark.png")),
                    ($id, false) => include_bytes!(concat!("../thumbs/", $id, "-light.png")),
                )*
                _ => return None,
            })
        }
    };
}

thumbs! {
    "plano-tangente",
    "silla-de-montar",
    "toro-parametrico",
    "helice",
    "esfera-y-giroide",
    "cardioide-polar",
    "familia-de-ondas",
    "ondas-estacionarias",
    "coloreado-de-dominio",
    "conjunto-de-mandelbrot",
    "conjunto-de-julia",
    "raices-y-fractal-de-newton",
    "mapa-de-curvatura",
    "curva-de-viviani",
    "secciones-de-un-toro",
    "recta-de-euler",
    "elipse-como-lugar",
    "solidos-platonicos",
    "solido-de-revolucion",
    "sumas-de-riemann",
    "taylor-y-fourier",
    "metodo-de-newton",
    "puntos-criticos",
    "triedro-de-frenet",
    "campo-vectorial",
    "flujo-por-una-esfera",
    "transformacion-lineal",
    "sistema-de-tres-planos",
    "gram-schmidt",
    "atractor-de-lorenz",
    "pendulo-doble",
    "depredador-presa",
    "bifurcacion-logistica",
    "telarana-logistica",
    "cuencas-de-atraccion",
    "seccion-de-poincare",
    "ecuacion-del-calor",
    "membrana-vibrante",
    "ajuste-de-un-modelo",
    "nube-y-plano",
    "muestra-aleatoria",
    "distribucion-normal",
}

const SIDE: f32 = 250.0;
/// Proporción de las miniaturas.
const RATIO: f32 = 0.625;

impl App {
    pub fn home_screen(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        if self.dialog.is_none()
            && !self.palette.open
            && !self.blank()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.home.open = false;
        }
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, t.canvas);
        let left = Rect::from_min_size(full.min, vec2(SIDE, full.height()));
        ui.painter().rect_filled(left, 0, t.panel);
        ui.painter().vline(
            left.right() - 0.5,
            left.y_range(),
            Stroke::new(1.0, t.border),
        );
        let column = egui::UiBuilder::new()
            .id_salt("home side")
            .max_rect(left.shrink2(vec2(16.0, 18.0)));
        self.home_side(&mut ui.new_child(column));
        let rest = Rect::from_min_max(pos2(left.right(), full.top()), full.max);
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("gallery").max_rect(rest));
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut c, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(22, 16))
                    .show(ui, |ui| self.gallery(ui));
            });
    }

    /// El proyecto actual está vacío: no hay a dónde volver.
    fn blank(&self) -> bool {
        self.hub.is_alone()
            && self.path().is_none()
            && self
                .doc
                .expressions
                .iter()
                .all(|r| r.data.is_none() && r.input.trim().is_empty())
    }

    fn home_side(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.icon).fit_to_exact_size(vec2(34.0, 34.0)));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("MathAxis").font(theme::strong(18.0)));
                let text = RichText::new(self.t(S::HomeTagline)).size(11.5);
                ui.label(text.color(t.text2));
            });
        });
        ui.add_space(12.0);
        for (icon, text, cmd, kind) in [
            (Icon::New, S::HomeNew, Cmd::New, Kind::Primary),
            (Icon::Open, S::HomeOpen, Cmd::Open, Kind::Normal),
            (Icon::Table, S::HomeImport, Cmd::ImportData, Kind::Normal),
        ] {
            let b = Btn::new(self.t(text)).with(icon).kind(kind).full();
            if b.height(32.0).show(ui).clicked() {
                self.exec(cmd);
            }
        }
        if !self.blank() {
            let b = Btn::new(self.t(S::HomeBack)).with(Icon::Curve).full();
            if b.height(32.0).show(ui).clicked() {
                self.home.open = false;
            }
        }
        ui.add_space(8.0);
        section(ui, self.t(S::Recent));
        let foot = 62.0;
        let room = (ui.available_height() - foot).max(40.0);
        let recent = self.settings.recent.clone();
        ScrollArea::vertical()
            .id_salt("recent")
            .max_height(room)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if recent.is_empty() {
                    ui.label(RichText::new(self.t(S::NoRecent)).color(t.muted));
                }
                for p in recent {
                    let name = crate::panels::stem(&p);
                    let folder = p.parent().map(|d| d.display().to_string());
                    let size = vec2(ui.available_width(), 38.0);
                    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                    if resp.hovered() || resp.has_focus() {
                        ui.painter().rect_filled(r, theme::RADIUS, t.hover);
                    }
                    let w = size.x - 16.0;
                    let a = elide(ui, &name, FontId::proportional(12.5), t.text, w);
                    let folder = folder.unwrap_or_default();
                    let b = elide(ui, &folder, FontId::proportional(10.5), t.muted, w);
                    ui.painter().galley(r.min + vec2(8.0, 4.0), a, t.text);
                    ui.painter().galley(r.min + vec2(8.0, 21.0), b, t.muted);
                    if resp.on_hover_text(p.display().to_string()).clicked() {
                        self.exec(Cmd::OpenPath(p));
                    }
                }
            });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let mut on = self.settings.welcome;
            if ui.checkbox(&mut on, self.t(S::HomeShow)).changed() {
                self.settings.welcome = on;
            }
            let text = RichText::new(self.t(S::HomeDrop)).size(11.0);
            ui.label(text.color(t.muted));
        });
    }

    fn gallery(&mut self, ui: &mut Ui) {
        let wide = ui.available_width();
        const GAP: f32 = 14.0;
        let n = ((wide + GAP) / (200.0 + GAP)).floor().max(1.0);
        let w = ((wide - GAP * (n - 1.0)) / n).floor();
        for g in Group::ALL {
            ui.label(RichText::new(self.t(g.name())).font(theme::strong(14.0)));
            ui.add_space(2.0);
            let list: Vec<&'static Example> =
                examples::ALL.iter().filter(|e| e.group == g).collect();
            for row in list.chunks(n as usize) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for e in row {
                        self.card(ui, e, w);
                    }
                });
                ui.add_space(6.0);
            }
            ui.add_space(8.0);
        }
    }

    fn card(&mut self, ui: &mut Ui, e: &'static Example, w: f32) {
        let t = Tokens::of(ui);
        let h = (w * RATIO).round();
        let (r, resp) = ui.allocate_exact_size(vec2(w, h + 30.0), Sense::click());
        let name = self.t(e.name);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if resp.gained_focus() {
            resp.scroll_to_me(None);
        }
        if ui.is_rect_visible(r) {
            let hot = resp.hovered() || resp.has_focus();
            let p = ui.painter();
            let line = if hot { t.accent } else { t.border };
            p.rect(
                r,
                theme::RADIUS,
                t.panel,
                Stroke::new(1.0, line),
                StrokeKind::Outside,
            );
            let at = Rect::from_min_size(r.min, vec2(w, h));
            if let Some(i) = self.picture(e.id, t.is_dark()) {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                p.image(i, at, uv, egui::Color32::WHITE);
            } else {
                icons::paint(
                    p,
                    Rect::from_center_size(at.center(), vec2(24.0, 24.0)),
                    Icon::Curve,
                    t.muted,
                );
            }
            let g = elide(ui, name, FontId::proportional(12.5), t.text, w - 18.0);
            let y = at.bottom() + 15.0 - g.size().y / 2.0;
            ui.painter().galley(pos2(r.left() + 9.0, y), g, t.text);
        }
        if resp.on_hover_text(self.t(e.note)).clicked() {
            self.exec(Cmd::Example(e.id));
        }
    }

    fn picture(&mut self, id: &'static str, dark: bool) -> Option<egui::TextureId> {
        let k = (id, dark);
        if !self.home.pictures.contains_key(&k) {
            // Al cambiar de tema sobran las del otro.
            self.home.pictures.retain(|(_, d), _| *d == dark);
            let i = crate::load_png(thumb(id, dark)?)?;
            let size = [i.width as usize, i.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &i.rgba);
            let h = self
                .ctx
                .load_texture(id, image, egui::TextureOptions::LINEAR);
            self.home.pictures.insert(k, h);
        }
        self.home.pictures.get(&k).map(TextureHandle::id)
    }

    /// Suelta las miniaturas cuando ya no se ven.
    pub fn tidy_home(&mut self) {
        if !self.home.open && !self.home.pictures.is_empty() {
            self.home.pictures = HashMap::new();
        }
    }
}
