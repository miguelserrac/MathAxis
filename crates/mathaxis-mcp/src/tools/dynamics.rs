//! Herramientas de sistemas dinámicos.

use super::*;
use mathaxis_core::{
    document::{
        Crossing, Document, EdgeRule, Event, Method, PdeLook, Poincare, SectionKind, SimView,
        Simulation, ViewMode, MAX_KEEP, MAX_STARTS, MAX_SWEEP, PDE_NODES,
    },
    Command,
};
use mathaxis_numeric::{
    basins::{Basins, Shape},
    lyapunov::{Effort, Motion},
    maps::Diagram,
    ode::{Stop, Track},
    pde::{self as fields, End, Scheme},
    phase::{self, Stability},
    system::{self, run, Cuts, Run, Source},
    Control,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "simulate_ode",
            "Simulate system",
            Effect::Edit,
            "Integrate a system of ordinary differential equations, or iterate a discrete map, and \
             return sampled results. Pass the equations, such as [\"x' = sigma (y - x)\", \
             \"y' = x (rho - z) - y\", \"z' = x y - beta z\", \"x(0) = 1\", \"y(0) = 1\", \
             \"z(0) = 1\"], \"x'' = -x\" or [\"map: x -> r x (1 - x)\", \"x(0) = 0.2\"], or use \
             a system that is already in the scene. The default solver switches by itself to an \
             implicit one when the system is stiff. It can also locate events: zero crossings of \
             any function of the states.",
            simulate,
        ),
        tool(
            "phase_portrait",
            "Phase portrait",
            Effect::Edit,
            "Equilibria of a system with their eigenvalues and stability, and, for two states, \
             the phase portrait in the window: direction field, nullclines and trajectories.",
            portrait,
        ),
        tool(
            "poincare_section",
            "Poincaré section",
            Effect::Edit,
            "States where the solutions of a differential system cross a section, such as z = 27, \
             x' = 0 or, for a force of angular frequency w, sin(w t / 2) = 0 in both directions, \
             which samples once per period.",
            section,
        ),
        tool(
            "bifurcation",
            "Bifurcation diagram",
            Effect::Edit,
            "Sweep a parameter and record the long-term behaviour: the visited values of a map, or \
             the local maxima or Poincaré section of a differential system.",
            bifurcation,
        ),
        tool(
            "lyapunov",
            "Lyapunov exponents",
            Effect::Edit,
            "Lyapunov exponents of a differential system or of a map, with their standard error: a \
             positive one means chaos. With parameter, from and to, the largest exponent along \
             that parameter, drawn as a curve.",
            exponents,
        ),
        tool(
            "basins",
            "Basins of attraction",
            Effect::Edit,
            "Attractors of a differential system with 2 to 4 states (fixed points, cycles and \
             strange attractors) and the part of a region of the plane that ends at each one, \
             drawn as a coloured map. Other states start at their initial value.",
            basins,
        ),
        tool(
            "solve_pde",
            "Partial differential equation",
            Effect::Edit,
            "Solve a partial differential equation in one or two dimensions by the method of \
             lines: heat, waves, advection, reaction and diffusion, or the equilibrium of \
             Laplace and Poisson. Equations: \"pde: u_t = 0.1 u_xx, x = 0..1, t = 0..2\", with \
             the conditions in rows of their own: \"u(x, 0) = sin(pi x)\", \"u(0, t) = 0\", \
             \"u_x(1, t) = 0\" or \"u(0, t) = u(1, t)\". Returns values, the stability of the \
             scheme and an estimate of the error.",
            pde,
        ),
    ]
}

fn yes() -> bool {
    true
}

/// Which system to use.
#[derive(Deserialize, JsonSchema)]
struct Which {
    /// Equations and initial conditions. If the scene already has a system with the same
    /// variables it is replaced.
    equations: Option<Vec<String>>,
    /// Without equations: id of any row of the system. It may be omitted if the scene has only one.
    id: Option<String>,
    /// Values of the parameters, such as {"sigma": 10, "beta": "8/3"}. Other symbols start at 1.
    #[serde(default)]
    parameters: BTreeMap<String, Scalar>,
    /// Add the system and its settings to the scene and draw it. With false nothing changes.
    #[serde(default = "yes")]
    show: bool,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MethodArg {
    /// Adaptive Dormand-Prince 5(4).
    Dopri5,
    /// Classic fixed-step Runge-Kutta.
    Rk4,
    /// Implicit Radau IIA of order 5, adaptive, for stiff systems.
    Radau,
    /// Dormand-Prince that switches to Radau when the system is stiff. The default.
    Auto,
}

impl From<MethodArg> for Method {
    fn from(m: MethodArg) -> Method {
        match m {
            MethodArg::Dopri5 => Method::Dopri5,
            MethodArg::Rk4 => Method::Rk4,
            MethodArg::Radau => Method::Radau,
            MethodArg::Auto => Method::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DirectionArg {
    /// From negative to positive.
    Up,
    /// From positive to negative.
    Down,
    Both,
}

impl From<DirectionArg> for Crossing {
    fn from(d: DirectionArg) -> Crossing {
        match d {
            DirectionArg::Up => Crossing::Up,
            DirectionArg::Down => Crossing::Down,
            DirectionArg::Both => Crossing::Both,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct EventArg {
    /// Function of the states and t, or an equality, such as "y", "x = 2" or "x'^2 - y".
    expression: String,
    /// Both by default.
    direction: Option<DirectionArg>,
    /// Stop the solution at the first crossing.
    #[serde(default)]
    stop: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Drawing {
    #[default]
    Trajectory,
    /// Each state against time.
    Series,
}

#[derive(Deserialize, JsonSchema)]
struct SimulateArgs {
    #[serde(flatten)]
    which: Which,
    /// Time span, or number of iterations of a map. Up to 1e6.
    duration: Option<f64>,
    method: Option<MethodArg>,
    /// Step of rk4.
    step: Option<f64>,
    rtol: Option<f64>,
    atol: Option<f64>,
    /// More initial states, each with one number per state, to compare trajectories.
    #[serde(default)]
    initial_states: Vec<Vec<f64>>,
    /// Zero crossings to locate and mark, 8 at most. Without it, those of the scene are kept.
    events: Option<Vec<EventArg>>,
    #[serde(default)]
    drawing: Drawing,
    /// Samples returned per trajectory, 2 to 2000; 100 by default.
    #[schemars(range(min = 2, max = 2000))]
    max_points: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct PortraitArgs {
    #[serde(flatten)]
    which: Which,
    /// Range [min, max] of each state, in order: region where equilibria are searched and drawn.
    /// [-5, 5] by default.
    #[serde(default)]
    ranges: Vec<[f64; 2]>,
    /// Initial states of the trajectories to draw.
    #[serde(default)]
    initial_states: Vec<Vec<f64>>,
    duration: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
struct PoincareArgs {
    #[serde(flatten)]
    which: Which,
    /// Function of the states and t that vanishes on the section, or an equality such as "z = 27".
    section: String,
    /// Sense of the crossing; up by default.
    direction: Option<DirectionArg>,
    /// Time discarded before recording; 50 by default.
    transient: Option<f64>,
    /// Points recorded for each trajectory; 1500 by default.
    #[schemars(range(min = 1, max = 20000))]
    keep: Option<u32>,
    /// The two states to draw, in order; the first two by default.
    axes: Option<[String; 2]>,
    /// More initial states, each with one number per state.
    #[serde(default)]
    initial_states: Vec<Vec<f64>>,
    method: Option<MethodArg>,
    rtol: Option<f64>,
    atol: Option<f64>,
    /// Points returned per trajectory, 1 to 2000; 100 by default.
    #[schemars(range(min = 1, max = 2000))]
    max_points: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SectionArg {
    /// Local maxima of the observed state.
    #[default]
    Maxima,
    /// Observed state when another state crosses a level upwards.
    Poincare,
}

#[derive(Deserialize, JsonSchema)]
struct BifurcationArgs {
    #[serde(flatten)]
    which: Which,
    /// Parameter to sweep.
    parameter: String,
    from: f64,
    to: f64,
    /// Values of the parameter. 600 by default for a map and 120 for a differential system.
    #[schemars(range(min = 2, max = 4000))]
    count: Option<u32>,
    /// State to observe; the first one by default.
    observe: Option<String>,
    #[serde(default)]
    section: SectionArg,
    /// State whose crossing defines the Poincaré section.
    crossing_state: Option<String>,
    /// Level of the Poincaré section; 0 by default.
    crossing_level: Option<f64>,
    /// Time or iterations discarded before recording; 100 by default, 300 for a map.
    transient: Option<f64>,
    /// Values recorded for each parameter value; 100 by default.
    #[schemars(range(min = 1, max = 1000))]
    keep: Option<u32>,
    /// Parameter values summarized in the answer, 2 to 200; 25 by default.
    #[schemars(range(min = 2, max = 200))]
    max_points: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct LyapunovArgs {
    #[serde(flatten)]
    which: Which,
    /// Parameter to sweep. Without it, all the exponents for the current values.
    parameter: Option<String>,
    from: Option<f64>,
    to: Option<f64>,
    /// Values of the parameter; 600 by default for a map and 200 for a differential system.
    #[schemars(range(min = 2, max = 4000))]
    count: Option<u32>,
    method: Option<MethodArg>,
    /// Parameter values returned, 2 to 500; 50 by default.
    #[schemars(range(min = 2, max = 500))]
    max_points: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct BasinsArgs {
    #[serde(flatten)]
    which: Which,
    /// Range [min, max] of the two states that span the plane.
    x: [f64; 2],
    y: [f64; 2],
    /// The two states of the plane, in order; the first two by default.
    axes: Option<[String; 2]>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum EdgeArg {
    /// Nothing flows through the edge: the derivative across it is 0.
    Insulated,
    /// The value is 0.
    Zero,
    /// The two ends of the axis are joined.
    Periodic,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum PdeDrawing {
    /// One dimension: u(x) at the time shown. Two dimensions: a colour map.
    #[default]
    Plane,
    /// One dimension: colour map with time upwards.
    Map,
    /// Surface u(x, t), or u(x, y) at the time shown.
    Surface,
}

#[derive(Deserialize, JsonSchema)]
struct PdePoint {
    x: f64,
    /// In two dimensions.
    y: Option<f64>,
    /// Not needed for an equilibrium; the final time by default.
    t: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
struct PdeArgs {
    #[serde(flatten)]
    which: Which,
    /// Intervals along the longest side: 200 by default in one dimension and 128 in two.
    #[schemars(range(min = 8, max = 4000))]
    nodes: Option<u32>,
    /// Fixed time step. Without it the step adapts, which is always stable.
    step: Option<f64>,
    /// Condition of the edges for which none is written; insulated by default.
    edges: Option<EdgeArg>,
    /// Points where the solution is wanted.
    #[serde(default)]
    at: Vec<PdePoint>,
    /// How to draw it.
    #[serde(default)]
    drawing: PdeDrawing,
    /// Unknown to draw, for a system.
    variable: Option<String>,
    /// Points of the final profile returned in one dimension, 2 to 500; 21 by default.
    #[schemars(range(min = 2, max = 500))]
    max_points: Option<usize>,
}

/// Documento con el sistema preparado, todavía sin mostrar.
struct Ready {
    session: Session,
    source: Source,
    sim: Simulation,
    ids: Vec<String>,
    created: Vec<String>,
}

fn variables(m: &Model) -> BTreeSet<String> {
    (0..m.rows.len())
        .filter_map(|i| Source::of(m, i))
        .flat_map(|s| match s {
            Source::Ode(o) => o.vars.iter().map(|v| v.to_string()).collect(),
            Source::Pde(p) => p.vars.iter().map(|v| v.to_string()).collect(),
            Source::Map(m) => vec![m.var.to_string()],
            Source::Terms(s) => vec![s.name.to_string()],
        })
        .collect()
}

fn prepare(doc: &Document, w: &Which) -> Result<Ready, String> {
    let mut s = Session::new(doc.clone());
    let mut created = Vec::new();
    let mut row = None;
    if let Some(eq) = &w.equations {
        if eq.is_empty() || eq.len() > 50 {
            return Err("equations must have between 1 and 50 rows.".into());
        }
        // Un sistema con las mismas variables se sustituye por el nuevo.
        let mut alone = Session::default();
        for e in eq {
            alone.execute(Command::add(e.trim()), "").map_err(fail)?;
        }
        alone.define_missing(None);
        let names = variables(&Model::build(alone.doc()));
        if names.is_empty() {
            return Err(
                "The equations do not define a system. Write derivatives as x' or \
                        x'', a map as map: x -> r x (1 - x), or a partial differential \
                        equation as pde: u_t = u_xx."
                    .into(),
            );
        }
        let m = Model::build(s.doc());
        let old: Vec<String> = (0..m.rows.len())
            .filter(|i| {
                Source::of(&m, *i).is_some_and(|x| {
                    let mut one = match x {
                        Source::Ode(o) => o.vars,
                        Source::Pde(p) => p.vars,
                        Source::Map(m) => vec![m.var],
                        Source::Terms(s) => vec![s.name],
                    }
                    .into_iter();
                    one.any(|v| names.contains(&*v))
                })
            })
            .map(|i| s.doc().expressions[i].id.clone())
            .collect();
        s.transient(|d| {
            // Los parámetros se conservan: los puede usar el sistema nuevo.
            d.expressions.retain(|r| !old.contains(&r.id));
            if let Some(r) = d.expressions.last() {
                if r.is_expression() && r.input.trim().is_empty() {
                    d.expressions.pop();
                }
            }
        });
        let o = Insert {
            parameters: true,
            ..Default::default()
        };
        let (ids, made) = insert(&mut s, eq, &o, String::new())?;
        let m = Model::build(s.doc());
        row = ids
            .iter()
            .filter_map(|id| s.doc().index(id).ok())
            .find(|i| Source::of(&m, *i).is_some());
        created = made;
    }
    for (name, v) in &w.parameters {
        let text = v.text();
        let m = Model::build(s.doc());
        let e = m.resolve_text(&text).map_err(|e| row_error(&text, &e))?;
        let doc = s.doc().clone();
        let x = mathaxis_core::program::eval_const(&e, &|n| doc.value(n)).map_err(fail)?;
        let patch = mathaxis_core::document::ParamPatch {
            value: Some(x),
            ..Default::default()
        };
        let (n, cmd) = scene::with_param(s.doc(), name, patch)?;
        if doc.param(&n).is_none() {
            created.push(n);
        }
        s.execute(cmd, "").map_err(fail)?;
    }
    let m = Model::build(s.doc());
    let leaders: Vec<usize> = {
        let mut seen = BTreeSet::new();
        (0..m.rows.len())
            .filter(|i| Source::of(&m, *i).is_some_and(|x| seen.insert(x.key())))
            .collect()
    };
    let row = match (row, &w.id) {
        (Some(i), _) => i,
        (None, Some(id)) => s.doc().index(id).map_err(fail)?,
        (None, None) => match leaders[..] {
            [i] => i,
            [] => {
                return Err("The scene has no differential equation or map: pass equations.".into())
            }
            _ => {
                let list: Vec<String> = leaders
                    .iter()
                    .map(|i| {
                        let r = &s.doc().expressions[*i];
                        format!("{} ({})", r.id, r.input)
                    })
                    .collect();
                return Err(format!(
                    "The scene has several systems; give the id of one of them: {}.",
                    list.join(", ")
                ));
            }
        },
    };
    let source = Source::of(&m, row).ok_or_else(|| {
        format!(
            "\"{}\" is not part of a differential system or map.",
            s.doc().expressions[row].id
        )
    })?;
    let key = source.key();
    let ids: Vec<String> = (0..m.rows.len())
        .filter(|i| Source::of(&m, *i).is_some_and(|x| x.key() == key))
        .map(|i| s.doc().expressions[i].id.clone())
        .collect();
    let missing: BTreeSet<String> = ids
        .iter()
        .filter_map(|id| m.row(id))
        .flat_map(|r| r.missing.iter().map(|x| x.to_string()))
        .collect();
    if !missing.is_empty() {
        let list: Vec<String> = missing.into_iter().collect();
        return Err(format!(
            "Undefined symbols: {}. Give their values in \"parameters\".",
            list.join(", ")
        ));
    }
    let sim = s.doc().simulation(&key);
    Ok(Ready {
        session: s,
        source,
        sim,
        ids,
        created,
    })
}

fn starts(r: &Ready, list: &[Vec<f64>]) -> Result<(), String> {
    let n = r.source.states();
    if list.len() > MAX_STARTS {
        return Err(format!("At most {MAX_STARTS} initial states."));
    }
    if r.source.is_map() && !list.is_empty() {
        return Err("A map takes its initial value from an equation such as x(0) = 0.2.".into());
    }
    if list.iter().any(|s| s.len() != n.len()) {
        return Err(format!(
            "Each initial state needs {} numbers, in this order: {}.",
            n.len(),
            n.join(", ")
        ));
    }
    Ok(())
}

/// Lleva el sistema a la ventana en un solo paso de deshacer.
fn publish(c: &Ctx, base: &Arc<Document>, r: &mut Ready, tool: &str) -> Result<(), String> {
    let mut s = c.hub.session.lock();
    // El usuario puede haber cambiado algo mientras se calculaba.
    if !Arc::ptr_eq(s.doc(), base) {
        return Err(
            "The scene changed while the system was being computed; call the tool again.".into(),
        );
    }
    let d = (**r.session.doc()).clone();
    s.seal();
    s.execute(Command::Replace(Box::new(d)), label(tool))
        .map_err(fail)?;
    s.seal();
    drop(s);
    c.hub.ask(Request::Play(r.source.key()));
    Ok(())
}

/// Encuadra lo dibujado en el documento preparado.
fn frame(c: &Ctx, r: &mut Ready, dims: usize) {
    r.session.transient(|d| {
        if d.view.mode != ViewMode::Split {
            d.view.mode = if dims >= 3 {
                ViewMode::D3
            } else {
                ViewMode::D2
            };
        }
    });
    if let Some(v) = c.host.fit(r.session.doc(), None) {
        r.session.transient(|d| d.view = v);
    }
}

fn describe(r: &Ready) -> Value {
    let vars: Vec<String> = match &r.source {
        Source::Ode(o) => o.vars.iter().map(|v| v.to_string()).collect(),
        Source::Pde(p) => p.vars.iter().map(|v| v.to_string()).collect(),
        Source::Map(m) => vec![m.var.to_string()],
        Source::Terms(s) => vec![s.name.to_string()],
    };
    json!({
        "kind": match r.source {
            Source::Ode(_) => "ode",
            Source::Pde(_) => "pde",
            _ => "map",
        },
        "variables": vars,
        "states": r.source.states(),
    })
}

fn shown(v: &mut Value, r: &Ready, show: bool) {
    v["shown"] = json!(show);
    if show {
        v["ids"] = json!(r.ids);
        v["created_parameters"] = json!(r.created);
    }
}

fn track_json(t: &Track, max: usize) -> Value {
    let n = t.len();
    let step = |i: usize| i * n.saturating_sub(1) / (max.min(n) - 1).max(1);
    let rows: Vec<Vec<f64>> = (0..max.min(n))
        .map(|i| {
            let j = step(i);
            let mut v = vec![t.t[j]];
            v.extend(t.state(j));
            v
        })
        .collect();
    let mut v = json!({
        "stop": match t.stop {
            Stop::End => "completed",
            Stop::Diverged => "diverged",
            Stop::Undefined => "undefined",
            Stop::MinStep => "step_too_small",
            Stop::TooManySteps => "too_many_steps",
            Stop::Cancelled => "cancelled",
            Stop::Event(_) => "event",
        },
        "steps": t.steps,
        "rejected_steps": t.rejected,
        "rows": rows,
    });
    if n > 0 {
        v["final_time"] = json!(t.t[n - 1]);
        v["final_state"] = json!(t.state(n - 1));
    }
    if !t.hits.is_empty() {
        v["events"] = t
            .hits
            .iter()
            .take(max)
            .map(|h| {
                json!({
                    "event": h.event,
                    "t": h.t,
                    "state": h.y,
                    "direction": if h.up { "up" } else { "down" },
                })
            })
            .collect();
        v["event_count"] = json!(t.hits.len());
    }
    if let Some(at) = t.switched {
        v["stiff_from"] = json!(at);
        v["notes"] = json!([
            "The system is stiff: the implicit Radau IIA solver took over at \
                             stiff_from."
        ]);
    }
    if t.stiff {
        v["warning"] = json!(
            "The system looks stiff: the explicit solver needs very small steps. Results may be \
             slow or inaccurate; use the method auto or radau."
        );
    }
    v
}

/// Resuelve el sistema preparado con sus sucesos y su sección.
fn solve(r: &Ready, ctl: &Control) -> Result<Run, String> {
    r.sim.check().map_err(fail)?;
    let doc = r.session.doc().clone();
    let m = Model::build(&doc);
    let cuts = Cuts::of(&m, &r.source, &r.sim).map_err(fail)?;
    let out = run(&r.source, &r.sim, &cuts, &known(&doc, &m, ctl), ctl).map_err(fail)?;
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    Ok(out)
}

fn section(c: &Ctx, a: PoincareArgs) -> Res {
    let max = a.max_points.unwrap_or(100);
    if !(1..=2000).contains(&max) {
        return Err("max_points must be between 1 and 2000.".into());
    }
    let base = c.hub.session.lock().doc().clone();
    let mut r = prepare(&base, &a.which)?;
    let states = r.source.states();
    if r.source.is_map() || states.len() < 2 {
        return Err(
            "A Poincaré section needs a differential system with two or more states.".into(),
        );
    }
    starts(&r, &a.initial_states)?;
    if let Some([x, y]) = &a.axes {
        r.sim.axes = vec![state(&r, x)?, state(&r, y)?];
    }
    if let Some(m) = a.method {
        r.sim.method = m.into();
    }
    (r.sim.rtol, r.sim.atol) = (a.rtol.unwrap_or(r.sim.rtol), a.atol.unwrap_or(r.sim.atol));
    r.sim.starts = a.initial_states;
    r.sim.view = SimView::Poincare;
    let old = Poincare::default();
    r.sim.poincare = Poincare {
        expr: a.section,
        direction: a.direction.map_or(old.direction, Into::into),
        transient: a.transient.unwrap_or(old.transient),
        keep: a.keep.unwrap_or(old.keep),
    };
    let ctl = control(c, a.which.timeout_ms);
    let out = solve(&r, &ctl)?;
    let mut v = json!({ "system": describe(&r) });
    let mut cols = vec!["t".to_owned()];
    cols.extend(states.iter().cloned());
    v["columns"] = json!(cols);
    v["trajectories"] = out
        .tracks
        .iter()
        .map(|t| {
            let mut o = track_json(t, max);
            o["points"] = json!(t.len());
            o
        })
        .collect();
    if out.tracks.iter().all(|t| t.is_empty()) {
        v["notes"] = json!(["No trajectory crosses the section after the transient."]);
    }
    if a.which.show {
        r.session
            .execute(Command::SetSimulation(Box::new(r.sim.clone())), "")
            .map_err(fail)?;
        frame(c, &mut r, 2);
        publish(c, &base, &mut r, "poincare_section")?;
    }
    shown(&mut v, &r, a.which.show);
    Ok(Out::new(v, r.source.key()))
}

fn simulate(c: &Ctx, a: SimulateArgs) -> Res {
    let max = a.max_points.unwrap_or(100);
    if !(2..=2000).contains(&max) {
        return Err("max_points must be between 2 and 2000.".into());
    }
    let base = c.hub.session.lock().doc().clone();
    let mut r = prepare(&base, &a.which)?;
    starts(&r, &a.initial_states)?;
    macro_rules! set {
        ($($f:ident),*) => { $(if let Some(x) = a.$f { r.sim.$f = x; })* };
    }
    set!(duration, step, rtol, atol);
    if let Some(m) = a.method {
        r.sim.method = m.into();
    }
    if let Some(list) = a.events {
        r.sim.events = list
            .into_iter()
            .map(|e| Event {
                expr: e.expression,
                direction: e.direction.map_or(Crossing::Both, Into::into),
                stop: e.stop,
            })
            .collect();
    }
    r.sim.starts = a.initial_states;
    r.sim.view = match a.drawing {
        Drawing::Trajectory => SimView::Trajectory,
        Drawing::Series => SimView::Series,
    };
    let ctl = control(c, a.which.timeout_ms);
    let out = solve(&r, &ctl)?;
    let mut v = json!({ "system": describe(&r) });
    let states = r.source.states();
    if r.source.is_map() {
        let n = out.orbit.len();
        let k = max.min(n);
        let rows: Vec<Value> = (0..k)
            .map(|i| i * n.saturating_sub(1) / k.saturating_sub(1).max(1))
            .map(|j| json!([out.first + j as i64, out.orbit[j]]))
            .collect();
        v["columns"] = json!(["n", states[0]]);
        v["rows"] = json!(rows);
        v["cycle"] = json!(out.cycle);
        v["period"] = json!((!out.cycle.is_empty()).then_some(out.cycle.len()));
    } else {
        let mut cols = vec!["t".to_owned()];
        cols.extend(states.iter().cloned());
        v["columns"] = json!(cols);
        v["trajectories"] = out.tracks.iter().map(|t| track_json(t, max)).collect();
    }
    if a.which.show {
        r.session
            .execute(Command::SetSimulation(Box::new(r.sim.clone())), "")
            .map_err(fail)?;
        let dims = match a.drawing {
            Drawing::Trajectory => states.len(),
            Drawing::Series => 2,
        };
        frame(c, &mut r, dims);
        publish(c, &base, &mut r, "simulate_ode")?;
    }
    shown(&mut v, &r, a.which.show);
    Ok(Out::new(v, r.source.key()))
}

fn stability(s: Stability) -> &'static str {
    match s {
        Stability::StableNode => "stable_node",
        Stability::UnstableNode => "unstable_node",
        Stability::StableFocus => "stable_focus",
        Stability::UnstableFocus => "unstable_focus",
        Stability::Saddle => "saddle",
        Stability::Center => "center_in_the_linearization",
        Stability::Degenerate => "undecided_zero_eigenvalue",
    }
}

fn portrait(c: &Ctx, a: PortraitArgs) -> Res {
    let base = c.hub.session.lock().doc().clone();
    let mut r = prepare(&base, &a.which)?;
    let Source::Ode(sys) = r.source.clone() else {
        return Err("phase_portrait needs a differential system, not a map.".into());
    };
    starts(&r, &a.initial_states)?;
    let n = sys.states.len();
    if a.ranges.len() > n {
        return Err(format!("The system has only {n} states."));
    }
    let mut ranges = a.ranges.clone();
    ranges.resize(n, [-5.0, 5.0]);
    if ranges
        .iter()
        .any(|x| !(x[0].is_finite() && x[1].is_finite() && x[1] > x[0]))
    {
        return Err("Each range must be [min, max] with min < max.".into());
    }
    if a.which.show && n != 2 {
        return Err(format!(
            "Only systems with two states have a phase portrait and this one has {n}. Pass show: \
             false to get its equilibria."
        ));
    }
    if let Some(x) = a.duration {
        r.sim.duration = x;
    }
    r.sim.starts = a.initial_states;
    r.sim.view = SimView::Phase;
    r.sim.check().map_err(fail)?;
    let ctl = control(c, a.which.timeout_ms);
    let doc = r.session.doc().clone();
    let value = known(&doc, &Model::build(&doc), &ctl);
    let eq = phase::equilibria(&sys, &ranges, &value, &ctl).map_err(fail)?;
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    let points: Vec<Value> = eq
        .points
        .iter()
        .map(|p| {
            json!({
                "at": p.at,
                "stability": stability(p.stability),
                "eigenvalues": p.eigenvalues.iter()
                    .map(|e| json!({ "re": e.0, "im": e.1 })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let detail = format!("{} · {}", r.source.key(), points.len());
    let mut v = json!({
        "system": describe(&r),
        "autonomous": eq.autonomous,
        "searched_ranges": ranges,
        "equilibria": points,
    });
    if !eq.autonomous {
        v["notes"] = json!(["The system depends on t, so it has no fixed equilibria."]);
    }
    if a.which.show {
        r.session
            .execute(Command::SetSimulation(Box::new(r.sim.clone())), "")
            .map_err(fail)?;
        r.session.transient(|d| {
            d.view.mode = ViewMode::D2;
            let mid = |r: [f64; 2]| (r[0] + r[1]) / 2.0;
            let [x, y] = [ranges[0], ranges[1]];
            d.view.plane.center = [mid(x), mid(y)];
            d.view.plane.stretch = 1.0;
            d.view.plane.width = (x[1] - x[0]).max(1.6 * (y[1] - y[0]));
        });
        publish(c, &base, &mut r, "phase_portrait")?;
    }
    shown(&mut v, &r, a.which.show);
    Ok(Out::new(v, detail))
}

fn state(r: &Ready, name: &str) -> Result<usize, String> {
    let s = r.source.states();
    let n = name.trim();
    s.iter()
        .position(|x| x == n || *x == canonical(n))
        .ok_or_else(|| format!("\"{n}\" is not a state; the states are {}.", s.join(", ")))
}

/// Valores distintos visitados para algunos valores del parámetro.
fn summary(d: &Diagram, max: usize) -> Vec<Value> {
    let mut groups: Vec<(f32, Vec<f32>)> = Vec::new();
    for [p, x] in &d.points {
        match groups.last_mut() {
            Some(g) if g.0 == *p => g.1.push(*x),
            _ => groups.push((*p, vec![*x])),
        }
    }
    let all = d.points.iter().map(|p| p[1]);
    let (lo, hi) = all.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let tol = ((hi - lo) * 1e-3).max(f32::MIN_POSITIVE);
    let (n, k) = (groups.len(), max.min(groups.len()));
    (0..k)
        .map(|i| i * (n - 1) / k.saturating_sub(1).max(1))
        .map(|j| {
            let (p, v) = &mut groups[j];
            v.sort_by(f32::total_cmp);
            let mut seen: Vec<f32> = Vec::new();
            for x in v.iter() {
                if seen.last().is_none_or(|y| x - y > tol) {
                    seen.push(*x);
                }
            }
            let mut o = json!({
                "parameter": f64::from(*p),
                "min": f64::from(v[0]),
                "max": f64::from(v[v.len() - 1]),
                "distinct_values": seen.len(),
            });
            if seen.len() <= 16 {
                o["values"] = json!(seen);
            }
            o
        })
        .collect()
}

fn bifurcation(c: &Ctx, a: BifurcationArgs) -> Res {
    let max = a.max_points.unwrap_or(25);
    if !(2..=200).contains(&max) {
        return Err("max_points must be between 2 and 200.".into());
    }
    let base = c.hub.session.lock().doc().clone();
    let mut r = prepare(&base, &a.which)?;
    let name = canonical(&a.parameter);
    if r.session.doc().param(&name).is_none() {
        return Err(format!("\"{name}\" is not a parameter of the system."));
    }
    if matches!(r.source, Source::Terms(_)) {
        return Err(fail(mathaxis_core::strings::S::WhyTerms.into()));
    }
    let map = r.source.is_map();
    let observe = match &a.observe {
        Some(s) => state(&r, s)?,
        None => 0,
    };
    let cross = match (&a.crossing_state, a.section) {
        (Some(s), _) => state(&r, s)?,
        (None, SectionArg::Poincare) => {
            return Err("A Poincaré section needs crossing_state.".into())
        }
        _ => 0,
    };
    let y = &mut r.sim.study;
    y.param.clone_from(&name);
    (y.from, y.to) = (a.from, a.to);
    y.count = a.count.unwrap_or(if map { 600 } else { 120 });
    y.observe = observe;
    y.cross = cross;
    y.level = a.crossing_level.unwrap_or(0.0);
    y.section = match a.section {
        SectionArg::Maxima => SectionKind::Maxima,
        SectionArg::Poincare => SectionKind::Poincare,
    };
    y.transient = a.transient.unwrap_or(if map { 300.0 } else { 100.0 });
    y.keep = a.keep.unwrap_or(100);
    if y.count > MAX_SWEEP || y.keep > MAX_KEEP {
        return Err(format!(
            "count must be at most {MAX_SWEEP} and keep at most {MAX_KEEP}."
        ));
    }
    r.sim.view = SimView::Bifurcation;
    let ctl = control(c, a.which.timeout_ms);
    let out = solve(&r, &ctl)?;
    let d = out.diagram.unwrap_or_default();
    let mut v = json!({
        "system": describe(&r),
        "parameter": name,
        "observed": r.source.states()[observe],
        "points": d.points.len(),
        "diverged_values": d.diverged,
        "samples": summary(&d, max),
    });
    if a.which.show {
        r.session
            .execute(Command::SetSimulation(Box::new(r.sim.clone())), "")
            .map_err(fail)?;
        frame(c, &mut r, 2);
        publish(c, &base, &mut r, "bifurcation")?;
    }
    shown(&mut v, &r, a.which.show);
    let detail = format!("{} · {name}", r.source.key());
    Ok(Out::new(v, detail))
}

/// `k` posiciones repartidas entre `n`, con la primera y la última.
fn spread(n: usize, k: usize) -> impl Iterator<Item = usize> {
    let k = k.min(n);
    (0..k).map(move |i| i * (n - 1) / k.saturating_sub(1).max(1))
}

fn exponents(c: &Ctx, a: LyapunovArgs) -> Res {
    let max = a.max_points.unwrap_or(50);
    if !(2..=500).contains(&max) {
        return Err("max_points must be between 2 and 500.".into());
    }
    let base = c.hub.session.lock().doc().clone();
    let mut r = prepare(&base, &a.which)?;
    if matches!(r.source, Source::Terms(_)) {
        return Err(fail(mathaxis_core::strings::S::WhyTerms.into()));
    }
    if let Some(m) = a.method {
        r.sim.method = m.into();
    }
    let ctl = control(c, a.which.timeout_ms);
    let mut detail = r.source.key();
    let mut v;
    if let Some(name) = &a.parameter {
        let name = canonical(name);
        if r.session.doc().param(&name).is_none() {
            return Err(format!("\"{name}\" is not a parameter of the system."));
        }
        let (Some(from), Some(to)) = (a.from, a.to) else {
            return Err("A sweep needs from and to.".into());
        };
        let map = r.source.is_map();
        let y = &mut r.sim.study;
        y.param.clone_from(&name);
        (y.from, y.to) = (from, to);
        y.count = a.count.unwrap_or(if map { 600 } else { 200 });
        if y.count > MAX_SWEEP {
            return Err(format!("count must be at most {MAX_SWEEP}."));
        }
        r.sim.view = SimView::Lyapunov;
        let out = solve(&r, &ctl)?.lyapunov;
        // Tramos seguidos del parámetro en los que hay caos.
        let wide = if map { 5e-3 } else { 1e-2 };
        let chaos = out.iter().filter(|p| p.1.is_some_and(|l| l > wide)).count();
        v = json!({
            "system": describe(&r),
            "parameter": name,
            "columns": [name, "largest_exponent"],
            "rows": spread(out.len(), max).map(|i| json!([out[i].0, out[i].1])).collect::<Vec<_>>(),
            "positive_fraction": chaos as f64 / out.len().max(1) as f64,
        });
        detail += &format!(" · {name}");
    } else {
        if a.from.is_some() || a.to.is_some() || a.count.is_some() {
            return Err("from, to and count need a parameter.".into());
        }
        r.sim.check().map_err(fail)?;
        let doc = r.session.doc().clone();
        let value = known(&doc, &Model::build(&doc), &ctl);
        let e = system::exponents(&r.source, &r.sim, &value, Effort::FULL, &ctl).map_err(fail)?;
        v = json!({
            "system": describe(&r),
            "exponents": e.values,
            "standard_errors": e.errors,
            "averaged_time": e.time,
            "motion": match e.motion() {
                Motion::Chaos => "chaotic",
                Motion::Neutral => "periodic_or_quasiperiodic",
                Motion::Settles => "converges",
            },
            "kaplan_yorke_dimension": e.dimension(),
        });
    }
    if a.which.show {
        r.session
            .execute(Command::SetSimulation(Box::new(r.sim.clone())), "")
            .map_err(fail)?;
        let dims = if a.parameter.is_some() {
            2
        } else {
            r.source.states().len()
        };
        frame(c, &mut r, dims);
        publish(c, &base, &mut r, "lyapunov")?;
    }
    shown(&mut v, &r, a.which.show);
    Ok(Out::new(v, detail))
}

fn basins(c: &Ctx, a: BasinsArgs) -> Res {
    let fine = |r: &[f64; 2]| r[0].is_finite() && r[1].is_finite() && r[0] < r[1];
    if !fine(&a.x) || !fine(&a.y) {
        return Err("x and y must be [min, max] with min < max.".into());
    }
    let base = c.hub.session.lock().doc().clone();
    let mut r = prepare(&base, &a.which)?;
    let Source::Ode(sys) = r.source.clone() else {
        return Err("basins needs a differential system, not a map.".into());
    };
    let axes = match &a.axes {
        Some([x, y]) => [state(&r, x)?, state(&r, y)?],
        None => [0, 1],
    };
    if axes[0] == axes[1] {
        return Err("axes must be two different states.".into());
    }
    r.sim.view = SimView::Basins;
    r.sim.axes = axes.to_vec();
    r.sim.check().map_err(fail)?;
    let ctl = control(c, a.which.timeout_ms);
    let doc = r.session.doc().clone();
    let value = known(&doc, &Model::build(&doc), &ctl);
    let b = Basins::find(&sys, &value, &r.sim, axes, [a.x, a.y], &ctl).map_err(fail)?;
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    let list: Vec<Value> = b
        .attractors
        .iter()
        .map(|a| {
            json!({
                "type": match a.shape {
                    Shape::Point => "fixed_point",
                    Shape::Cycle => "cycle",
                    Shape::Strange => "strange_or_quasiperiodic",
                },
                "at": a.points[0][..b.n],
                "share": a.share,
            })
        })
        .collect();
    let detail = format!("{} · {}", r.source.key(), list.len());
    let mut v = json!({
        "system": describe(&r),
        "attractors": list,
        "escaping_share": b.escaping,
        "undecided_share": b.unsettled,
    });
    if b.attractors.is_empty() {
        v["notes"] = json!(["No attractor was found from this region."]);
    }
    if a.which.show {
        r.session
            .execute(Command::SetSimulation(Box::new(r.sim.clone())), "")
            .map_err(fail)?;
        r.session.transient(|d| {
            d.view.mode = ViewMode::D2;
            let mid = |r: [f64; 2]| (r[0] + r[1]) / 2.0;
            d.view.plane.center = [mid(a.x), mid(a.y)];
            d.view.plane.stretch = 1.0;
            d.view.plane.width = (a.x[1] - a.x[0]).max(1.6 * (a.y[1] - a.y[0]));
        });
        publish(c, &base, &mut r, "basins")?;
    }
    shown(&mut v, &r, a.which.show);
    Ok(Out::new(v, detail))
}

fn pde(c: &Ctx, a: PdeArgs) -> Res {
    let max = a.max_points.unwrap_or(21);
    if !(2..=500).contains(&max) {
        return Err("max_points must be between 2 and 500.".into());
    }
    if a.at.len() > 1000 {
        return Err("At most 1000 points.".into());
    }
    let base = c.hub.session.lock().doc().clone();
    let mut r = prepare(&base, &a.which)?;
    let Source::Pde(sys) = r.source.clone() else {
        return Err(
            "solve_pde needs a partial differential equation, such as pde: u_t = u_xx.".into(),
        );
    };
    let shown_var = match &a.variable {
        Some(v) => state(&r, v)?,
        None => 0,
    };
    let q = &mut r.sim.pde;
    q.shown = shown_var;
    if let Some(n) = a.nodes {
        if !PDE_NODES[sys.dims - 1].contains(&n) {
            let k = &PDE_NODES[sys.dims - 1];
            return Err(format!(
                "nodes must be between {} and {}.",
                k.start(),
                k.end()
            ));
        }
        q.nodes = n;
    }
    if let Some(h) = a.step {
        q.step = h;
    }
    if let Some(e) = a.edges {
        q.edges = match e {
            EdgeArg::Insulated => EdgeRule::Insulated,
            EdgeArg::Zero => EdgeRule::Zero,
            EdgeArg::Periodic => EdgeRule::Periodic,
        };
    }
    q.look = match a.drawing {
        PdeDrawing::Map => PdeLook::Map,
        _ => PdeLook::Profile,
    };
    r.sim.check().map_err(fail)?;
    if sys.dims == 2 && a.at.iter().any(|p| p.y.is_none()) {
        return Err("Each point needs x and y.".into());
    }
    let ctl = control(c, a.which.timeout_ms);
    let doc = r.session.doc().clone();
    let value = known(&doc, &Model::build(&doc), &ctl);
    let stops: Vec<f64> = a.at.iter().filter_map(|p| p.t).collect();
    let s = fields::solve(&sys, &r.sim, &stops, &value, &ctl).map_err(fail)?;
    let h = &s.health;
    if matches!(h.end, End::Cancelled(_)) {
        return Err(calc::stopped());
    }
    let last = s.times.last().copied().unwrap_or(0.0);
    let mut points = Vec::new();
    for p in &a.at {
        let t = p.t.unwrap_or(last);
        let at = [p.x, p.y.unwrap_or(0.0)];
        if !s.steady() && !(s.times[0]..=last).contains(&t) {
            return Err(format!(
                "The solution goes from t = {} to t = {last}.",
                s.times[0]
            ));
        }
        let mut o = json!({ "x": p.x });
        if sys.dims == 2 {
            o["y"] = json!(at[1]);
        }
        if !s.steady() {
            o["t"] = json!(t);
        }
        for (v, name) in s.vars.iter().enumerate() {
            let x = s
                .value(v, at, t)
                .ok_or_else(|| format!("({}, {}) is outside the domain.", at[0], at[1]))?;
            o[name] = json!(x);
        }
        points.push(o);
    }
    let mut notes: Vec<String> = Vec::new();
    if h.assumed > 0 {
        notes.push(format!(
            "{} edge conditions were not given and follow the option edges ({}); with pure \
             advection the solution leaves freely.",
            h.assumed,
            match r.sim.pde.edges {
                EdgeRule::Insulated => "insulated",
                EdgeRule::Zero => "zero",
                EdgeRule::Periodic => "periodic",
            }
        ));
    }
    if !sys.assumed.is_empty() {
        notes.push(format!(
            "Ranges not given were taken as 0..1: {}.",
            sys.assumed.join(", ")
        ));
    }
    if h.unstable {
        notes.push(format!(
            "The step is above the stability limit ({:.3e}): the solution is not reliable.",
            h.stable_step
        ));
    }
    let mut v = json!({
        "system": describe(&r),
        "dimensions": s.dims,
        "nodes": s.nodes[..s.dims],
        "domain": (0..s.dims).map(|k| json!([s.lo[k], s.hi[k]])).collect::<Vec<_>>(),
        "scheme": match h.scheme {
            Scheme::Chebyshev => "runge_kutta_chebyshev",
            Scheme::Explicit => "explicit_runge_kutta_5",
            Scheme::Fixed => "classic_runge_kutta_fixed_step",
            Scheme::Newton => "newton_equilibrium",
        },
        "steps": h.steps,
        "stable": !h.unstable,
        "error_estimate": h.error,
        "range": s.vars.iter().zip(&s.range).map(|(n, r)| (n.clone(), json!(r)))
            .collect::<serde_json::Map<_, _>>(),
        "notes": notes,
    });
    if !points.is_empty() {
        v["values"] = json!(points);
    }
    if !s.steady() {
        v["times"] = json!([s.times[0], last]);
        v["largest_stable_explicit_step"] = json!(h.stable_step);
        v["stop"] = json!(match h.end {
            End::Done => "completed",
            End::BlewUp(_) => "blew_up",
            End::Exhausted(_) => "too_many_steps",
            End::Cancelled(_) => "cancelled",
        });
        if let End::BlewUp(t) | End::Exhausted(t) = h.end {
            v["stopped_at"] = json!(t);
        }
    }
    if s.dims == 1 {
        let mut cols = vec!["x".to_owned()];
        cols.extend(s.vars.iter().cloned());
        let k = s.times.len() - 1;
        let w = (s.hi[0] - s.lo[0]) / (s.nodes[0] - 1) as f64;
        let row = |i: usize| {
            let mut o = vec![s.lo[0] + w * i as f64];
            o.extend((0..s.vars.len()).map(|v| f64::from(s.frame(k, v)[i])));
            o
        };
        v["columns"] = json!(cols);
        v["final_profile"] = json!(spread(s.nodes[0], max).map(row).collect::<Vec<_>>());
    }
    if a.which.show {
        r.session
            .execute(Command::SetSimulation(Box::new(r.sim.clone())), "")
            .map_err(fail)?;
        let dims = match a.drawing {
            PdeDrawing::Surface => 3,
            _ => 2,
        };
        frame(c, &mut r, dims);
        publish(c, &base, &mut r, "solve_pde")?;
    }
    shown(&mut v, &r, a.which.show);
    Ok(Out::new(v, r.source.key()))
}
