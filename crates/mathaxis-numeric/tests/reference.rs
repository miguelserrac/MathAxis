//! Valores de referencia comprobados y propiedades del cálculo numérico.

use mathaxis_core::{
    document::{
        Command, Crossing, Document, Event, Method, Poincare, Session, SimView, Simulation,
    },
    expr::Expr,
    model::{Kind, Model},
    strings::Lang,
    S,
};
use mathaxis_numeric::{
    answer::{answer, Answer, Body, MarkKind, Rel},
    linalg::{self, Solution},
    maps::{self, Section, Sweep},
    ode::{self, Stop, System},
    phase::{equilibria, Stability},
    quad::{integrate, Quad, Status},
    system::{self, Cuts, Source},
    Control,
};
use std::f64::consts::PI;

fn doc(rows: &[&str]) -> Document {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
        s.define_missing(None);
    }
    (**s.doc()).clone()
}

fn run(rows: &[&str]) -> Answer {
    let d = doc(rows);
    let m = Model::build(&d);
    let r = m.rows.last().unwrap();
    if let Some(e) = &r.error {
        panic!("{rows:?}: {}", e.msg.text(Lang::Es));
    }
    answer(&r.kind, r.decimals, &|n| d.value(n), &Control::default())
        .unwrap()
        .unwrap_or_else(|e| panic!("{rows:?}: {}", e.text(Lang::Es)))
}

fn number(e: &Expr) -> f64 {
    mathaxis_core::program::eval_const(e, &|_| None).unwrap()
}

/// Valor de la línea `k`.
fn value(a: &Answer, k: usize) -> f64 {
    match &a.lines[k].body {
        Body::Expr(e) => number(e),
        b => panic!("{b:?}"),
    }
}

fn quad(rows: &[&str]) -> Quad {
    let d = doc(rows);
    let m = Model::build(&d);
    let r = m.rows.last().unwrap();
    match &r.kind {
        Kind::Calc(c) => match &**c {
            mathaxis_core::Calc::Integral { f, over } => {
                integrate(f, over, &|n| d.value(n), &Control::default()).unwrap()
            }
            c => panic!("{c:?}"),
        },
        k => panic!("{k:?} {:?}", r.error),
    }
}

#[track_caller]
fn close(a: f64, b: f64, tol: f64) {
    assert!(
        (a - b).abs() <= tol * (1.0 + b.abs()),
        "{a} en lugar de {b}"
    );
}

/// La integral converge al valor y el error estimado cubre el real.
#[track_caller]
fn integral(rows: &[&str], want: f64, tol: f64) {
    let q = quad(rows);
    assert_eq!(q.status, Status::Converged, "{rows:?}: {q:?}");
    close(q.value, want, tol);
    let real = (q.value - want).abs();
    assert!(
        real <= q.error * 3.0 + 4e-16 * (1.0 + want.abs()),
        "{rows:?}: error real {real:e}, estimado {:e}",
        q.error
    );
}

#[test]
fn reference_integrals() {
    integral(&["integral(sin(x), x, 0, pi)"], 2.0, 1e-14);
    integral(&["integral(x^(-1/2), x, 0, 1)"], 2.0, 1e-12);
    integral(&["integral(ln(x) x^(-1/2), x, 0, 1)"], -4.0, 1e-12);
    integral(&["integral(e^(-x^2), x, 0, inf)"], 0.886226925452758, 1e-14);
    integral(
        &[
            "f(x,y) = 1.5 sin(x) cos(y)",
            "integral2(f(x,y)^2, x, -pi, pi, y, -pi, pi)",
        ],
        22.206609902451056,
        1e-12,
    );
    integral(
        &["integral3(1, x, -1, 1, y, -sqrt(1-x^2), sqrt(1-x^2), z, -sqrt(1-x^2-y^2), sqrt(1-x^2-y^2))"],
        4.188790204786391,
        1e-9,
    );
    let r = run(&["revolve(sqrt(x), 0, 4, x)"]);
    close(value(&r, 0), 25.132741228718345, 1e-13);
}

#[test]
fn harder_integrals() {
    integral(&["integral(1/(1+x^2), x, -inf, inf)"], PI, 1e-12);
    integral(&["integral((1-x)^(-1/2), x, 0, 1)"], 2.0, 1e-11);
    integral(&["integral(x^2, x, 1, 0)"], -1.0 / 3.0, 1e-14);
    integral(&["integral(abs(x - 0.3), x, 0, 1)"], 0.29, 1e-12);
    integral(&["integral(floor(x), x, 0, 5)"], 10.0, 1e-13);
    integral(&["integral(exp(-(x-1000)^2), x, 0, inf)"], PI.sqrt(), 1e-9);
    integral(
        &["integral(exp(-10000(x-0.7123)^2), x, 0, 1)"],
        PI.sqrt() / 100.0,
        1e-11,
    );
    integral(&["integral(1/x^2, x, 1, inf)"], 1.0, 1e-12);
    integral(&["integral(exp(x), x, -inf, 0)"], 1.0, 1e-12);
    integral(&["integral2(x y, x, 0, 1, y, 0, x)"], 0.125, 1e-12);
    integral(&["integral(x, x, 0, 0)"], 0.0, 0.0);
    integral(&["integral(sin(50x)^2, x, 0, pi)"], PI / 2.0, 1e-12);
}

#[test]
fn divergent_and_undefined_integrals_are_reported() {
    for (s, want) in [
        ("integral(1/x, x, 0, 1)", Status::Divergent),
        ("integral(1/x, x, -1, 1)", Status::Divergent),
        ("integral(1/(x-0.3), x, 0, 1)", Status::Divergent),
        ("integral(1/x, x, 1, inf)", Status::Divergent),
        ("integral(1, x, 0, inf)", Status::Divergent),
        ("integral(1/x^2, x, -1, 1)", Status::Divergent),
        ("integral(tan(x), x, 0, 3)", Status::Divergent),
        ("integral(ln(x), x, -1, 1)", Status::Undefined),
        ("integral(sqrt(x), x, -2, 1)", Status::Undefined),
    ] {
        let q = quad(&[s]);
        assert_eq!(q.status, want, "{s}: {q:?}");
    }
    // Oscila sin decaer: nunca se da por buena.
    let q = quad(&["integral(sin(x), x, 0, inf)"]);
    assert_ne!(q.status, Status::Converged, "{q:?}");
}

#[test]
fn reference_roots_and_extrema() {
    let r = run(&["roots(x^3 - 2x - 5, -10, 10)"]);
    assert_eq!(r.lines.len(), 1);
    close(value(&r, 0), 2.0945514815423265, 1e-15);

    let r = run(&["extrema(x^3 - 3x, -3, 3)"]);
    let text = r.to_text(Lang::Es);
    assert_eq!(text, "Máximo: = (-1, 2)\nMínimo: = (1, -2)");
    assert_eq!(r.marks[0].kind, MarkKind::Max);

    // Raíz doble.
    let r = run(&["roots((x-1)^2 (x+2), -5, 5)"]);
    assert_eq!(r.to_text(Lang::Es), "x_{1} = -2\nRaíz múltiple: x_{2} = 1");
    let r = run(&["roots(x^2 - 2x + 1, -5, 5)"]);
    assert_eq!(r.lines.len(), 1);
    // Sin raíces falsas en polos ni saltos.
    assert_eq!(run(&["roots(1/x, -1, 1)"]).marks.len(), 0);
    assert_eq!(run(&["roots(floor(x) + 0.5, -3, 3)"]).marks.len(), 0);
    assert_eq!(run(&["roots(x^2 + 1, -3, 3)"]).marks.len(), 0);
    assert_eq!(run(&["roots(tan(x), -4, 4)"]).marks.len(), 3);
    assert_eq!(run(&["roots(sin(x), 0, 100)"]).marks.len(), 32);
    // Dos raíces muy próximas no se funden.
    assert_eq!(run(&["roots((x-0.5)(x-0.50001), 0, 1)"]).marks.len(), 2);
    assert_eq!(run(&["roots(sqrt(x), 0, 1)"]).marks.len(), 1);

    let r = run(&["extrema(abs(x - 1), -3, 3)"]);
    assert_eq!(r.marks.len(), 1);
    close(r.marks[0].at[0], 1.0, 1e-9);
    assert_eq!(run(&["extrema(x^3, -3, 3)"]).marks.len(), 0);
    assert_eq!(run(&["extrema(1/x^2, -3, 3)"]).marks.len(), 0);

    let r = run(&["intersect(x^2, x + 2, -5, 5)"]);
    assert_eq!(r.to_text(Lang::Es), "P_{1} = (-1, 1)\nP_{2} = (2, 4)");
}

#[test]
fn reference_linear_algebra() {
    let a = "A = [[2,1],[1,3]]";
    let r = run(&[a, "det(A)"]);
    assert_eq!(r.lines[0].rel, Rel::Eq);
    assert_eq!(value(&r, 0), 5.0);
    let e = linalg::eigen(&vec![vec![2.0, 1.0], vec![1.0, 3.0]]).unwrap();
    close(e.values[0].0, 1.381966011250105, 1e-15);
    close(e.values[1].0, 3.618033988749895, 1e-15);
    let r = run(&[a, "eig(A)"]);
    close(value(&r, 0), 1.381966011250105, 1e-15);
    assert_eq!(r.lines[0].rel, Rel::Eq);
    assert!(r.notes.is_empty());

    let j = vec![vec![1.0, 1.0], vec![0.0, 1.0]];
    let s = linalg::svd(&j).unwrap();
    close(s.s[0], (1.0 + 5f64.sqrt()) / 2.0, 1e-15);
    close(s.s[1], 0.618033988749895, 1e-15);
    let e = linalg::eigen(&j).unwrap();
    assert!(!e.diagonalizable);
    assert_eq!(e.values, vec![(1.0, 0.0), (1.0, 0.0)]);
    let r = run(&["eig([[1,1],[0,1]])"]);
    assert_eq!(r.notes[0].id, S::NotDiagonalizable);

    let r = run(&["eig([[0,-1],[1,0]])"]);
    let t = r.to_text(Lang::Es);
    assert!(t.contains("λ_{1} = i") && t.contains("λ_{2} = -i"), "{t}");
    let e = linalg::eigen(&vec![vec![0.0, -1.0], vec![1.0, 0.0]]).unwrap();
    close(e.values[0].1, 1.0, 1e-15);
    close(e.values[1].1, -1.0, 1e-15);
    assert!(e.diagonalizable);
}

#[test]
fn defective_matrices_of_size_three() {
    // Semejante a un bloque de Jordan 3×3 con autovalor 2.
    let j = vec![
        vec![2.0, 1.0, 0.0],
        vec![0.0, 2.0, 1.0],
        vec![0.0, 0.0, 2.0],
    ];
    let p = vec![
        vec![1.0, 2.0, 0.0],
        vec![0.0, 1.0, 3.0],
        vec![1.0, 0.0, 1.0],
    ];
    let q = linalg::inverse(&p).unwrap();
    let a = linalg::mul(&linalg::mul(&p, &j), &q);
    assert!(!linalg::eigen(&a).unwrap().diagonalizable);
    // Autovalor repetido, pero diagonalizable.
    let d = vec![
        vec![2.0, 0.0, 0.0],
        vec![0.0, 2.0, 0.0],
        vec![0.0, 0.0, 5.0],
    ];
    let a = linalg::mul(&linalg::mul(&p, &d), &q);
    assert!(linalg::eigen(&a).unwrap().diagonalizable);
}

#[test]
fn factorisations_rebuild_the_matrix() {
    let mut s = 1u64;
    let mut r = || {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (s >> 40) as f64 / (1u64 << 24) as f64 * 2.0 - 1.0
    };
    for (m, n) in [(1, 1), (3, 3), (6, 6), (5, 3), (3, 5), (12, 12)] {
        let a: Vec<Vec<f64>> = (0..m).map(|_| (0..n).map(|_| r()).collect()).collect();
        let same = |b: &Vec<Vec<f64>>, a: &Vec<Vec<f64>>| {
            for (x, y) in a.iter().flatten().zip(b.iter().flatten()) {
                assert!((x - y).abs() < 1e-12, "{m}×{n}");
            }
        };
        let (q, t) = linalg::qr(&a).unwrap();
        same(&linalg::mul(&q, &t), &a);
        let d = linalg::svd(&a).unwrap();
        let us: Vec<Vec<f64>> =
            d.u.iter()
                .map(|u| u.iter().zip(&d.s).map(|(u, s)| u * s).collect())
                .collect();
        let vt: Vec<Vec<f64>> = (0..d.s.len())
            .map(|k| d.v.iter().map(|v| v[k]).collect())
            .collect();
        same(&linalg::mul(&us, &vt), &a);
        let l = linalg::lu(&a).unwrap();
        let pa: Vec<Vec<f64>> = l.perm.iter().map(|i| a[*i].clone()).collect();
        same(&linalg::mul(&l.l, &l.u), &pa);
        if m == n {
            let i = linalg::mul(&a, &linalg::inverse(&a).unwrap());
            for (p, row) in i.iter().enumerate() {
                for (q, x) in row.iter().enumerate() {
                    assert!((x - (p == q) as u8 as f64).abs() < 1e-9);
                }
            }
            let e = linalg::eigen(&a).unwrap();
            let sum: f64 = e.values.iter().map(|v| v.0).sum();
            let tr: f64 = (0..n).map(|k| a[k][k]).sum();
            assert!((sum - tr).abs() < 1e-11);
        }
    }
}

#[test]
fn linear_systems_tell_how_many_solutions() {
    let t = |s: &str| run(&[s]).to_text(Lang::Es);
    let u = t("solve([[2,1],[1,3]], [1,2])");
    assert!(u.starts_with("Solución única\nx = [1/5, 3/5]"), "{u}");
    assert!(t("solve([[1,2],[2,4]], [1,2])").starts_with("Infinitas soluciones"));
    assert!(t("solve([[1,2],[2,4]], [1,3])").starts_with("Sistema incompatible"));
    // Lo mismo con números que no son racionales.
    let r2 = 2f64.sqrt();
    let a = vec![vec![1.0, r2], vec![r2, 2.0]];
    assert!(matches!(
        linalg::solve(&a, &vec![vec![1.0], vec![r2]]),
        Some(Solution::Infinite { .. })
    ));
    assert!(matches!(
        linalg::solve(&a, &vec![vec![1.0], vec![0.0]]),
        Some(Solution::None { .. })
    ));
    let r = run(&[
        "det([[1, 1.00000000001],[1,1]])",
        "inv([[1, 1.00000000001],[1,1]])",
    ]);
    assert_eq!(r.notes[0].id, S::IllConditioned);
}

#[test]
fn tangent_plane_reference() {
    let r = run(&[
        "a = 1.5",
        "g(x,y) = a sin(x) cos(y)",
        "tangentplane(g, 1, 0)",
    ]);
    let line = r.lines.iter().find(|l| l.rel == Rel::Approx).unwrap();
    let Body::Expr(e) = &line.body else { panic!() };
    let at = |x: i64| number(&e.subst(&|v| Some(Expr::int(if v == "x" { x } else { 0 }))));
    close(at(1), 1.262206, 1e-6);
    close(at(2) - at(1), 0.810453, 1e-6);
    let t = line.to_text(Lang::Es, false);
    assert!(t.starts_with("z ≈ 1.262206"), "{t}");
}

fn system(rows: &[&str]) -> (Document, Model, System) {
    let d = doc(rows);
    let m = Model::build(&d);
    for r in &m.rows {
        assert!(r.error.is_none(), "{:?}", r.error);
    }
    let s = System::new(&m.systems[0]).unwrap();
    (d, m, s)
}

const LORENZ: [&str; 9] = [
    "x' = σ(y-x)",
    "y' = x(ρ-z) - y",
    "z' = x y - β z",
    "x(0) = 1",
    "y(0) = 1",
    "z(0) = 1",
    "σ = 10",
    "ρ = 28",
    "β = 2.6666666666666665",
];

#[test]
fn reference_lorenz() {
    let (d, m, s) = system(&LORENZ);
    let b = s.bind(&|n| d.value(n));
    let (t0, y0) = ode::initial(&m.systems[0], &|n| d.value(n)).unwrap();
    assert_eq!(y0, [1.0, 1.0, 1.0]);
    for (method, step, tol) in [(Method::Dopri5, 0.01, 2e-6), (Method::Rk4, 1e-4, 1e-6)] {
        let cfg = Simulation {
            method,
            step,
            duration: 1.0,
            rtol: 1e-10,
            atol: 1e-12,
            ..Default::default()
        };
        let t = ode::track(&b, t0, &y0, &cfg, &Control::default());
        assert_eq!(t.stop, Stop::End);
        let end = t.state(t.len() - 1);
        for (a, b) in end.iter().zip([-9.378570, -8.357034, 29.362325]) {
            assert!((a - b).abs() < tol, "{method:?}: {end:?}");
        }
    }
}

#[test]
fn harmonic_oscillator_returns_and_keeps_energy() {
    let (d, m, s) = system(&["x'' = -x", "x(0) = 1", "x'(0) = 0"]);
    let b = s.bind(&|n| d.value(n));
    let (t0, y0) = ode::initial(&m.systems[0], &|n| d.value(n)).unwrap();
    let cfg = Simulation {
        duration: 2.0 * PI,
        rtol: 1e-11,
        atol: 1e-12,
        ..Default::default()
    };
    let t = ode::track(&b, t0, &y0, &cfg, &Control::default());
    close(t.state(t.len() - 1)[0], 1.0, 1e-9);
    for i in 0..t.len() {
        let y = t.state(i);
        close(y[0] * y[0] + y[1] * y[1], 1.0, 1e-8);
        // La salida densa sigue al coseno también entre pasos.
        close(y[0], t.t[i].cos(), 1e-8);
    }
}

#[test]
fn integrators_have_their_order() {
    let (d, _, s) = system(&["y' = y cos(t)", "y(0) = 1"]);
    let b = s.bind(&|n| d.value(n));
    let end = |step: f64| {
        let cfg = Simulation {
            method: Method::Rk4,
            step,
            duration: 2.0,
            ..Default::default()
        };
        let t = ode::track(&b, 0.0, &[1.0], &cfg, &Control::default());
        (t.state(t.len() - 1)[0] - 2f64.sin().exp()).abs()
    };
    let ratio = end(0.1) / end(0.05);
    assert!((12.0..22.0).contains(&ratio), "{ratio}");
}

#[test]
fn difficult_systems_are_reported() {
    let go = |rows: &[&str], y0: &[f64], duration: f64| {
        let (d, _, s) = system(rows);
        let b = s.bind(&|n| d.value(n));
        let cfg = Simulation {
            method: Method::Dopri5,
            duration,
            rtol: 1e-6,
            atol: 1e-8,
            ..Default::default()
        };
        ode::track(&b, 0.0, y0, &cfg, &Control::default())
    };
    let t = go(&["y' = y^2"], &[1.0], 5.0);
    assert!(
        matches!(t.stop, Stop::Diverged | Stop::MinStep),
        "{:?}",
        t.stop
    );
    let t = go(&["y' = -100000(y - cos(t))"], &[0.0], 1.0);
    assert!(t.stiff, "{} pasos", t.steps);
    assert!(!go(&["x' = y", "y' = -x"], &[1.0, 0.0], 50.0).stiff);
    let t = go(&["y' = -1/(2y)"], &[1.0], 5.0);
    assert_ne!(t.stop, Stop::End);
}

#[test]
fn trajectories_are_bounded_in_memory() {
    let (d, _, s) = system(&LORENZ);
    let b = s.bind(&|n| d.value(n));
    let cfg = Simulation {
        method: Method::Rk4,
        step: 0.001,
        duration: 300.0,
        ..Default::default()
    };
    let t = ode::track(&b, 0.0, &[1.0, 1.0, 1.0], &cfg, &Control::default());
    assert_eq!(t.stop, Stop::End);
    assert!(t.len() <= ode::MAX_POINTS + 1);
    assert!(t.t.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(*t.t.last().unwrap(), 300.0);
}

#[test]
fn logistic_map() {
    let d = doc(&["map: x -> r x (1 - x)", "r = 3.2"]);
    let m = Model::build(&d);
    let Kind::Map { var, rhs, .. } = &m.rows[0].kind else {
        panic!("{:?}", m.rows[0])
    };
    let p = maps::compile_map(var, rhs).unwrap();
    let b = p.bind(&|n| d.value(n));
    let c = maps::cycle(&b, 0.3);
    assert_eq!(c.len(), 2);
    close(c[0], 0.513044509532630, 1e-13);
    close(c[1], 0.799455490467370, 1e-13);

    let sweep = Sweep {
        from: 2.8,
        to: 4.0,
        count: 13,
    };
    let g = maps::map_bifurcation(&b, "r", &sweep, 0.5, 2000, 200, &Control::default());
    let at = |i: usize| {
        g.points
            .iter()
            .filter(|q| q[0] == sweep.at(i) as f32)
            .count()
    };
    assert_eq!(at(0), 1);
    assert_eq!(at(4), 2);
    assert!(at(9) > 50, "{}", at(9));
}

#[test]
fn ode_sections() {
    // Van der Pol: todas las órbitas tienen la misma amplitud máxima, ≈ 2.
    let (d, _, s) = system(&["x' = y", "y' = μ(1 - x^2) y - x", "μ = 1"]);
    let b = s.bind(&|n| d.value(n));
    let cfg = Simulation {
        duration: 100.0,
        ..Default::default()
    };
    let v = maps::section(
        &b,
        0.0,
        &[0.5, 0.0],
        0,
        Section::Maxima,
        50.0,
        10,
        &cfg,
        &Control::default(),
    )
    .unwrap();
    assert_eq!(v.len(), 10);
    for x in &v {
        close(*x, 2.008619860874843, 1e-6);
    }
    let kind = Section::Poincare {
        state: 0,
        level: 0.0,
    };
    let v = maps::section(
        &b,
        0.0,
        &[0.5, 0.0],
        1,
        kind,
        50.0,
        10,
        &cfg,
        &Control::default(),
    )
    .unwrap();
    assert!(v.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-6), "{v:?}");
}

#[test]
fn equilibria_are_classified() {
    let get = |rows: &[&str], region: &[[f64; 2]]| {
        let (d, m, _) = system(rows);
        equilibria(&m.systems[0], region, &|n| d.value(n), &Control::default())
            .unwrap()
            .points
    };
    let r = [[-5.0, 5.0], [-5.0, 5.0]];
    let lv = get(&["x' = x(1 - y)", "y' = -y(1 - x)"], &r);
    assert_eq!(lv.len(), 2);
    assert_eq!(lv[0].stability, Stability::Saddle);
    assert_eq!(lv[1].stability, Stability::Center);
    close(lv[1].at[0], 1.0, 1e-12);
    let p = get(&["θ'' = -sin(θ) - 0.2 θ'"], &r);
    assert_eq!(p.len(), 3);
    assert_eq!(p[1].stability, Stability::StableFocus);
    assert_eq!(p[0].stability, Stability::Saddle);
    let (d, m, _) = system(&LORENZ);
    let e = equilibria(
        &m.systems[0],
        &[[-30.0, 30.0], [-30.0, 30.0], [0.0, 50.0]],
        &|n| d.value(n),
        &Control::default(),
    )
    .unwrap();
    assert_eq!(e.points.len(), 3);
}

#[test]
fn long_calculations_can_be_cancelled() {
    let ctl = Control::with_timeout(std::time::Duration::from_millis(100));
    let d = doc(&["integral3(abs(sin(37x y z)) sqrt(abs(x-y)), x, 0, 9, y, 0, 9, z, 0, 9)"]);
    let m = Model::build(&d);
    let from = std::time::Instant::now();
    let a = answer(&m.rows[0].kind, false, &|_| None, &ctl)
        .unwrap()
        .unwrap();
    assert!(from.elapsed().as_secs_f64() < 3.0);
    assert!(
        matches!(&a.lines[0].body, Body::Text(m) if m.id == S::Cancelled),
        "{a:?}"
    );
}

#[test]
fn exact_and_approximate_results_are_told_apart() {
    let t = |rows: &[&str]| run(rows).to_text(Lang::Es);
    assert_eq!(t(&["1/2 + 1/3"]), "= 5/6\n≈ 0.8333333333333334");
    assert_eq!(t(&["2 + 2"]), "= 4");
    assert_eq!(t(&["a = 1.5", "2a"]), "= 3");
    assert!(t(&["sqrt(2)"]).starts_with("= sqrt(2)\n≈ 1.4142135623"));
    assert_eq!(t(&["ln(-1)"]), "No está definido");
    assert_eq!(t(&["diff(x^3, x)"]), "= 3x^2");
}

fn solve(rows: &[&str], cfg: Simulation) -> system::Run {
    let d = doc(rows);
    let m = Model::build(&d);
    for r in &m.rows {
        assert!(r.error.is_none(), "{:?}", r.error);
    }
    let src = Source::of(&m, 0).unwrap();
    let cuts = Cuts::of(&m, &src, &cfg).unwrap();
    system::run(&src, &cfg, &cuts, &|n| d.value(n), &Control::default()).unwrap()
}

const ROBERTSON: [&str; 6] = [
    "x' = -0.04 x + 1e4 y z",
    "y' = 0.04 x - 1e4 y z - 3e7 y^2",
    "z' = 3e7 y^2",
    "x(0) = 1",
    "y(0) = 0",
    "z(0) = 0",
];

#[test]
fn stiff_reference_robertson() {
    for method in [Method::Radau, Method::Auto] {
        let cfg = Simulation {
            method,
            duration: 40.0,
            rtol: 1e-9,
            atol: 1e-13,
            ..Default::default()
        };
        let r = solve(&ROBERTSON, cfg);
        let t = &r.tracks[0];
        assert_eq!(t.stop, Stop::End);
        assert_eq!(t.switched.is_some(), method == Method::Auto);
        let y = t.state(t.len() - 1);
        close(y[0], 0.7158270687, 2e-10);
        close(y[1], 9.18553e-6, 1e-10);
        close(y[2], 0.2841637457, 2e-10);
        close(y.iter().sum::<f64>(), 1.0, 1e-12);
        assert!(t.steps < 6000, "{method:?}: {} pasos", t.steps);
    }
}

#[test]
fn stiff_reference_van_der_pol() {
    let rows = [
        "x' = y",
        "y' = μ (1 - x^2) y - x",
        "x(0) = 2",
        "y(0) = 0",
        "μ = 1000",
    ];
    for method in [Method::Radau, Method::Auto] {
        let cfg = |duration| Simulation {
            method,
            duration,
            rtol: 1e-8,
            atol: 1e-10,
            ..Default::default()
        };
        let r = solve(&rows, cfg(500.0));
        let t = &r.tracks[0];
        let y = t.state(t.len() - 1);
        close(y[0], 1.596769, 5e-7);
        close(y[1], -1.03039e-3, 5e-9);
        // Un ciclo completo pasa por los dos saltos rápidos.
        let r = solve(&rows, cfg(3000.0));
        let t = &r.tracks[0];
        assert_eq!(t.stop, Stop::End);
        assert!(t.steps < 5000, "{} pasos", t.steps);
        let x = t.series(0);
        assert!(x.iter().any(|v| *v < -1.9) && x.iter().all(|v| v.abs() < 2.1));
    }
}

#[test]
fn implicit_method_has_order_five_and_follows_soft_systems() {
    // Con la tolerancia, el error baja y la salida densa sigue a la solución.
    let mut last = 1.0;
    for rtol in [1e-4, 1e-7, 1e-10] {
        let cfg = Simulation {
            method: Method::Radau,
            duration: 10.0,
            rtol,
            atol: rtol,
            ..Default::default()
        };
        let r = solve(&["x'' = -x", "x(0) = 1", "x'(0) = 0"], cfg);
        let t = &r.tracks[0];
        let worst = (0..t.len())
            .map(|i| (t.state(i)[0] - t.t[i].cos()).abs())
            .fold(0.0, f64::max);
        assert!(
            worst < last * 0.1 && worst < 300.0 * rtol,
            "{rtol}: {worst}"
        );
        last = worst;
    }
}

#[test]
fn automatic_method_only_switches_when_needed() {
    let cfg = Simulation {
        duration: 20.0,
        ..Default::default()
    };
    assert_eq!(cfg.method, Method::Auto);
    let explicit = Simulation {
        method: Method::Dopri5,
        ..cfg.clone()
    };
    let (a, b) = (solve(&LORENZ, cfg), solve(&LORENZ, explicit));
    assert_eq!(a.tracks, b.tracks);
    assert_eq!(a.tracks[0].switched, None);
    // Sin derivada simbólica o con un segundo miembro indefinido no hay fallos.
    let cfg = Simulation {
        method: Method::Radau,
        duration: 5.0,
        ..Default::default()
    };
    let r = solve(&["y' = -1/(2y)", "y(0) = 1"], cfg.clone());
    assert_ne!(r.tracks[0].stop, Stop::End);
    let r = solve(&["y' = -50 floor(y) - y", "y(0) = 0.5"], cfg.clone());
    assert_eq!(r.tracks[0].stop, Stop::End);
    let r = solve(&["y' = y^2", "y(0) = 1"], cfg);
    let t = &r.tracks[0];
    assert!(matches!(t.stop, Stop::Diverged | Stop::MinStep));
    close(*t.t.last().unwrap(), 1.0, 1e-6);
}

fn event(expr: &str, direction: Crossing, stop: bool) -> Event {
    Event {
        expr: expr.into(),
        direction,
        stop,
    }
}

#[test]
fn events_are_located() {
    for method in [Method::Dopri5, Method::Radau, Method::Rk4] {
        let cfg = Simulation {
            method,
            step: 0.01,
            duration: 10.0,
            rtol: 1e-10,
            atol: 1e-12,
            events: vec![
                event("x", Crossing::Both, false),
                event("x' = a", Crossing::Down, false),
                event("tan(t)", Crossing::Both, false),
            ],
            ..Default::default()
        };
        let r = solve(&["x'' = -x", "x(0) = 1", "x'(0) = 0", "a = 0"], cfg);
        let hits = &r.tracks[0].hits;
        let at = |k| -> Vec<f64> { hits.iter().filter(|h| h.event == k).map(|h| h.t).collect() };
        // cos t se anula en π/2 + kπ; −sin t baja por cero en 2πk, sin contar el inicio.
        let x = at(0);
        assert_eq!(x.len(), 3, "{method:?} {x:?}");
        for (k, t) in x.iter().enumerate() {
            close(*t, PI * (k as f64 + 0.5), 1e-7);
        }
        let v = at(1);
        assert_eq!(v.len(), 1, "{v:?}");
        close(v[0], 2.0 * PI, 1e-7);
        // Los polos de la tangente no son ceros.
        assert_eq!(at(2).len(), 3, "{:?}", at(2));
        assert!(hits.windows(2).all(|w| w[0].t <= w[1].t));
    }
}

#[test]
fn a_terminal_event_stops_the_solution() {
    // Caída libre desde 20 m: llega al suelo en √(2h/g).
    let cfg = Simulation {
        duration: 50.0,
        events: vec![event("y", Crossing::Down, true)],
        ..Default::default()
    };
    let r = solve(&["y'' = -9.8", "y(0) = 20", "y'(0) = 0"], cfg);
    let t = &r.tracks[0];
    assert_eq!(t.stop, Stop::Event(0));
    let end = (40.0f64 / 9.8).sqrt();
    close(*t.t.last().unwrap(), end, 1e-9);
    close(t.state(t.len() - 1)[0], 0.0, 1e-9);
    close(t.state(t.len() - 1)[1], -9.8 * end, 1e-8);
    assert!(t.t.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(r.events("y").rows.len(), 1);
}

#[test]
fn poincare_sections() {
    let cut = |expr: &str, direction, keep, duration| Simulation {
        view: SimView::Poincare,
        duration,
        poincare: Poincare {
            expr: expr.into(),
            direction,
            transient: 40.0,
            keep,
        },
        ..Default::default()
    };
    // Todos los cortes de Lorenz están en el plano y suben.
    let r = solve(&LORENZ, cut("z = 27", Crossing::Up, 300, 40.0));
    let t = &r.tracks[0];
    assert_eq!((t.len(), t.stop), (300, Stop::End));
    for i in 0..t.len() {
        let y = t.state(i);
        close(y[2], 27.0, 1e-6);
        assert!(y[0] * y[1] - 8.0 / 3.0 * y[2] > 0.0);
        assert!(t.t[i] >= 40.0);
    }
    // Un oscilador forzado y amortiguado repite el mismo punto en cada periodo.
    let forced = ["x'' = -x - 0.5 x' + cos(2 t)", "x(0) = 1", "x'(0) = 0"];
    let r = solve(&forced, cut("sin(t)", Crossing::Both, 50, 40.0));
    let t = &r.tracks[0];
    assert_eq!(t.len(), 50);
    for i in 0..t.len() {
        close(t.state(i)[0], -0.3, 1e-4);
        close(t.state(i)[1], 0.2, 1e-4);
    }
    // Si no la cruza nunca, termina y no se inventa puntos.
    let r = solve(&forced, cut("x = 100", Crossing::Up, 50, 5.0));
    assert!(r.tracks[0].is_empty());
}

#[test]
fn bad_sections_are_explained() {
    let d = doc(&LORENZ);
    let m = Model::build(&d);
    let src = Source::of(&m, 0).unwrap();
    for bad in ["q - 1", "x +", "[x, y]", ""] {
        let mut cfg = Simulation {
            view: SimView::Poincare,
            ..Default::default()
        };
        cfg.poincare.expr = bad.into();
        assert!(Cuts::of(&m, &src, &cfg).is_err(), "{bad}");
    }
}
