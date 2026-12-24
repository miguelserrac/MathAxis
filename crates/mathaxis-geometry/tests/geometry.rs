//! Curvas sin uniones falsas, contornos, regiones y mallas estancas.

use mathaxis_core::{
    document::Bounds,
    expr::{CmpOp, Expr},
    model::{Curve, Kind, Model},
    program::{Bound, Program},
    Command, Session,
};
use mathaxis_geometry::{
    curve::{self, CurveProgram, Metric},
    extent::{extent, tighten, Extent},
    field::{self, Field, Flow},
    implicit2::{self, Lattice},
    mesh::{self, Mesh},
    net::Net,
    pick::{self, Ray},
    surface::SurfaceProgram,
    ticks, write,
};
use std::f64::consts::PI;

fn kind(s: &str) -> Kind {
    let mut d = Session::default();
    d.execute(Command::add(s), "").unwrap();
    let m = Model::build(d.doc());
    assert!(m.rows[0].error.is_none(), "{s}: {:?}", m.rows[0].error);
    m.rows[0].kind.clone()
}

fn none(_: &str) -> Option<f64> {
    None
}

fn metric() -> Metric {
    Metric {
        scale: [0.01; 3],
        window: [[-5.0, 5.0]; 3],
    }
}

fn sample(s: &str) -> Vec<Vec<[f64; 3]>> {
    let Kind::Curve(c) = kind(s) else {
        panic!("{s}")
    };
    let (lo, hi) = match &c {
        Curve::Param { .. } | Curve::R(_) => (0.0, 2.0 * PI),
        _ => (-5.0, 5.0),
    };
    let p = CurveProgram::new(&c).unwrap();
    curve::sample(&p.prog.bind(&none), p.dim, lo, hi, 600, &metric())
}

#[test]
fn asymptotes_and_jumps_are_not_joined() {
    for (s, pieces) in [
        ("y = x^2", 1),
        ("y = 1/x", 2),
        ("y = tan(x)", 5),
        ("y = floor(x)", 10),
        ("y = sqrt(x)", 1),
        ("y = sqrt(x^2 - 1)", 2),
        ("y = sin(x)/x", 1),
        ("y = atan(1000x)", 1),
        ("y = abs(x)", 1),
        ("y = {x < 0: -1, 1}", 2),
        ("y = ln(x)", 1),
    ] {
        let l = sample(s);
        // Un hueco evitable de una muestra no rompe el dibujo de forma visible.
        assert!(
            l.len() == pieces || (s.contains("/x") && l.len() == 2),
            "{s}: {}",
            l.len()
        );
        for seg in l.iter().flat_map(|l| l.windows(2)) {
            let jump = (seg[1][1] - seg[0][1]).abs();
            let seen = |p: &[f64; 3]| p[1].abs() < 5.0;
            assert!(
                jump < 1.0 || !(seen(&seg[0]) && seen(&seg[1])) || s.contains("1000"),
                "{s}: {seg:?}"
            );
        }
    }
    // El borde del dominio se alcanza.
    let l = sample("y = sqrt(x)");
    assert!(
        l[0][0][0].abs() < 1e-5 && l[0][0][1] < 3e-3,
        "{:?}",
        l[0][0]
    );
}

#[test]
fn curves_stay_close_to_the_function() {
    let l = sample("y = 3 sin(5x)");
    for w in l[0].windows(2) {
        let x = 0.5 * (w[0][0] + w[1][0]);
        let y = 0.5 * (w[0][1] + w[1][1]);
        assert!((y - 3.0 * (5.0 * x).sin()).abs() < 0.004);
    }
    let c = sample("r = 2 + cos(θ)");
    assert_eq!(c.len(), 1);
    assert!((c[0][0][0] - 3.0).abs() < 1e-12);
}

fn implicit(s: &str, dim: usize) -> Program {
    let Kind::Implicit { f, .. } = kind(s) else {
        panic!("{s}")
    };
    Program::one(&f, &["x", "y", "z"][..dim]).unwrap()
}

#[test]
fn implicit_curves_are_closed_and_exact() {
    let p = implicit("x^2 + y^2 = 4", 2);
    let lat = Lattice::new([-5.0, 5.0], [-5.0, 5.0], 1000.0, 6.0);
    let c = implicit2::contours(&p.bind(&none), &lat, &[0.0]);
    assert_eq!(c[0].len(), 1);
    let l = &c[0][0];
    assert_eq!(l.first(), l.last());
    assert!(l.iter().all(|p| (p[0].hypot(p[1]) - 2.0).abs() < 1e-7));
    // Un polo no es una curva.
    let e = mathaxis_core::parser::parse_expr("1/(x - 0.3)", &Default::default()).unwrap();
    let p = Program::one(&e, &["x", "y"]).unwrap();
    assert!(implicit2::contours(&p.bind(&none), &lat, &[0.0])[0].is_empty());
    // Hipérbola: dos ramas.
    let p = implicit("x y = 1", 2);
    assert_eq!(
        implicit2::contours(&p.bind(&none), &lat, &[0.0])[0].len(),
        2
    );
}

/// Estas tocan el cero sin cambiar de signo.
#[test]
fn implicits_of_even_multiplicity_are_found() {
    let b = [[-5.0, 5.0]; 3];
    for s in [
        "(x^2+y^2+z^2-4)^2 = 0",
        "abs(x^2+y^2+z^2-4) = 0",
        "x^4+y^4+z^4+2x^2y^2+2y^2z^2+2x^2z^2-8x^2-8y^2-8z^2+16 = 0",
    ] {
        check(
            &mesh::implicit(&implicit(s, 3).bind(&none), &b, 64, false),
            32.0 * PI / 3.0,
            0.01,
            s,
        );
    }
    let lat = Lattice::new([-5.0, 5.0], [-5.0, 5.0], 1000.0, 6.0);
    for (s, n) in [
        ("(x^2+y^2-4)^2 = 0", 1),
        ("cos(x) = 1", 1),
        ("sin(y) = -1", 2),
    ] {
        let c = implicit2::contours(&implicit(s, 2).bind(&none), &lat, &[0.0]);
        assert_eq!(c[0].len(), n, "{s}");
    }
}

#[test]
fn bounded_implicits_know_their_extent() {
    let find = |s: &str| {
        let p = implicit(s, 3);
        let b = p.bind(&none);
        let r = extent(
            &|r| {
                let v = b.interval(r)[0];
                !v.is_empty() && v.has_zero()
            },
            &[None; 3],
        );
        match r {
            Extent::Bounded(v) => Some(v),
            Extent::Empty => Some(Vec::new()),
            Extent::Open => None,
        }
    };
    for (s, half, tol) in [
        ("x^2+y^2+z^2 = 400", [20.0; 3], 1e-3),
        ("(sqrt(x^2+y^2)-50)^2+z^2 = 100", [60.0, 60.0, 10.0], 1e-3),
        ("x^2/10000 + y^2 + z^2 = 1", [100.0, 1.0, 1.0], 1e-2),
        ("abs(x)+abs(y)+abs(z) = 3", [3.0; 3], 1e-3),
        ("x^4+y^4+z^4 = 1e-8", [0.01; 3], 1e-3),
    ] {
        let r = find(s).expect(s);
        for k in 0..3 {
            assert!(r[k][1] >= half[k] && -r[k][0] >= half[k], "{s}: {r:?}");
            let e = (r[k][1] - half[k]).max(-r[k][0] - half[k]);
            assert!(e < tol * half[k], "{s}: {r:?}");
        }
    }
    // El mismo toro sin raíces: los intervalos dejan holgura y se mide después.
    let s = "(x^2+y^2+z^2+2400)^2 = 10000(x^2+y^2)";
    let r = find(s).unwrap();
    let r: [[f64; 2]; 3] = std::array::from_fn(|k| r[k]);
    assert!(r[0][1] >= 60.0 && r[2][1] >= 10.0);
    let r = tighten(&implicit(s, 3).bind(&none), &r);
    for (r, h) in r.iter().zip([60.0, 60.0, 10.0]) {
        assert!((r[1] - h).abs() < 0.03 * h && (r[0] + h).abs() < 0.03 * h);
    }
    // Una caja lejos del origen.
    let r = find("(x-300)^2+(y+40)^2+z^2 = 1").unwrap();
    assert!((r[0][0] - 299.0).abs() < 0.02 && (r[1][1] + 39.0).abs() < 0.02);
    assert_eq!(find("x^2+y^2+z^2 = -1"), Some(Vec::new()));
    for s in [
        "z^2 = x^2+y^2",
        "sin(x)cos(y)+sin(y)cos(z)+sin(z)cos(x) = 0",
        "x+y+z = 1",
    ] {
        assert_eq!(find(s), None, "{s}");
    }
}

#[test]
fn regions_have_the_right_area() {
    let lat = Lattice::new([-5.0, 5.0], [-5.0, 5.0], 1000.0, 3.0);
    for (s, want) in [
        ("x^2 + y^2 < 4", 4.0 * PI),
        ("1 < x^2 + y^2 <= 4", 3.0 * PI),
        ("y > x", 50.0),
    ] {
        let Kind::Region(c) = kind(s) else { panic!() };
        let g: Vec<Expr> = c
            .iter()
            .map(|c| match c.op {
                CmpOp::Lt | CmpOp::Le => c.rhs.clone().sub(c.lhs.clone()),
                _ => c.lhs.clone().sub(c.rhs.clone()),
            })
            .collect();
        let r: Vec<&Expr> = g.iter().collect();
        let p = Program::new(&r, &["x", "y"]).unwrap();
        let a = implicit2::region(&p.bind(&none), &lat).area();
        assert!((a - want).abs() < 2e-3 * want, "{s}: {a} {want}");
    }
}

fn surface(s: &str, nu: usize, nv: usize) -> Mesh {
    let Kind::Surface(f) = kind(s) else {
        panic!("{s}")
    };
    let p = SurfaceProgram::new(&f).unwrap();
    let d = p
        .domain(&Bounds::default().axes(), &Default::default(), &none)
        .unwrap();
    mesh::grid(&p.prog.bind(&none), d, nu, nv)
}

fn check(m: &Mesh, volume: f64, tol: f64, name: &str) {
    assert!(m.is_watertight(), "{name}: no es estanca");
    let v = m.volume();
    assert!(
        (v - volume).abs() < tol * volume,
        "{name}: {v} en vez de {volume}"
    );
}

#[test]
fn closed_surfaces_are_watertight() {
    let b = [[-5.0, 5.0]; 3];
    let p = implicit("x^2 + y^2 + z^2 = 4", 3);
    check(
        &mesh::implicit(&p.bind(&none), &b, 64, false),
        32.0 * PI / 3.0,
        0.01,
        "esfera",
    );
    // Toro implícito.
    let p = implicit("(sqrt(x^2+y^2) - 3)^2 + z^2 = 1", 3);
    check(
        &mesh::implicit(&p.bind(&none), &b, 80, false),
        6.0 * PI * PI,
        0.02,
        "toro",
    );
    // Giroide cortado por la caja y cerrado.
    let p = implicit("sin(x)cos(y) + sin(y)cos(z) + sin(z)cos(x) = 0", 3);
    let m = mesh::implicit(&p.bind(&none), &b, 48, true);
    assert!(m.is_watertight() && m.volume() > 0.0);
    // Sin cerrar queda abierto.
    assert!(!mesh::implicit(&p.bind(&none), &b, 48, false).is_watertight());

    let mut t = surface(
        "((3+cos(v))cos(u), (3+cos(v))sin(u), sin(v)), u = 0..2pi, v = 0..2pi",
        96,
        48,
    )
    .weld(1e-6);
    t.orient();
    check(&t, 6.0 * PI * PI, 0.01, "toro paramétrico");
    let mut s = surface(
        "(cos(u) sin(v), sin(u) sin(v), cos(v)), u = 0..2pi, v = 0..pi",
        96,
        48,
    )
    .weld(1e-6);
    s.orient();
    check(&s, 4.0 * PI / 3.0, 0.01, "esfera paramétrica");
}

#[test]
fn open_surfaces_can_be_made_printable() {
    let m = surface("z = 2 + sin(x) cos(y)", 40, 40);
    assert!(!m.is_watertight());
    check(&m.thicken(0.2), 0.2 * area(&m), 0.02, "grosor");
    check(&m.close_with_base(0.0), 200.0, 0.01, "base");
    // Con el dominio recortado los bordes también se cierran.
    let m = surface("z = 1 + x^2 {x^2 + y^2 < 4}", 60, 60).weld(1e-9);
    check(&m.close_with_base(0.0), 8.0 * PI, 0.01, "recorte");
}

fn area(m: &Mesh) -> f64 {
    m.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| m.points[i as usize]);
            let n = mesh::cross(mesh::sub(b, a), mesh::sub(c, a));
            0.5 * mesh::dot(n, n).sqrt()
        })
        .sum()
}

#[test]
fn clipping_keeps_half() {
    let m = surface("z = 0 x", 20, 20).clip([1.0, 0.0, 0.0], 0.13);
    assert!((area(&m) - 51.3).abs() < 1e-9);
    let m = surface("z = 1/x", 64, 64).clip_box(&[[-5.0, 5.0]; 3]);
    assert!(m.extent()[2][1] <= 5.0 && m.extent()[2][0] >= -5.0);
}

#[test]
fn files_are_well_formed() {
    let p = implicit("x^2 + y^2 + z^2 = 4", 3);
    let m = mesh::implicit(&p.bind(&none), &[[-5.0, 5.0]; 3], 16, false);
    let mut b = Vec::new();
    write::stl_binary(&m, &mut b).unwrap();
    assert_eq!(b.len(), 84 + 50 * m.triangles.len());
    assert_eq!(
        u32::from_le_bytes(b[80..84].try_into().unwrap()) as usize,
        m.triangles.len()
    );
    // Un STL binario no puede empezar como uno de texto.
    assert!(!b.starts_with(b"solid"));
    let mut a = Vec::new();
    write::stl_ascii(&m, &mut a).unwrap();
    let a = String::from_utf8(a).unwrap();
    assert_eq!(a.matches("facet normal").count(), m.triangles.len());
    let mut o = Vec::new();
    write::obj(&m, &mut o).unwrap();
    let o = String::from_utf8(o).unwrap();
    assert_eq!(
        o.lines().filter(|l| l.starts_with("f ")).count(),
        m.triangles.len()
    );
    assert_eq!(
        o.lines().filter(|l| l.starts_with("vn ")).count(),
        m.points.len()
    );
}

#[test]
fn rays_hit_surfaces() {
    let r = Ray {
        from: [0.0, 0.0, 10.0],
        dir: [0.0, 0.0, -1.0],
    };
    let span = r.clip(&[[-5.0, 5.0]; 3]).unwrap();
    let p = implicit("x^2 + y^2 + z^2 = 4", 3);
    let t = pick::implicit(&p.bind(&none), &r, span, &|_| true).unwrap();
    assert!((r.at(t)[2] - 2.0).abs() < 1e-9);
    let m = surface("z = cos(x) cos(y)", 50, 50);
    let t = pick::mesh(&m, &r, span, &|_| true).unwrap();
    assert!((r.at(t)[2] - 1.0).abs() < 1e-3);
}

fn field(s: &str) -> Program {
    let Kind::Field(v) = kind(s) else { panic!() };
    let e: Vec<&Expr> = v.iter().collect();
    let mut c = ["x", "y", "z"][..v.len()].to_vec();
    c.push("t");
    Program::new(&e, &c).unwrap()
}

#[test]
fn fields_flow_along_their_lines() {
    let p = field("F(x,y) = (-y, x)");
    let b: Bound = p.bind(&none);
    let mut f = Field {
        ev: b.evaluator(),
        dim: 2,
        t: 0.0,
    };
    let bx = [[-5.0, 5.0]; 3];
    assert_eq!(field::arrows(&mut f, &bx, 10).len(), 100);
    let l = field::streamlines(&mut f, &bx, 60);
    assert!(l.len() > 5);
    for s in &l {
        let r0 = s[0][0].hypot(s[0][1]);
        assert!(s.iter().all(|p| (p[0].hypot(p[1]) - r0).abs() < 1e-3));
    }
    let mut w = Flow::new(500);
    let v = field::typical_speed(&mut f, &bx);
    for _ in 0..100 {
        w.advance(&mut f, &bx, 0.03, v);
    }
    assert!(w.at.iter().all(|p| p[0].abs() <= 5.0 && p[1].abs() <= 5.0));
}

#[test]
fn ticks_are_round() {
    assert_eq!(ticks::ticks(-5.0, 5.0, 5.0), [-4.0, -2.0, 0.0, 2.0, 4.0]);
    assert_eq!(ticks::label(0.30000000000000004, 0.1), "0.3");
    assert_eq!(ticks::label(-0.0, 0.1), "0");
    assert_eq!(ticks::label(1500000.0, 500000.0), "1.5e6");
    let l = ticks::levels(-1.5, 1.5, 12);
    assert!((6..=16).contains(&l.len()), "{l:?}");
}

fn program(s: &str) -> (SurfaceProgram, [[f64; 2]; 2]) {
    let Kind::Surface(f) = kind(s) else {
        panic!("{s}")
    };
    let p = SurfaceProgram::new(&f).unwrap();
    let d = p.domain(&Bounds::default().axes(), &Default::default(), &none);
    (p, d.unwrap())
}

/// Mayor distancia en vertical entre `z = f(x, y)` y su malla.
fn worst(p: &SurfaceProgram, m: &Mesh) -> f64 {
    let b = p.prog.bind(&none);
    let mut ev = b.evaluator();
    let mut out = vec![0.0; p.prog.outs.len()];
    let mid = |t: &[u32; 3]| -> [f64; 3] {
        std::array::from_fn(|k| t.iter().map(|i| m.points[*i as usize][k]).sum::<f64>() / 3.0)
    };
    m.triangles
        .iter()
        .map(|t| {
            let c = mid(t);
            ev.eval(&[c[0], c[1]], &mut out);
            (out[2] - c[2]).abs()
        })
        .fold(0.0, f64::max)
}

#[test]
fn nets_are_finer_where_the_surface_bends() {
    let (p, d) = program("z = 3 exp(-20((x - 1.3)^2 + (y + 0.7)^2))");
    let b = p.prog.bind(&none);
    let net = Net::adapt(&b, d, [1.0; 3], 32, 4, 0.004, 40_000);
    let m = mesh::over(&b, d, &net, None);
    let same = (m.triangles.len() as f64 / 2.0).sqrt() as usize;
    let flat = mesh::grid(&b, d, same, same);
    // Con los mismos triángulos, el error baja más de un orden de magnitud.
    let (a, u) = (worst(&p, &m), worst(&p, &flat));
    assert!(a < 0.012 && a * 10.0 < u, "{a} {u} {}", m.triangles.len());
    assert!(m.triangles.len() < 12_000, "{}", m.triangles.len());

    // Un plano no necesita más que la red de partida.
    let (p, d) = program("z = x + 2y");
    let net = Net::adapt(&p.prog.bind(&none), d, [1.0; 3], 16, 4, 1e-3, 40_000);
    assert_eq!(net.triangles.len(), 512);
}

#[test]
fn adaptive_nets_have_no_cracks() {
    let s = "((3+cos(v)) cos(u), (3+cos(v)) sin(u), sin(v) + 0.5exp(-9(u-2)^2) cos(3v)), \
             u = 0..2pi, v = 0..2pi";
    let (p, d) = program(s);
    let b = p.prog.bind(&none);
    let net = Net::adapt(&b, d, [1.0; 3], 24, 3, 0.004, 40_000);
    let m = mesh::over(&b, d, &net, None).weld(1e-6);
    assert!(m.is_watertight(), "{} triángulos", m.triangles.len());
    let sizes: std::collections::BTreeSet<u32> =
        net.at.iter().map(|p| (1.0 / p[2]).round() as u32).collect();
    assert!(sizes.len() >= 2, "{sizes:?}");
    // El tamaño no pasa del tope aunque haya un polo.
    let (p, d) = program("z = 1/(x^2 - y^2)");
    let net = Net::adapt(&p.prog.bind(&none), d, [1.0; 3], 32, 5, 1e-4, 9000);
    assert!(net.triangles.len() < 80_000, "{}", net.triangles.len());
}

#[test]
fn colors_follow_every_mesh_operation() {
    let Kind::Surface(f) = kind("z = x + y") else {
        panic!()
    };
    let two = Expr::int(2);
    let tint = Expr::Mul(vec![two, Expr::var("x")]);
    let p = SurfaceProgram::painted(&f, Some(&tint)).unwrap();
    let d = p.domain(&Bounds::default().axes(), &Default::default(), &none);
    let m = mesh::over(&p.prog.bind(&none), d.unwrap(), &Net::uniform(9, 9), p.tint);
    let ok = |m: &Mesh| {
        assert_eq!(m.paint.len(), m.points.len());
        assert!(!m.points.is_empty());
        for (p, c) in m.points.iter().zip(&m.paint) {
            assert!((2.0 * p[0] - c).abs() < 1e-9, "{p:?} {c}");
        }
    };
    ok(&m);
    let cut = m.clip([1.0, 0.5, 0.0], 0.7).weld(1e-9);
    ok(&cut);
    ok(&cut.close_with_base(-20.0));
    let mut two = cut.clone();
    two.append(&cut);
    ok(&two);
    assert_eq!(cut.thicken(0.1).paint.len(), 2 * cut.points.len());
}

/// Lee un archivo de un ZIP por su índice final.
fn unzip(z: &[u8], want: &str) -> String {
    let u16_at = |i: usize| u16::from_le_bytes([z[i], z[i + 1]]) as usize;
    let u32_at = |i: usize| u32::from_le_bytes(z[i..i + 4].try_into().unwrap()) as usize;
    let end = z.len() - 22;
    assert_eq!(&z[end..end + 4], b"PK\x05\x06");
    let mut at = u32_at(end + 16);
    for _ in 0..u16_at(end + 10) {
        assert_eq!(&z[at..at + 4], b"PK\x01\x02");
        let n = u16_at(at + 28);
        let (packed, local) = (u32_at(at + 20), u32_at(at + 42));
        if &z[at + 46..at + 46 + n] == want.as_bytes() {
            let data = local + 30 + n;
            let v = miniz_oxide::inflate::decompress_to_vec(&z[data..data + packed]).unwrap();
            assert_eq!(v.len(), u32_at(at + 24));
            assert_eq!(crc32fast::hash(&v) as usize, u32_at(at + 16));
            return String::from_utf8(v).unwrap();
        }
        at += 46 + n;
    }
    panic!("{want}");
}

#[test]
fn coloured_files_keep_shape_and_colour() {
    use mathaxis_geometry::scene::{glb, threemf, Part};
    // Un tetraedro con un color por vértice y otro translúcido.
    let m = Mesh {
        points: vec![[0., 0., 0.], [10., 0., 0.], [0., 10., 0.], [0., 0., 10.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        paint: Vec::new(),
    };
    assert!(m.is_watertight());
    let many = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [255, 0, 0, 255],
        [0, 0, 255, 255],
    ];
    let one = [[10, 20, 30, 128]];
    let part = |colors, name| Part {
        mesh: &m,
        name,
        colors,
    };
    let parts = [part(&many[..], "a < b"), part(&one[..], "q\"")];
    let mut out = Vec::new();
    threemf(&parts, &mut out).unwrap();
    let x = unzip(&out, "3D/3dmodel.model");
    assert_eq!(x.matches("<m:color ").count(), 3, "sin repetidos");
    assert_eq!(x.matches("<vertex ").count(), 8);
    assert_eq!(x.matches("<triangle ").count(), 8);
    assert_eq!(x.matches("type=\"model\"").count(), 2);
    assert!(x.contains("name=\"a &lt; b\"") && x.contains("displaycolor=\"#0A141E80\""));
    assert!(unzip(&out, "_rels/.rels").contains("3dmodel.model"));
    unzip(&out, "[Content_Types].xml");

    let mut out = Vec::new();
    glb(&parts, &mut out).unwrap();
    let u = |i: usize| u32::from_le_bytes(out[i..i + 4].try_into().unwrap()) as usize;
    assert_eq!((&out[..4], u(4), u(8)), (&b"glTF"[..], 2, out.len()));
    let n = u(12);
    assert_eq!(
        (n % 4, &out[16..20], &out[24 + n..28 + n]),
        (0, &b"JSON"[..], &b"BIN\0"[..])
    );
    let t = std::str::from_utf8(&out[20..20 + n]).unwrap();
    // Cuatro caras vivas de tres vértices; 10 mm son 0,01 m y z pasa a y.
    assert!(t.contains(
        "\"count\":12,\"type\":\"VEC3\",\"min\":[0.0, 0.0, -0.01],\"max\":[0.01, 0.01, "
    ));
    assert_eq!(t.matches("COLOR_0").count(), 1);
    assert_eq!(t.matches("\"BLEND\"").count(), 1);
    assert_eq!(u(20 + n) + 28 + n, out.len());
}
