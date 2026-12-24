//! Exponentes de Lyapunov, cuencas y fractales.

use mathaxis_core::{
    model::{Fractal, Kind},
    Command, Model, Session,
};
use mathaxis_numeric::{
    basins::{Basins, Fate, Shape},
    fractal::{End, Orbits},
    lyapunov::{exponents, map_derivative, map_exponent, Effort, Exponents, Motion},
    maps,
    ode::{initial, System},
    system::Source,
    Control,
};

fn model(rows: &[&str]) -> (Session, Model) {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    s.define_missing(None);
    let m = Model::build(s.doc());
    for r in &m.rows {
        assert!(r.error.is_none(), "{rows:?} {:?}", r.error);
    }
    (s, m)
}

fn lyapunov(rows: &[&str]) -> Exponents {
    let (s, m) = model(rows);
    let v = |n: &str| s.doc().value(n);
    let Some(Source::Ode(o)) = Source::of(&m, 0) else {
        panic!()
    };
    let sys = System::new(&o).unwrap();
    let (t0, y0) = initial(&o, &v).unwrap();
    let sim = s.doc().simulation(&o.key());
    exponents(
        &sys.bind(&v),
        t0,
        &y0,
        &sim,
        Effort::FULL,
        &Control::default(),
    )
    .unwrap()
}

#[test]
fn lorenz_is_chaotic() {
    let e = lyapunov(&[
        "x' = 10 (y - x)",
        "y' = x (28 - z) - y",
        "z' = x y - 8/3 z",
        "x(0) = 1",
        "y(0) = 1",
        "z(0) = 1",
    ]);
    println!("{e:?}");
    assert!((e.values[0] - 0.906).abs() < 0.02, "{e:?}");
    assert!(e.values[1].abs() < 0.01, "{e:?}");
    // La suma es la divergencia del campo, constante en Lorenz.
    let sum: f64 = e.values.iter().sum();
    assert!((sum + 41.0 / 3.0).abs() < 1e-6, "{sum}");
    assert_eq!(e.motion(), Motion::Chaos);
    assert!((e.dimension().unwrap() - 2.062).abs() < 0.01);
}

#[test]
fn cycles_and_equilibria_are_not_chaotic() {
    // Ciclo límite de Van der Pol: un exponente nulo y otro negativo.
    let e = lyapunov(&["x' = y", "y' = (1 - x^2) y - x"]);
    assert!(e.values[0].abs() < 2e-3 && e.values[1] < -0.9, "{e:?}");
    assert_eq!(e.motion(), Motion::Neutral);
    // Sistema lineal: los exponentes son las partes reales de los autovalores.
    let e = lyapunov(&["x' = -x + y", "y' = -3 y"]);
    assert!((e.values[0] + 1.0).abs() < 1e-3, "{e:?}");
    assert!((e.values[1] + 3.0).abs() < 1e-3, "{e:?}");
    assert_eq!(e.motion(), Motion::Settles);
}

#[test]
fn the_logistic_map_has_its_known_exponent() {
    let run = |r: f64| {
        let (_, m) = model(&["map: x -> r x (1 - x)", "x(0) = 0.4"]);
        let Some(Source::Map(s)) = Source::of(&m, 0) else {
            panic!()
        };
        let v = |n: &str| (n == "r").then_some(r);
        let f = maps::compile_map(&s.var, &s.rhs).unwrap();
        let d = map_derivative(&s.var, &s.rhs).unwrap();
        map_exponent(&f.bind(&v), &d.bind(&v), 0.4, 1000, 400_000).unwrap()
    };
    // En r = 4 vale ln 2.
    let e = run(4.0);
    assert!((e.values[0] - 2f64.ln()).abs() < 5e-3, "{e:?}");
    // En un punto fijo es ln|2 − r|.
    let e = run(2.5);
    assert!((e.values[0] - 0.5f64.ln()).abs() < 1e-9, "{e:?}");
    assert_eq!(run(3.2).motion(), Motion::Settles);
}

fn fractal(row: &str) -> Orbits {
    let (s, m) = model(&[row]);
    let Kind::Fractal(f) = &m.rows[0].kind else {
        panic!("{row}: {:?}", m.rows[0].kind)
    };
    let f: &Fractal = f;
    Orbits::new(f, &|n| s.doc().value(n)).unwrap()
}

#[test]
fn escape_times() {
    let o = fractal("complex: mandelbrot(z^2 + c)");
    let b = o.bind(&|_| None);
    let mut ev = b.evaluator();
    assert_eq!(o.degree, 2.0);
    for c in [
        [0.0, 0.0],
        [-1.0, 0.0],
        [-0.12, 0.74],
        [0.25, 0.0],
        [-2.0, 0.0],
    ] {
        assert_eq!(o.follow(&mut ev, c), End::Inside, "{c:?}");
    }
    for c in [[1.0, 0.0], [0.3, 0.0], [-2.1, 0.0], [0.0, 1.1]] {
        assert!(matches!(o.follow(&mut ev, c), End::Escaped(_)), "{c:?}");
    }
    // El número de iteraciones varía sin saltos.
    let k = |x: f64, ev: &mut _| match o.follow(ev, [x, 0.0]) {
        End::Escaped(k) => k,
        e => panic!("{e:?}"),
    };
    let v: Vec<f64> = (0..400)
        .map(|i| k(0.3 + f64::from(i) * 0.005, &mut ev))
        .collect();
    assert!(
        v.windows(2).all(|w| w[1] < w[0] && w[0] - w[1] < 0.8),
        "{v:?}"
    );
    let j = fractal("complex: julia(z^3 + 0.4)");
    assert_eq!(j.degree, 3.0);
}

#[test]
fn newton_finds_the_roots() {
    let o = fractal("complex: newton(z^3 - 1)");
    assert_eq!(o.roots.len(), 3, "{:?}", o.roots);
    let b = o.bind(&|_| None);
    let mut ev = b.evaluator();
    for (k, r) in o.roots.iter().enumerate() {
        let near = [r[0] + 0.05, r[1] - 0.03];
        assert!(matches!(o.follow(&mut ev, near), End::Root(Some(i), _) if i == k));
    }
    assert_eq!(o.follow(&mut ev, [0.0, 0.0]), End::Undefined);
}

fn basins(rows: &[&str], region: [[f64; 2]; 2]) -> (Basins, Session) {
    let (s, m) = model(rows);
    let v = |n: &str| s.doc().value(n);
    let Some(Source::Ode(o)) = Source::of(&m, 0) else {
        panic!()
    };
    let sim = s.doc().simulation(&o.key());
    let b = Basins::find(&o, &v, &sim, [0, 1], region, &Control::default()).unwrap();
    (b, s)
}

#[test]
fn basins_of_a_double_well() {
    let r = [[-3.0, 3.0], [-3.0, 3.0]];
    let (b, s) = basins(&["x' = y", "y' = x - x^3 - 0.3 y"], r);
    assert_eq!(b.attractors.len(), 2, "{:?}", b.attractors);
    assert!(b.attractors.iter().all(|a| a.shape == Shape::Point));
    assert!((b.attractors[0].points[0][0] + 1.0).abs() < 1e-9);
    // Por simetría, cada pozo se lleva la mitad.
    let share = b.attractors.iter().map(|a| a.share).sum::<f64>();
    assert!(share > 0.995, "{share} {}", b.unsettled);
    assert!((b.attractors[0].share - 0.5).abs() < 0.01);
    let f = b.bind(&|n| s.doc().value(n));
    let mut ev = f.evaluator();
    assert!(matches!(
        b.fate(&mut ev, b.start([1.1, 0.0])),
        Fate::Reaches(1, _)
    ));
    assert!(matches!(
        b.fate(&mut ev, b.start([-1.1, 0.0])),
        Fate::Reaches(0, _)
    ));
}

#[test]
fn a_cycle_attracts_everything_and_the_rest_escapes() {
    let r = [[-3.0, 3.0], [-3.0, 3.0]];
    let (b, _) = basins(&["x' = y", "y' = (1 - x^2) y - x"], r);
    assert_eq!(b.attractors.len(), 1, "{:?}", b.attractors.len());
    assert_eq!(b.attractors[0].shape, Shape::Cycle);
    assert!(
        b.attractors[0].share > 0.99,
        "{} {}",
        b.attractors[0].share,
        b.unsettled
    );
    // Un ciclo inestable de radio 1 separa el origen de lo que se escapa.
    let (b, _) = basins(
        &["x' = -y + x (x^2 + y^2 - 1)", "y' = x + y (x^2 + y^2 - 1)"],
        [[-2.0, 2.0], [-2.0, 2.0]],
    );
    assert_eq!(b.attractors.len(), 1, "{:?}", b.attractors);
    let disc = std::f64::consts::PI / 16.0;
    assert!(
        (b.attractors[0].share - disc).abs() < 0.01,
        "{}",
        b.attractors[0].share
    );
    assert!((b.escaping - (1.0 - disc)).abs() < 0.02, "{}", b.escaping);
}

#[test]
fn forced_and_larger_systems() {
    // Duffing con dos órbitas periódicas que conviven.
    let (b, _) = basins(
        &["x' = y", "y' = x - x^3 - 0.25 y + 0.1 cos(t)"],
        [[-2.0, 2.0], [-2.0, 2.0]],
    );
    assert!(b.attractors.len() >= 2, "{:?}", b.attractors);
    let share: f64 = b.attractors.iter().map(|a| a.share).sum();
    assert!(share > 0.95, "{share}");
    // Lorenz con ρ = 14: dos focos estables.
    let (b, _) = basins(
        &[
            "x' = 10 (y - x)",
            "y' = x (14 - z) - y",
            "z' = x y - 8/3 z",
            "z(0) = 10",
        ],
        [[-20.0, 20.0], [-20.0, 20.0]],
    );
    assert_eq!(b.attractors.len(), 2, "{:?}", b.attractors);
    let share: f64 = b.attractors.iter().map(|a| a.share).sum();
    assert!(share > 0.95, "{share} {b:?}");
}

#[test]
fn a_zoomed_view_finds_the_same_attractors() {
    let rows = ["x' = y", "y' = x - x^3 - 0.3 y"];
    let (b, _) = basins(&rows, [[2.0, 2.001], [2.0, 2.001]]);
    assert!(b.attractors.len() <= 2 && b.unsettled == 0.0, "{b:?}");
    let share: f64 = b.attractors.iter().map(|a| a.share).sum();
    assert_eq!(share, 1.0);
}

#[test]
fn exponents_along_a_parameter() {
    use mathaxis_core::document::SimView;
    let (s, m) = model(&["map: x -> r x (1 - x)", "x(0) = 0.4"]);
    let src = Source::of(&m, 0).unwrap();
    let mut sim = s.doc().simulation(&src.key());
    sim.view = SimView::Lyapunov;
    (sim.study.param, sim.study.from, sim.study.to) = ("r".into(), 2.5, 4.0);
    sim.study.count = 301;
    let cuts = mathaxis_numeric::system::Cuts::of(&m, &src, &sim).unwrap();
    let v = |n: &str| s.doc().value(n);
    let r = mathaxis_numeric::system::run(&src, &sim, &cuts, &v, &Control::default()).unwrap();
    let l: Vec<f64> = r.lyapunov.iter().map(|p| p.1.unwrap()).collect();
    assert_eq!(l.len(), 301);
    assert!((l[0] - 0.5f64.ln()).abs() < 1e-6);
    assert!((l[300] - 2f64.ln()).abs() < 0.02, "{}", l[300]);
    // Se anula en la primera duplicación de periodo, r = 3.
    assert!(l[100].abs() < 0.01 && l[90] < -0.05 && l[120] < -0.05);
    let t = r.table("x", &sim);
    assert_eq!((t.columns.len(), t.rows.len()), (2, 301));
}

#[test]
fn a_conservative_system_has_no_attractors() {
    let r = [[-3.0, 3.0], [-3.0, 3.0]];
    let (b, _) = basins(&["x' = y", "y' = -sin(x)"], r);
    assert!(b.attractors.is_empty(), "{:?}", b.attractors);
}
