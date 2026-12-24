//! Tablas de datos editables dentro de la lista de expresiones.

use crate::{
    app::App,
    icons::Icon,
    list::item,
    pieces::Values,
    theme::{self, Tokens},
    widgets::Btn,
};
use egui::{
    pos2, vec2, Align2, Event, FontId, Id, Key, Modifiers, Popup, Rect, ScrollArea, Sense, Stroke,
    TextEdit, Ui,
};
use mathaxis_core::{
    data::{cell_text, number, read, Column, DataTable, Import},
    document::Row,
    model::{columnar, Kind},
    program::eval_const,
    Command, Model, Msg, S,
};
use std::{collections::HashMap, sync::Arc};

/// Sitio del cursor en una tabla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// Encabezado de una columna.
    Head(usize),
    /// Fila y columna.
    Cell(usize, usize),
}

/// Celda que se escribe.
struct Active {
    row: String,
    at: At,
    text: String,
    before: String,
    /// Debe recibir el foco en este fotograma.
    fresh: bool,
}

#[derive(Default)]
pub struct Sheet {
    active: Option<Active>,
    /// Desplazamiento vertical de cada tabla.
    offsets: HashMap<String, f32>,
    /// Valores de las columnas con fórmula.
    computed: HashMap<String, (u64, Arc<Vec<Vec<f64>>>)>,
}

/// Número con las cifras que caben en una celda; al editarla se ven todas.
fn fitting(x: f64) -> String {
    let t = cell_text(x);
    if t.chars().count() <= 9 {
        return t;
    }
    (2..7)
        .rev()
        .map(|d| mathaxis_core::num::fmt_sig(x, d))
        .find(|t| t.chars().count() <= 9)
        .unwrap_or_else(|| format!("{x:.2e}"))
}

const LINE: f32 = 22.0;
const WIDE: f32 = 74.0;
const NUMBERS: f32 = 30.0;
/// Filas visibles antes de que aparezca el desplazamiento.
const SHOWN: usize = 9;

fn cell_id(row: &str) -> Id {
    Id::unique("sheet").with(row)
}

/// Un texto que ocupa varias celdas.
fn block(t: &str) -> bool {
    let t = t.trim_end_matches(['\r', '\n']);
    t.contains('\t') || t.contains('\n')
}

/// Lo que se pega parece una tabla y no una lista de fórmulas.
pub fn looks_like_table(t: &str) -> Option<Import> {
    let i = read(t).ok()?;
    let rows = i.columns.first().map_or(0, Vec::len);
    (rows > 1 && i.columns.len() > 1 && i.skipped == 0).then_some(i)
}

impl App {
    /// Nombre libre para la columna `k`-ésima de una tabla.
    fn free_column(&self, t: &DataTable, extra: &[String]) -> String {
        let used = |n: &str| {
            let own = t.columns().iter().map(|c| c.name.clone());
            own.chain(extra.iter().cloned())
                .any(|c| mathaxis_core::data::canonical_name(&c).as_deref() == Some(n))
        };
        (1..)
            .map(|k: usize| (k, format!("y_{{{k}}}")))
            .find(|(_, n)| !used(n) && !self.doc.is_taken(n))
            .map_or_else(
                String::new,
                |(k, n)| {
                    if k < 10 {
                        format!("y_{k}")
                    } else {
                        n
                    }
                },
            )
    }

    fn set_table(&mut self, id: &str, t: Result<DataTable, Msg>) -> bool {
        match t {
            Ok(t) => {
                self.run(
                    Command::SetTable {
                        id: id.to_owned(),
                        data: Arc::new(t),
                    },
                    S::EditTable,
                );
                self.commit(id);
                true
            }
            Err(e) => {
                self.error(e.text(self.lang()));
                false
            }
        }
    }

    /// Añade a la lista unos datos leídos de un archivo o del portapapeles.
    pub fn add_import(&mut self, i: Import) {
        self.home.open = false;
        let skipped = i.skipped;
        let doc = self.doc.clone();
        match i.table(&|n| doc.is_taken(n)) {
            Ok(t) => {
                self.add_table(t);
                self.viewer.fit = true;
                if skipped > 0 {
                    let t = self.tf(S::CellsSkipped, &[&skipped.to_string()]);
                    self.notify(t);
                }
            }
            Err(e) => self.error(e.text(self.lang())),
        }
    }

    pub fn add_table(&mut self, t: DataTable) {
        let ids = self.insert_table(t);
        self.selected = ids.last().cloned().or(self.selected.take());
    }

    /// Escribe lo pendiente; `false` si no se entiende.
    fn commit_cell(&mut self) -> bool {
        let Some(a) = &self.sheet.active else {
            return true;
        };
        if a.text == a.before {
            return true;
        }
        let (id, at, text) = (a.row.clone(), a.at, a.text.trim().to_owned());
        let Some(t) = self.doc.row(&id).ok().and_then(|r| r.data.clone()) else {
            return true;
        };
        let ok = match at {
            At::Head(k) => {
                let (name, formula) = match text.split_once('=') {
                    Some((n, f)) => (n.trim().to_owned(), f.trim().to_owned()),
                    None => (text.clone(), String::new()),
                };
                let same = mathaxis_core::data::canonical_name(&name);
                let own = t
                    .columns()
                    .get(k)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let own = mathaxis_core::data::canonical_name(&own);
                if same != own && same.as_ref().is_some_and(|n| self.doc.is_taken(n)) {
                    let m = Msg::with(S::Repeated, [name]);
                    self.error(m.text(self.lang()));
                    false
                } else {
                    let new = t.with(|c| {
                        if let Some(c) = c.get_mut(k) {
                            c.name = name;
                            c.formula = formula;
                        }
                    });
                    self.set_table(&id, new)
                }
            }
            At::Cell(r, k) => match self.cell_value(&text) {
                Some(x) => {
                    let new = t.write(r, k, &[vec![x]], &mut |_| String::new());
                    self.set_table(&id, new)
                }
                None => {
                    let m = Msg::with(S::NotANumber, [text]);
                    self.error(m.text(self.lang()));
                    false
                }
            },
        };
        if let Some(a) = &mut self.sheet.active {
            a.before = a.text.clone();
        }
        ok
    }

    /// Número escrito en una celda, que puede ser una operación como `pi/2`.
    fn cell_value(&self, t: &str) -> Option<f64> {
        if t.is_empty() {
            return Some(f64::NAN);
        }
        number(t, false).or_else(|| {
            let e = self.engine.model.resolve_text(t).ok()?;
            eval_const(&e, &|_| None).ok().filter(|x| x.is_finite())
        })
    }

    /// Lleva el cursor a una celda.
    fn go_cell(&mut self, row: &Row, at: At) {
        let Some(t) = &row.data else { return };
        let text = match at {
            At::Head(k) => t.columns().get(k).map_or_else(String::new, |c| {
                if c.is_formula() {
                    format!("{} = {}", c.name, c.formula)
                } else {
                    c.name.clone()
                }
            }),
            At::Cell(r, k) => t
                .columns()
                .get(k)
                .and_then(|c| c.values.get(r))
                .filter(|x| !x.is_nan())
                .map_or_else(String::new, |x| x.to_string()),
        };
        if let At::Cell(r, _) = at {
            // Se desplaza lo justo para que se vea.
            let y = self.sheet.offsets.entry(row.id.clone()).or_default();
            let (top, view) = (r as f32 * LINE, SHOWN as f32 * LINE);
            *y = y.clamp((top + LINE - view).max(0.0), top);
        }
        self.sheet.active = Some(Active {
            row: row.id.clone(),
            at,
            before: text.clone(),
            text,
            fresh: true,
        });
        self.selected = Some(row.id.clone());
    }

    /// Valores que se ven, con las columnas calculadas.
    fn table_values(&mut self, i: usize, row: &Row, t: &DataTable) -> Arc<Vec<Vec<f64>>> {
        let k = self.engine.content(i);
        if let Some((o, v)) = self.sheet.computed.get(&row.id) {
            if *o == k {
                return v.clone();
            }
        }
        let v = computed(&self.engine.model, i, t, &self.engine.values);
        let v = Arc::new(v);
        self.sheet.computed.insert(row.id.clone(), (k, v.clone()));
        v
    }

    /// Medidas de cada columna de la tabla seleccionada.
    pub fn table_card(&mut self, ui: &mut Ui, i: usize) {
        use mathaxis_core::num::fmt_sig;
        let row = self.doc.expressions[i].clone();
        let Some(t) = row.data.clone() else { return };
        let computed = self.table_values(i, &row, &t);
        let tk = Tokens::of(ui);
        for (k, c) in t.columns().iter().enumerate() {
            let v: &[f64] = if c.is_formula() {
                computed.get(k).map_or(&[], Vec::as_slice)
            } else {
                &c.values
            };
            let v: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(crate::engine::italic(&c.name))
                    .font(FontId::new(16.0, theme::math())),
            );
            if !c.label.is_empty() {
                ui.label(egui::RichText::new(&c.label).size(11.0).color(tk.text2));
            }
            let n = v.len() as f64;
            let mut lines = vec![(S::CountLabel, v.len().to_string())];
            if n > 0.0 {
                let mean = v.iter().sum::<f64>() / n;
                lines.push((S::MeanLabel, fmt_sig(mean, 7)));
                if n > 1.0 {
                    let s = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
                    lines.push((S::DeviationLabel, fmt_sig(s.sqrt(), 7)));
                }
                let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                lines.push((S::Minimum, fmt_sig(lo, 7)));
                lines.push((S::Maximum, fmt_sig(hi, 7)));
            }
            for (l, x) in lines {
                self.forms
                    .copied
                    .push(format!("{} · {}: {x}", c.name, self.t(l)));
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(self.t(l)).size(11.5).color(tk.text2));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(x).font(theme::mono(11.5)));
                    });
                });
            }
        }
    }

    pub fn table_row(&mut self, ui: &mut Ui, i: usize, row: &Row) {
        let Some(t) = row.data.clone() else { return };
        let tk = Tokens::of(ui);
        if self.focus.as_deref() == Some(&row.id) {
            self.focus = None;
            self.go_cell(row, At::Cell(0, 0));
        }
        let computed = self.table_values(i, row, &t);
        let model = self.engine.model.clone();
        let error = model.rows.get(i).and_then(|r| r.error.as_ref());
        let n = t.columns().len();
        let lines = t.rows() + 1;
        let own = self.sheet.active.as_ref().filter(|a| a.row == row.id);
        let mut on = own.map(|a| a.at);
        // El cursor pudo quedar fuera al deshacer.
        if on.is_some_and(|a| match a {
            At::Head(k) => k >= n,
            At::Cell(r, k) => k >= n || r >= lines,
        }) {
            self.sheet.active = None;
            on = None;
        }
        if on.is_some() && ui.memory(|m| m.has_focus(cell_id(&row.id))) {
            self.cell_keys(ui, row, &t);
            on = self
                .sheet
                .active
                .as_ref()
                .filter(|a| a.row == row.id)
                .map(|a| a.at);
        }
        ui.add_space(5.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let width = NUMBERS + WIDE * n as f32;
        let mut go = None;
        ScrollArea::horizontal()
            .id_salt("sheet-x")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                // Encabezado.
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(width, LINE + 2.0), Sense::hover());
                    for (k, c) in t.columns().iter().enumerate() {
                        let b = Rect::from_min_size(
                            pos2(r.left() + NUMBERS + WIDE * k as f32, r.top()),
                            vec2(WIDE, r.height()),
                        );
                        if on == Some(At::Head(k)) {
                            self.cell_edit(ui, row, b);
                            continue;
                        }
                        let q = ui.interact(b, cell_id(&row.id).with(("head", k)), Sense::click());
                        q.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &c.name)
                        });
                        let bad = error.is_some_and(|e| e.pos == k);
                        let color = if bad {
                            tk.alert_text()
                        } else if c.is_formula() {
                            tk.accent_text()
                        } else {
                            tk.text
                        };
                        if q.hovered() {
                            ui.painter().rect_filled(b.shrink(1.0), 3, tk.hover);
                        }
                        ui.painter().with_clip_rect(b).text(
                            b.center(),
                            Align2::CENTER_CENTER,
                            crate::engine::italic(&c.name),
                            FontId::new(15.0, theme::math()),
                            color,
                        );
                        if q.clicked() {
                            go = Some(At::Head(k));
                        }
                        Popup::context_menu(&q).show(|ui| self.column_menu(ui, row, &t, k));
                        let mut hint = String::new();
                        if !c.label.is_empty() {
                            hint = format!("{}\n", c.label);
                        }
                        if c.is_formula() {
                            hint += &format!("{} = {}\n", c.name, c.formula);
                        }
                        q.on_hover_text(hint + self.t(S::ColumnHint));
                    }
                    let add = Btn::icon(Icon::Plus)
                        .height(20.0)
                        .hint(self.t(S::AddColumn))
                        .show(ui);
                    if add.clicked() {
                        let name = self.free_column(&t, &[]);
                        self.set_table(&row.id, t.with(|c| c.push(Column::new(name, Vec::new()))));
                    }
                    ui.painter()
                        .hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, tk.border));
                });
                let high = LINE * lines.min(SHOWN) as f32;
                let mut area = ScrollArea::vertical()
                    .id_salt("sheet-y")
                    .max_height(high)
                    .min_scrolled_height(high)
                    .auto_shrink([true, false]);
                let fresh = self
                    .sheet
                    .active
                    .as_ref()
                    .is_some_and(|a| a.fresh && a.row == row.id);
                if fresh {
                    let y = self.sheet.offsets.get(&row.id).copied().unwrap_or(0.0);
                    area = area.vertical_scroll_offset(y);
                }
                let out = area.show_rows(ui, LINE, lines, |ui, range| {
                    for r in range {
                        let (line, _) = ui.allocate_exact_size(vec2(width, LINE), Sense::hover());
                        let num = Rect::from_min_size(line.min, vec2(NUMBERS, LINE));
                        let q = ui.interact(num, cell_id(&row.id).with(("row", r)), Sense::click());
                        let p = ui.painter().clone();
                        if r < t.rows() {
                            p.text(
                                pos2(num.right() - 6.0, num.center().y),
                                Align2::RIGHT_CENTER,
                                (r + 1).to_string(),
                                theme::mono(9.5),
                                tk.muted,
                            );
                            Popup::context_menu(&q).show(|ui| self.line_menu(ui, row, &t, r));
                            q.on_hover_text(self.t(S::RowHint));
                        }
                        for (k, c) in t.columns().iter().enumerate() {
                            let b = Rect::from_min_size(
                                pos2(line.left() + NUMBERS + WIDE * k as f32, line.top()),
                                vec2(WIDE, LINE),
                            );
                            p.vline(
                                b.left(),
                                b.y_range(),
                                Stroke::new(1.0, tk.border.gamma_multiply(0.6)),
                            );
                            if on == Some(At::Cell(r, k)) && !c.is_formula() {
                                self.cell_edit(ui, row, b);
                                continue;
                            }
                            let q = ui.interact(
                                b,
                                cell_id(&row.id).with(("cell", r, k)),
                                Sense::click(),
                            );
                            let x = if c.is_formula() {
                                computed.get(k).and_then(|c| c.get(r)).copied()
                            } else {
                                c.values.get(r).copied()
                            };
                            let text = x.map(fitting).unwrap_or_default();
                            q.widget_info(|| {
                                let l = format!("{} {}: {text}", c.name, r + 1);
                                egui::WidgetInfo::labeled(egui::Role::Button, true, l)
                            });
                            if q.hovered() && !c.is_formula() {
                                p.rect_filled(b.shrink(1.0), 2, tk.hover.gamma_multiply(0.7));
                            }
                            p.with_clip_rect(b.shrink2(vec2(3.0, 0.0))).text(
                                pos2(b.right() - 6.0, b.center().y),
                                Align2::RIGHT_CENTER,
                                text,
                                theme::mono(11.5),
                                if c.is_formula() { tk.text2 } else { tk.text },
                            );
                            if q.clicked() {
                                go = Some(if c.is_formula() {
                                    At::Head(k)
                                } else {
                                    At::Cell(r, k)
                                });
                            }
                        }
                        p.hline(
                            line.x_range(),
                            line.bottom() - 0.5,
                            Stroke::new(1.0, tk.border.gamma_multiply(0.45)),
                        );
                    }
                });
                self.sheet
                    .offsets
                    .insert(row.id.clone(), out.state.clamped_offset().y);
            });
        if t.rows() >= SHOWN {
            ui.add_space(3.0);
            let s = self.tf(S::TableSize, &[&t.rows().to_string(), &n.to_string()]);
            ui.label(egui::RichText::new(s).size(10.5).color(tk.muted));
        }
        if let Some(at) = go {
            if self.commit_cell() {
                if let Ok(r) = self.doc.clone().row(&row.id) {
                    self.go_cell(r, at);
                }
            }
        }
        if let Some(e) = error {
            self.problem(ui, &e.msg);
        } else if let Some(m) = model.rows.get(i).filter(|m| !m.missing.is_empty()) {
            self.offer(ui, row, &m.missing);
        }
    }

    /// Campo de la celda activa.
    fn cell_edit(&mut self, ui: &mut Ui, row: &Row, b: Rect) {
        let id = cell_id(&row.id);
        let tk = Tokens::of(ui);
        let Some(mut a) = self.sheet.active.take() else {
            return;
        };
        ui.painter()
            .rect_stroke(b, 2, Stroke::new(1.5, tk.accent), egui::StrokeKind::Inside);
        let head = matches!(a.at, At::Head(_));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(b).id_salt("cell"));
        let r = child.put(
            b,
            TextEdit::singleline(&mut a.text)
                .id(id)
                .frame(egui::Frame::NONE)
                .font(theme::mono(11.5))
                .margin(egui::Margin::symmetric(5, 4))
                .align(if head {
                    Align2::CENTER_CENTER
                } else {
                    Align2::RIGHT_CENTER
                })
                .text_color(tk.text)
                .desired_width(b.width()),
        );
        if a.fresh {
            a.fresh = false;
            r.request_focus();
            // Como en una hoja de cálculo, escribir sustituye lo que había.
            let mut s = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let end = egui::text::CCursor::new(a.text.chars().count());
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
            s.cursor.set_char_range(Some(all));
            s.store(ui.ctx(), id);
        }
        self.sheet.active = Some(a);
        if r.lost_focus() {
            self.commit_cell();
            self.sheet.active = None;
        }
    }

    /// Teclas de la celda activa, antes de que las vea el campo de texto.
    fn cell_keys(&mut self, ui: &mut Ui, row: &Row, t: &DataTable) {
        let Some(at) = self.sheet.active.as_ref().map(|a| a.at) else {
            return;
        };
        // Un bloque copiado de una hoja de cálculo.
        let mut pasted = None;
        ui.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Paste(s) if block(s) => {
                    pasted = Some(s.clone());
                    false
                }
                _ => true,
            });
        });
        if let Some(s) = pasted {
            self.paste_block(row, t, at, &s);
            return;
        }
        let key = |k, m| ui.input_mut(|i| i.consume_key(m, k));
        const NONE: Modifiers = Modifiers::NONE;
        let (n, lines) = (t.columns().len(), t.rows() + 1);
        if key(Key::Escape, NONE) {
            self.sheet.active = None;
            ui.memory_mut(|m| m.surrender_focus(cell_id(&row.id)));
            return;
        }
        let back = key(Key::Tab, Modifiers::SHIFT);
        let next = key(Key::Tab, NONE);
        let up = key(Key::ArrowUp, NONE);
        let down = key(Key::ArrowDown, NONE) | key(Key::Enter, NONE);
        let to = match at {
            At::Head(k) if next || back => {
                let k = if back { k.checked_sub(1) } else { Some(k + 1) };
                k.filter(|k| *k < n).map(At::Head)
            }
            At::Head(k) if down => Some(At::Cell(0, k)),
            At::Cell(0, k) if up => Some(At::Head(k)),
            At::Cell(r, k) if up => Some(At::Cell(r - 1, k)),
            // Se escriben columnas enteras: una más que las filas que hay.
            At::Cell(r, k) if down => Some(At::Cell(r + 1, k)),
            At::Cell(r, k) if next || back => {
                let free = |k: &usize| !t.columns()[*k].is_formula();
                if back {
                    match (0..k).rev().find(free) {
                        Some(k) => Some(At::Cell(r, k)),
                        None if r > 0 => (0..n).rev().find(free).map(|k| At::Cell(r - 1, k)),
                        None => None,
                    }
                } else {
                    let same = (k + 1..n).find(free).map(|k| At::Cell(r, k));
                    same.or_else(|| (0..n).find(free).map(|k| At::Cell(r + 1, k)))
                }
            }
            _ => return,
        };
        if !self.commit_cell() {
            return;
        }
        let doc = self.doc.clone();
        let Ok(row) = doc.row(&row.id) else { return };
        let lines = lines.max(row.data.as_ref().map_or(0, |t| t.rows() + 1));
        match to {
            Some(At::Cell(r, _)) if r >= lines => self.go_cell(row, at),
            Some(to) => {
                ui.memory_mut(|m| m.surrender_focus(cell_id(&row.id)));
                self.go_cell(row, to);
            }
            None => self.go_cell(row, at),
        }
    }

    fn paste_block(&mut self, row: &Row, t: &DataTable, at: At, s: &str) {
        let i = match read(s) {
            Ok(i) => i,
            Err(e) => return self.error(e.text(self.lang())),
        };
        let (r, k) = match at {
            At::Head(k) => (0, k),
            At::Cell(r, k) => (r, k),
        };
        let high = i.columns.iter().map(Vec::len).max().unwrap_or(0);
        let cells: Vec<Vec<f64>> = (0..high)
            .map(|r| {
                let cell = |c: &Vec<f64>| c.get(r).copied().unwrap_or(f64::NAN);
                i.columns.iter().map(cell).collect()
            })
            .collect();
        let mut made: Vec<String> = Vec::new();
        let new = t.write(r, k, &cells, &mut |_| {
            let n = self.free_column(t, &made);
            made.push(n.clone());
            n
        });
        self.sheet.active = None;
        if self.set_table(&row.id, new) {
            self.viewer.fit = true;
            if i.skipped > 0 {
                let t = self.tf(S::CellsSkipped, &[&i.skipped.to_string()]);
                self.notify(t);
            }
        }
    }

    fn column_menu(&mut self, ui: &mut Ui, row: &Row, t: &DataTable, k: usize) {
        ui.set_width(210.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        if item(ui, Icon::Text, self.t(S::EditColumn), "").clicked() {
            self.go_cell(row, At::Head(k));
            ui.close();
        }
        if item(ui, Icon::Plus, self.t(S::InsertColumn), "").clicked() {
            let name = self.free_column(t, &[]);
            let new = t.with(|c| c.insert(k, Column::new(name, Vec::new())));
            self.set_table(&row.id, new);
            ui.close();
        }
        let more = t.columns().len() > 1;
        ui.add_enabled_ui(more, |ui| {
            if item(ui, Icon::Trash, self.t(S::DeleteColumn), "").clicked() {
                self.set_table(
                    &row.id,
                    t.with(|c| {
                        c.remove(k);
                    }),
                );
                ui.close();
            }
        });
    }

    fn line_menu(&mut self, ui: &mut Ui, row: &Row, t: &DataTable, r: usize) {
        ui.set_width(190.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        if item(ui, Icon::Plus, self.t(S::InsertLine), "").clicked() {
            self.set_table(&row.id, t.insert_row(r));
            ui.close();
        }
        if item(ui, Icon::Trash, self.t(S::DeleteLine), "").clicked() {
            self.set_table(&row.id, t.remove_rows(r..r + 1));
            ui.close();
        }
    }
}

/// Columnas calculadas de una tabla; vacío si no tiene ninguna.
pub fn computed(m: &Model, i: usize, t: &DataTable, v: &Values) -> Vec<Vec<f64>> {
    match m.rows.get(i).map(|r| &r.kind) {
        Some(Kind::Table(m)) if t.columns().iter().any(Column::is_formula) => {
            let e: Vec<_> = m.cols.iter().collect();
            columnar(&e, &m.data, m.rows, &crate::pieces::value(v)).unwrap_or_default()
        }
        _ => Vec::new(),
    }
}
