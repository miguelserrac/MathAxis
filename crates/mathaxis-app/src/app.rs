//! Ventana principal: estado, acciones y ciclo de cada fotograma.

use crate::{
    actions::{self, BottomTab, Cmd, Side},
    animate::{self, Film},
    capture::{self, Plays},
    dialogs::{Dialog, ImageDraft},
    dynamics::Source,
    engine::{Engine, Play, Trails},
    export,
    formula::widget::State,
    list::Shown,
    palette::PaletteState,
    recovery::Safety,
    remote::Look,
    revive::{Health, Slot},
    settings::Settings,
    tools,
    viewer::Viewer,
};
use egui::{Context, ViewportCommand};
use mathaxis_core::{
    document::{
        Animation, ClipPlane, Coords, Document, RowType, SimView, Simulation, SpaceMode, View,
        ViewMode, MAX_CLIPS,
    },
    examples,
    model::FractalSet,
    model::{Kind, SurfaceForm},
    parser::ParseCtx,
    presets, project,
    strings::fill,
    Command, Lang, Msg, Session, S,
};
use mathaxis_mcp::{Hub, McpConfig, McpServer, Present};
use mathaxis_numeric::Control;
use mathaxis_render::{Fields, Quality, Renderer};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// Uso de un diálogo de archivo del sistema.
#[derive(Clone, Debug)]
pub enum Pick {
    Open,
    SaveAs,
    /// Contenido ya preparado, su extensión y el nombre del tipo.
    Write(Arc<Vec<u8>>, &'static str, S),
    Image(crate::capture::Shot),
    Svg(crate::capture::Shot),
    Movie(crate::capture::Shot, crate::animate::Movie),
    Report,
    /// Carpeta permitida a los clientes MCP.
    Folder,
    /// Datos que se añaden como una tabla.
    Data,
}

/// Aviso de un trabajo en segundo plano.
pub enum Event {
    Picked(Pick, PathBuf),
    Opened(PathBuf, Box<Result<Document, Msg>>),
    /// Proyecto guardado, dónde y con qué contenido.
    Saved(u64, PathBuf, Arc<Document>),
    Exported(PathBuf),
    Pixels(egui::ColorImage),
    Mesh(u64, Box<Result<export::Prepared, Msg>>),
    Failed(String),
    Data(Box<Result<mathaxis_core::data::Import, Msg>>),
}

/// Acción aplazada hasta resolver los cambios sin guardar.
#[derive(Clone, Debug)]
pub enum Pending {
    /// Cierra la pestaña de un proyecto.
    Close(u64),
    Quit,
}

/// Archivo que se está escribiendo en segundo plano.
pub struct Export {
    pub name: String,
    pub ctl: Control,
    /// Vive mientras dura el trabajo.
    alive: std::sync::Weak<()>,
}

pub struct Notice {
    pub text: String,
    pub at: Instant,
    pub error: bool,
    pub mcp: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RibbonTab {
    Graph,
    Geometry,
    Calculus,
    Algebra,
    Data,
    Dynamics,
    Export,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Analysis,
    Style,
    View,
}

/// Opciones de arranque.
#[derive(Clone, Default)]
pub struct Start {
    pub open: Option<PathBuf>,
    /// Pruebas de interfaz: sin servidor ni recuperación.
    pub quiet: bool,
    /// Trabajo de una ventana que perdió el dispositivo gráfico.
    pub heir: Slot,
}

pub struct App {
    pub ctx: Context,
    pub hub: Arc<Hub>,
    /// Documento que se dibuja en este fotograma.
    pub doc: Arc<Document>,
    /// El mismo sin la vista de una presentación.
    pub base: Arc<Document>,
    pub engine: Engine,
    pub renderer: Renderer,
    pub gpu: egui_wgpu::RenderState,
    pub look: Arc<Mutex<Look>>,
    pub server: Option<McpServer>,
    pub backend: String,
    pub settings: Settings,
    saved_settings: Settings,
    pub mcp: McpConfig,
    /// Proyecto al que pertenece el estado de la ventana.
    project: u64,
    pub selected: Option<String>,
    /// Fila cuya fórmula tiene el cursor.
    pub editing: Option<String>,
    /// Fila que debe recibir el cursor en este fotograma.
    pub focus: Option<String>,
    pub editors: HashMap<String, State>,
    pub list: crate::list::ListState,
    pub sheet: crate::sheet::Sheet,
    /// Lo próximo que se pegue es una tabla.
    paste_table: bool,
    /// Resultados ya maquetados.
    pub shown: HashMap<String, Shown>,
    pub viewer: Viewer,
    pub ribbon: RibbonTab,
    pub tab: InspectorTab,
    pub bottom: BottomTab,
    pub forms: crate::inspector::Forms,
    pub table: crate::bottom::TableForm,
    pub dialog: Option<Dialog>,
    pub palette: PaletteState,
    pub notices: Vec<Notice>,
    pub export: Option<Export>,
    pub events: crossbeam_channel::Receiver<Event>,
    pub tx: crossbeam_channel::Sender<Event>,
    pub icon: egui::TextureHandle,
    pub frame_ms: f32,
    pub memory: (Instant, usize),
    pub safety: Option<Safety>,
    pub home: crate::home::Home,
    pub show: Option<crate::show::Show>,
    /// Estado de los proyectos que no están a la vista.
    pub(crate) desks: HashMap<u64, crate::tabs::Desk>,
    /// Proyectos que se dejan sin guardar al cerrar la ventana.
    pub(crate) leaving: HashSet<u64>,
    /// Acciones del menú Editar que se entregan al campo que tiene el cursor.
    pub inject: Vec<egui::Event>,
    /// Momento del último cambio de texto, para agrupar los de deshacer.
    pub typed: Option<Instant>,
    /// Filas dibujables del fotograma anterior.
    /// Número de objetos, el primero y la vista que le corresponde.
    drawables: (usize, Option<String>, ViewMode),
    pub(crate) quitting: bool,
    /// Título que ya tiene la ventana.
    shown_title: String,
    pub health: Arc<Health>,
    pub heir: Slot,
    pub reviving: bool,
    /// Pruebas de interfaz: los ajustes no se leen ni se guardan.
    quiet: bool,
    /// Respuesta de las pruebas al próximo diálogo de archivos.
    pub chosen: Option<PathBuf>,
}

/// Duración visible de un aviso.
const NOTICE: Duration = Duration::from_secs(6);
/// Pausa al escribir que cierra un paso de deshacer.
const PAUSE: Duration = Duration::from_millis(800);

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start: Start) -> Result<Self, String> {
        let ctx = cc.egui_ctx.clone();
        crate::theme::install(&ctx);
        let gpu = cc
            .wgpu_render_state
            .clone()
            .ok_or("No hay un adaptador gráfico compatible / No compatible graphics adapter")?;
        let backend = match gpu.adapter.get_info().backend {
            wgpu::Backend::Dx12 => "DX12",
            wgpu::Backend::Vulkan => "Vulkan",
            wgpu::Backend::Metal => "Metal",
            wgpu::Backend::Gl => "OpenGL",
            _ => "wgpu",
        };
        let settings = if start.quiet {
            Settings::default()
        } else {
            Settings::load()
        };
        let repaint = {
            let ctx = ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };
        let (tx, events) = crossbeam_channel::unbounded();
        let r = repaint.clone();
        let icon = crate::load_png(include_bytes!("../../../assets/icon.png")).unwrap_or_default();
        let size = [icon.width as usize, icon.height as usize];
        let image = if icon.rgba.is_empty() {
            egui::ColorImage::filled([1, 1], egui::Color32::TRANSPARENT)
        } else {
            egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba)
        };
        let engine = Engine::new(repaint.clone(), false);
        let again = repaint.clone();
        gpu.renderer.write().callback_resources.insert(Fields::new(
            &gpu.device,
            gpu.target_format,
            engine.broken.clone(),
            false,
            move || again(),
        ));
        let mut app = Self {
            hub: Arc::new(Hub::new(repaint.clone())),
            doc: Arc::default(),
            base: Arc::default(),
            engine,
            renderer: Renderer::new(&gpu.device, &gpu.queue, move || r()),
            backend: backend.into(),
            saved_settings: settings.clone(),
            settings,
            mcp: McpConfig::load(),
            project: 0,
            selected: None,
            editing: None,
            focus: None,
            editors: HashMap::new(),
            list: Default::default(),
            sheet: Default::default(),
            paste_table: false,
            shown: HashMap::new(),
            viewer: Viewer::default(),
            ribbon: RibbonTab::Graph,
            tab: InspectorTab::Analysis,
            bottom: BottomTab::Results,
            forms: Default::default(),
            table: Default::default(),
            dialog: None,
            palette: PaletteState::default(),
            notices: Vec::new(),
            export: None,
            events,
            tx,
            icon: ctx.load_texture("icon", image, egui::TextureOptions::LINEAR),
            frame_ms: 16.7,
            memory: (Instant::now(), 0),
            safety: None,
            home: Default::default(),
            show: None,
            desks: HashMap::new(),
            leaving: HashSet::new(),
            inject: Vec::new(),
            typed: None,
            drawables: Default::default(),
            quitting: false,
            shown_title: String::new(),
            health: Health::watch(&gpu.device, &ctx),
            heir: start.heir.clone(),
            reviving: false,
            quiet: start.quiet,
            chosen: None,
            look: Arc::new(Mutex::new(Look {
                device: gpu.device.clone(),
                queue: gpu.queue.clone(),
                play: Default::default(),
                dark: true,
                size: [1000.0, 700.0],
            })),
            server: None,
            gpu,
            ctx,
        };
        app.apply_look();
        app.ctx.set_zoom_factor(app.settings.scale);
        let heir = start.heir.lock().take();
        let revived = heir.is_some();
        if let Some(h) = heir {
            app.hub.put_projects(h.projects);
            *app.hub.log.lock() = h.log;
            app.safety = h.safety;
            let text = app.t(S::WindowRestored).to_owned();
            app.push_notice(text, false, false);
        } else {
            app.hub.session.lock().open(new_document(), None);
        }
        if !start.quiet {
            if !revived {
                app.safety = Safety::start();
                app.home.open = app.settings.welcome && start.open.is_none();
            }
            if let Some(f) = app.safety.as_mut().and_then(Safety::take_lost) {
                app.dialog = Some(Dialog::Recover(f));
            }
            app.restart_server();
        }
        if let Some(p) = start.open.as_ref().filter(|_| !revived) {
            app.open_path(p);
        }
        app.refresh();
        Ok(app)
    }

    /// Pone al día lo que depende del tema, el contraste y los colores.
    pub fn apply_look(&mut self) {
        crate::theme::set_contrast(self.settings.contrast);
        crate::theme::set_accessible(self.settings.accessible);
        crate::theme::style(&self.ctx);
        self.engine.set_decimals(self.settings.decimals);
        self.engine.scale = self.settings.detail.apply(Quality::STILL).scale;
        self.shown.clear();
        self.ctx.set_theme(if self.settings.dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
    }

    pub fn lang(&self) -> Lang {
        self.settings.lang
    }

    /// Texto en el idioma de la interfaz.
    pub fn t(&self, s: S) -> &'static str {
        s.text(self.settings.lang)
    }

    pub fn tf(&self, s: S, args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        fill(self.t(s), &args)
    }

    pub fn notify(&mut self, text: impl Into<String>) {
        self.push_notice(text.into(), false, false);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push_notice(text.into(), true, false);
    }

    pub fn push_notice(&mut self, text: String, error: bool, mcp: bool) {
        self.notices.retain(|n| n.text != text);
        self.notices.push(Notice {
            text,
            at: Instant::now(),
            error,
            mcp,
        });
        if self.notices.len() > 3 {
            self.notices.remove(0);
        }
    }

    /// Ejecuta `f` en otro hilo y entrega su resultado a la interfaz.
    pub fn spawn(&self, f: impl FnOnce() -> Option<Event> + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let e =
                r.unwrap_or_else(|_| Some(Event::Failed("Error interno / Internal error".into())));
            if let Some(e) = e {
                // Si la ventana ya se cerró no queda nadie a quien informar.
                let _ = tx.send(e);
            }
            ctx.request_repaint();
        });
    }

    // --- Documento ---------------------------------------------------------

    /// Relee el documento y pone al día el modelo.
    pub fn refresh(&mut self) {
        let project = {
            let s = self.hub.session.lock();
            self.base = s.doc().clone();
            s.project()
        };
        self.doc = match self.show.as_mut().filter(|_| project == self.project) {
            Some(s) => s.dress(&self.base),
            None => self.base.clone(),
        };
        self.engine.update(&self.doc);
        if project != self.project {
            let old = std::mem::replace(&mut self.project, project);
            self.new_project(old);
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|id| self.doc.row(id).is_err())
        {
            self.selected = None;
        }
    }

    /// Aplica un cambio como paso de deshacer. Lo creado se ve en el siguiente
    /// fotograma.
    pub fn run(&mut self, c: Command, label: S) -> Vec<String> {
        let text = self.t(label);
        let r = self.hub.session.lock().execute(c, text);
        self.ctx.request_repaint();
        match r {
            Ok(ids) => ids,
            Err(m) => {
                let t = m.text(self.lang());
                self.error(t);
                Vec::new()
            }
        }
    }

    pub fn seal(&self) {
        self.hub.session.lock().seal();
    }

    /// Cambia la vista. Los ajustes seguidos forman un solo paso.
    pub fn view(&mut self, f: impl FnOnce(&mut View)) {
        if self.show.is_some() {
            return self.navigate(f);
        }
        let mut v = self.hub.session.lock().doc().view.clone();
        f(&mut v);
        self.run(Command::SetView(Box::new(v)), S::ChangeView);
    }

    /// Navegación con el ratón: no entra en el historial.
    pub fn navigate(&mut self, f: impl FnOnce(&mut View)) {
        if let Some(s) = &mut self.show {
            if s.steer(f) {
                self.ctx.request_repaint();
            }
            return;
        }
        let mut s = self.hub.session.lock();
        let mut v = s.doc().view.clone();
        f(&mut v);
        if v.check().is_ok() && v != s.doc().view {
            s.transient(|d| d.view = v);
            self.ctx.request_repaint();
        }
    }

    pub fn style(&mut self, id: &str, f: impl FnOnce(&mut mathaxis_core::document::Style)) {
        let style = self
            .hub
            .session
            .lock()
            .doc()
            .row(id)
            .map(|r| r.style.clone());
        if let Ok(mut style) = style {
            f(&mut style);
            self.run(
                Command::SetStyle {
                    id: id.into(),
                    style,
                },
                S::ChangeStyle,
            );
        }
    }

    pub fn simulate(&mut self, system: &str, f: impl FnOnce(&mut Simulation)) {
        let mut s = self.hub.session.lock().doc().simulation(system);
        f(&mut s);
        self.run(Command::SetSimulation(Box::new(s)), S::ChangeSimulation);
    }

    pub fn index(&self) -> Option<usize> {
        self.doc.index(self.selected.as_deref()?).ok()
    }

    pub fn kind(&self) -> Option<&Kind> {
        self.engine.model.rows.get(self.index()?).map(|r| &r.kind)
    }

    /// Sistema dinámico activo: el de la fila seleccionada o el primero.
    pub fn system(&self) -> Option<(usize, Source)> {
        let own = self.index().and_then(|i| {
            let s = self.engine.source(i)?;
            Some((i, s))
        });
        own.or_else(|| {
            let i = *self.engine.leaders(&self.doc).first()?;
            Some((i, self.engine.source(i)?))
        })
    }

    /// Crea los parámetros que faltan en una fila que se da por terminada.
    pub fn commit(&mut self, id: &str) {
        let made = {
            let mut s = self.hub.session.lock();
            let made = s.define_missing(Some(id));
            s.seal();
            made
        };
        if !made.is_empty() {
            self.ctx.request_repaint();
        }
    }

    pub fn commit_all(&mut self) {
        let mut s = self.hub.session.lock();
        s.define_missing(None);
        s.seal();
    }

    /// Añade filas tras la seleccionada y devuelve sus identificadores.
    pub fn insert(&mut self, rows: Vec<String>, label: S) -> Vec<String> {
        self.insert_with(Vec::new(), rows, label)
    }

    /// Lo mismo, con otros cambios en el mismo paso de deshacer.
    pub fn insert_with(&mut self, list: Vec<Command>, rows: Vec<String>, label: S) -> Vec<String> {
        self.insert_around(list, rows, Vec::new(), label)
    }

    /// Añade una tabla tras la fila seleccionada.
    pub fn insert_table(&mut self, t: mathaxis_core::data::DataTable) -> Vec<String> {
        let blank = self.blank_row();
        let index = blank.or(self.index().map(|i| i + 1));
        let folder = blank
            .or(self.index())
            .and_then(|i| self.doc.expressions[i].folder.clone());
        let mut list: Vec<Command> = self.take_blank(blank).into_iter().collect();
        list.push(Command::AddTable {
            data: Arc::new(t),
            index,
            folder,
        });
        self.seal();
        let ids = self.run(Command::Batch(list), S::TableObject);
        self.commit_all();
        if let Some(id) = ids.last() {
            self.viewer.reveal = Some(id.clone());
        }
        ids
    }

    fn insert_around(
        &mut self,
        mut list: Vec<Command>,
        rows: Vec<String>,
        after_rows: Vec<Command>,
        label: S,
    ) -> Vec<String> {
        self.seal();
        let blank = self.blank_row();
        let after = match (blank, self.index()) {
            (Some(i), _) => i,
            (None, Some(i)) => i + 1,
            _ => self.doc.expressions.len(),
        };
        let folder = blank
            .or(self.index())
            .and_then(|i| self.doc.expressions[i].folder.clone());
        let adds: Vec<Command> = rows
            .into_iter()
            .enumerate()
            .map(|(k, input)| Command::Add {
                input,
                kind: RowType::Expression,
                index: Some(after + k),
                folder: folder.clone(),
                color: None,
            })
            .collect();
        list.extend(self.take_blank(blank));
        list.extend(adds);
        list.extend(after_rows);
        let ids = self.run(Command::Batch(list), label);
        self.commit_all();
        if let Some(id) = ids.last() {
            self.viewer.reveal = Some(id.clone());
        }
        ids
    }

    /// Fila vacía que se puede aprovechar: la seleccionada o la última.
    fn blank_row(&self) -> Option<usize> {
        let e = &self.doc.expressions;
        let i = self.index().or(e.len().checked_sub(1))?;
        (e[i].is_expression() && e[i].input.trim().is_empty()).then_some(i)
    }

    fn take_blank(&mut self, i: Option<usize>) -> Option<Command> {
        let id = self.doc.expressions[i?].id.clone();
        if self.editing.as_ref() == Some(&id) {
            self.editing = None;
        }
        self.focus = None;
        Some(Command::Remove { ids: vec![id] })
    }

    fn new_row(&mut self, kind: RowType, input: &str) {
        let at = self.index().map(|i| i + 1);
        let folder = self
            .index()
            .and_then(|i| self.doc.expressions[i].folder.clone());
        let ids = self.run(
            Command::Add {
                input: input.into(),
                kind,
                index: at,
                folder,
                color: None,
            },
            S::AddRow,
        );
        if let Some(id) = ids.first() {
            self.selected = Some(id.clone());
            self.focus = Some(id.clone());
        }
    }

    // --- Archivos ----------------------------------------------------------

    pub fn name(&self) -> String {
        let name = self.hub.session.lock().name();
        name.unwrap_or_else(|| self.t(S::Untitled).into())
    }

    pub fn is_dirty(&self) -> bool {
        self.hub.session.lock().is_dirty()
    }

    pub fn title(&self) -> String {
        let star = if self.is_dirty() { "*" } else { "" };
        format!("{}{star} — MathAxis", self.name())
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.hub.session.lock().file()
    }

    /// Olvida lo que pertenecía al proyecto anterior.
    fn new_project(&mut self, old: u64) {
        self.change_desk(old);
        self.editing = None;
        self.editors.clear();
        self.sheet = Default::default();
        self.shown.clear();
        self.viewer.forget();
        self.engine.forget_images();
        let all = &mut self.gpu.renderer.write().callback_resources;
        if let Some(f) = all.get_mut::<Fields>() {
            f.clear();
        }
        self.drawables = self.count_drawables();
    }

    pub fn open_path(&mut self, p: &Path) {
        let p = p.to_owned();
        self.spawn(move || {
            let r = project::load(&p);
            Some(Event::Opened(p, Box::new(r)))
        });
    }

    /// Lee un archivo de datos y lo añade como tabla.
    pub fn import_file(&mut self, p: PathBuf) {
        let l = self.lang();
        self.spawn(move || {
            let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > 64 << 20);
            if big {
                return Some(Event::Failed(S::FileTooBig.text(l).into()));
            }
            Some(match std::fs::read(&p) {
                Ok(b) => {
                    let text = mathaxis_core::data::decode(&b);
                    Event::Data(Box::new(mathaxis_core::data::read(&text)))
                }
                Err(e) => Event::Failed(format!("{}: {e}", p.display())),
            })
        });
    }

    fn save_to(&mut self, path: PathBuf) {
        let (id, doc) = {
            let s = self.hub.session.lock();
            (s.project(), s.doc().clone())
        };
        let lang = self.lang();
        self.spawn(move || {
            Some(match project::save(&path, &doc) {
                Ok(()) => Event::Saved(id, path, doc),
                Err(e) => Event::Failed(e.text(lang)),
            })
        });
    }

    pub fn save(&mut self) {
        match self.path() {
            Some(p) => self.save_to(p),
            None => self.pick(Pick::SaveAs),
        }
    }

    /// Abre un diálogo de archivo del sistema sin bloquear la interfaz.
    pub fn pick(&mut self, what: Pick) {
        if let Some(p) = self.chosen.take() {
            return self.on_event(Event::Picked(what, p));
        }
        let l = self.lang();
        let name = file_name(&self.name());
        self.spawn(move || {
            let d = rfd::FileDialog::new();
            let kind = S::ProjectFile.text(l);
            let save = |ext: &str, kind: &str| {
                rfd::FileDialog::new()
                    .add_filter(kind, &[ext])
                    .set_file_name(format!("{name}.{ext}"))
                    .save_file()
                    .map(|p| p.with_extension(ext))
            };
            let path = match &what {
                Pick::Open => d.add_filter(kind, &[project::EXTENSION]).pick_file(),
                Pick::SaveAs => save(project::EXTENSION, kind),
                Pick::Write(_, ext, kind) => save(ext, kind.text(l)),
                Pick::Image(_) => save("png", S::PngFile.text(l)),
                Pick::Svg(_) => save("svg", S::SvgFile.text(l)),
                Pick::Report => save("html", S::HtmlFile.text(l)),
                Pick::Movie(_, m) => {
                    let kind = match m.film {
                        Film::Gif => S::GifFile,
                        Film::Apng => S::ApngFile,
                        Film::Frames => S::FramesFile,
                    };
                    save(m.film.extension(), kind.text(l))
                }
                Pick::Folder => d.pick_folder(),
                Pick::Data => d
                    .add_filter(S::DataFiles.text(l), &["csv", "tsv", "txt", "json"])
                    .pick_file(),
            };
            path.map(|p| Event::Picked(what, p))
        });
    }

    fn on_event(&mut self, e: Event) {
        let l = self.lang();
        match e {
            Event::Picked(Pick::Open, p) => self.exec(Cmd::OpenPath(p)),
            Event::Picked(Pick::SaveAs, p) => self.save_to(p),
            Event::Picked(Pick::Folder, p) => self.allow_folder(p),
            Event::Picked(Pick::Data, p) => self.import_file(p),
            Event::Data(r) => match *r {
                Ok(i) => self.add_import(i),
                Err(e) => self.error(e.text(l)),
            },
            Event::Picked(Pick::Write(bytes, ..), p) => self.spawn(move || {
                Some(match project::write_atomic(&p, &bytes) {
                    Ok(()) => Event::Exported(p),
                    Err(e) => Event::Failed(e.text(l)),
                })
            }),
            Event::Picked(Pick::Image(shot), p) => {
                let s = self.studio_input();
                self.run_export(p, move |p, ctl| {
                    let wrong = |e| Msg::with(S::DrawFailed, [e]);
                    project::write_with(p, |out| {
                        let (d, q, doc, play, trails) = &s;
                        capture::write_png(d, q, doc, play, trails, &shot, out, ctl).map_err(wrong)
                    })?;
                    Ok(p.to_owned())
                });
            }
            Event::Picked(Pick::Svg(shot), p) => {
                let s = self.studio_input();
                self.run_export(p, move |p, _| {
                    let (d, q, doc, play, trails) = &s;
                    let text = crate::svg::plane(d, q, doc, play, trails, &shot)?;
                    project::write_atomic(p, text.as_bytes())?;
                    Ok(p.to_owned())
                });
            }
            Event::Picked(Pick::Movie(shot, m), p) => {
                let s = self.studio_input();
                self.run_export(p, move |p, ctl| {
                    let (d, q, doc, play, trails) = &s;
                    let made = animate::write(d, q, doc, play, trails, &shot, &m, p, ctl)?;
                    Ok(made.path)
                });
            }
            Event::Picked(Pick::Report, p) => {
                let s = self.studio_input();
                let look = crate::report::Look {
                    lang: l,
                    name: self.name(),
                    size: self.viewer.shot(1.0, false, false, false).size,
                };
                self.run_export(p, move |p, ctl| {
                    let (d, q, doc, play, trails) = &s;
                    let text = crate::report::html(d, q, doc, play, trails, &look, ctl)?;
                    project::write_atomic(p, text.as_bytes())?;
                    Ok(p.to_owned())
                });
            }
            Event::Opened(p, r) => match *r {
                Ok(doc) => {
                    self.settings.remember(&p);
                    if self.load(doc, Some(p)) {
                        let t = self.tf(S::Opened, &[&self.name()]);
                        self.notify(t);
                    }
                }
                Err(e) => {
                    self.settings.recent.retain(|r| *r != p);
                    self.error(e.text(l));
                }
            },
            Event::Saved(id, p, doc) => {
                self.settings.remember(&p);
                let t = self.tf(S::SavedTo, &[&p.display().to_string()]);
                self.hub.with_project(id, |s| {
                    s.mark_saved_as(doc);
                    s.set_file(Some(p));
                });
                self.notify(t);
                if let Some(Dialog::Unsaved(after, true)) = self.dialog.take() {
                    self.resume(after);
                }
            }
            Event::Exported(p) => {
                let t = self.tf(S::ExportedTo, &[&p.display().to_string()]);
                self.notify(t);
            }
            Event::Pixels(i) => {
                self.ctx.copy_image(i);
                self.notify(self.t(S::ImageCopied));
            }
            Event::Mesh(id, r) => {
                if let Some(Dialog::Mesh(d)) = &mut self.dialog {
                    d.receive(id, *r);
                }
            }
            Event::Failed(t) => {
                if let Some(Dialog::Unsaved(_, saving)) = &mut self.dialog {
                    *saving = false;
                }
                self.error(t);
            }
        }
    }

    /// Hay un archivo escribiéndose.
    pub fn exporting(&self) -> bool {
        self.export
            .as_ref()
            .is_some_and(|e| e.alive.strong_count() > 0)
    }

    /// Lo que hace falta para dibujar el proyecto en otro hilo.
    fn studio_input(&self) -> (wgpu::Device, wgpu::Queue, Arc<Document>, Plays, Trails) {
        (
            self.gpu.device.clone(),
            self.gpu.queue.clone(),
            self.doc.clone(),
            self.engine.play.clone(),
            self.engine.trails.clone(),
        )
    }

    /// Escribe un archivo en segundo plano, con su progreso a la vista.
    fn run_export(
        &mut self,
        path: PathBuf,
        job: impl FnOnce(&Path, &Control) -> Result<PathBuf, Msg> + Send + 'static,
    ) {
        if self.exporting() {
            self.error(self.t(S::WhyExporting));
            return;
        }
        let (alive, ctl, l) = (Arc::new(()), Control::default(), self.lang());
        self.export = Some(Export {
            name: path
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
            ctl: ctl.clone(),
            alive: Arc::downgrade(&alive),
        });
        self.spawn(move || {
            let _alive = alive;
            match job(&path, &ctl) {
                Ok(p) => Some(Event::Exported(p)),
                // Quien lo cancela ya lo sabe.
                Err(_) if ctl.is_cancelled() => None,
                Err(e) => Some(Event::Failed(e.text(l))),
            }
        });
    }

    /// Trabajo que dibuja el visor en una imagen.
    pub fn image_job(
        &self,
        shot: crate::capture::Shot,
    ) -> impl FnOnce() -> Result<mathaxis_render::capture::Image, String> + Send + 'static {
        let (d, q) = (self.gpu.device.clone(), self.gpu.queue.clone());
        let (doc, play) = (self.doc.clone(), self.engine.play.clone());
        let trails = self.engine.trails.clone();
        move || crate::capture::shoot_with(&d, &q, &doc, &play, &trails, &shot)
    }

    // --- Acciones ----------------------------------------------------------

    /// Motivo por el que una acción no se puede usar ahora.
    pub fn why(&self, c: &Cmd) -> Option<S> {
        let kind = self.kind();
        match c {
            Cmd::Undo if self.hub.session.lock().can_undo().is_none() => Some(S::NothingToUndo),
            Cmd::Redo if self.hub.session.lock().can_redo().is_none() => Some(S::NothingToRedo),
            Cmd::Cut | Cmd::Copy | Cmd::Duplicate | Cmd::Delete if self.selected.is_none() => {
                Some(S::WhySelect)
            }
            Cmd::Tool(t) => tools::rows(*t, &self.engine.model, &self.doc, self.index()).err(),
            Cmd::Levels => match kind {
                Some(Kind::Surface(s)) if s.form == SurfaceForm::Z => None,
                _ => Some(S::WhySurface),
            },
            Cmd::Trail => match kind {
                Some(Kind::Point(_) | Kind::Geo(_) | Kind::Curve(_)) => None,
                _ => Some(S::WhyTrail),
            },
            Cmd::Join => match kind {
                Some(Kind::Table(_)) => None,
                Some(Kind::Each(k, _)) if matches!(**k, Kind::Point(_)) => None,
                _ => Some(S::WhyJoin),
            },
            Cmd::Residuals => (!kind.is_some_and(is_fit)).then_some(S::WhyFit),
            Cmd::ClearTrails if self.engine.trails.is_empty() => Some(S::WhyNoTrail),
            Cmd::FitRow if self.selected.is_none() => Some(S::WhySelect),
            Cmd::Cut3 if self.doc.view.clip_planes.len() >= MAX_CLIPS => Some(S::WhyClips),
            Cmd::Animate => match kind {
                Some(
                    Kind::Field(_)
                    | Kind::Param(..)
                    | Kind::Ode(_)
                    | Kind::Pde(_)
                    | Kind::Map { .. }
                    | Kind::Sequence(_),
                ) => None,
                Some(Kind::Calc(c)) if matches!(**c, mathaxis_core::Calc::Transform(_)) => None,
                _ => Some(S::WhyAnimate),
            },
            Cmd::Clock | Cmd::Rewind if self.clock().is_none() => Some(S::WhyClock),
            Cmd::Resample if !self.engine.model.sampled => Some(S::WhyRandom),
            // La barra espaciadora también vale para el reloj.
            Cmd::Play if self.system().is_none() && self.clock().is_some() => None,
            Cmd::Play | Cmd::Restart if self.system().is_none() => Some(S::WhySystem),
            Cmd::Play | Cmd::Restart if matches!(self.system(), Some((_, Source::Pde(s))) if s.is_steady()) => {
                Some(S::PdeSteadyStill)
            }
            Cmd::Method(_) => match self.system() {
                Some((_, Source::Ode(_))) => None,
                _ => Some(S::WhyOde),
            },
            Cmd::SimView(v) => match self.system() {
                None => Some(S::WhySystem),
                Some((_, Source::Pde(_))) => Some(S::PdeOwn),
                Some((_, Source::Terms(_))) if *v != SimView::Series => Some(S::WhyTerms),
                Some((_, Source::Map(_)))
                    if matches!(
                        v,
                        SimView::Phase | SimView::Sweep | SimView::Poincare | SimView::Basins
                    ) =>
                {
                    Some(S::WhyOde)
                }
                Some((_, Source::Ode(s))) if *v == SimView::Phase && s.states.len() != 2 => {
                    Some(S::WhyTwoStates)
                }
                Some((_, Source::Ode(s))) if *v == SimView::Poincare && s.states.len() < 2 => {
                    Some(S::WhySection)
                }
                Some((_, Source::Ode(s)))
                    if *v == SimView::Basins && !mathaxis_numeric::basins::suits(&s) =>
                {
                    Some(S::WhyBasins)
                }
                Some((i, _)) if v.is_study() && self.engine.params_of(i).is_empty() => {
                    Some(S::WhyParameter)
                }
                _ => None,
            },
            Cmd::Mesh(_) => self.exportable().is_none().then_some(S::WhyMesh),
            Cmd::Svg if self.doc.view.mode == ViewMode::D3 => Some(S::WhySvg),
            Cmd::Movie if self.movable() == [false; 3] => Some(S::MovieStill),
            Cmd::Data(_) | Cmd::CopyTable => {
                (!crate::bottom::has_table(self)).then_some(S::WhyTable)
            }
            _ => None,
        }
    }

    /// Fila cuya superficie se exporta: la seleccionada o la primera que la tenga.
    pub fn exportable(&self) -> Option<usize> {
        let ok = |i: &usize| {
            self.engine
                .model
                .rows
                .get(*i)
                .is_some_and(|r| crate::engine::exportable(&r.kind).is_some())
        };
        self.index()
            .filter(ok)
            .or_else(|| (0..self.engine.model.rows.len()).find(ok))
    }

    pub fn exec(&mut self, c: Cmd) {
        if let Some(why) = self.why(&c) {
            self.error(self.t(why));
            return;
        }
        // Lo que actúa sobre el proyecto lo pone a la vista.
        if !c.is_general() {
            self.home.open = false;
        }
        match c {
            Cmd::New => {
                if self.load(new_document(), None) {
                    self.focus = self.doc.expressions.first().map(|r| r.id.clone());
                }
            }
            Cmd::Open => self.pick(Pick::Open),
            Cmd::OpenPath(p) => {
                let list = self.hub.projects();
                match list.iter().position(|x| x.file.as_ref() == Some(&p)) {
                    // Ya está abierto: se pasa a él sin perder sus cambios.
                    Some(k) if !list[k].active || list[k].dirty => self.show_tab(k),
                    _ => self.open_path(&p),
                }
            }
            Cmd::CloseTab => {
                let k = self.hub.projects().iter().position(|p| p.active);
                self.close_tab(k.unwrap_or(0));
            }
            Cmd::NextTab => self.turn_tab(1),
            Cmd::PrevTab => self.turn_tab(-1),
            Cmd::Home => self.home.open ^= true,
            Cmd::SaveView => self.save_current_view(),
            Cmd::View(k) => self.go_to_view(k),
            Cmd::Present => self.present(Present::Start),
            Cmd::Save => self.save(),
            Cmd::SaveAs => self.pick(Pick::SaveAs),
            Cmd::Example(id) => {
                if let Some(e) = examples::find(id) {
                    self.load(e.document(self.lang()), None);
                }
            }
            Cmd::Quit => self.ctx.send_viewport_cmd(ViewportCommand::Close),
            Cmd::Undo => {
                let l = self.hub.session.lock().undo();
                if let Some(l) = l {
                    let t = self.tf(S::Undone, &[&l]);
                    self.notify(t);
                }
            }
            Cmd::Redo => {
                let l = self.hub.session.lock().redo();
                if let Some(l) = l {
                    let t = self.tf(S::Redone, &[&l]);
                    self.notify(t);
                }
            }
            Cmd::Cut | Cmd::Copy | Cmd::Paste if self.is_typing() => {
                if c == Cmd::Paste {
                    self.ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
                } else {
                    self.inject.push(if c == Cmd::Cut {
                        egui::Event::Cut
                    } else {
                        egui::Event::Copy
                    });
                }
            }
            Cmd::Cut | Cmd::Copy => {
                if let Some(r) = self.index().map(|i| self.doc.expressions[i].clone()) {
                    let text = match r.data {
                        Some(_) => crate::bottom::table(self).map(|t| t.to_tsv()),
                        None => Some(r.input),
                    };
                    self.ctx.copy_text(text.unwrap_or_default());
                    if c == Cmd::Cut {
                        self.exec(Cmd::Delete);
                    }
                }
            }
            Cmd::Paste => self.ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
            Cmd::Duplicate => {
                if let Some(id) = self.selected.clone() {
                    let ids = self.run(Command::Duplicate { id }, S::Duplicate);
                    self.selected = ids.first().cloned().or(self.selected.take());
                }
            }
            Cmd::Delete => {
                if let Some(id) = self.selected.clone() {
                    self.remove(&id);
                }
            }
            Cmd::Settings => self.dialog = Some(Dialog::Settings),
            Cmd::Rows => self.settings.rows ^= true,
            Cmd::Inspector => self.settings.inspector ^= true,
            Cmd::Bottom => self.settings.bottom ^= true,
            Cmd::BottomTab(t) => {
                self.settings.bottom = !(self.settings.bottom && self.bottom == t);
                self.bottom = t;
            }
            Cmd::Ribbon => self.settings.ribbon ^= true,
            Cmd::Mode(m) => self.view(|v| v.mode = m),
            Cmd::Theme => {
                self.settings.dark ^= true;
                self.apply_look();
            }
            Cmd::Language => {
                self.settings.lang = match self.settings.lang {
                    Lang::Es => Lang::En,
                    Lang::En => Lang::Es,
                };
            }
            Cmd::ZoomIn | Cmd::ZoomOut | Cmd::ZoomReset => {
                let s = self.settings.scale;
                self.settings.scale = match c {
                    Cmd::ZoomIn => (s + 0.1).min(2.0),
                    Cmd::ZoomOut => (s - 0.1).max(0.7),
                    _ => 1.0,
                };
                self.ctx.set_zoom_factor(self.settings.scale);
            }
            Cmd::FullScreen => {
                let on = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!on));
            }
            Cmd::Syntax => self.dialog = Some(Dialog::Syntax(String::new())),
            Cmd::Shortcuts => self.dialog = Some(Dialog::Shortcuts),
            Cmd::Mcp => self.dialog = Some(Dialog::mcp(&self.mcp)),
            Cmd::About => self.dialog = Some(Dialog::About(false)),
            Cmd::Palette => self.palette.toggle(),
            Cmd::NewRow => self.new_row(RowType::Expression, ""),
            Cmd::Note => self.new_row(RowType::Note, ""),
            Cmd::Folder => self.new_row(RowType::Folder, self.t(S::FolderRow)),
            Cmd::Table => {
                let doc = self.doc.clone();
                let names = mathaxis_core::data::default_names(2, &|n| doc.is_taken(n));
                let cols = names
                    .into_iter()
                    .map(|n| mathaxis_core::data::Column::new(n, Vec::new()));
                if let Ok(t) = mathaxis_core::data::DataTable::new(cols.collect()) {
                    self.add_table(t);
                    self.focus = self.selected.clone();
                }
            }
            Cmd::ImportData => self.pick(Pick::Data),
            Cmd::PasteData => {
                self.editing = None;
                self.ctx.memory_mut(egui::Memory::stop_text_input);
                self.paste_table = true;
                self.ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
            }
            Cmd::Join | Cmd::Residuals => {
                if let Some(id) = self.selected.clone() {
                    self.style(&id, |s| {
                        if c == Cmd::Join {
                            s.join ^= true;
                        } else {
                            s.residuals ^= true;
                        }
                    });
                }
            }
            Cmd::Point | Cmd::Vector | Cmd::Plane | Cmd::Field | Cmd::Matrix | Cmd::Column => {
                let text = self.template(&c);
                let ids = self.insert(vec![text], S::AddRow);
                self.selected = ids.first().cloned().or(self.selected.take());
            }
            Cmd::Coords(k) => self.view(|v| v.coords = k),
            Cmd::Fit => self.viewer.fit = true,
            Cmd::FitRow => {
                self.viewer.fit = true;
                self.viewer.only = self.selected.clone();
            }
            Cmd::Space(m) => {
                let fit = m == SpaceMode::Box && self.doc.view.space != m;
                self.view(|v| v.space = m);
                // Una caja nueva se ajusta a lo que hay.
                self.viewer.fit |= fit;
            }
            Cmd::Enlarge => {
                let doc = self.doc.clone();
                if let Some(b) = self.engine.overflow(&doc) {
                    self.view(|v| v.bounds = b);
                }
            }
            Cmd::Side(s) => self.look_from(s),
            Cmd::Levels => {
                if let Some(id) = self.selected.clone() {
                    self.style(&id, |s| s.contours ^= true);
                }
            }
            Cmd::Cut3 => {
                self.view(|v| {
                    let k = v.clip_planes.len();
                    let mut normal = [0.0; 3];
                    normal[[1, 0, 2][k.min(2)]] = 1.0;
                    v.clip_planes.push(ClipPlane {
                        enabled: true,
                        normal,
                        offset: 0.0,
                    });
                    if v.mode == ViewMode::D2 {
                        v.mode = ViewMode::D3;
                    }
                });
                self.settings.inspector = true;
                self.tab = InspectorTab::View;
            }
            Cmd::Slice => self.toggle_slice(),
            Cmd::Animate => self.animate(),
            Cmd::Tool(t) => match tools::rows(t, &self.engine.model, &self.doc, self.index()) {
                Ok(rows) => {
                    // Un número de términos avanza de uno en uno.
                    let after = tools::counter(t, &rows).map(|(name, max)| Command::SetParam {
                        name,
                        patch: mathaxis_core::document::ParamPatch {
                            min: Some(1.0),
                            max: Some(max),
                            step: Some(1.0),
                            ..Default::default()
                        },
                    });
                    let ids = self.insert_around(
                        Vec::new(),
                        rows,
                        after.into_iter().collect(),
                        actions::tool_label(t),
                    );
                    // Los residuos se piden sobre el propio ajuste.
                    if matches!(t, tools::Tool::Fit(_)) {
                        self.selected = ids.last().cloned().or(self.selected.take());
                    }
                }
                Err(why) => self.error(self.t(why)),
            },
            Cmd::Make(m) => self.start_make(m),
            Cmd::Snap => self.settings.snap ^= true,
            Cmd::Trail => {
                if let Some(id) = self.selected.clone() {
                    self.style(&id, |s| s.trail ^= true);
                }
            }
            Cmd::ClearTrails => self.engine.trails.clear(),
            Cmd::Ode => {
                let ids = self.insert(
                    vec![
                        "x' = y".into(),
                        "y' = -x".into(),
                        "x(0) = 1".into(),
                        "y(0) = 0".into(),
                    ],
                    S::OdeSystem,
                );
                self.after_system(ids);
            }
            Cmd::Pde => {
                let rows = [
                    "pde: u_t = 0.1 u_xx, x = 0..1, t = 0..2",
                    "u(x, 0) = sin(pi x)",
                    "u(0, t) = 0",
                    "u(1, t) = 0",
                ];
                let ids = self.insert(rows.map(String::from).into(), S::PdeLabel);
                self.after_system(ids);
            }
            Cmd::Fractal(f) => {
                let row = match f {
                    FractalSet::Mandelbrot => "complex: mandelbrot(z^2 + c)",
                    FractalSet::Julia => "complex: julia(z^2 - 0.8 + 0.156i)",
                    FractalSet::Newton => "complex: newton(z^3 - 1)",
                };
                let ids = self.insert(vec![row.into()], Cmd::Fractal(f).label());
                self.after_system(ids);
            }
            Cmd::Map => {
                let ids = self.insert(
                    vec!["map: x -> r x (1 - x)".into(), "x(0) = 0.4".into()],
                    S::MapSystem,
                );
                self.after_system(ids);
            }
            Cmd::Family => {
                self.insert(vec!["y = sin(k x)/k for k = 1...4".into()], S::FamilyRow);
            }
            Cmd::Sequence => {
                let rows = ["a_0 = 1", "a_{n+1} = 0.5 a_n + 1"].map(String::from);
                self.insert(rows.into(), S::SequenceRow);
            }
            Cmd::Complex => {
                let row = "complex: w = (z^2 - 1)/(z^2 + 1)";
                self.insert(vec![row.into()], S::ComplexFunction);
            }
            Cmd::Preset(id) => {
                if let Some(p) = presets::find(id) {
                    let mut list: Vec<Command> =
                        self.take_blank(self.blank_row()).into_iter().collect();
                    list.push(p.commands(&self.doc));
                    let ids = self.run(Command::Batch(list), p.name);
                    self.selected = ids.first().cloned();
                    self.engine.play.remove(p.system);
                    // La vista ya es la que pide el sistema.
                    self.refresh();
                    self.drawables = self.count_drawables();
                }
            }
            Cmd::Method(m) => {
                if let Some((_, s)) = self.system() {
                    self.simulate(&s.key(), |s| s.method = m);
                }
            }
            Cmd::Play if self.system().is_none() => self.toggle_param("t"),
            Cmd::Play => self.toggle_play(),
            Cmd::Clock => self.toggle_param("t"),
            Cmd::Rewind => self.rewind(),
            Cmd::Angles => {
                use mathaxis_core::document::AngleUnit::*;
                let unit = if self.doc.angles.is_radians() {
                    Degrees
                } else {
                    Radians
                };
                self.run(Command::SetAngles(unit), S::ToggleAngles);
            }
            Cmd::Resample => {
                let next = self.doc.seed.wrapping_add(1);
                self.run(Command::SetSeed(next), S::NewSample);
            }
            Cmd::Restart => {
                if let Some((_, s)) = self.system() {
                    let key = s.key();
                    let from = self.engine.span(&key).map_or(0.0, |s| s.0);
                    let playing = self.engine.play.get(&key).is_some_and(|p| p.playing);
                    self.engine.play.insert(
                        key,
                        Play {
                            time: from,
                            playing,
                        },
                    );
                }
            }
            Cmd::SimView(v) => self.sim_view(v),
            Cmd::Mesh(f) => {
                if let Some(i) = self.exportable() {
                    let id = |i: usize| self.doc.expressions[i].id.clone();
                    let all = export::visible(&self.doc, &self.engine.model);
                    let d = export::MeshDraft::new(id(i), all.into_iter().map(id).collect(), f);
                    self.dialog = Some(Dialog::Mesh(Box::new(d)));
                }
            }
            Cmd::Image | Cmd::Svg => {
                self.dialog = Some(Dialog::Image(ImageDraft::new(c == Cmd::Svg)));
            }
            Cmd::Movie => self.dialog = Some(Dialog::Movie(Box::new(self.movie_draft()))),
            Cmd::Report => self.pick(Pick::Report),
            Cmd::CopyImage => {
                let job = self.image_job(self.viewer.shot(2.0, self.settings.dark, false, false));
                self.spawn(move || {
                    Some(match job() {
                        Ok(i) => Event::Pixels(egui::ColorImage::from_rgba_unmultiplied(
                            [i.width as usize, i.height as usize],
                            &i.rgba,
                        )),
                        Err(e) => Event::Failed(e),
                    })
                });
            }
            Cmd::Data(f) => crate::bottom::export(self, f),
            Cmd::CopyTable => {
                if let Some(t) = crate::bottom::table(self) {
                    self.ctx.copy_text(t.to_tsv());
                    self.notify(self.t(S::TableCopied));
                }
            }
            Cmd::Go(id) => {
                self.settings.rows = true;
                self.selected = Some(id.clone());
                self.focus = Some(id);
            }
        }
    }

    /// Texto inicial de los objetos que inserta la cinta.
    fn template(&self, c: &Cmd) -> String {
        let flat = self.doc.view.mode == ViewMode::D2;
        let m = &self.engine.model;
        let free = |names: &[&str]| {
            names
                .iter()
                .find(|n| !m.is_defined(n))
                .map_or_else(String::new, |n| format!("{n} = "))
        };
        let f = ["F", "G", "H", "E"]
            .into_iter()
            .find(|n| !m.is_defined(n))
            .unwrap_or("F_1");
        match (c, flat) {
            (Cmd::Point, true) => free(&["P", "Q", "R", "S"]) + "(1, 2)",
            (Cmd::Point, false) => free(&["P", "Q", "R", "S"]) + "(1, 2, 3)",
            (Cmd::Vector, true) => "vector((0, 0), (2, 1))".into(),
            (Cmd::Vector, false) => "vector((0, 0, 0), (1, 2, 3))".into(),
            (Cmd::Plane, _) => "plane((0, 0, 0), (1, 1, 2))".into(),
            (Cmd::Field, true) => format!("{f}(x, y) = (-y, x)"),
            (Cmd::Field, false) => format!("{f}(x, y, z) = (-y, x, 0.2)"),
            (Cmd::Matrix, _) => free(&["A", "B", "C", "D", "M"]) + "[[2, 1], [1, 3]]",
            _ => free(&["b", "c", "d", "w"]) + "[1, 2]",
        }
    }

    pub fn remove(&mut self, id: &str) {
        let next = self.doc.index(id).ok().and_then(|i| {
            let e = &self.doc.expressions;
            e.get(i + 1).or(if i > 0 { e.get(i - 1) } else { None })
        });
        let next = next.map(|r| r.id.clone());
        self.run(
            Command::Remove {
                ids: vec![id.to_owned()],
            },
            S::Delete,
        );
        if self.selected.as_deref() == Some(id) {
            self.selected = next;
        }
        self.editors.remove(id);
        self.shown.remove(id);
        if self.editing.as_deref() == Some(id) {
            self.editing = None;
        }
    }

    fn after_system(&mut self, ids: Vec<String>) {
        if let Some(id) = ids.first() {
            self.selected = Some(id.clone());
            self.viewer.fit = true;
        }
    }

    /// Anima lo seleccionado: el flujo de un campo, un parámetro, un sistema o
    /// una transformación.
    fn animate(&mut self) {
        let (Some(i), Some(kind)) = (self.index(), self.kind().cloned()) else {
            return;
        };
        let id = self.doc.expressions[i].id.clone();
        match kind {
            Kind::Field(_) => self.style(&id, |s| s.flow ^= true),
            Kind::Param(name, _) => self.toggle_param(&name),
            Kind::Ode(_) | Kind::Pde(_) | Kind::Map { .. } | Kind::Sequence(_) => {
                self.toggle_play()
            }
            Kind::Calc(_) => self.viewer.morph = Some((id, 0.0)),
            _ => {}
        }
    }

    /// Parámetro `t` cuando es el reloj del proyecto y alguna fila lo usa.
    pub fn clock(&self) -> Option<&mathaxis_core::document::Param> {
        let p = self.doc.param("t")?;
        let used = |r: &mathaxis_core::model::RowModel| r.uses.iter().any(|u| **u == *"t");
        (p.animation == Animation::Clock && self.engine.model.rows.iter().any(used)).then_some(p)
    }

    /// Lleva el reloj a su principio sin pararlo.
    fn rewind(&mut self) {
        let on = self.hub.animated.lock().contains_key("t");
        self.hub.set_animated("t", false);
        let Some(p) = self.doc.param("t") else { return };
        let value = Some(p.min);
        self.set_param(
            "t",
            mathaxis_core::document::ParamPatch {
                value,
                ..Default::default()
            },
        );
        self.hub.set_animated("t", on);
        self.ctx.request_repaint();
    }

    pub fn toggle_param(&mut self, name: &str) {
        let on = self.hub.animated.lock().contains_key(name);
        self.hub.set_animated(name, !on);
        self.ctx.request_repaint();
    }

    fn toggle_play(&mut self) {
        let Some((_, s)) = self.system() else { return };
        let key = s.key();
        let sim = self.doc.simulation(&key);
        if !sim.view.moves() && !s.is_pde() {
            self.sim_view(if matches!(s, Source::Terms(_)) {
                SimView::Series
            } else {
                SimView::Trajectory
            });
        }
        let (from, to) = self.engine.span(&key).unwrap_or((0.0, sim.duration));
        let p = self.engine.play.entry(key).or_insert(Play {
            time: from,
            playing: false,
        });
        p.playing ^= true;
        if p.playing && p.time >= to {
            p.time = from;
        }
        self.ctx.request_repaint();
    }

    pub fn sim_view(&mut self, v: SimView) {
        let Some((i, src)) = self.system() else {
            return;
        };
        let params = self.engine.params_of(i);
        let doc = self.doc.clone();
        let map = src.is_map();
        let section = match &src {
            Source::Ode(o) if v == SimView::Poincare => {
                let r = self.engine.solution(&src.key());
                let r = r.and_then(|r| r.as_ref().as_ref().ok());
                let old = doc.simulation(&src.key()).view != SimView::Poincare;
                Some(crate::dynamics::suggest_section(
                    o,
                    r.filter(|_| old).map_or(&[][..], |r| &r.tracks[..]),
                ))
            }
            _ => None,
        };
        self.simulate(&src.key(), |s| {
            s.view = v;
            if let Some(x) = section.filter(|_| s.poincare.expr.trim().is_empty()) {
                (s.poincare.expr, s.poincare.direction) = x;
            }
            if !v.is_study() {
                return;
            }
            // Primer estudio: el primer parámetro en todo su intervalo.
            if !params.contains(&s.study.param) {
                if let Some(p) = params.first().and_then(|n| doc.param(n)) {
                    s.study.param.clone_from(&p.name);
                    (s.study.from, s.study.to) = (p.min, p.max);
                    s.study.transient = if map { 400.0 } else { 60.0 };
                    s.study.keep = if map { 200 } else { 60 };
                    s.study.count = if map { 1000 } else { 240 };
                }
            }
            // Un barrido dibuja trayectorias enteras: con pocas ya se lee.
            if v == SimView::Sweep {
                s.study.count = s.study.count.min(24);
            } else if s.study.count <= crate::dynamics::MAX_TRACKS {
                s.study.count = if map { 1000 } else { 240 };
            }
        });
        if v.is_study() && v != SimView::Sweep || matches!(v, SimView::Poincare | SimView::Basins) {
            self.settings.inspector = true;
            self.tab = InspectorTab::Analysis;
        }
        // La trayectoria de tres estados se ve en el espacio; el resto, en el plano.
        let solid = v == SimView::Trajectory || v == SimView::Sweep;
        let mode = self.doc.view.mode;
        let want = match (solid && src.states().len() >= 3, mode) {
            (_, ViewMode::Split) => ViewMode::Split,
            (true, _) => ViewMode::D3,
            (false, _) => ViewMode::D2,
        };
        if want != mode {
            self.view(|v| v.mode = want);
        }
        self.viewer.fit = true;
    }

    fn look_from(&mut self, s: Side) {
        let (yaw, pitch) = match s {
            Side::Iso => (-52.0, 27.0),
            Side::Xy => (-90.0, 90.0),
            Side::Xz => (-90.0, 0.0),
            Side::Yz => (0.0, 0.0),
        };
        self.viewer.turn = Some((yaw, pitch));
        self.ctx.request_repaint();
    }

    // --- Fotograma ---------------------------------------------------------

    /// Hay un campo de texto o una fórmula con el cursor.
    pub fn is_typing(&self) -> bool {
        // Al pasar de una fila a otra hay un fotograma sin foco.
        self.editing.is_some() || self.focus.is_some() || self.ctx.text_edit_focused()
    }

    fn shortcuts(&mut self) {
        if self.paste_table {
            let mut text = None;
            self.ctx.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Paste(t) => {
                        text = Some(t.clone());
                        false
                    }
                    _ => true,
                });
            });
            if let Some(t) = text {
                self.paste_table = false;
                match mathaxis_core::data::read(&t) {
                    Ok(i) => self.add_import(i),
                    Err(e) => self.error(e.text(self.lang())),
                }
            }
        }
        if self.show.is_some() {
            return;
        }
        let modal = self.dialog.is_some();
        let text = self.ctx.text_edit_focused();
        if !modal && !text && self.editing.is_some() {
            self.paste_over_formula();
        }
        for (k, cmd) in actions::global() {
            // En un campo de texto normal, deshacer y duplicar son del campo.
            if text && matches!(cmd, Cmd::Undo | Cmd::Redo | Cmd::Duplicate) {
                continue;
            }
            if self.ctx.input_mut(|i| i.consume_shortcut(&k)) && !modal {
                self.exec(cmd);
            }
        }
        if modal || self.palette.open || self.home.open || self.is_typing() {
            return;
        }
        for (k, cmd) in actions::viewer() {
            if self.ctx.input_mut(|i| i.consume_shortcut(&k)) && self.why(&cmd).is_none() {
                self.exec(cmd);
            }
        }
        let clipboard: Vec<egui::Event> = self.ctx.input(|i| {
            i.events
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
                    )
                })
                .cloned()
                .collect()
        });
        for e in clipboard {
            match e {
                egui::Event::Paste(t) => {
                    if let Some(i) = crate::sheet::looks_like_table(&t) {
                        self.add_import(i);
                        continue;
                    }
                    let rows = crate::formula::widget::lines(&t);
                    if !rows.is_empty() {
                        self.insert(rows, S::Paste);
                    }
                }
                e if self.selected.is_some() => self.exec(if e == egui::Event::Cut {
                    Cmd::Cut
                } else {
                    Cmd::Copy
                }),
                _ => {}
            }
        }
    }

    /// Con el cursor en una fórmula, un bloque de celdas sigue siendo una tabla:
    /// leído como texto, `1` y `2` en dos columnas darían `12`. Sin tabuladores
    /// solo se toma así en una fila vacía.
    fn paste_over_formula(&mut self) {
        let blank = self.blank_row().map(|i| &self.doc.expressions[i].id);
        let blank = blank == self.editing.as_ref();
        let mut found = None;
        self.ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Paste(t) if blank || t.contains('\t') => {
                    let table = crate::sheet::looks_like_table(t);
                    let taken = table.is_some();
                    found = table.or(found.take());
                    !taken
                }
                _ => true,
            });
        });
        if let Some(i) = found {
            self.add_import(i);
        }
    }

    fn count_drawables(&self) -> (usize, Option<String>, ViewMode) {
        let m = &self.engine.model;
        let first = m.drawable().next().map(|r| r.id.clone());
        (m.drawable().count(), first, m.natural_mode(&self.doc))
    }

    /// La vista ya es la que corresponde a los objetos que hay.
    pub fn has_followed(&self) -> bool {
        self.drawables == self.count_drawables()
    }

    /// Al dibujar el primer objeto se pasa a la vista que le corresponde. Si es
    /// un sistema y gana una tercera ecuación, la vista también lo sigue.
    fn follow_dimension(&mut self) {
        if self.show.is_some() {
            return;
        }
        let n = self.count_drawables();
        let old = &self.drawables;
        let first = old.0 == 0 && n.0 > 0;
        let grown = n.1.is_some() && n.1 == old.1 && self.doc.view.mode == old.2;
        if (first || grown) && self.doc.view.mode != ViewMode::Split {
            let mode = n.2;
            if self.doc.view.mode != mode {
                self.navigate(|v| v.mode = mode);
                self.refresh();
            }
        }
        // Un fractal cabe en unas pocas unidades: la vista inicial lo deja pequeño.
        let m = &self.engine.model;
        if first
            && m.drawable()
                .any(|r| matches!(r.kind, Kind::Fractal(_) | Kind::Pde(_)))
        {
            self.viewer.fit = true;
        }
        self.drawables = n;
    }

    fn tick(&mut self) {
        self.engine.begin_frame();
        let ctx = self.ctx.clone();
        let dt = ctx.input(|i| i.unstable_dt);
        if dt < 0.25 {
            self.frame_ms += (dt * 1000.0 - self.frame_ms) * 0.08;
        }
        let dt = f64::from(dt.min(0.1));
        while let Ok(e) = self.events.try_recv() {
            self.on_event(e);
        }
        // Soltar el ratón o dejar de escribir cierra el paso de deshacer.
        if ctx.input(|i| i.pointer.any_released()) {
            self.seal();
        }
        if let Some(t) = self.typed {
            if t.elapsed() >= PAUSE {
                self.seal();
                self.typed = None;
            } else {
                ctx.request_repaint_after(PAUSE - t.elapsed());
            }
        }
        if self.hub.animate(dt) {
            ctx.request_repaint();
        }
        self.refresh();
        self.attend();
        self.tidy_home();
        self.advance_show();
        self.refresh();
        self.follow_dimension();
        self.shortcuts();
        self.advance(dt);
        self.refresh();

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            self.drop_file(f.path().to_owned());
        }
        let live: HashSet<&str> = self.doc.expressions.iter().map(|r| r.id.as_str()).collect();
        self.editors.retain(|k, _| live.contains(k.as_str()));
        self.shown
            .retain(|k, _| k.starts_with('|') || live.contains(k.as_str()));
        self.notices.retain(|n| n.at.elapsed() < NOTICE);
        if !self.notices.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
        if self.engine.busy() > 0 || self.exporting() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.memory.0.elapsed() > Duration::from_secs(1) || self.memory.1 == 0 {
            let used = memory_stats::memory_stats().map_or(0, |m| m.physical_mem);
            // En reposo no se redibuja: se vuelve a mirar hasta que se estabiliza,
            // para no dejar a la vista una cifra antigua.
            if used.abs_diff(self.memory.1) > 2 << 20 {
                ctx.request_repaint_after(Duration::from_millis(1500));
            }
            self.memory = (Instant::now(), used);
        }
        if self.settings != self.saved_settings && !self.quiet {
            if let Err(e) = self.settings.save() {
                let t = self.tf(S::SettingsNotSaved, &[&e.to_string()]);
                self.error(t);
            }
            self.saved_settings = self.settings.clone();
        }
        if self.settings.autosave {
            if let Some(wait) = self.safety.as_mut().and_then(|s| s.tick(&self.hub)) {
                ctx.request_repaint_after(wait);
            }
        }
        let title = self.title();
        // Enviar una orden pide otro fotograma: solo cuando cambia.
        if title != self.shown_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.shown_title = title;
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && self.hub.projects().iter().any(|p| p.dirty)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.leaving.clear();
            self.leave();
        }
    }

    /// Avanza las simulaciones, el flujo de los campos y las transformaciones.
    fn advance(&mut self, dt: f64) {
        let mut busy = false;
        let keys: Vec<String> = self.engine.play.keys().cloned().collect();
        for k in keys {
            let span = self.engine.span(&k);
            let speed = self.doc.simulation(&k).speed * self.engine.pace(&k);
            let Some(p) = self.engine.play.get_mut(&k) else {
                continue;
            };
            let Some((from, to)) = span.filter(|_| p.playing) else {
                continue;
            };
            p.time = (p.time + dt * speed).max(from);
            if p.time >= to {
                p.time = to;
                p.playing = false;
            }
            busy = true;
        }
        if let Some((id, mut at)) = self.viewer.morph.take() {
            at = (at + dt as f32 / 3.0).min(1.0);
            // Suavizado al empezar y al terminar.
            let s = at * at * (3.0 - 2.0 * at);
            let ok = self.doc.row(&id).is_ok();
            if ok {
                self.hub.session.lock().transient(|d| {
                    if let Some(r) = d.expressions.iter_mut().find(|r| r.id == id) {
                        r.style.progress = s;
                    }
                });
                if at < 1.0 {
                    self.viewer.morph = Some((id, at));
                }
                busy = true;
            }
        }
        if busy {
            self.ctx.request_repaint();
        }
    }

    /// Abre un proyecto o añade los datos de un archivo que se suelta.
    fn drop_file(&mut self, p: PathBuf) {
        let kind = p.extension().map(|e| e.to_string_lossy().to_lowercase());
        match kind.as_deref() {
            Some(project::EXTENSION) => self.exec(Cmd::OpenPath(p)),
            Some("csv" | "tsv" | "txt" | "json") => {
                self.home.open = false;
                self.import_file(p);
            }
            _ => {
                let name = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy();
                let t = self.tf(S::BadDrop, &[&name]);
                self.error(t);
            }
        }
    }

    pub fn parse_ctx(&self) -> ParseCtx {
        self.engine.model.ctx.clone()
    }

    pub fn animation_name(&self, a: Animation) -> &'static str {
        self.t(match a {
            Animation::Loop => S::AnimLoop,
            Animation::Bounce => S::AnimBounce,
            Animation::Once => S::AnimOnce,
            Animation::Clock => S::AnimClock,
        })
    }

    pub fn coords_name(&self, c: Coords) -> &'static str {
        self.t(Cmd::Coords(c).label())
    }
}

/// Proyecto nuevo con una fila vacía.
pub fn new_document() -> Document {
    let mut s = Session::default();
    // Añadir una fila vacía a un documento nuevo no puede fallar.
    let _ = s.execute(Command::add(""), "");
    (**s.doc()).clone()
}

/// Nombre de archivo válido en Windows a partir del nombre del proyecto.
pub fn file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_end_matches('.');
    if s.is_empty() {
        "mathaxis".into()
    } else {
        s.into()
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if self.check_device() {
            return;
        }
        self.tick();
        if self.show.is_some() {
            let t = crate::theme::Tokens::of(ui);
            egui::CentralPanel::no_frame()
                .frame(egui::Frame::new().fill(t.canvas))
                .show(ui, |ui| self.viewer(ui));
            self.show_notices();
            return;
        }
        self.panels(ui);
        self.drop_hint();
        self.show_dialogs();
        self.show_palette();
        self.show_notices();
    }

    fn raw_input_hook(&mut self, _: &Context, input: &mut egui::RawInput) {
        input.events.splice(0..0, self.inject.drain(..));
        // `Intro` cambia de campo y `Ctrl+K` abre la búsqueda: lo que se teclea
        // detrás es para el campo nuevo, aunque llegue en el mismo fotograma.
        let moves = |e: &egui::Event| {
            matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                if *key == egui::Key::Enter
                    || *key == egui::Key::K && modifiers.command)
        };
        if let Some(i) = input.events.iter().position(moves) {
            self.inject = input.events.split_off(i + 1);
            if !self.inject.is_empty() {
                self.ctx.request_repaint();
            }
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        crate::theme::Tokens::get(self.settings.dark)
            .canvas
            .to_normalized_gamma_f32()
    }

    fn on_exit(&mut self) {
        self.server = None;
        if let Some(s) = &mut self.safety {
            s.finish();
        }
    }
}

/// Fila que ajusta un modelo a unos datos.
pub fn is_fit(k: &Kind) -> bool {
    matches!(k, Kind::Calc(c) if matches!(&**c, mathaxis_core::Calc::Study(s)
        if s.op == mathaxis_core::expr::OpKind::Regression))
}
