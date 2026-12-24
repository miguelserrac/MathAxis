//! Sistemas dinámicos preparados.

use crate::{
    colormap::Colormap,
    document::{
        Bounds, Command, Crossing, Mechanism, ParamPatch, PdeLook, PdeOptions, Plane2, Poincare,
        SimView, Simulation, SpaceMode, Study, ViewMode,
    },
    strings::S,
    Document,
};

pub struct Preset {
    pub id: &'static str,
    pub name: S,
    pub rows: &'static [&'static str],
    /// Nombre, valor, mínimo y máximo.
    params: &'static [(&'static str, f64, f64, f64)],
    pub system: &'static str,
    duration: f64,
    speed: f64,
    view: SimView,
    axes: &'static [usize],
    mechanism: Mechanism,
    /// Sección de Poincaré.
    section: Option<(&'static str, Crossing)>,
    mode: ViewMode,
    bounds: Option<[[f64; 2]; 3]>,
    /// Centro, ancho y escala vertical del plano.
    plane: ([f64; 2], f64, f64),
    /// Dibujo de una EDP y cuál de sus incógnitas.
    look: PdeLook,
    shown: usize,
    map: Colormap,
}

const BASE: Preset = Preset {
    id: "",
    name: S::SysHarmonic,
    rows: &[],
    params: &[],
    system: "x",
    duration: 40.0,
    speed: 1.0,
    view: SimView::Phase,
    axes: &[],
    mechanism: Mechanism::None,
    section: None,
    mode: ViewMode::D2,
    bounds: None,
    plane: ([0.0, 0.0], 10.0, 1.0),
    look: PdeLook::Profile,
    shown: 0,
    map: Colormap::Ember,
};

const PDE: Preset = Preset {
    system: "pde u",
    view: SimView::Trajectory,
    plane: ([0.5, 0.5], 1.6, 1.0),
    ..BASE
};

pub const ALL: &[Preset] = &[
    Preset {
        id: "lorenz",
        name: S::SysLorenz,
        rows: &[
            "x' = σ (y - x)",
            "y' = x (ρ - z) - y",
            "z' = x y - β z",
            "x(0) = 1",
            "y(0) = 1",
            "z(0) = 1",
        ],
        params: &[
            ("σ", 10.0, 0.0, 20.0),
            ("ρ", 28.0, 0.0, 60.0),
            ("β", 8.0 / 3.0, 0.0, 8.0),
        ],
        system: "x,y,z",
        duration: 50.0,
        speed: 2.0,
        view: SimView::Trajectory,
        mode: ViewMode::D3,
        bounds: Some([[-22.0, 22.0], [-28.0, 28.0], [0.0, 50.0]]),
        plane: ([0.0, 12.0], 60.0, 1.0),
        ..BASE
    },
    Preset {
        id: "rossler",
        name: S::SysRossler,
        rows: &[
            "x' = -y - z",
            "y' = x + a y",
            "z' = b + z (x - c)",
            "x(0) = 1",
            "y(0) = 1",
            "z(0) = 0",
        ],
        params: &[("a", 0.2, 0.0, 0.5), ("b", 0.2, 0.0, 2.0), ("c", 5.7, 1.0, 18.0)],
        system: "x,y,z",
        duration: 200.0,
        speed: 6.0,
        view: SimView::Trajectory,
        mode: ViewMode::D3,
        bounds: Some([[-12.0, 14.0], [-13.0, 11.0], [0.0, 26.0]]),
        plane: ([0.0, 0.0], 34.0, 1.0),
        ..BASE
    },
    Preset {
        id: "van-der-pol",
        name: S::SysVanDerPol,
        rows: &["x' = y", "y' = μ (1 - x^2) y - x", "x(0) = 0.5", "y(0) = 0"],
        params: &[("μ", 1.5, 0.0, 6.0)],
        system: "x,y",
        plane: ([0.0, 0.0], 11.0, 1.0),
        ..BASE
    },
    Preset {
        id: "lotka-volterra",
        name: S::SysLotkaVolterra,
        rows: &["x' = a x - b x y", "y' = d x y - c y", "x(0) = 2", "y(0) = 1"],
        params: &[
            ("a", 1.1, 0.0, 3.0),
            ("b", 0.4, 0.0, 2.0),
            ("c", 0.4, 0.0, 2.0),
            ("d", 0.1, 0.0, 1.0),
        ],
        system: "x,y",
        duration: 60.0,
        speed: 2.0,
        plane: ([9.0, 4.0], 22.0, 0.75),
        ..BASE
    },
    Preset {
        id: "pendulum",
        name: S::SysPendulum,
        rows: &["θ'' = -(g/L) sin(θ)", "θ(0) = 1", "θ'(0) = 0"],
        params: &[("g", 9.81, 0.0, 20.0), ("L", 1.0, 0.2, 4.0)],
        system: "θ",
        duration: 30.0,
        plane: ([0.0, 0.0], 14.0, 1.4),
        ..BASE
    },
    Preset {
        id: "driven-pendulum",
        name: S::SysDrivenPendulum,
        rows: &["θ'' = -(g/L) sin(θ) - k θ' + F cos(ω t)", "θ(0) = 1", "θ'(0) = 0"],
        params: &[
            ("g", 9.81, 0.0, 20.0),
            ("L", 9.81, 0.2, 20.0),
            ("k", 0.5, 0.0, 3.0),
            ("F", 1.15, 0.0, 3.0),
            ("ω", 2.0 / 3.0, 0.0, 4.0),
        ],
        system: "θ",
        duration: 120.0,
        speed: 4.0,
        view: SimView::Series,
        plane: ([60.0, 0.0], 130.0, 0.25),
        ..BASE
    },
    Preset {
        id: "duffing",
        name: S::SysDuffing,
        rows: &[
            "x'' = x - x^3 - δ x' + F cos(ω t)",
            "x(0) = 1",
            "x'(0) = 0",
        ],
        params: &[
            ("δ", 0.3, 0.0, 1.0),
            ("F", 0.5, 0.0, 1.0),
            ("ω", 1.2, 0.1, 3.0),
        ],
        duration: 200.0,
        speed: 4.0,
        view: SimView::Poincare,
        // Una vez por periodo de la fuerza.
        section: Some(("sin(ω t / 2)", Crossing::Both)),
        plane: ([0.0, 0.1], 4.4, 0.8),
        ..BASE
    },
    Preset {
        id: "robertson",
        name: S::SysRobertson,
        rows: &[
            "x' = -0.04 x + 10^4 y z",
            "y' = 0.04 x - 10^4 y z - 3*10^7 y^2",
            "z' = 3*10^7 y^2",
            "x(0) = 1",
            "y(0) = 0",
            "z(0) = 0",
        ],
        system: "x,y,z",
        duration: 40.0,
        speed: 4.0,
        view: SimView::Series,
        plane: ([20.0, 0.5], 46.0, 0.045),
        ..BASE
    },
    Preset {
        id: "relaxation",
        name: S::SysRelaxation,
        rows: &["x' = μ (x - x^3/3 - y)", "y' = x/μ", "x(0) = 2", "y(0) = 0"],
        params: &[("μ", 100.0, 1.0, 1000.0)],
        system: "x,y",
        duration: 400.0,
        speed: 20.0,
        view: SimView::Series,
        plane: ([200.0, 0.0], 440.0, 0.018),
        ..BASE
    },
    Preset {
        id: "double-pendulum",
        name: S::SysDoublePendulum,
        rows: &[
            "θ'' = (-g (2 m_1 + m_2) sin(θ) - m_2 g sin(θ - 2 φ) - 2 sin(θ - φ) m_2 (φ'^2 L_2 + θ'^2 L_1 cos(θ - φ))) / (L_1 (2 m_1 + m_2 - m_2 cos(2 θ - 2 φ)))",
            "φ'' = (2 sin(θ - φ) (θ'^2 L_1 (m_1 + m_2) + g (m_1 + m_2) cos(θ) + φ'^2 L_2 m_2 cos(θ - φ))) / (L_2 (2 m_1 + m_2 - m_2 cos(2 θ - 2 φ)))",
            "θ(0) = 2",
            "φ(0) = 2.5",
            "θ'(0) = 0",
            "φ'(0) = 0",
        ],
        params: &[
            ("g", 9.81, 0.0, 20.0),
            ("m_{1}", 1.0, 0.1, 5.0),
            ("m_{2}", 1.0, 0.1, 5.0),
            ("L_{1}", 1.0, 0.2, 2.0),
            ("L_{2}", 1.0, 0.2, 2.0),
        ],
        system: "θ,φ",
        view: SimView::Trajectory,
        mechanism: Mechanism::DoublePendulum,
        plane: ([0.0, -0.3], 7.0, 1.0),
        ..BASE
    },
    Preset {
        id: "harmonic",
        name: S::SysHarmonic,
        rows: &["x'' = -ω^2 x", "x(0) = 1", "x'(0) = 0"],
        params: &[("ω", 1.0, 0.1, 5.0)],
        plane: ([0.0, 0.0], 5.0, 1.0),
        duration: 20.0,
        ..BASE
    },
    Preset {
        id: "two-body",
        name: S::SysTwoBody,
        rows: &[
            "x'' = -G M x / (x^2 + y^2)^(3/2)",
            "y'' = -G M y / (x^2 + y^2)^(3/2)",
            "x(0) = 1",
            "y(0) = 0",
            "x'(0) = 0",
            "y'(0) = 1.2",
        ],
        params: &[("G", 1.0, 0.1, 5.0), ("M", 1.0, 0.1, 5.0)],
        system: "x,y",
        duration: 60.0,
        speed: 3.0,
        view: SimView::Trajectory,
        // La órbita: x frente a y, sin las velocidades.
        axes: &[0, 2],
        plane: ([-0.8, 0.0], 7.0, 1.0),
        ..BASE
    },
    Preset {
        id: "sir",
        name: S::SysSir,
        rows: &[
            "S' = -β S I",
            "I' = β S I - γ I",
            "R' = γ I",
            "S(0) = 0.99",
            "I(0) = 0.01",
            "R(0) = 0",
        ],
        params: &[("β", 0.5, 0.0, 2.0), ("γ", 0.1, 0.0, 1.0)],
        system: "S,I,R",
        duration: 80.0,
        speed: 5.0,
        view: SimView::Series,
        plane: ([40.0, 0.5], 92.0, 0.022),
        ..BASE
    },
    Preset {
        id: "logistic",
        name: S::SysLogistic,
        rows: &["map: x -> r x (1 - x)", "x(0) = 0.4"],
        params: &[("r", 3.2, 0.0, 4.0)],
        system: "map x",
        duration: 60.0,
        speed: 4.0,
        view: SimView::Trajectory,
        plane: ([0.5, 0.5], 1.9, 1.0),
        ..BASE
    },
    Preset {
        id: "double-well",
        name: S::SysDoubleWell,
        rows: &["x' = y", "y' = x - x^3 - k y", "x(0) = 2", "y(0) = 1"],
        params: &[("k", 0.15, 0.0, 1.0)],
        system: "x,y",
        duration: 60.0,
        view: SimView::Basins,
        plane: ([0.0, 0.0], 5.0, 1.0),
        ..BASE
    },
    Preset {
        id: "heat",
        name: S::SysHeat,
        rows: &[
            "pde: u_t = k u_xx, x = 0..1, t = 0..1",
            "u(x, 0) = sin(π x) + 0.5 sin(4 π x)",
            "u(0, t) = 0",
            "u(1, t) = 0",
        ],
        params: &[("k", 0.1, 0.01, 1.0)],
        ..PDE
    },
    Preset {
        id: "string",
        name: S::SysString,
        rows: &[
            "pde: u_tt = c^2 u_xx, x = 0..1, t = 0..4",
            "u(x, 0) = 0.2 exp(-150 (x - 0.3)^2)",
            "u(0, t) = 0",
            "u(1, t) = 0",
        ],
        params: &[("c", 1.0, 0.1, 3.0)],
        look: PdeLook::Map,
        map: Colormap::Balance,
        plane: ([0.5, 2.0], 1.2, 3.0),
        ..PDE
    },
    Preset {
        id: "burgers",
        name: S::SysTraffic,
        rows: &[
            "pde: u_t = ν u_xx - u u_x, x = 0..1, t = 0..1",
            "u(x, 0) = sin(2 π x)",
            "u(0, t) = 0",
            "u(1, t) = 0",
        ],
        params: &[("ν", 0.01, 0.005, 0.1)],
        map: Colormap::Balance,
        plane: ([0.5, 0.0], 1.2, 2.0),
        ..PDE
    },
    Preset {
        id: "membrane",
        name: S::SysMembrane,
        rows: &[
            "pde: u_tt = laplacian(u), x = 0..1, y = 0..1, t = 0..2",
            "u(x, y, 0) = 0.4 exp(-80 ((x - 0.35)^2 + (y - 0.4)^2))",
            "u(0, y, t) = 0",
            "u(1, y, t) = 0",
            "u(x, 0, t) = 0",
            "u(x, 1, t) = 0",
        ],
        mode: ViewMode::D3,
        bounds: Some([[0.0, 1.0], [0.0, 1.0], [-0.5, 0.5]]),
        ..PDE
    },
    Preset {
        id: "laplace",
        name: S::SysPoisson,
        rows: &[
            "pde: laplacian(u) = 0, x = 0..1, y = 0..1",
            "u(0, y) = 0",
            "u(1, y) = 0",
            "u(x, 0) = 0",
            "u(x, 1) = sin(π x)",
        ],
        ..PDE
    },
    Preset {
        id: "gray-scott",
        name: S::SysGrayScott,
        rows: &[
            "pde: u_t = 0.2 laplacian(u) - u v^2 + F (1 - u), x = 0..128, y = 0..128, t = 0..3000",
            "pde: v_t = 0.1 laplacian(v) + u v^2 - (F + k) v",
            "u(x, y, 0) = 1 - 0.5 exp(-((x - 64)^2 + (y - 60)^2)/60)",
            "v(x, y, 0) = 0.25 exp(-((x - 64)^2 + (y - 60)^2)/60)",
            "u(0, y, t) = u(128, y, t)",
            "u(x, 0, t) = u(x, 128, t)",
            "v(0, y, t) = v(128, y, t)",
            "v(x, 0, t) = v(x, 128, t)",
        ],
        params: &[("F", 0.037, 0.01, 0.08), ("k", 0.06, 0.04, 0.07)],
        system: "pde u,v",
        shown: 1,
        plane: ([64.0, 64.0], 160.0, 1.0),
        ..PDE
    },
];

pub fn find(id: &str) -> Option<&'static Preset> {
    ALL.iter().find(|p| p.id == id)
}

impl Preset {
    /// Cambios que añaden el sistema al documento y encuadran su dibujo.
    pub fn commands(&self, doc: &Document) -> Command {
        let mut list: Vec<Command> = self.rows.iter().map(|r| Command::add(*r)).collect();
        if self.map != Colormap::Ember {
            list.insert(1, Command::PaintLast(self.map));
        }
        let names = self.params.iter().map(|p| p.0.to_owned()).collect();
        list.push(Command::AddParams(names));
        for (name, value, min, max) in self.params {
            list.push(Command::SetParam {
                name: (*name).into(),
                patch: ParamPatch {
                    value: Some(*value),
                    min: Some(*min),
                    max: Some(*max),
                    // Un paso de 0.01 redondearía 8/3 o 2/3.
                    step: Some(if (value * 100.0).fract() == 0.0 {
                        0.01
                    } else {
                        0.0
                    }),
                    ..Default::default()
                },
            });
        }
        let study = if self.system == "map x" {
            Study {
                param: "r".into(),
                from: 2.4,
                to: 4.0,
                count: 1200,
                transient: 400.0,
                keep: 200,
                ..Default::default()
            }
        } else {
            Study::default()
        };
        let poincare = match self.section {
            Some((expr, direction)) => Poincare {
                expr: expr.into(),
                direction,
                transient: 100.0,
                keep: 4000,
            },
            None => Poincare::default(),
        };
        list.push(Command::SetSimulation(Box::new(Simulation {
            system: self.system.into(),
            duration: self.duration,
            speed: self.speed,
            view: self.view,
            axes: self.axes.to_vec(),
            mechanism: self.mechanism,
            study,
            poincare,
            pde: PdeOptions {
                look: self.look,
                shown: self.shown,
                ..Default::default()
            },
            ..Default::default()
        })));
        let mut v = doc.view.clone();
        v.mode = self.mode;
        // En el espacio abierto basta con encuadrar después.
        if let Some([x, y, z]) = self.bounds.filter(|_| v.space == SpaceMode::Box) {
            v.bounds = Bounds { x, y, z };
        }
        v.plane = Plane2 {
            center: self.plane.0,
            width: self.plane.1,
            stretch: self.plane.2,
        };
        list.push(Command::SetView(Box::new(v)));
        Command::Batch(list)
    }
}
