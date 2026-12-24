//! Vistas guardadas y presentación a pantalla completa.
//!
//! Presentar no cambia el documento: la cámara, el encuadre y las filas ocultas
//! son los de la presentación mientras dura.

use crate::{
    actions::Cmd,
    app::App,
    icons::Icon,
    theme::{self, Tokens},
    widgets::{Btn, Kind},
};
use egui::{
    pos2, vec2, Align2, FontId, Frame, Key, Margin, Modifiers, Rect, RichText, Stroke, StrokeKind,
    TextEdit, Ui, ViewportCommand,
};
use mathaxis_core::{
    document::{SavedView, View},
    Command, Document, S,
};
use mathaxis_mcp::Present;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Duración del paso de una vista a otra.
const TURN: Duration = Duration::from_millis(1100);
/// Tiempo que se ven los controles tras mover el ratón.
const CONTROLS: Duration = Duration::from_secs(3);

pub struct Show {
    pub at: usize,
    view: View,
    hidden: Vec<String>,
    /// Vista de partida mientras dura la transición.
    from: Option<(View, Instant)>,
    /// Documento presentado y con qué se compuso.
    made: Option<(Arc<Document>, View, Arc<Document>)>,
    /// Ya estaba a pantalla completa.
    full: bool,
    selected: Option<String>,
    awake: Instant,
}

impl Show {
    /// El documento con la vista de la presentación.
    pub fn dress(&mut self, base: &Arc<Document>) -> Arc<Document> {
        if let Some((b, v, d)) = &self.made {
            if Arc::ptr_eq(b, base) && *v == self.view {
                return d.clone();
            }
        }
        let mut d = (**base).clone();
        d.view = self.view.clone();
        for r in &mut d.expressions {
            r.visible = !self.hidden.contains(&r.id);
        }
        let d = Arc::new(d);
        self.made = Some((base.clone(), self.view.clone(), d.clone()));
        d
    }

    /// Cambia lo que se ve sin tocar el documento.
    pub fn steer(&mut self, f: impl FnOnce(&mut View)) -> bool {
        let mut v = self.view.clone();
        f(&mut v);
        if v.check().is_err() || v == self.view {
            return false;
        }
        self.from = None;
        self.view = v;
        true
    }

    fn turn(&mut self, to: &SavedView, k: usize) {
        self.at = k;
        self.hidden.clone_from(&to.hidden);
        self.made = None;
        self.from = Some((self.view.clone(), Instant::now()));
    }
}

/// Vista intermedia entre dos, con `s` de 0 a 1.
pub fn blend(a: &View, b: &View, s: f64) -> View {
    let mut v = b.clone();
    if s >= 1.0 {
        return v;
    }
    let mix = |x: f64, y: f64| x + (y - x) * s;
    // Los tamaños cambian en proporción, para que el acercamiento sea uniforme.
    let scale = |x: f64, y: f64| {
        if x > 0.0 && y > 0.0 {
            x * (y / x).powf(s)
        } else {
            mix(x, y)
        }
    };
    let (p, q) = (&a.camera, &b.camera);
    let c = &mut v.camera;
    let turn = (q.yaw - p.yaw + 180.0).rem_euclid(360.0) - 180.0;
    c.yaw = (p.yaw + turn * s).rem_euclid(360.0);
    c.pitch = mix(p.pitch, q.pitch);
    c.distance = scale(p.distance, q.distance);
    for k in 0..3 {
        c.target[k] = mix(p.target[k], q.target[k]);
    }
    if a.space == b.space {
        for k in 0..3 {
            let (x, y) = (a.bounds.axes()[k], b.bounds.axes()[k]);
            v.bounds.set(k, [mix(x[0], y[0]), mix(x[1], y[1])]);
        }
    }
    v.plane.width = scale(a.plane.width, b.plane.width);
    v.plane.stretch = scale(a.plane.stretch, b.plane.stretch);
    for k in 0..2 {
        v.plane.center[k] = mix(a.plane.center[k], b.plane.center[k]);
    }
    if let (Some(x), Some(y)) = (&a.section, &mut v.section) {
        if x.normal == y.normal {
            y.offset = mix(x.offset, y.offset);
        }
    }
    v
}

impl App {
    /// Vistas que se presentan; sin ninguna guardada, la actual.
    fn slides(&self) -> Vec<SavedView> {
        if self.base.views.is_empty() {
            vec![self.base.save_view("")]
        } else {
            self.base.views.clone()
        }
    }

    pub fn present(&mut self, what: Present) {
        match (what, self.show.is_some()) {
            (Present::Start, false) => {
                self.commit_all();
                self.refresh();
                let list = self.slides();
                self.home.open = false;
                self.viewer.draft = None;
                self.palette = Default::default();
                self.dialog = None;
                let full = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.show = Some(Show {
                    at: 0,
                    view: list[0].view.clone(),
                    hidden: list[0].hidden.clone(),
                    from: None,
                    made: None,
                    full,
                    selected: self.selected.take(),
                    awake: Instant::now(),
                });
                self.editing = None;
                self.focus = None;
                self.drop_focus();
                if !full {
                    self.ctx
                        .send_viewport_cmd(ViewportCommand::Fullscreen(true));
                }
                self.refresh();
            }
            (Present::Next, true) => self.slide(1),
            (Present::Previous, true) => self.slide(-1),
            (Present::Stop, true) => {
                if let Some(s) = self.show.take() {
                    if !s.full {
                        self.ctx
                            .send_viewport_cmd(ViewportCommand::Fullscreen(false));
                    }
                    self.selected = s.selected;
                }
                self.refresh();
            }
            _ => {}
        }
        self.ctx.request_repaint();
    }

    fn slide(&mut self, by: isize) {
        let list = self.slides();
        let Some(s) = &mut self.show else { return };
        let k = s.at.saturating_add_signed(by).min(list.len() - 1);
        if k != s.at {
            s.turn(&list[k], k);
        }
        s.awake = Instant::now();
        self.viewer.turn = None;
        self.viewer.fit = false;
        self.refresh();
    }

    /// Teclado y transición; se llama una vez por fotograma.
    pub fn advance_show(&mut self) {
        if self.show.is_none() {
            return;
        }
        let list = self.slides();
        if let Some(s) = &mut self.show {
            // Un cliente pudo quitar vistas mientras tanto.
            s.at = s.at.min(list.len() - 1);
            if let Some((from, since)) = &s.from {
                let u = since.elapsed().as_secs_f64() / TURN.as_secs_f64();
                let u = u.min(1.0);
                let ease = u * u * (3.0 - 2.0 * u);
                s.view = blend(from, &list[s.at].view, ease);
                if u >= 1.0 {
                    s.from = None;
                }
                self.viewer.touch();
                self.ctx.request_repaint();
            }
        }
        let pressed = |keys: &[Key]| {
            self.ctx.input_mut(|i| {
                // Se consumen todas, no solo la primera.
                let used = keys.iter().filter(|k| i.consume_key(Modifiers::NONE, **k));
                used.count() > 0
            })
        };
        if pressed(&[Key::Escape, Key::F5, Key::F11]) {
            self.present(Present::Stop);
        } else if pressed(&[
            Key::ArrowRight,
            Key::ArrowDown,
            Key::Space,
            Key::PageDown,
            Key::Enter,
        ]) {
            self.slide(1);
        } else if pressed(&[Key::ArrowLeft, Key::ArrowUp, Key::Backspace, Key::PageUp]) {
            self.slide(-1);
        } else if pressed(&[Key::Home]) {
            self.slide(-(list.len() as isize));
        } else if pressed(&[Key::End]) {
            self.slide(list.len() as isize);
        } else if pressed(&[Key::P]) && self.why(&Cmd::Play).is_none() {
            self.exec(Cmd::Play);
        }
    }

    /// Nombre de la vista y controles, que se ocultan al dejar quieto el ratón.
    pub fn show_controls(&mut self, ui: &mut Ui, full: Rect) {
        let t = Tokens::of(ui);
        let list = self.slides();
        let Some(s) = &mut self.show else { return };
        let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_down());
        if moved {
            s.awake = Instant::now();
        }
        let rest = CONTROLS.saturating_sub(s.awake.elapsed());
        let at = s.at;
        let name = list[at].name.clone();
        let p = ui.painter();
        if !name.is_empty() {
            let g = p.layout_no_wrap(name, theme::strong(17.0), t.text);
            let r = Rect::from_min_size(full.min + vec2(18.0, 16.0), g.size() + vec2(24.0, 14.0));
            p.rect_filled(r, theme::RADIUS, t.panel.gamma_multiply(0.85));
            p.galley(r.min + vec2(12.0, 7.0), g, t.text);
        }
        if rest.is_zero() {
            return;
        }
        ui.ctx().request_repaint_after(rest);
        let area = Rect::from_min_size(
            pos2(full.center().x - 82.0, full.bottom() - 50.0),
            vec2(164.0, 34.0),
        );
        p.rect(
            area,
            egui::CornerRadius::same(7),
            t.panel,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
        p.text(
            pos2(area.left() + 66.0, area.center().y),
            Align2::CENTER_CENTER,
            format!("{} / {}", at + 1, list.len()),
            FontId::proportional(12.5),
            t.text,
        );
        let mut act = None;
        for (x, icon, hint, on, what) in [
            (5.0, Icon::Back, S::ShowPrev, at > 0, Present::Previous),
            (
                100.0,
                Icon::Right,
                S::ShowNext,
                at + 1 < list.len(),
                Present::Next,
            ),
            (132.0, Icon::Close, S::ShowEnd, true, Present::Stop),
        ] {
            let r = Rect::from_min_size(area.min + vec2(x, 5.0), vec2(26.0, 24.0));
            let mut c = ui.new_child(egui::UiBuilder::new().id_salt(x as i32).max_rect(r));
            let b = Btn::icon(icon).height(24.0).hint(self.t(hint));
            if c.add_enabled_ui(on, |ui| b.show(ui)).inner.clicked() {
                act = Some(what);
            }
        }
        if let Some(a) = act {
            self.present(a);
        }
    }

    // --- Vistas guardadas --------------------------------------------------

    /// Nombre libre para una vista nueva.
    fn view_name(&self) -> String {
        (self.doc.views.len() + 1..)
            .map(|n| self.tf(S::ViewNumber, &[&n.to_string()]))
            .find(|n| self.doc.views.iter().all(|v| v.name != *n))
            .unwrap_or_default()
    }

    pub fn save_current_view(&mut self) {
        let mut v = self.doc.views.clone();
        v.push(self.doc.save_view(self.view_name()));
        self.seal();
        self.run(Command::SetViews(v), S::SaveView);
        self.seal();
        self.settings.inspector = true;
        self.tab = crate::app::InspectorTab::View;
    }

    pub fn go_to_view(&mut self, k: usize) {
        if let Some(v) = self.doc.views.get(k) {
            let c = self.doc.recall(v);
            self.viewer.turn = None;
            self.seal();
            self.run(c, S::ChangeView);
            self.seal();
        }
    }

    pub fn saved_views(&mut self, ui: &mut Ui) {
        self.section(ui, S::SavedViews);
        let t = Tokens::of(ui);
        let doc = self.doc.clone();
        if doc.views.is_empty() {
            let text = RichText::new(self.t(S::NoSavedViews)).size(11.5);
            ui.label(text.color(t.text2));
        }
        let mut next = doc.views.clone();
        let mut go = None;
        for (k, v) in doc.views.iter().enumerate() {
            ui.push_id(("saved view", k), |ui| {
                Frame::new()
                    .fill(t.card)
                    .corner_radius(theme::RADIUS)
                    .inner_margin(Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 1.0;
                            let name = format!("{} {}", self.t(S::ShortGo), v.name);
                            let b = Btn::icon(Icon::Play).height(20.0).hint(&name);
                            if b.show(ui).clicked() {
                                go = Some(k);
                            }
                            let w = (ui.available_width() - 4.0 * 27.0).max(50.0);
                            let mut text = v.name.clone();
                            let e = TextEdit::singleline(&mut text)
                                .frame(Frame::NONE)
                                .margin(Margin::symmetric(5, 3))
                                .char_limit(120);
                            let r = ui.add_sized(vec2(w, 20.0), e);
                            if r.changed() && !text.trim().is_empty() {
                                next[k].name = text;
                            }
                            for (icon, hint, on) in [
                                (Icon::Restart, S::UpdateView, true),
                                (Icon::Up, S::MoveEarlier, k > 0),
                                (Icon::Down, S::MoveLater, k + 1 < doc.views.len()),
                                (Icon::Trash, S::Delete, true),
                            ] {
                                let b = Btn::icon(icon).height(20.0).hint(self.t(hint));
                                if !ui.add_enabled_ui(on, |ui| b.show(ui)).inner.clicked() {
                                    continue;
                                }
                                match hint {
                                    S::UpdateView => next[k] = doc.save_view(v.name.clone()),
                                    S::MoveEarlier => next.swap(k, k - 1),
                                    S::MoveLater => next.swap(k, k + 1),
                                    _ => drop(next.remove(k)),
                                }
                            }
                        });
                    });
            });
        }
        if next != doc.views {
            self.run(Command::SetViews(next), S::SavedViews);
        }
        if let Some(k) = go {
            self.go_to_view(k);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let half = (ui.available_width() - 4.0) / 2.0;
            for c in [Cmd::SaveView, Cmd::Present] {
                ui.allocate_ui(vec2(half, 26.0), |ui| {
                    let b = Btn::new(self.t(c.label())).with(c.icon()).full();
                    if b.kind(Kind::Normal).show(ui).clicked() {
                        self.exec(c);
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_starts_and_ends_exactly_and_takes_the_short_way() {
        let (mut a, mut b) = (View::default(), View::default());
        a.camera.yaw = 350.0;
        b.camera.yaw = 20.0;
        a.camera.distance = 1.0;
        b.camera.distance = 100.0;
        a.plane.center = [0.0, 4.0];
        b.plane.center = [2.0, 0.0];
        assert_eq!(blend(&a, &b, 1.0), b);
        assert_eq!(blend(&a, &b, 0.0).camera, a.camera);
        let m = blend(&a, &b, 0.5);
        assert!((m.camera.yaw - 5.0).abs() < 1e-9);
        assert!((m.camera.distance - 10.0).abs() < 1e-9);
        assert_eq!(m.plane.center, [1.0, 2.0]);
        assert!(m.check().is_ok());
    }
}
