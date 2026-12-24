//! Puntos arrastrables: qué se escribe al soltarlos.

use mathaxis_core::{
    drag::{Goal, Handle},
    program::eval_const,
    Command, Kind, Model, Session,
};

struct Board(Session);

impl Board {
    fn new(rows: &[&str], params: &[(&str, f64)]) -> Board {
        let mut s = Session::default();
        for r in rows {
            s.execute(Command::add(*r), "").unwrap();
        }
        for (n, v) in params {
            s.execute(Command::AddParams(vec![(*n).into()]), "")
                .unwrap();
            let patch = mathaxis_core::document::ParamPatch {
                value: Some(*v),
                ..Default::default()
            };
            let name = (*n).to_owned();
            s.execute(Command::SetParam { name, patch }, "").unwrap();
        }
        s.seal();
        Board(s)
    }
    fn handle(&self, i: usize) -> Option<Handle> {
        let d = self.0.doc();
        Handle::of(&Model::build(d), d, i)
    }
    fn drag(&mut self, i: usize, goal: Goal) {
        let h = self.handle(i).expect("no se puede mover");
        if let Some(c) = h.drag(self.0.doc(), goal, 0.01) {
            self.0.execute(c, "").unwrap();
        }
    }
    fn text(&self, i: usize) -> &str {
        &self.0.doc().expressions[i].input
    }
    fn at(&self, i: usize) -> Vec<f64> {
        let d = self.0.doc();
        let Kind::Point(p) = &Model::build(d).rows[i].kind else {
            panic!()
        };
        p.iter()
            .map(|e| eval_const(e, &|n| d.value(n)).unwrap())
            .collect()
    }
}

#[test]
fn numbers_are_rewritten_in_place() {
    let mut b = Board::new(&["A = ( 1, -2.5 )", "(0,3)"], &[]);
    b.drag(0, Goal::At([-3.1423, 2.0, 0.0]));
    assert_eq!(b.text(0), "A = ( -3.14, 2 )");
    b.drag(0, Goal::At([0.5, 0.0, 0.0]));
    assert_eq!(b.text(0), "A = ( 0.5, 0 )");
    b.drag(1, Goal::At([4.0, 5.0, 0.0]));
    assert_eq!(b.text(1), "(4,5)");
    // Un arrastre entero se deshace de una vez.
    b.0.undo();
    b.0.undo();
    assert_eq!(b.text(0), "A = ( 1, -2.5 )");
}

#[test]
fn parameters_follow_the_point() {
    let mut b = Board::new(&["P = (a + 1, 2 b)"], &[("a", 0.0), ("b", 0.0)]);
    b.drag(0, Goal::At([3.0, -4.0, 0.0]));
    assert_eq!(b.at(0), [3.0, -4.0]);
    assert_eq!(b.0.doc().value("a"), Some(2.0));
    assert_eq!(b.text(0), "P = (a + 1, 2 b)");
    // Se para en el límite del deslizador.
    b.drag(0, Goal::At([50.0, 0.0, 0.0]));
    assert_eq!(b.0.doc().value("a"), Some(10.0));
    // Dos parámetros a la vez son un solo paso.
    b.0.undo();
    assert_eq!(b.at(0), [1.0, 0.0]);
    // Los números que acompañan a un parámetro no se tocan.
    let mut b = Board::new(&["P = (a, 1)"], &[("a", 0.0)]);
    b.drag(0, Goal::At([2.0, 3.0, 0.0]));
    assert_eq!((b.at(0), b.text(0)), (vec![2.0, 1.0], "P = (a, 1)"));
    // Un punto de una circunferencia no cambia su radio.
    let mut b = Board::new(
        &["pointon(circle((0, 0), r), a)"],
        &[("r", 2.0), ("a", 0.0)],
    );
    b.drag(0, Goal::At([5.0, 0.0, 0.0]));
    assert_eq!(b.at(0), [2.0, 0.0]);
}

#[test]
fn a_point_stays_on_its_object() {
    let mut b = Board::new(&["P = (a, a^2)"], &[("a", 1.0)]);
    b.drag(0, Goal::At([-2.0, 4.0, 0.0]));
    assert_eq!(b.at(0), [-2.0, 4.0]);
    let mut b = Board::new(&["P = pointon(circle((0, 0), 2), 0.1)"], &[]);
    b.drag(0, Goal::At([0.0, -7.0, 0.0]));
    let p = b.at(0);
    assert!(p[0].abs() < 0.02 && (p[1] + 2.0).abs() < 0.02, "{p:?}");
    assert_eq!(b.text(0), "P = pointon(circle((0, 0), 2), 0.75)");
    let mut b = Board::new(&["P = pointon(segment((0, 0), (4, 0)), 0.5)"], &[]);
    b.drag(0, Goal::At([9.0, 1.0, 0.0]));
    assert_eq!(b.at(0), [4.0, 0.0]);
    let mut b = Board::new(&["P = pointon(line((0, 0), (4, 0)), 0.5)"], &[]);
    b.drag(0, Goal::At([80.0, 1.0, 0.0]));
    assert_eq!(b.at(0), [80.0, 0.0]);
}

#[test]
fn space_points_move_with_the_cursor() {
    let mut b = Board::new(
        &["P = (1, 2, 3)", "Q = (0, 0, c)", "R = (a, b, a^2 + b^2)"],
        &[("a", 0.5), ("b", 0.5), ("c", 1.0)],
    );
    let freedom = |b: &Board, i| b.handle(i).unwrap().freedom();
    assert_eq!([freedom(&b, 0), freedom(&b, 1), freedom(&b, 2)], [3, 1, 2]);
    b.drag(0, Goal::At([4.0, 5.0, 3.0]));
    assert_eq!(b.text(0), "P = (4, 5, 3)");
    // Sobre un eje: lo más cerca posible de la recta del cursor.
    let ray = Goal::Ray {
        from: [10.0, 0.0, 4.0],
        dir: [-1.0, 0.0, 0.0],
    };
    b.drag(1, ray);
    assert_eq!(b.at(1), [0.0, 0.0, 4.0]);
    // Sobre un paraboloide, visto desde arriba.
    let ray = Goal::Ray {
        from: [1.0, 2.0, 30.0],
        dir: [0.0, 0.0, -1.0],
    };
    b.drag(2, ray);
    assert_eq!(b.at(2), [1.0, 2.0, 5.0]);
}

#[test]
fn computed_points_do_not_move() {
    let b = Board::new(
        &[
            "A = (1, 2)",
            "B = (3, 4)",
            "M = midpoint(A, B)",
            "N = (1, 2) + (0, 1)",
        ],
        &[],
    );
    assert!(b.handle(0).is_some());
    assert!(b.handle(2).is_none());
    assert!(b.handle(3).is_none());
}
