//! Lo que comparten las herramientas de geometría de la ventana y las del
//! servidor: nombres libres, filas que reciben nombre y puntos sobre objetos.

use crate::{
    document::{Command, Document, Row, RowType, Session},
    drag::{Goal, Handle},
    expr::{Expr, OpKind, Sym},
    geo::{Geo, Skin},
    lexer::{lex, Tok},
    model::{Curve, Kind, Model, SurfaceForm},
    parser::{parse_row, RowAst},
    print::to_text,
    strings::{Msg, S},
};
use std::collections::BTreeSet;

/// Costumbre con la que se nombra cada clase de objeto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Naming {
    Point,
    Line,
    Round,
    Function,
    Number,
}

/// Todo lo que ya se llama de alguna manera en el documento.
pub fn taken(doc: &Document) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = doc.parameters.iter().map(|p| p.name.clone()).collect();
    for r in doc.expressions.iter().filter(|r| r.is_expression()) {
        for t in lex(&r.input).unwrap_or_default() {
            if let Tok::Ident(v, _) = &t.tok {
                out.insert(v.to_string());
            }
        }
    }
    out
}

/// Primer nombre libre de una clase; queda reservado en `taken`.
pub fn fresh(taken: &mut BTreeSet<String>, n: Naming) -> String {
    let list = match n {
        Naming::Point => "A B C D E F G H I J K L M N O P Q R S T U V W",
        Naming::Line => "l m n p q h g f s u v w a b c d k",
        Naming::Round => "c k d s p q u v w a b m n l",
        Naming::Function => "f g h p q u v w",
        Naming::Number => "d m n a b c k p q s u v w",
    };
    let list: Vec<&str> = list.split(' ').collect();
    let free = |s: &String| !taken.contains(s) && !crate::parser::RESERVED.contains(&&**s);
    let name = list
        .iter()
        .map(|s| (*s).to_owned())
        .find(free)
        .or_else(|| {
            (1..10_000)
                .flat_map(|k| list[..3].iter().map(move |s| format!("{s}_{k}")))
                .find(free)
        })
        .unwrap_or_default();
    taken.insert(name.clone());
    name
}

/// Nombre que le va a una figura.
pub fn naming(g: &Geo) -> Naming {
    match g {
        Geo::Point(_) => Naming::Point,
        Geo::Line { .. } => Naming::Line,
        Geo::Many(v) if matches!(v.first(), Some(Geo::Point(_))) => Naming::Point,
        Geo::Many(_) => Naming::Line,
        Geo::Measure { .. } => Naming::Number,
        _ => Naming::Round,
    }
}

/// Nombre de la fila `i` para construir con ella y, si no tenía, la orden que
/// se lo pone. `None` si la fila no es un objeto con el que se construye.
pub fn name_of(
    m: &Model,
    doc: &Document,
    i: usize,
    taken: &mut BTreeSet<String>,
) -> Option<(String, Option<Command>)> {
    let (r, row) = (m.rows.get(i)?, doc.expressions.get(i)?);
    if r.error.is_some() {
        return None;
    }
    let function = |args: &str, body: &str, taken: &mut BTreeSet<String>| {
        let n = fresh(taken, Naming::Function);
        let input = format!("{n}({args}) = {}", body.trim());
        Some((n, Some(rewrite(row, input))))
    };
    let ast = parse_row(&row.input, &m.ctx).ok()?;
    if let RowAst::FuncDef(n, args, ..) = &ast {
        return (args.len() <= 2).then(|| (n.to_string(), None));
    }
    let named = r.name.as_ref().map(|n| n.to_string());
    let rhs = || {
        let t = lex(&row.input).ok()?;
        let at = t.iter().position(|t| matches!(t.tok, Tok::Cmp(_)));
        let from = at.map_or(0, |i| t[i].pos + t[i].len);
        Some(row.input.chars().skip(from).collect::<String>())
    };
    match &r.kind {
        Kind::Curve(Curve::Y(_)) => function("x", &rhs()?, taken),
        Kind::Surface(s) if s.form == SurfaceForm::Z => function("x, y", &rhs()?, taken),
        Kind::Point(_) | Kind::Plane { .. } | Kind::Geo(_) => {
            if let Some(n) = named {
                return Some((n, None));
            }
            let kind = match &r.kind {
                Kind::Point(_) => Naming::Point,
                Kind::Geo(g) => naming(g),
                _ => Naming::Round,
            };
            let n = fresh(taken, kind);
            let input = format!("{n} = {}", row.input.trim());
            Some((n, Some(rewrite(row, input))))
        }
        _ => None,
    }
}

fn rewrite(r: &Row, input: String) -> Command {
    Command::Edit {
        id: r.id.clone(),
        input,
    }
}

/// Orden que elige la solución `k` (desde uno) de una fila con varias.
pub fn pick_solution(m: &Model, doc: &Document, i: usize, k: usize) -> Option<String> {
    let row = doc.expressions.get(i)?;
    let e = match parse_row(&row.input, &m.ctx).ok()? {
        RowAst::Expr(e, _) | RowAst::Eq(Expr::Var(_), e, _) => e,
        _ => return None,
    };
    let Expr::Op(o @ (OpKind::Intersect | OpKind::Tangent), mut a) = e else {
        return None;
    };
    if a.len() != 2 {
        return None;
    }
    a.push(Expr::int(k as i64));
    Some(to_text(&Expr::Op(o, a), true))
}

/// `pointon(objeto, t)` con el punto del objeto más próximo a donde se pide.
pub fn point_on(doc: &Document, object: &str, goal: Goal, unit: f64) -> Option<String> {
    let mut d = doc.clone();
    let k = d.expressions.len();
    let mut row = Row {
        id: "·".into(),
        input: format!("pointon({object}, 0.5)"),
        visible: true,
        color: String::new(),
        style: Default::default(),
        kind: RowType::Expression,
        folder: None,
        collapsed: false,
        text_mode: false,
        data: None,
    };
    // Dos vueltas: la segunda afina una función cuyo recorrido no se conoce.
    for _ in 0..2 {
        d.expressions.truncate(k);
        d.expressions.push(row.clone());
        let m = Model::build(&d);
        let h = Handle::of(&m, &d, k)?;
        if let Some(Command::Edit { input, .. }) = h.drag(&d, goal, unit) {
            row.input = input;
        }
    }
    Some(row.input)
}

/// Filas que cambian al mover el punto `i`: las que lo usan y las que usan sus
/// parámetros, a cualquier distancia.
pub fn dependents(m: &Model, doc: &Document, i: usize) -> BTreeSet<usize> {
    let mut names: BTreeSet<Sym> = m.rows[i].name.iter().cloned().collect();
    names.extend(
        m.rows[i]
            .uses
            .iter()
            .filter(|n| doc.param(n).is_some())
            .cloned(),
    );
    let mut out = BTreeSet::from([i]);
    let words: Vec<BTreeSet<Sym>> = doc
        .expressions
        .iter()
        .map(|r| {
            let t = if r.is_expression() {
                lex(&r.input).unwrap_or_default()
            } else {
                Vec::new()
            };
            t.into_iter()
                .filter_map(|t| match t.tok {
                    Tok::Ident(v, _) => Some(v),
                    _ => None,
                })
                .collect()
        })
        .collect();
    loop {
        let before = out.len();
        for (k, w) in words.iter().enumerate() {
            if !out.contains(&k) && w.intersection(&names).next().is_some() {
                out.insert(k);
                names.extend(m.rows.get(k).and_then(|r| r.name.clone()));
                if let Ok(RowAst::FuncDef(n, ..)) = parse_row(&doc.expressions[k].input, &m.ctx) {
                    names.insert(n);
                }
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Dato que una herramienta ha recogido.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// Una fila que ya existe.
    Row(String),
    /// La solución `k`, desde uno, de una fila con varias.
    Nth(String, usize),
    /// Punto nuevo sobre el objeto de una fila, cerca de un sitio.
    On(String, Goal),
    /// Punto nuevo con estas coordenadas.
    Free(String),
    /// Un número o cualquier otra expresión.
    Value(String),
}

/// Órdenes que hacen falta para una construcción.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Filas que reciben nombre.
    pub edits: Vec<Command>,
    /// Filas nuevas; la última es la construcción.
    pub rows: Vec<String>,
}

/// Figura que dibuja una fila; las gráficas cuentan como figuras.
pub fn figure_of(m: &Model, i: usize) -> Option<Geo> {
    let r = m.rows.get(i).filter(|r| r.error.is_none())?;
    Some(match &r.kind {
        Kind::Point(v) => Geo::Point(v.clone()),
        Kind::Plane { point, normal } => Geo::Plane {
            p: point.to_vec(),
            n: normal.to_vec(),
        },
        Kind::Geo(g) => (**g).clone(),
        Kind::Curve(Curve::Y(e)) => Geo::Graph {
            dim: 2,
            f: e.clone(),
        },
        Kind::Surface(s) if s.form == SurfaceForm::Z => Geo::Graph {
            dim: 3,
            f: s.value.clone(),
        },
        Kind::Surface(s) => Geo::Skin(Box::new(Skin::Sheet((**s).clone()))),
        Kind::Implicit { dim: 3, f, only } => Geo::level(f.clone(), only.clone()),
        _ => return None,
    })
}

/// Prepara una construcción: nombra lo elegido, crea los puntos nuevos y
/// escribe la fila que devuelve `rhs` con los nombres. Sin `rhs` solo crea los
/// puntos. `unit` es la precisión con la que se escriben.
pub fn assemble(
    doc: &Document,
    picks: &[Pick],
    rhs: Option<&dyn Fn(&[String]) -> String>,
    unit: f64,
) -> Result<Plan, Msg> {
    let mut s = Session::new(doc.clone());
    let mut plan = Plan::default();
    let mut names = taken(doc);
    let mut args = Vec::new();
    let lost = || Msg::from(S::NotBuildable);
    for p in picks {
        let text = match p {
            Pick::Value(t) => {
                args.push(t.clone());
                continue;
            }
            Pick::Row(id) | Pick::On(id, _) => {
                let d = s.doc().clone();
                let i = d.index(id)?;
                let m = Model::build(&d);
                let Some((name, edit)) = name_of(&m, &d, i, &mut names) else {
                    // Una ecuación no tiene nombre: se copia.
                    if !matches!(p, Pick::Row(_)) || figure_of(&m, i).is_none() {
                        return Err(lost());
                    }
                    args.push(d.expressions[i].input.trim().to_owned());
                    continue;
                };
                if let Some(c) = edit {
                    s.execute(c.clone(), "")?;
                    plan.edits.push(c);
                }
                let Pick::On(_, goal) = p else {
                    args.push(name);
                    continue;
                };
                point_on(s.doc(), &name, *goal, unit).ok_or_else(lost)?
            }
            Pick::Nth(id, k) => {
                let i = doc.index(id)?;
                pick_solution(&Model::build(doc), doc, i, *k).ok_or_else(lost)?
            }
            Pick::Free(t) => t.clone(),
        };
        let name = fresh(&mut names, Naming::Point);
        let row = format!("{name} = {text}");
        s.execute(Command::add(&row), "")?;
        plan.rows.push(row);
        args.push(name);
    }
    if let Some(f) = rhs {
        let text = f(&args);
        let kind = Model::build(s.doc())
            .classify_text(&text)
            .map_err(|e| e.msg)?;
        let class = match &kind {
            Kind::Point(_) => Naming::Point,
            Kind::Geo(g) => naming(g),
            Kind::Plane { .. } => Naming::Round,
            _ => Naming::Line,
        };
        plan.rows
            .push(format!("{} = {text}", fresh(&mut names, class)));
    }
    Ok(plan)
}
