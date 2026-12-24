//! Lectura de las ecuaciones en derivadas parciales y sus condiciones.

use mathaxis_core::{
    model::Edge,
    print::to_text,
    strings::{Lang, S},
    Command, Kind, Model, Session,
};

fn model(rows: &[&str]) -> Model {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    Model::build(s.doc())
}

fn fine(rows: &[&str]) -> Model {
    let m = model(rows);
    for (r, t) in m.rows.iter().zip(rows) {
        assert!(r.error.is_none(), "{t}: {:?}", r.error);
    }
    m
}

fn text(e: &mathaxis_core::Expr) -> String {
    to_text(e, false)
}

#[test]
fn the_heat_equation_with_its_conditions() {
    let m = fine(&[
        "pde: u_t = a u_xx, x = 0..1, t = 0..2",
        "u(x, 0) = sin(pi x)",
        "u(0, t) = 0",
        "u_x(1, t) = b t",
    ]);
    assert_eq!(m.pdes.len(), 1);
    let s = &m.pdes[0];
    assert_eq!(
        (s.dims, &s.order[..], s.key().as_str()),
        (1, &[1][..], "pde u")
    );
    assert_eq!(text(&s.rhs[0]), "a u_{xx}");
    assert_eq!(text(&s.space[0][1]), "1");
    assert_eq!(text(&s.time[1]), "2");
    assert_eq!(text(s.init[0][0].as_ref().unwrap()), "sin(π x)");
    assert!(matches!(&s.edges[0][0], Some(Edge::Value(e)) if e.is_zero()));
    assert!(matches!(&s.edges[0][1], Some(Edge::Slope(_))));
    assert!(s.assumed.is_empty());
    assert!(matches!(m.rows[0].kind, Kind::Pde(0)));
    assert!(m.rows[1..].iter().all(|r| r.kind == Kind::PdeCond(0)));
    // Los símbolos sin definir se ofrecen como parámetros en su fila.
    assert_eq!(m.rows[0].missing.len(), 1);
    assert_eq!(&*m.rows[3].missing[0], "b");
    assert!(m.rows[1].missing.is_empty());
}

#[test]
fn waves_laplace_and_reactions() {
    let m = fine(&[
        "pde: u_tt = 4 laplacian(u) - 0.1 u_t, x = -1..1, y = -1..1, t = 0..3",
        "u(x, y, 0) = e^(-20(x^2 + y^2))",
        "u_t(x, y, 0) = 0",
        "u(-1, y, t) = 0",
    ]);
    let s = &m.pdes[0];
    assert_eq!((s.dims, s.order[0]), (2, 2));
    let t = text(&s.rhs[0]);
    assert!(t.contains("u_{xx}") && t.contains("u_{yy}"), "{t}");
    assert!(s.init[0][1].is_some());

    let m = fine(&[
        "pde: u_xx + u_yy = x y",
        "u(0, y) = 0",
        "u(x, 1) = sin(pi x)",
    ]);
    let s = &m.pdes[0];
    assert!(s.is_steady() && s.dims == 2);
    assert_eq!(s.assumed.len(), 2);
    assert!(s.edges[0][3].is_some());

    let m = fine(&[
        "pde: u_t = 0.16 laplacian(u) - u v^2 + F (1 - u), x = 0..100, y = 0..100, t = 0..50",
        "pde: v_t = 0.08 laplacian(v) + u v^2 - (F + k) v",
        "u(0, y, t) = u(100, y, t)",
        "u(x, 0, t) = u(x, 100, t)",
    ]);
    assert_eq!(m.pdes.len(), 1);
    let s = &m.pdes[0];
    assert_eq!((s.vars.len(), s.dims, s.key().as_str()), (2, 2, "pde u,v"));
    // Un eje periódico lo es para todas las incógnitas.
    assert!(s.edges.iter().flatten().all(|e| *e == Some(Edge::Wrap)));
}

#[test]
fn derivatives_are_read_only_in_their_rows() {
    // El coeficiente de la derivada temporal pasa al otro lado.
    let m = fine(&["pde: 2 u_t + u_x = u_{xx} + u_yx, y = 0..1"]);
    let t = text(&m.pdes[0].rhs[0]);
    assert!(t.contains("u_{xy}"), "{t}");
    // Fuera de una EDP, nada cambia de significado.
    let m = model(&["y = u_x x"]);
    assert_eq!(&*m.rows[0].missing[0], "u_{x}");
    // Dos EDP sin incógnitas comunes son independientes.
    let m = fine(&["pde: u_t = u_xx", "pde: w_t = -w_x", "w(x, 0) = x"]);
    assert_eq!(m.pdes.len(), 2);
    assert_eq!(m.rows[2].kind, Kind::PdeCond(1));
}

#[test]
fn wrong_rows_say_what_is_wrong() {
    let fails = |rows: &[&str], i: usize, id: S| {
        let m = model(rows);
        let e = m.rows[i].error.as_ref();
        let e = e.unwrap_or_else(|| panic!("{rows:?} no falla"));
        assert_eq!(e.msg.id, id, "{rows:?}: {}", e.msg.text(Lang::Es));
    };
    let heat = "pde: u_t = u_xx, x = 0..1, t = 0..1";
    fails(&["pde: u = x"], 0, S::PdeNoUnknown);
    fails(&["pde: u_t = v_xx"], 0, S::PdeCount);
    fails(&["pde: (u_t)^2 = u_xx"], 0, S::PdeLinearTime);
    fails(&["pde: u_t = laplacian(u^3 - u)"], 0, S::PdeOperator);
    fails(&["pde: u_t = u_xx + diff(u, x)"], 0, S::PdeOperator);
    fails(&["pde: u_t = u_xxt"], 0, S::PdeDerivative);
    fails(&["pde: u_t = v_xx", "pde: v_xx = u"], 0, S::PdeMixed);
    fails(&["pde: u_xx = t"], 0, S::PdeSteadyTime);
    fails(&["pde: u_t = u_xx, s = 0..1"], 0, S::PdeRange);
    fails(&[heat, "u(x) = 1"], 1, S::PdeCondArgs);
    fails(&[heat, "u(0, 0) = 1"], 1, S::PdeCondArgs);
    fails(&[heat, "u(x, 1) = 1"], 1, S::PdeCondStart);
    fails(&[heat, "u(0.5, t) = 1"], 1, S::PdeCondEdge);
    fails(&[heat, "u_t(x, 0) = 1"], 1, S::InitOrder);
    fails(&[heat, "u(0, t) = 1", "u_x(0, t) = 1"], 2, S::Repeated);
    fails(&[heat, "u(0, t) = u(0.5, t)"], 1, S::PdeWrapForm);
    fails(&[heat, "u(0, t) = u(1, t)", "u(0, t) = 1"], 2, S::Repeated);
    // Nada de lo que se escriba provoca un pánico.
    for r in [
        "pde:",
        "pde: =",
        "pde: u_t",
        "pde: u_t = ",
        "pde: laplacian(u",
        "u(",
        "u(x",
        "u()=1",
        "u(x,0)=u(",
        "u_x(0,t)=u_x(1,t)",
    ] {
        model(&[heat, r]);
        model(&[r]);
    }
}

#[test]
fn the_dimension_follows_from_what_is_written() {
    let dims = |rows: &[&str]| model(rows).pdes[0].dims;
    assert_eq!(dims(&["pde: laplacian(u) = -1"]), 2);
    assert_eq!(dims(&["pde: laplacian(u) = -1", "u(0) = 1"]), 1);
    assert_eq!(
        dims(&["pde: laplacian(u) = 0", "u(0, y) = y", "u(1, y) = 0"]),
        2
    );
    assert_eq!(dims(&["pde: laplacian(u) = 0, x = 0..2"]), 1);
    assert_eq!(dims(&["pde: u_t = laplacian(u)", "u(x, 0) = x"]), 1);
    assert_eq!(dims(&["pde: u_t = laplacian(u)", "u(x, y, 0) = x y"]), 2);
    assert_eq!(dims(&["pde: u_t = u_xx", "u(x, 0) = x"]), 1);
}
