//! Proyectos abiertos en pestañas.

use crate::{
    actions::Cmd,
    app::{new_document, App, Pending},
    dialogs::Dialog,
    engine::{Play, Trails},
    icons::{self, Icon},
    theme::{self, Tokens},
    widgets::{elide, Btn, Kind},
};
use egui::{
    pos2, vec2, Align, FontId, Layout, PointerButton, Rect, Sense, Stroke, Ui, ViewportCommand,
};
use mathaxis_core::{Document, Session, S};
use mathaxis_mcp::hub::MAX_PROJECTS;
use std::{collections::HashMap, path::PathBuf};

pub const TABS: f32 = 30.0;

/// Lo que se veía de un proyecto al apartarlo.
#[derive(Default)]
pub struct Desk {
    selected: Option<String>,
    play: HashMap<String, Play>,
    trails: Trails,
}

/// Proyecto recién abierto.
pub fn session(doc: Document, file: Option<PathBuf>) -> Session {
    let mut s = Session::default();
    s.open(doc, file);
    s
}

impl App {
    /// Abre un proyecto. Ocupa el lugar del actual si este está intacto; si no,
    /// se añade en otra pestaña.
    pub fn load(&mut self, doc: Document, file: Option<PathBuf>) -> bool {
        {
            let mut s = self.hub.session.lock();
            if !s.is_dirty() && (s.file().is_none() || s.file() == file) {
                s.open(doc, file);
                drop(s);
                self.home.open = false;
                self.refresh();
                return true;
            }
        }
        if !self.hub.add_project(session(doc, file)) {
            let t = self.tf(S::TooManyTabs, &[&MAX_PROJECTS.to_string()]);
            self.error(t);
            return false;
        }
        self.home.open = false;
        self.refresh();
        true
    }

    /// Olvida lo que era del proyecto que se deja y recupera lo del que llega.
    pub(crate) fn change_desk(&mut self, old: u64) {
        self.hub.animated.lock().clear();
        self.show = None;
        // Dos proyectos usan los mismos identificadores de fila: el cursor de uno
        // no debe pasar al otro.
        self.focus = None;
        self.drop_focus();
        let left = Desk {
            selected: self.selected.take(),
            play: std::mem::take(&mut self.engine.play),
            trails: std::mem::take(&mut self.engine.trails),
        };
        let mut open = Vec::new();
        self.hub.each(|s| open.push(s.project()));
        self.desks.insert(old, left);
        self.desks.retain(|id, _| open.contains(id));
        let now = self.hub.session.lock().project();
        match self.desks.remove(&now) {
            Some(d) => {
                self.selected = d.selected;
                self.engine.play = d.play;
                self.engine.trails = d.trails;
            }
            None => self.selected = self.doc.expressions.first().map(|r| r.id.clone()),
        }
    }

    /// Nadie tiene el cursor del teclado.
    pub(crate) fn drop_focus(&self) {
        self.ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    pub fn show_tab(&mut self, k: usize) {
        self.commit_all();
        self.hub.show_project(k);
        self.home.open = false;
        self.refresh();
    }

    /// Pasa a la pestaña que está `by` lugares más allá.
    pub fn turn_tab(&mut self, by: isize) {
        let list = self.hub.projects();
        let at = list.iter().position(|p| p.active).unwrap_or(0) as isize;
        self.show_tab((at + by).rem_euclid(list.len() as isize) as usize);
    }

    /// Cierra la pestaña `k`; si tiene cambios, pregunta antes.
    pub fn close_tab(&mut self, k: usize) {
        let list = self.hub.projects();
        let Some(p) = list.get(k) else { return };
        if p.dirty {
            if !p.active {
                self.show_tab(k);
            }
            self.dialog = Some(Dialog::Unsaved(Pending::Close(p.id), false));
            return;
        }
        let alone = list.len() == 1;
        self.hub.close_project(k, || session(new_document(), None));
        if alone && self.settings.welcome {
            self.home.open = true;
        }
        self.refresh();
    }

    /// Cierra la ventana preguntando por cada proyecto con cambios.
    pub fn leave(&mut self) {
        let list = self.hub.projects();
        let next = list
            .iter()
            .position(|p| p.dirty && !self.leaving.contains(&p.id));
        match next {
            Some(k) => {
                if !list[k].active {
                    self.show_tab(k);
                }
                self.dialog = Some(Dialog::Unsaved(Pending::Quit, false));
            }
            None => {
                self.quitting = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    /// Continúa lo que se aplazó por los cambios sin guardar, ya guardados o
    /// descartados.
    pub fn resume(&mut self, p: Pending) {
        match p {
            Pending::Close(id) => {
                self.hub.with_project(id, Session::mark_saved);
                if let Some(k) = self.hub.projects().iter().position(|p| p.id == id) {
                    self.close_tab(k);
                }
            }
            Pending::Quit => {
                let id = self.hub.session.lock().project();
                self.leaving.insert(id);
                self.leave();
            }
        }
    }

    /// Tira de pestañas; con un solo proyecto no hace falta.
    pub fn tab_strip(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        let list = self.hub.projects();
        let n = list.len() as f32;
        let w = ((full.width() - 40.0) / n).clamp(34.0, 190.0);
        let mut show = None;
        let mut close = None;
        ui.painter().hline(
            full.x_range().expand(8.0),
            full.bottom() - 0.5,
            Stroke::new(1.0, t.border),
        );
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (k, p) in list.iter().enumerate() {
                let on = p.active && !self.home.open;
                let (r, resp) = ui.allocate_exact_size(vec2(w, TABS), Sense::click());
                let name = p.name.clone();
                let name = name.unwrap_or_else(|| self.t(S::Untitled).to_owned());
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, on, &name)
                });
                let q = ui.painter();
                if on || resp.hovered() || resp.has_focus() {
                    let c = if on { t.canvas } else { t.hover };
                    q.rect_filled(r.with_max_y(r.bottom() - 1.0), 0, c);
                }
                if on {
                    q.hline(r.x_range(), r.top() + 1.0, Stroke::new(2.0, t.accent));
                }
                q.vline(
                    r.right() - 0.5,
                    r.shrink(7.0).y_range(),
                    Stroke::new(1.0, t.border),
                );
                // El punto de los cambios deja su sitio al botón de cerrar.
                let x =
                    Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(18.0, 18.0));
                let over = ui.rect_contains_pointer(r);
                let wide = w > 60.0;
                let c = if on { t.text } else { t.text2 };
                let room = w - if wide { 34.0 } else { 14.0 };
                let g = elide(ui, &name, FontId::proportional(12.0), c, room);
                let at = pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0);
                ui.painter().galley(at, g, c);
                if wide && over {
                    let b = ui.interact(x, ui.scope_id().with(("close", p.id)), Sense::click());
                    let label = self.t(S::CloseTab);
                    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                    if b.hovered() {
                        ui.painter().rect_filled(x, theme::RADIUS, t.border);
                    }
                    icons::paint(ui.painter(), x.shrink(4.0), Icon::Close, t.text2);
                    if b.on_hover_text(label).clicked() {
                        close = Some(k);
                    }
                } else if wide && p.dirty {
                    ui.painter().circle_filled(x.center(), 3.0, t.accent);
                }
                if resp.clicked() && close.is_none() {
                    show = Some(k);
                }
                if resp.clicked_by(PointerButton::Middle) {
                    close = Some(k);
                }
                let text = match &p.file {
                    Some(f) => f.display().to_string(),
                    None if p.dirty => format!("{name} · {}", self.t(S::UnsavedChanges)),
                    None => name,
                };
                resp.on_hover_text(text);
            }
            ui.add_space(6.0);
            let b = Btn::icon(Icon::Plus).kind(Kind::Ghost).height(22.0);
            if b.hint(self.t(S::HomeNew)).show(ui).clicked() {
                self.exec(Cmd::New);
            }
        });
        if let Some(k) = close {
            self.close_tab(k);
        } else if let Some(k) = show {
            self.show_tab(k);
        }
    }
}
