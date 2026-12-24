//! Resultados que acompañan a cada figura.

use mathaxis_core::{Command, Lang, Model, Session};
use mathaxis_numeric::{answer::answer, Control};

/// Texto del resultado de la última fila.
fn text(rows: &[&str]) -> String {
    let mut s = Session::default();
    for r in rows {
        s.execute(Command::add(*r), "").unwrap();
    }
    let m = Model::build(s.doc());
    let r = m.rows.last().unwrap();
    assert!(r.error.is_none(), "{:?}", r.error);
    let a = answer(&r.kind, r.decimals, &|_| None, &Control::default());
    a.unwrap().unwrap().to_text(Lang::En)
}

#[test]
fn figures_tell_their_data() {
    for (rows, want) in [
        (&["segment((0, 0), (3, 4))"][..], "Length: = 5"),
        (&["line((0, 1), (2, 4))"], "Equation: y = 3x/2 + 1"),
        (&["line((2, 1), (2, 4))"], "Equation: x = 2"),
        (
            &["circle((0, 0), (1, 1))"],
            "Center: = (0, 0)\nRadius: = sqrt(2)\n≈ 1.4142135623730951",
        ),
        (
            &["polygon((0, 0), (4, 0), (4, 3))"],
            "Area: = 6\nPerimeter: = 12",
        ),
        (
            &["cube((0, 0, 0), 2)"],
            "Volume: = 8\nTotal area: = 24\n8 vertices, 12 edges, 6 faces",
        ),
        (&["angle((1, 0), (0, 0), (1, 1))"], "= π/4\n= 45°"),
        (&["distance((0, 0), (1.5, 0))"], "= 1.5"),
        (&["midpoint((0, 0), (1, 5))"], "= (1/2, 5/2)"),
    ] {
        assert_eq!(text(rows), want, "{rows:?}");
    }
}

#[test]
fn intersections_say_when_they_are_numeric_or_empty() {
    assert_eq!(
        text(&["intersect(circle((0, 0), 5), line((0, 3), (1, 3)))"]),
        "1: = (-4, 3)\n2: = (4, 3)"
    );
    assert_eq!(
        text(&["intersect(circle((0, 0), 1), line((0, 3), (1, 3)))"]),
        "They do not intersect"
    );
    let t = text(&["f(x) = x^2", "intersect(circle((0, 0), 1), f)"]);
    assert!(t.starts_with("1: ≈ (-0.78615137775742"), "{t}");
    assert!(t.contains("\n2: ≈ (0.78615137775742"), "{t}");
    let t = text(&["intersect(sphere((0, 0, 0), 1), cylinder((0, 0, -3), (0, 0, 3), 0.5))"]);
    // Dos circunferencias de radio ½.
    assert!(
        t.starts_with("Length: ≈ 6.28") && t.ends_with("2 curves"),
        "{t}"
    );
    assert_eq!(
        text(&["intersect(cube((0, 0, 0), 1), cube((5, 0, 0), 1))"]),
        "No intersection was found"
    );
    assert_eq!(
        text(&["tangent(circle((0, 0), 2), (1, 0))"]),
        "No tangent goes through that point"
    );
}
