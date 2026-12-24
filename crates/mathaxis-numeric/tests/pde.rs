//! Soluciones de EDP comparadas con las exactas.

use mathaxis_core::{
    document::{EdgeRule, Simulation},
    model::PdeSystem,
    strings::{Msg, S},
    Command, Model, Session,
};
use mathaxis_numeric::{
    pde::{self, End, Scheme, Solution},
    Control,
};
use std::f64::consts::PI;

fn system(rows: &[&str]) -> PdeSystem {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    let m = Model::build(s.doc());
    for (r, t) in m.rows.iter().zip(rows) {
        assert!(r.error.is_none(), "{t}: {:?}", r.error);
    }
    m.pdes[0].clone()
}

fn attempt(rows: &[&str], sim: &Simulation, stops: &[f64]) -> Result<Solution, Msg> {
    pde::solve(&system(rows), sim, stops, &|_| None, &Control::default())
}

fn solve(rows: &[&str], stops: &[f64]) -> Solution {
    let s = attempt(rows, &Simulation::default(), stops).unwrap();
    assert_eq!(s.health.end, End::Done, "{rows:?}: {:?}", s.health);
    s
}

#[test]
fn heat_matches_the_reference_value() {
    let s = solve(
        &[
            "pde: u_t = u_xx, x = 0..1, t = 0..0.2",
            "u(x, 0) = sin(pi x)",
            "u(0, t) = 0",
            "u(1, t) = 0",
        ],
        &[0.1],
    );
    let u = s.value(0, [0.5, 0.0], 0.1).unwrap();
    assert!(
        (u - 0.372_707_838_853_438).abs() < 1e-7,
        "{u}: {:?}",
        s.health
    );
    assert_eq!(s.health.scheme, Scheme::Chebyshev);
    // El error que se anuncia acota el verdadero en todo el tiempo.
    let e = s.health.error.unwrap();
    for t in [0.03, 0.1, 0.17] {
        let exact = (-PI * PI * t).exp() * (PI * 0.3).sin();
        let d = (s.value(0, [0.3, 0.0], t).unwrap() - exact).abs();
        assert!(d <= e && e < 1e-5, "{d} {e}");
    }
}

#[test]
fn neumann_moving_and_robin_edges() {
    // Extremos aislados sin escribirlos: el coseno se apaga y la media queda.
    let s = solve(
        &[
            "pde: u_t = u_xx, x = 0..1, t = 0..0.1",
            "u(x, 0) = 2 + cos(pi x)",
        ],
        &[0.1],
    );
    let exact = 2.0 + (-PI * PI * 0.1f64).exp();
    assert!((s.value(0, [0.0, 0.0], 0.1).unwrap() - exact).abs() < 1e-6);
    assert_eq!(s.health.assumed, 2);
    // u = e^(-t) sin(x) con el extremo derecho móvil y la pendiente impuesta.
    let s = solve(
        &[
            "pde: u_t = u_xx, x = 0..2, t = 0..1",
            "u(x, 0) = sin(x)",
            "u_x(0, t) = e^(-t)",
            "u(2, t) = e^(-t) sin(2)",
        ],
        &[1.0],
    );
    let d = s.value(0, [0.7, 0.0], 1.0).unwrap() - (-1.0f64).exp() * 0.7f64.sin();
    assert!(d.abs() < 1e-6, "{d}");
    // Robin: u = e^(-t) cos(x) cumple u_x = -tan(1) u en x = 1.
    let s = solve(
        &[
            "pde: u_t = u_xx, x = 0..1, t = 0..1",
            "u(x, 0) = cos(x)",
            "u_x(0, t) = 0",
            "u_x(1, t) = -tan(1) u",
        ],
        &[1.0],
    );
    let d = s.value(0, [0.5, 0.0], 1.0).unwrap() - (-1.0f64).exp() * 0.5f64.cos();
    assert!(d.abs() < 1e-6, "{d}");
}

#[test]
fn waves_keep_their_shape() {
    let s = solve(
        &[
            "pde: u_tt = 4 u_xx, x = 0..1, t = 0..3",
            "u(x, 0) = sin(2 pi x)",
            "u_t(x, 0) = 0",
            "u(0, t) = 0",
            "u(1, t) = 0",
        ],
        &[2.9],
    );
    assert_eq!(s.health.scheme, Scheme::Explicit);
    let exact = (2.0 * PI * 0.2).sin() * (4.0 * PI * 2.9).cos();
    let d = s.value(0, [0.2, 0.0], 2.9).unwrap() - exact;
    assert!(d.abs() < 1e-4, "{d}: {:?}", s.health);
}

#[test]
fn advection_periodic_and_leaving() {
    let s = solve(
        &[
            "pde: u_t = -u_x, x = 0..1, t = 0..2",
            "u(x, 0) = e^(-200 (x - 0.5)^2)",
            "u(0, t) = u(1, t)",
        ],
        &[2.0],
    );
    // Tras dos vueltas vuelve al mismo sitio.
    let d = s.value(0, [0.5, 0.0], 2.0).unwrap() - 1.0;
    assert!(d.abs() < 0.012 && d.abs() < s.health.error.unwrap(), "{d}");
    // Sin condición a la salida, el pulso se va sin dejar rastro.
    let s = solve(
        &[
            "pde: u_t = -u_x, x = 0..1, t = 0..2",
            "u(x, 0) = e^(-200 (x - 0.5)^2)",
            "u(0, t) = 0",
        ],
        &[2.0],
    );
    let left = s.at_time(0, 2.0).iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(left < 1e-5, "{left}");
}

#[test]
fn laplace_poisson_and_nonlinear_equilibria() {
    // u = sin(πx) sinh(πy) / sinh(π)
    let s = solve(
        &[
            "pde: u_xx + u_yy = 0, x = 0..1, y = 0..1",
            "u(0, y) = 0",
            "u(1, y) = 0",
            "u(x, 0) = 0",
            "u(x, 1) = sin(pi x)",
        ],
        &[],
    );
    assert!(s.steady());
    let u = s.value(0, [0.5, 0.5], 0.0).unwrap();
    let exact = (PI / 2.0).sinh() / PI.sinh();
    assert!((u - exact).abs() < 1e-6, "{u} {exact}");
    assert!(s.health.error.unwrap() < 1e-4);
    // Poisson en una dimensión con una pendiente impuesta: u = x² - 1.
    let s = solve(&["pde: u_xx = 2, x = 0..1", "u_x(0) = 0", "u(1) = 0"], &[]);
    let u = s.value(0, [0.5, 0.0], 0.0).unwrap();
    assert!((u + 0.75).abs() < 1e-6, "{u}");
    // Bratu: u'' = -e^u, con máximo conocido 0.140539214400472.
    let s = solve(
        &["pde: u_xx + e^u = 0, x = 0..1", "u(0) = 0", "u(1) = 0"],
        &[],
    );
    let u = s.value(0, [0.5, 0.0], 0.0).unwrap();
    assert!((u - 0.140_539_214_4).abs() < 1e-7, "{u}");
}

#[test]
fn higher_orders_and_systems() {
    // Solitón de KdV: 2 sech²(x - 4t) avanza sin deformarse.
    let s = solve(
        &[
            "pde: u_t = -6 u u_x - u_xxx, x = -10..10, t = 0..1",
            "u(x, 0) = 2/cosh(x)^2",
            "u(-10, t) = u(10, t)",
        ],
        &[1.0],
    );
    let u = s.value(0, [4.0, 0.0], 1.0).unwrap();
    assert!((u - 2.0).abs() < 0.03, "{u}: {:?}", s.health);
    // Viga apoyada: u = sin(πx) cos(π²t).
    let s = solve(
        &[
            "pde: u_tt = -u_xxxx, x = 0..1, t = 0..0.3",
            "u(x, 0) = sin(pi x)",
            "u_t(x, 0) = 0",
            "u(0, t) = 0",
            "u(1, t) = 0",
        ],
        &[0.3],
    );
    let d = s.value(0, [0.5, 0.0], 0.3).unwrap() - (PI * PI * 0.3).cos();
    assert!(d.abs() < 2e-3, "{d}");
    // Schrödinger libre como sistema real: la norma se conserva.
    let s = solve(
        &[
            "pde: u_t = -v_xx, x = 0..1, t = 0..0.05",
            "pde: v_t = u_xx",
            "u(x, 0) = sin(pi x)",
            "v(x, 0) = 0",
            "u(0, t) = 0",
            "u(1, t) = 0",
            "v(0, t) = 0",
            "v(1, t) = 0",
        ],
        &[0.05],
    );
    assert_eq!(s.health.scheme, Scheme::Explicit);
    let u = s.value(0, [0.5, 0.0], 0.05).unwrap();
    assert!((u - (PI * PI * 0.05).cos()).abs() < 1e-5, "{u}");
}

#[test]
fn two_dimensions_and_reactions() {
    let s = solve(
        &[
            "pde: u_t = laplacian(u), x = 0..1, y = 0..2, t = 0..0.05",
            "u(x, y, 0) = sin(pi x) cos(pi y)",
            "u(0, y, t) = 0",
            "u(1, y, t) = 0",
        ],
        &[0.05],
    );
    assert_eq!(s.nodes, [65, 129]);
    let u = s.value(0, [0.5, 1.0], 0.05).unwrap();
    let exact = -(-2.0 * PI * PI * 0.05f64).exp();
    assert!((u - exact).abs() < 1e-5, "{u} {exact}");
    // La derivada cruzada: u = x y t no cambia de forma.
    let s = solve(
        &[
            "pde: u_t = 0.1 laplacian(u) + 0.1 u_xy - 0.1 t + x y, x = 0..1, y = 0..1, t = 0..1",
            "u(x, y, 0) = 0",
            "u(0, y, t) = 0",
            "u(1, y, t) = y t",
            "u(x, 0, t) = 0",
            "u(x, 1, t) = x t",
        ],
        &[1.0],
    );
    let u = s.value(0, [0.4, 0.6], 1.0).unwrap();
    assert!((u - 0.24).abs() < 1e-6, "{u}");
    // Gray-Scott: la reacción se extiende y las concentraciones no se disparan.
    let mut sim = Simulation::default();
    sim.pde.nodes = 64;
    let s = attempt(
        &[
            "pde: u_t = 0.16 laplacian(u) - u v^2 + 0.037 (1 - u), x = 0..128, y = 0..128, t = 0..1500",
            "pde: v_t = 0.08 laplacian(v) + u v^2 - 0.097 v",
            "u(x, y, 0) = 1 - 0.5 e^(-((x - 64)^2 + (y - 64)^2)/150)",
            "v(x, y, 0) = 0.25 e^(-((x - 64)^2 + (y - 64)^2)/150)",
            "u(0, y, t) = u(128, y, t)",
            "u(x, 0, t) = u(x, 128, t)",
        ],
        &sim,
        &[],
    )
    .unwrap();
    assert_eq!(s.health.end, End::Done);
    let far = s.value(1, [64.0, 44.0], 1500.0).unwrap();
    // El mismo valor sale de otro programa con pasos cortos.
    assert!((far - 0.0385).abs() < 2e-3, "{far} {:?}", s.range);
    assert!(
        s.range[1][1] < 1.0 && s.range[0][0] > -0.01,
        "{:?}",
        s.range
    );
}

#[test]
fn stability_is_checked_and_reported() {
    let rows = [
        "pde: u_t = u_xx, x = 0..1, t = 0..0.1",
        "u(x, 0) = sin(pi x)",
        "u(0, t) = 0",
        "u(1, t) = 0",
    ];
    let mut sim = Simulation::default();
    sim.pde.nodes = 50;
    let limit = attempt(&rows, &sim, &[]).unwrap().health.stable_step;
    assert!(
        (limit - 2.78 / (16.0 / 3.0 * 2500.0)).abs() < 1e-9,
        "{limit}"
    );
    sim.pde.step = limit * 0.9;
    let s = attempt(&rows, &sim, &[0.1]).unwrap();
    assert!(!s.health.unstable && s.health.scheme == Scheme::Fixed);
    assert!((s.value(0, [0.5, 0.0], 0.1).unwrap() - 0.372_707_8).abs() < 1e-5);
    // Un poco por encima del límite, el error crece y se avisa.
    sim.pde.step = limit * 1.3;
    let s = attempt(&rows, &sim, &[]).unwrap();
    assert!(s.health.unstable);
    // El calor hacia atrás no se intenta.
    let back = attempt(
        &["pde: u_t = -u_xx", "u(x, 0) = x"],
        &Simulation::default(),
        &[],
    );
    assert_eq!(back.unwrap_err().id, S::PdeIllPosed);
    let cross = attempt(
        &[
            "pde: u_t = 0.01 laplacian(u) + u_xy, y = 0..1",
            "u(x, y, 0) = x",
        ],
        &Simulation::default(),
        &[],
    );
    assert_eq!(cross.unwrap_err().id, S::PdeIllPosed);
    // Una reacción que explota se detiene y dice cuándo.
    let s = attempt(
        &["pde: u_t = u_xx + u^2, t = 0..5", "u(x, 0) = 1"],
        &Simulation::default(),
        &[],
    )
    .unwrap();
    assert!(
        matches!(s.health.end, End::BlewUp(t) if (t - 1.0).abs() < 1e-3),
        "{:?}",
        s.health
    );
    // Sin ningún valor fijo hay infinitas soluciones.
    let free = attempt(&["pde: u_xx = 0"], &Simulation::default(), &[]);
    assert_eq!(free.unwrap_err().id, S::PdeNeedsValue);
    let none = attempt(&["pde: u_t = u_xx"], &Simulation::default(), &[]);
    assert_eq!(none.unwrap_err().id, S::PdeNeedsInit);
}

#[test]
fn default_edges_follow_the_option() {
    let mut sim = Simulation::default();
    let rows = ["pde: u_t = u_xx, t = 0..0.1", "u(x, 0) = sin(2 pi x) + 1"];
    sim.pde.edges = EdgeRule::Periodic;
    let s = attempt(&rows, &sim, &[0.1]).unwrap();
    let exact = 1.0 + (-4.0 * PI * PI * 0.1f64).exp();
    assert!((s.value(0, [0.25, 0.0], 0.1).unwrap() - exact).abs() < 1e-6);
    let (a, b) = (s.frame(100, 0)[0], s.frame(100, 0)[200]);
    assert_eq!(a, b);
    sim.pde.edges = EdgeRule::Zero;
    let s = attempt(&rows, &sim, &[]).unwrap();
    assert_eq!(s.value(0, [0.0, 0.0], 0.05).unwrap(), 0.0);
    // La cancelación detiene el cálculo sin error.
    let ctl = Control::default();
    ctl.cancel();
    let s = pde::solve(&system(&rows), &sim, &[], &|_| None, &ctl).unwrap();
    assert!(matches!(s.health.end, End::Cancelled(_)));
}
