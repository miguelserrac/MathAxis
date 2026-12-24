//! Teclas → texto lineal, e ida y vuelta entre el texto y el árbol.

use mathaxis_app::formula::{layout, parse, to_text, Cursor, Editor, Key, Node};
use mathaxis_core::{
    expr::{Expr, Sym},
    parser::{parse_row, ParseCtx, RowAst},
};

/// Teclea `keys`; `‹ › « » ⌫ ⌦` son izquierda, derecha, inicio, fin y borrar.
fn typed(keys: &str) -> Editor {
    let mut e = Editor::default();
    press(&mut e, keys);
    e
}

fn press(e: &mut Editor, keys: &str) {
    for c in keys.chars() {
        let k = match c {
            '‹' => Key::Left,
            '›' => Key::Right,
            '«' => Key::Home,
            '»' => Key::End,
            '⌫' => Key::Backspace,
            '⌦' => Key::Delete,
            c => {
                e.type_text(&c.to_string());
                continue;
            }
        };
        e.key(k, false);
    }
}

#[test]
fn keys_give_linear_text() {
    let table = [
        // Exponentes y subíndices.
        ("x^2+1", "x^(2)+1"),
        ("e^-x", "e^(-x)"),
        ("x^-1+2", "x^(-1)+2"),
        ("x^2-1", "x^(2)-1"),
        ("x^2=4", "x^(2) = 4"),
        ("x^2<y", "x^(2) < y"),
        ("x^2>y", "x^(2) > y"),
        ("x^2,3", "x^(2), 3"),
        ("x^2 y", "x^(2)y"),
        ("x^2›y", "x^(2)y"),
        ("x^(a+b)+1", "x^(a+b)+1"),
        ("x^y^2", "x^(y^(2))"),
        ("x^y^2+1", "x^(y^(2))+1"),
        ("(x+1)^2", "(x+1)^(2)"),
        ("x²", "x^(2)"),
        ("x³+x", "x^(3)+x"),
        ("x_1", "x_{1}"),
        ("m_12+1", "m_{12}+1"),
        ("m_1 g", "m_{1}g"),
        ("x_1^2+1", "x_{1}^(2)+1"),
        ("x^2^", "x^(2^())"),
        ("ê+1", "^(e)+1"),
        ("2^a*b", "2^(a*b)"),
        // Fracciones.
        ("1/x", "(1)/(x)"),
        ("1/x+1", "(1)/(x+1)"),
        ("1/x›+1", "(1)/(x)+1"),
        ("a+b/c", "a+(b)/(c)"),
        ("a*b/c", "a*(b)/(c)"),
        ("2x/3", "(2x)/(3)"),
        ("(x+1)/2", "(x+1)/(2)"),
        ("(1,2)/2", "(1, 2)/(2)"),
        ("sin(x)/x", "(sin(x))/(x)"),
        ("x^2/2", "x^((2)/(2))"),
        ("x^2›/2", "(x^(2))/(2)"),
        ("1/2/3", "(1)/((2)/(3))"),
        ("y=1/2›x", "y = (1)/(2)x"),
        ("/1›2", "(1)/(2)"),
        ("1/2›^2", "((1)/(2))^(2)"),
        ("sin1/2", "(sin1)/(2)"),
        ("sin(1/2)", "sin((1)/(2))"),
        ("1e-5/x", "(1e-5)/(x)"),
        // Raíces y valor absoluto.
        ("sqrt x", "sqrt(x)"),
        ("sqrtx+1", "sqrt(x+1)"),
        ("sqrtx›+1", "sqrt(x)+1"),
        ("2sqrt3", "2sqrt(3)"),
        ("cbrtx", "cbrt(x)"),
        ("nthroot4›x", "nthroot(4, x)"),
        ("√2", "sqrt(2)"),
        ("|x|", "abs(x)"),
        ("|x|+1", "abs(x)+1"),
        ("|x-1|^2", "abs(x-1)^(2)"),
        ("a|x|", "a abs(x)"),
        // Paréntesis que se completan solos.
        ("sin(x", "sin(x)"),
        ("sin(x)+1", "sin(x)+1"),
        ("f(x)=x", "f(x) = x"),
        ("(x+1", "(x+1)"),
        ("x+1«(›››)", "(x+1)"),
        ("x+1«(›)", "(x)+1"),
        ("x)", "x"),
        ("{x<0:-x,x}", "{x < 0: -x, x}"),
        ("x{x>1}", "x{x > 1}"),
        ("e^(-x)", "e^(-x)"),
        ("(x^2)", "(x^(2))"),
        // Signos y letras griegas.
        ("x<=1", "x <= 1"),
        ("x>=1", "x >= 1"),
        ("x!=1", "x != 1"),
        ("map:x->rx", "map: x -> rx"),
        ("theta", "θ"),
        ("epsilon", "ε"),
        ("epsilon+beta", "ε+β"),
        ("sinpi", "sinπ"),
        ("2pi", "2π"),
        ("maxi", "maxi"),
        ("gamma+1", "γ+1"),
        ("gamma(x)", "gamma(x)"),
        ("inf", "inf"),
        ("theta'=1", "θ' = 1"),
        ("theta''", "θ''"),
        ("t=0..6pi", "t = 0..6π"),
        ("a tan(x)", "a tan(x)"),
        // Matrices.
        ("[1,2]", "[1, 2]"),
        ("[1,2;3,4]", "[[1, 2], [3, 4]]"),
        ("[[2,1],[1,3]]", "[[2, 1], [1, 3]]"),
        ("[[2,1],[1,3]]^-1", "[[2, 1], [1, 3]]^(-1)"),
        ("A=[1;2]", "A = [1, 2]"),
        ("[1,2;3,4]+1", "[[1, 2], [3, 4]]+1"),
        ("[1,2;3,4‹‹‹,9", "[[1, 2], [3, 49]]"),
        // Borrado.
        ("x^2⌫", "x^()"),
        ("x^2⌫⌫", "x"),
        ("x^2›⌫", "x^(2)"),
        ("x^2›⌫⌫", "x^()"),
        ("1/2⌫⌫", "1"),
        ("1/2‹⌫", "12"),
        ("(x+1)⌫⌫", "(x+)"),
        ("(x)«›⌫", "x"),
        ("sqrtx‹⌫", "x"),
        ("[1,2⌫⌫", "[1]"),
        ("[1,2;3⌫⌫", "[[1, 2]]"),
        ("abc«⌦", "bc"),
        ("|x⌫⌫", ""),
    ];
    let mut bad = Vec::new();
    for (keys, want) in table {
        let got = typed(keys).text();
        if got != want {
            bad.push(format!("{keys}: {got} ≠ {want}"));
        }
    }
    assert!(table.len() >= 60);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn selection_wraps_cuts_and_replaces() {
    let mut e = typed("x+1");
    e.select_all();
    press(&mut e, "/2");
    assert_eq!(e.text(), "(x+1)/(2)");
    let mut e = typed("x+1");
    e.select_all();
    press(&mut e, "^2");
    assert_eq!(e.text(), "(x+1)^(2)");
    let mut e = typed("ab");
    e.key(Key::Left, true);
    assert_eq!(e.selected_text().as_deref(), Some("b"));
    assert_eq!(e.cut().as_deref(), Some("b"));
    assert_eq!(e.text(), "a");
    // Una selección que cruza el borde de una fracción la abarca entera.
    let mut e = typed("a+1/2");
    e.key(Key::Left, true);
    e.key(Key::Left, true);
    e.key(Key::Left, true);
    e.key(Key::Left, true);
    assert_eq!(e.selected_text().as_deref(), Some("(1)/(2)"));
    press(&mut e, "c");
    assert_eq!(e.text(), "a+c");
}

#[test]
fn matrix_buttons() {
    let mut e = typed("[1,2;3,4");
    assert_eq!(e.matrix(), Some((2, 2)));
    e.add_column();
    e.add_row();
    assert_eq!(e.matrix(), Some((3, 3)));
    e.remove_row();
    e.remove_column();
    assert_eq!(e.text(), "[[1, 2], [3, 4]]");
    e.remove_row();
    e.remove_row();
    assert_eq!(e.matrix(), Some((1, 2)));
}

#[test]
fn lists_are_written_as_they_read() {
    for (keys, text) in [
        ("[1...10]", "[1...10]"),
        ("[0,0.5...3]", "[0, 0.5...3]"),
        ("[n^2 for n=1...5]", "[n^(2)for n = 1...5]"),
        ("[n for n=1...5,m=1...3]", "[n for n = 1...5, m = 1...3]"),
        ("L[3]", "L[3]"),
        ("L_1[3]^2", "L_{1}[3]^(2)"),
        ("L[1...3]", "L[1...3]"),
        ("2[1...3]x", "2[1...3]x"),
        // Con más de una celda sigue siendo una matriz.
        ("A[1,2]", "A[1, 2]"),
        ("a [3]", "a [3]"),
        ("y=[1,2,3]x", "y = [1, 2, 3]x"),
    ] {
        let e = typed(keys);
        assert_eq!(e.text(), text, "{keys}");
        // Al volver a abrirlo dice lo mismo.
        assert_eq!(to_text(&parse(text, &ctx())), text, "{keys}");
    }
    // Un espacio separa el producto del índice.
    assert_eq!(typed("a [1...3]").text(), "a*[1...3]");
    assert_eq!(to_text(&parse("a [1...3]", &ctx())), "a*[1...3]");
}

#[test]
fn completion_opens_arguments() {
    let mut e = typed("2inte");
    assert_eq!(e.prefix().as_deref(), Some("inte"));
    e.complete("inte", "integral");
    press(&mut e, "x");
    assert_eq!(e.text(), "2integral(x)");
    let mut e = typed("sq");
    e.complete("sq", "sqrt");
    press(&mut e, "2");
    assert_eq!(e.text(), "sqrt(2)");
}

/// Números al azar reproducibles, sin dependencias.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.below(v.len() as u64) as usize]
    }
}

fn random(r: &mut Rng, depth: u32) -> String {
    if depth == 0 || r.below(6) == 0 {
        return r
            .pick(&[
                "x", "y", "a", "2", "3.5", "π", "theta", "x_1", "1e-3", "k", "e", "L_{12}",
            ])
            .into();
    }
    let e = |r: &mut Rng| random(r, depth - 1);
    match r.below(17) {
        0 => format!("{} + {}", e(r), e(r)),
        1 => format!("{} - {}", e(r), e(r)),
        2 => format!("({})*({})", e(r), e(r)),
        3 => format!("({})/({})", e(r), e(r)),
        4 => format!("({})^({})", e(r), e(r)),
        5 => format!("sin({})", e(r)),
        6 => format!("sqrt({})", e(r)),
        7 => format!("|{}|", e(r).replace('|', "")),
        8 => format!("-({})", e(r)),
        9 => format!("f({})", e(r)),
        10 => format!("{}{})", r.pick(&["nthroot(5, ", "cbrt("]), e(r)),
        11 => format!("max({}, {})", e(r), e(r)),
        12 => format!(
            "2 {} x",
            r.pick(&["x", "a", "y^2", "cos(x)", "sqrt(x)", "/3"])
        ),
        13 => format!("x^-{}", r.pick(&["2", "a", "x^2", "f(x)", "sin(x)"])),
        14 => format!(
            "{} / {}",
            r.pick(&["x", "2a", "cos(x)", "x^2"]),
            r.pick(&["2", "x^2", "f(2)", "sin(x)^2", "a(b)"])
        ),
        15 => format!("{{x < 0: {}, {}}}", e(r), e(r)),
        _ => format!("sin^2({})", e(r)),
    }
}

fn ctx() -> ParseCtx {
    ParseCtx {
        functions: [Sym::from("f")].into_iter().collect(),
        ..Default::default()
    }
}

/// Quita la agrupación de los productos: `(2a)/b` y `2a/b` son lo mismo.
fn flat(e: &Expr) -> Expr {
    match e.map(&mut flat) {
        Expr::Mul(v) => Expr::Mul(
            v.into_iter()
                .flat_map(|f| match f {
                    Expr::Mul(w) => w,
                    f => vec![f],
                })
                .collect(),
        ),
        e => e,
    }
}

fn flat_row(r: &RowAst) -> RowAst {
    match r {
        RowAst::Expr(e, g) => RowAst::Expr(flat(e), g.clone()),
        r => r.clone(),
    }
}

#[test]
fn text_round_trips_through_the_tree() {
    let c = ctx();
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let mut checked = 0;
    for i in 0..4000 {
        let t = random(&mut r, 1 + i % 5);
        let Ok(a) = parse_row(&t, &c) else { continue };
        let tree = parse(&t, &c);
        let u = to_text(&tree);
        match parse_row(&u, &c) {
            Ok(b) => assert_eq!(flat_row(&a), flat_row(&b), "{t}  →  {u}"),
            Err(e) => panic!("{t}  →  {u}: {:?}", e.msg),
        }
        // La segunda vuelta ya no cambia nada.
        assert_eq!(to_text(&parse(&u, &c)), u, "{t}");
        checked += 1;
    }
    assert!(checked > 3000, "{checked}");
}

#[test]
fn semicolons_separate_matrix_rows() {
    let shape = |t: &str| match &parse(t, &ctx())[..] {
        [Node::Matrix { cells, cols, .. }] => (cells.len(), *cols),
        s => panic!("{t}: {s:?}"),
    };
    assert_eq!(shape("[1, 2; 3, 4; 5, 6]"), (6, 2));
    assert_eq!(shape("[1; 2; 3]"), (3, 1));
    assert_eq!(shape("[1, 2, 3]"), (3, 1));
    assert_eq!(to_text(&parse("[1, 2; 3, 4]", &ctx())), "[[1, 2], [3, 4]]");
}

#[test]
fn rows_of_every_kind_round_trip() {
    let c = ctx();
    for t in [
        "a = 1.5",
        "f(x) = x^2 - 1",
        "r = 1 + cos(θ)",
        "x^2 + y^2 + z^2/4 = 9",
        "y > x^2",
        "z = x^2 {x^2+y^2 < 4}",
        "y = {x < 0: -x, x}",
        "(cos(t), sin(t), t/5), t = 0..6pi",
        "(cos(u) sin(v), sin(u) sin(v), cos(v)), u = 0..2pi, v = 0..pi",
        "v = vector(P, (1,0,1))",
        "A = [[2,1],[1,3]]",
        "b = [1,2]",
        "contour(f, [0, 1, 2])",
        "x' = σ(y-x)",
        "θ'' = -(g/L) sin(θ) - k θ'",
        "θ'(0) = 0",
        "map: x -> r x (1 - x)",
        "integral2(x y, y, 0, x, x, 0, inf)",
        "A^-1 b",
        "|x| + |y| = 1",
        "x!/2",
        "log2(x) + ln(x)/2",
        "1 < x < 2",
    ] {
        let u = to_text(&parse(t, &c));
        let (a, b) = (parse_row(t, &c), parse_row(&u, &c));
        assert!(a.is_ok(), "{t}: {a:?}");
        assert_eq!(a, b, "{t}  →  {u}");
    }
}

#[test]
fn any_text_and_any_keys_are_safe() {
    let c = ctx();
    let mut r = Rng(12345);
    let bits = [
        "x", "1", "(", ")", "[", "]", "{", "}", "|", "/", "^", "_", ",", ";", "-", "+", "=",
        "sqrt", "nthroot", "sin", "'", " ", "..", "ñ", "∫", "‹", "›", "«", "»", "⌫", "⌦", "abs(",
        "gamma", "²",
    ];
    for _ in 0..3000 {
        let n = 1 + r.below(24);
        let s: String = (0..n).map(|_| r.pick(&bits)).collect();
        let tree = parse(&s, &c);
        let l = layout(&tree, 17.0);
        assert!(l.width.is_finite() && l.height() > 0.0);
        let mut e = Editor::default();
        for k in s.chars() {
            press(&mut e, &k.to_string());
            // El cursor siempre está en un lugar que existe y se dibuja.
            let l = layout(&e.root, 17.0);
            assert!(l.caret(&e.cursor).is_some(), "{s:?}: {:?}", e.cursor);
        }
        let _ = e.selected_text();
    }
}

#[test]
fn arrows_visit_every_position() {
    for t in [
        "(a)/(b)+x^(2)",
        "sqrt(x)+nthroot(3, y)",
        "[[1, 2], [3, 4]]",
        "abs(x_{1})",
    ] {
        let tree = parse(t, &ctx());
        let l = layout(&tree, 17.0);
        let mut e = Editor::new(tree);
        e.cursor = Cursor::default();
        let mut seen = std::collections::HashSet::from([e.cursor.clone()]);
        while e.key(Key::Right, false) {
            seen.insert(e.cursor.clone());
        }
        assert_eq!(seen.len(), l.carets.len(), "{t}");
        while e.key(Key::Left, false) {}
        assert_eq!(e.cursor, Cursor::default());
    }
}

#[test]
fn layout_stacks_and_hits() {
    let tree = parse("(x+1)/(2)", &ctx());
    let l = layout(&tree, 20.0);
    let num = Cursor {
        path: vec![(0, 0)],
        pos: 0,
    };
    let den = Cursor {
        path: vec![(0, 1)],
        pos: 0,
    };
    let (a, b) = (l.caret(&num).unwrap(), l.caret(&den).unwrap());
    assert!(a.bottom < b.top + 6.0 && a.top < b.top);
    assert_eq!(l.vertical(&num, true).unwrap().at.path, den.path);
    assert_eq!(l.vertical(&den, false).unwrap().at.path, num.path);
    let hit = l.hit(b.x, 0.5 * (b.top + b.bottom)).unwrap();
    assert_eq!(hit.at, den);
    // Los delimitadores crecen con el contenido.
    let tall = layout(&parse("(1/2)^2 + ((1/(2/3)))", &ctx()), 20.0);
    assert!(tall.height() > 1.8 * l.height() * 0.8);
}
