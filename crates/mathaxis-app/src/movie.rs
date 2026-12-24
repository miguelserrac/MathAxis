//! Diálogo de animaciones: qué se mueve, cuánto dura y en qué formato.

use crate::{
    animate::{Film, Motion, Movie},
    app::{App, Pick},
    capture::Shot,
    dialogs::{footer, note, title, Dialog, Next},
    dynamics::Source,
    theme::{self, Tokens},
    widgets::{combo, field, segmented},
};
use egui::{vec2, DragValue, RichText, Ui};
use mathaxis_core::{
    document::{Animation, ViewMode},
    S,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Camera,
    Param,
    Run,
}

pub struct MovieDraft {
    pub what: What,
    /// Giro en grados.
    pub turn: f64,
    pub param: String,
    pub range: [f64; 2],
    pub back: bool,
    /// Sistema que se reproduce; `None`, todos.
    pub system: Option<String>,
    pub span: [f64; 2],
    pub seconds: f64,
    pub fps: u32,
    pub film: Film,
    pub width: u32,
    pub transparent: bool,
    pub fit: bool,
}

impl MovieDraft {
    pub fn movie(&self) -> Movie {
        Movie {
            motion: match self.what {
                What::Camera => Motion::Turn(self.turn),
                What::Param => Motion::Sweep {
                    name: self.param.clone(),
                    from: self.range[0],
                    to: self.range[1],
                    back: self.back,
                },
                What::Run => Motion::Run {
                    system: self.system.clone(),
                    span: self.span.map(Some),
                },
            },
            seconds: self.seconds,
            fps: self.fps,
            film: self.film,
        }
    }
}

impl App {
    /// Sistemas y EDP con una solución que se puede reproducir.
    fn playable(&self) -> Vec<(String, [f64; 2])> {
        let mut out: Vec<(String, [f64; 2])> = Vec::new();
        for i in 0..self.engine.model.rows.len() {
            let Some(k) = self.engine.source(i).as_ref().map(Source::key) else {
                continue;
            };
            if let Some((a, b)) = self.engine.span(&k).filter(|s| s.1 > s.0) {
                if out.iter().all(|x| x.0 != k) {
                    out.push((k, [a, b]));
                }
            }
        }
        out
    }

    /// Lo que se puede mover: la cámara, un parámetro, una simulación.
    pub fn movable(&self) -> [bool; 3] {
        [
            self.doc.view.mode != ViewMode::D2,
            !self.doc.parameters.is_empty(),
            !self.playable().is_empty(),
        ]
    }

    pub fn movie_draft(&self) -> MovieDraft {
        let can = self.movable();
        let runs = self.playable();
        let mut d = MovieDraft {
            what: if can[2] {
                What::Run
            } else if can[1] {
                What::Param
            } else {
                What::Camera
            },
            turn: 360.0,
            param: String::new(),
            range: [0.0, 1.0],
            back: true,
            system: None,
            span: [0.0, 1.0],
            seconds: 6.0,
            fps: 25,
            film: Film::Gif,
            width: 960,
            transparent: false,
            fit: false,
        };
        if let Some(p) = self.doc.parameters.first() {
            let clock = self
                .doc
                .parameters
                .iter()
                .find(|p| p.animation == Animation::Clock);
            self.sweep_of(&mut d, &clock.unwrap_or(p).name.clone());
        }
        self.run_of(
            &mut d,
            runs.first()
                .map(|r| r.0.clone())
                .filter(|_| runs.len() == 1),
        );
        d
    }

    /// Recorrido propio de un parámetro.
    fn sweep_of(&self, d: &mut MovieDraft, name: &str) {
        let Some(p) = self.doc.parameters.iter().find(|p| p.name == name) else {
            return;
        };
        d.param = name.to_owned();
        d.back = p.animation == Animation::Bounce;
        d.range = if p.animation == Animation::Clock {
            [p.value, p.value + d.seconds * p.speed]
        } else {
            [p.min, p.max]
        };
    }

    fn run_of(&self, d: &mut MovieDraft, system: Option<String>) {
        let runs = self.playable();
        let chosen = runs
            .iter()
            .filter(|r| system.as_ref().is_none_or(|s| *s == r.0));
        let span = chosen
            .map(|r| r.1)
            .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]);
        d.span = span.unwrap_or([0.0, 1.0]);
        d.system = system;
    }

    pub fn movie_dialog(&mut self, ui: &mut Ui, mut d: Box<MovieDraft>) -> Next {
        let t = Tokens::of(ui);
        title(ui, self.t(S::ExportMovie));
        let can = self.movable();
        let kinds = [
            (What::Camera, self.t(S::MovieCamera)),
            (What::Param, self.t(S::MovieParam)),
            (What::Run, self.t(S::MovieRun)),
        ];
        let kinds: Vec<_> = kinds
            .into_iter()
            .zip(can)
            .filter(|k| k.1)
            .map(|k| k.0)
            .collect();
        if kinds.len() > 1 {
            field(ui, self.t(S::MovieMoves), |ui| {
                segmented(ui, &mut d.what, &kinds)
            });
        }
        match d.what {
            What::Camera => {
                field(ui, self.t(S::MovieTurn), |ui| {
                    let w = DragValue::new(&mut d.turn)
                        .range(-3600.0..=3600.0)
                        .speed(1.0)
                        .max_decimals(1)
                        .suffix("°");
                    ui.add_sized(vec2(ui.available_width(), 22.0), w)
                });
            }
            What::Param => {
                let names: Vec<(String, String)> = self
                    .doc
                    .parameters
                    .iter()
                    .map(|p| (p.name.clone(), p.name.clone()))
                    .collect();
                let mut name = d.param.clone();
                let changed = field(ui, self.t(S::MovieParam), |ui| {
                    let w = ui.available_width();
                    combo(ui, "movie-param", &mut name, &names, w)
                });
                if changed {
                    self.sweep_of(&mut d, &name);
                }
                field(ui, self.t(S::MovieRange), |ui| ends(ui, &mut d.range));
                ui.checkbox(&mut d.back, self.t(S::MovieBack));
            }
            What::Run => {
                let runs = self.playable();
                if runs.len() > 1 {
                    let mut items = vec![(None, self.t(S::MovieAll).to_owned())];
                    items.extend(runs.iter().map(|r| (Some(r.0.clone()), r.0.clone())));
                    let mut s = d.system.clone();
                    let changed = field(ui, self.t(S::MovieRun), |ui| {
                        let w = ui.available_width();
                        combo(ui, "movie-run", &mut s, &items, w)
                    });
                    if changed {
                        self.run_of(&mut d, s);
                    }
                }
                field(ui, self.t(S::MovieRange), |ui| ends(ui, &mut d.span));
            }
        }
        field(ui, self.t(S::Format), |ui| {
            let items = [
                (Film::Gif, "GIF"),
                (Film::Apng, "APNG"),
                (Film::Frames, "PNG"),
            ];
            segmented(ui, &mut d.film, &items)
        });
        field(ui, self.t(S::Duration), |ui| {
            let w = DragValue::new(&mut d.seconds)
                .range(0.5..=crate::animate::MAX_SECONDS)
                .speed(0.1)
                .max_decimals(2)
                .suffix(" s");
            ui.add_sized(vec2(ui.available_width(), 22.0), w)
        });
        d.fps = d.fps.min(d.film.max_fps());
        field(ui, self.t(S::MovieFps), |ui| {
            let mut items = vec![(10, "10"), (15, "15"), (25, "25"), (30, "30"), (50, "50")];
            if d.film != Film::Gif {
                items.push((60, "60"));
            }
            segmented(ui, &mut d.fps, &items)
        });
        field(ui, self.t(S::MovieWidth), |ui| {
            let items = [
                (480, "480"),
                (720, "720"),
                (960, "960"),
                (1280, "1280"),
                (1920, "1920"),
            ];
            segmented(ui, &mut d.width, &items)
        });
        if d.film != Film::Gif {
            ui.checkbox(&mut d.transparent, self.t(S::TransparentBackground));
        }
        ui.checkbox(&mut d.fit, self.t(S::FitContent));
        let movie = d.movie();
        let shot = self.movie_shot(&d);
        let [w, h] = shot.size.map(|x| (x as f32 * shot.scale).round() as u32);
        let wrong = movie.check(&self.doc).err();
        ui.label(
            RichText::new(format!(
                "{} · {w} × {h} px",
                format_args!(
                    "{} {}",
                    movie.frames(),
                    self.t(S::MovieFrames).to_lowercase()
                )
            ))
            .font(theme::mono(11.0))
            .color(t.text2),
        );
        if d.film == Film::Frames {
            note(ui, self.t(S::MovieFrameFiles));
        }
        if let Some(e) = &wrong {
            ui.label(RichText::new(e.text(self.lang())).color(t.alert_text()));
        }
        let ok = wrong.is_none();
        match footer(ui, self.t(S::Cancel), self.t(S::ChooseLocation), ok) {
            (true, _) => return Next::Close,
            (_, true) => {
                self.pick(Pick::Movie(shot, movie));
                return Next::Close;
            }
            _ => {}
        }
        Next::Keep(Dialog::Movie(d))
    }

    /// Encuadre de la ventana con el ancho pedido.
    fn movie_shot(&self, d: &MovieDraft) -> Shot {
        let mut s = self
            .viewer
            .shot(1.0, self.settings.dark, d.transparent, d.fit);
        s.scale = d.width as f32 / s.size[0] as f32;
        s
    }
}

/// Principio y fin de un recorrido; puede ir hacia atrás.
fn ends(ui: &mut Ui, r: &mut [f64; 2]) {
    let w = (ui.available_width() - 14.0) / 2.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let speed = ((r[1] - r[0]).abs() / 200.0).max(1e-3);
        for x in r {
            ui.add_sized(
                vec2(w, 22.0),
                DragValue::new(x).speed(speed).max_decimals(5),
            );
        }
    });
}
