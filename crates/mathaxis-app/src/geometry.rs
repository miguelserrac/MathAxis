//! Geometría con el ratón: puntos que se arrastran y herramientas que
//! construyen eligiendo objetos en el visor. Todo acaba escrito en la lista.

use crate::{
    app::App,
    engine::Hit,
    icons::Icon,
    pieces::{value, Piece, Prim, Window, P3},
    plane::{self, Map},
    space,
    theme::Tokens,
};
use egui::{pos2, CursorIcon, Key, PointerButton, Pos2, Rect, Response, Stroke, Ui};
use mathaxis_core::{
    build::{assemble, dependents, figure_of, Pick, Plan},
    document::{Dash, Style, ViewMode},
    drag::{number, Goal, Handle},
    expr::{Expr, OpKind},
    geo::{self, Geo},
    parser::{parse_row, RowAst},
    S,
};
use mathaxis_geometry::figure::{self, p3, Figure};
use mathaxis_render::Eye;
use std::collections::BTreeSet;

/// Alcance del cursor, en puntos de pantalla.
const REACH: f32 = 10.0;
/// Distancia a la que atrae el imán.
const PULL: f32 = 8.0;

/// Lo que construye cada herramienta.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Make {
    Point,
    Midpoint,
    Intersect,
    Segment,
    Line,
    Ray,
    Perpendicular,
    Parallel,
    Mediator,
    Bisector,
    Tangents,
    Circle,
    Circle3,
    Polygon,
    Center,
    Plane,
    Sphere,
    Cylinder,
    Cone,
    Prism,
    Pyramid,
    Tetrahedron,
    Cube,
    Octahedron,
    Dodecahedron,
    Icosahedron,
    Distance,
    Angle,
    Length,
    Perimeter,
    Area,
    Volume,
    Locus,
}

/// Lo que pide el siguiente paso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Point,
    Vertex,
    Line,
    Circle,
    Round,
    Object,
    Second,
    /// Un punto o cualquier objeto.
    Place,
    /// Un punto o una recta.
    Corner,
    Polygon,
    Measured,
    Radius,
    Size,
    Height,
    Traced,
    Driver,
}

/// Algo ya elegido.
#[derive(Clone, Debug)]
struct Chosen {
    pick: Pick,
    /// Cómo se escribe mientras no tiene nombre.
    text: String,
    at: P3,
    figure: Option<Figure>,
    row: Option<usize>,
}

/// Construcción en curso.
#[derive(Clone, Debug)]
pub struct Draft {
    pub make: Make,
    picks: Vec<Chosen>,
    solid: bool,
}

/// Punto que se está arrastrando.
#[derive(Clone, Debug)]
pub struct Hold {
    row: String,
    /// Del cursor al punto, en la pantalla.
    offset: egui::Vec2,
    solid: bool,
    /// Filas que se mueven con él: el imán no las tiene en cuenta.
    follow: BTreeSet<usize>,
}

/// Vista en la que está el cursor.
#[derive(Clone, Copy)]
pub enum Sight<'a> {
    Flat(&'a Map, &'a Window),
    /// Cámara en píxeles, rectángulo en puntos y píxeles por punto.
    Solid(&'a Eye, Rect, f64),
}

impl Sight<'_> {
    pub fn solid(&self) -> bool {
        matches!(self, Sight::Solid(..))
    }

    pub fn screen(&self, p: P3) -> Option<Pos2> {
        match self {
            Sight::Flat(m, _) => Some(m.to_screen([p[0], p[1]])),
            Sight::Solid(e, r, k) => e
                .project(p)
                .map(|q| pos2(r.left() + (q[0] / k) as f32, r.top() + (q[1] / k) as f32)),
        }
    }

    pub fn pixel(&self, c: Pos2) -> [f64; 2] {
        match self {
            Sight::Flat(..) => [f64::from(c.x), f64::from(c.y)],
            Sight::Solid(_, r, k) => [f64::from(c.x - r.left()) * k, f64::from(c.y - r.top()) * k],
        }
    }

    /// Lo que mide un punto de pantalla junto a `p`.
    pub fn unit(&self, p: P3) -> f64 {
        match self {
            Sight::Flat(m, _) => m.unit[0].min(m.unit[1]),
            Sight::Solid(e, _, k) => {
                let u = e.unit.iter().copied().fold(f64::INFINITY, f64::min);
                e.pixel_at(e.to_norm(p)) * u * k
            }
        }
    }

    fn grain(&self) -> P3 {
        match self {
            Sight::Flat(m, _) => {
                let [x, y] = plane::grain(m);
                [x, y, 0.0]
            }
            Sight::Solid(e, ..) => space::grain(e),
        }
    }

    /// Sitio bajo el cursor: en el plano, él mismo; en el espacio, sobre el
    /// plano horizontal que pasa por `near`, o el vertical si se ve de canto.
    fn place(&self, c: Pos2, near: P3) -> Option<P3> {
        match self {
            Sight::Flat(m, _) => {
                let [x, y] = m.to_world(c);
                Some([x, y, 0.0])
            }
            Sight::Solid(e, ..) => {
                let r = e.ray(self.pixel(c));
                let f = e.forward;
                let axis = if f[2].abs() > 0.12 {
                    2
                } else if f[0].abs() > f[1].abs() {
                    0
                } else {
                    1
                };
                let t = (near[axis] - r.from[axis]) / r.dir[axis];
                let mut p = r.at(t);
                p[axis] = near[axis];
                (t > 0.0 && p.iter().all(|x| x.is_finite())).then_some(p)
            }
        }
    }
}

impl Make {
    pub const ALL: [Make; 33] = [
        Make::Point,
        Make::Midpoint,
        Make::Intersect,
        Make::Segment,
        Make::Line,
        Make::Ray,
        Make::Perpendicular,
        Make::Parallel,
        Make::Mediator,
        Make::Bisector,
        Make::Tangents,
        Make::Circle,
        Make::Circle3,
        Make::Polygon,
        Make::Center,
        Make::Plane,
        Make::Sphere,
        Make::Cylinder,
        Make::Cone,
        Make::Prism,
        Make::Pyramid,
        Make::Tetrahedron,
        Make::Cube,
        Make::Octahedron,
        Make::Dodecahedron,
        Make::Icosahedron,
        Make::Distance,
        Make::Angle,
        Make::Length,
        Make::Perimeter,
        Make::Area,
        Make::Volume,
        Make::Locus,
    ];

    pub fn label(self) -> S {
        match self {
            Make::Point => S::Point,
            Make::Midpoint => S::MidpointTool,
            Make::Intersect => S::Intersection,
            Make::Segment => S::Segment,
            Make::Line => S::StraightLine,
            Make::Ray => S::Ray,
            Make::Perpendicular => S::PerpendicularTool,
            Make::Parallel => S::ParallelTool,
            Make::Mediator => S::MediatorTool,
            Make::Bisector => S::BisectorTool,
            Make::Tangents => S::TangentsTool,
            Make::Circle => S::CircleTool,
            Make::Circle3 => S::Circle3Tool,
            Make::Polygon => S::Polygon,
            Make::Center => S::Center,
            Make::Plane => S::Plane3Tool,
            Make::Sphere => S::Sphere,
            Make::Cylinder => S::Cylinder,
            Make::Cone => S::Cone,
            Make::Prism => S::Prism,
            Make::Pyramid => S::Pyramid,
            Make::Tetrahedron => S::Tetrahedron,
            Make::Cube => S::CubeBody,
            Make::Octahedron => S::Octahedron,
            Make::Dodecahedron => S::Dodecahedron,
            Make::Icosahedron => S::Icosahedron,
            Make::Distance => S::Distance,
            Make::Angle => S::Angle,
            Make::Length => S::Length,
            Make::Perimeter => S::Perimeter,
            Make::Area => S::Area,
            Make::Volume => S::Volume,
            Make::Locus => S::LocusTool,
        }
    }

    pub fn short(self) -> S {
        match self {
            Make::Intersect => S::IntersectTool,
            Make::Circle => S::Circle,
            Make::Plane => S::PlaneObject,
            Make::Tangents => S::Tangent,
            Make::Locus => S::LocusShort,
            m => m.label(),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Make::Point => Icon::Point,
            Make::Midpoint => Icon::Midpoint,
            Make::Intersect => Icon::Cross,
            Make::Segment => Icon::Segment,
            Make::Line => Icon::Line,
            Make::Ray => Icon::Ray,
            Make::Perpendicular => Icon::Perpendicular,
            Make::Parallel => Icon::Parallel,
            Make::Mediator => Icon::Mediator,
            Make::Bisector => Icon::Bisector,
            Make::Tangents => Icon::Tangents,
            Make::Circle => Icon::Circle,
            Make::Circle3 => Icon::Circle3,
            Make::Polygon => Icon::Polygon,
            Make::Center => Icon::Center,
            Make::Plane => Icon::Plane,
            Make::Sphere => Icon::Sphere,
            Make::Cylinder => Icon::Cylinder,
            Make::Cone => Icon::Cone,
            Make::Prism => Icon::Prism,
            Make::Pyramid | Make::Tetrahedron => Icon::Pyramid,
            Make::Cube => Icon::Cube,
            Make::Octahedron | Make::Dodecahedron | Make::Icosahedron => Icon::Octahedron,
            Make::Distance | Make::Length => Icon::Ruler,
            Make::Angle => Icon::Angle,
            Make::Perimeter => Icon::Polygon,
            Make::Area => Icon::Area,
            Make::Volume => Icon::Cube,
            Make::Locus => Icon::Locus,
        }
    }

    /// Vista en la que tiene sentido, si no sirven las dos.
    pub fn view(self) -> Option<ViewMode> {
        use Make::*;
        match self {
            Plane | Sphere | Cylinder | Cone | Prism | Pyramid | Tetrahedron | Cube
            | Octahedron | Dodecahedron | Icosahedron | Volume => Some(ViewMode::D3),
            Bisector | Tangents => Some(ViewMode::D2),
            _ => None,
        }
    }

    fn want(self, picks: &[Chosen]) -> Option<Want> {
        use Make::*;
        let n = picks.len();
        let list: &[Want] = match self {
            Point => &[Want::Point],
            Midpoint | Segment | Line | Ray | Mediator | Circle | Sphere => {
                &[Want::Point, Want::Point]
            }
            Bisector | Circle3 | Plane => &[Want::Point, Want::Point, Want::Point],
            Polygon => return Some(if n < 3 { Want::Point } else { Want::Vertex }),
            Intersect => &[Want::Object, Want::Second],
            Perpendicular | Parallel => &[Want::Line, Want::Point],
            Tangents => &[Want::Circle, Want::Point],
            Center => &[Want::Round],
            Cylinder | Cone => &[Want::Point, Want::Point, Want::Radius],
            Prism | Pyramid => &[Want::Polygon, Want::Height],
            Tetrahedron | Cube | Octahedron | Dodecahedron | Icosahedron => {
                &[Want::Point, Want::Size]
            }
            Distance => &[Want::Place, Want::Place],
            Angle if matches!(picks.first(), Some(p) if is_line(p)) => &[Want::Corner, Want::Line],
            Angle => &[Want::Corner, Want::Point, Want::Point],
            Length | Perimeter | Area | Volume => &[Want::Measured],
            Locus => &[Want::Traced, Want::Driver],
        };
        list.get(n).copied()
    }

    /// Orden que se escribe, si ya hay datos suficientes.
    fn text(self, a: &[String], solid: bool) -> Option<String> {
        use Make::*;
        let (name, n) = match self {
            Point => return None,
            Midpoint => ("midpoint", 2),
            Intersect => ("intersect", 2),
            Segment => ("segment", 2),
            Line => ("line", 2),
            Ray => ("ray", 2),
            Perpendicular => ("perpendicular", 2),
            Parallel => ("parallel", 2),
            Mediator => ("bisector", 2),
            Bisector => ("bisector", 3),
            Tangents => ("tangent", 2),
            Circle if solid => {
                // En el espacio, horizontal: la normal se cambia en la fila.
                let [c, q] = a else { return None };
                return Some(format!("circle({c}, distance({c}, {q}), (0, 0, 1))"));
            }
            Circle => ("circle", 2),
            Circle3 => ("circle", 3),
            Polygon => ("polygon", a.len().max(3)),
            Center => ("center", 1),
            Plane => ("plane", 3),
            Sphere => ("sphere", 2),
            Cylinder => ("cylinder", 3),
            Cone => ("cone", 3),
            Prism => ("prism", 2),
            Pyramid => ("pyramid", 2),
            Tetrahedron => ("tetrahedron", 2),
            Cube => ("cube", 2),
            Octahedron => ("octahedron", 2),
            Dodecahedron => ("dodecahedron", 2),
            Icosahedron => ("icosahedron", 2),
            Distance => ("distance", 2),
            Angle => ("angle", a.len().clamp(2, 3)),
            Length => ("length", 1),
            Perimeter => ("perimeter", 1),
            Area => ("area", 1),
            Volume => ("volume", 1),
            Locus => ("locus", 2),
        };
        (a.len() == n).then(|| format!("{name}({})", a.join(", ")))
    }

    /// Arista de un poliedro regular de radio 1.
    fn edge(self) -> f64 {
        match self {
            Make::Tetrahedron => 1.632_993_161_855_452,
            Make::Cube => 1.154_700_538_379_251_5,
            Make::Octahedron => std::f64::consts::SQRT_2,
            Make::Dodecahedron => 0.713_644_179_546_179_6,
            _ => 1.051_462_224_238_267_2,
        }
    }
}

impl Want {
    fn hint(self) -> S {
        match self {
            Want::Point | Want::Place | Want::Corner => S::PickPoint,
            Want::Vertex => S::PickVertex,
            Want::Line => S::PickLine,
            Want::Circle => S::PickCircle,
            Want::Round => S::PickRound,
            Want::Object => S::PickObject,
            Want::Second => S::PickSecond,
            Want::Polygon => S::PickPolygon,
            Want::Measured => S::PickMeasured,
            Want::Radius => S::PickRadius,
            Want::Size => S::PickSize,
            Want::Height => S::PickHeight,
            Want::Traced => S::PickTraced,
            Want::Driver => S::PickDriver,
        }
    }
}

fn is_line(c: &Chosen) -> bool {
    matches!(c.figure, Some(Geo::Line { .. } | Geo::Plane { .. }))
}

/// Distancia entre un rayo y una recta, y lo que se avanza por la recta hasta
/// el punto más próximo.
pub fn gap(from: P3, dir: P3, p: P3, d: P3) -> Option<(f64, f64)> {
    use mathaxis_geometry::mesh::{cross, dot, sub};
    let w = sub(p, from);
    let n = cross(dir, d);
    let nn = dot(n, n);
    if nn < 1e-18 {
        return None;
    }
    let s = -dot(cross(w, dir), n) / nn;
    Some((dot(w, n).abs() / nn.sqrt(), -s))
}

impl App {
    // --- Arrastre ----------------------------------------------------------

    /// Punto arrastrable bajo el cursor.
    fn handle_at(&mut self, v: Sight, c: Pos2) -> Option<(usize, P3)> {
        let m = self.engine.model.clone();
        let doc = self.doc.clone();
        let mut best: Option<(f32, usize, P3)> = None;
        for (i, r) in m.rows.iter().enumerate() {
            let k = r.kind.dim();
            let fits = if v.solid() { k.is_some() } else { k == Some(2) };
            if !matches!(r.kind, mathaxis_core::Kind::Point(_))
                || !fits
                || !self.engine.drawable(&doc, i)
            {
                continue;
            }
            let Some(p) = self.figure(i).and_then(|g| match g {
                Geo::Point(p) => Some(p3(&p)),
                _ => None,
            }) else {
                continue;
            };
            let d = v.screen(p).map_or(f32::MAX, |s| s.distance(c));
            if d < REACH && best.is_none_or(|b| d < b.0) {
                best = Some((d, i, p));
            }
        }
        let (_, i, p) = best?;
        if let Sight::Solid(e, _, k) = v {
            // Un punto tapado por una superficie no se coge.
            let hit = self
                .engine
                .trace_space(&doc, e, v.pixel(c), f64::from(REACH) * k);
            let (a, b) = (hit.map(|h| (h.row, e.to_norm(h.at))), e.to_norm(p));
            if a.is_some_and(|(r, q)| {
                r != i && (0..3).map(|k| (q[k] - b[k]).powi(2)).sum::<f64>() > 0.01
            }) {
                return None;
            }
        }
        Handle::of(&m, &doc, i).map(|_| (i, p))
    }

    /// Figura numérica de una fila.
    fn figure(&self, i: usize) -> Option<Figure> {
        let g = figure_of(&self.engine.model, i)?;
        figure::figure(&g, &value(&self.engine.values)).ok()
    }

    /// Arrastra el punto que hay bajo el cursor. Devuelve si el ratón está
    /// ocupado con él, para que la vista no se mueva.
    pub fn drag_point(&mut self, ui: &Ui, r: &Response, v: Sight) -> bool {
        if r.drag_started_by(PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin());
            let grabbed = from.and_then(|c| Some((c, self.handle_at(v, c)?)));
            self.viewer.hold = grabbed.and_then(|(c, (i, p))| {
                self.seal();
                self.selected = Some(self.doc.expressions[i].id.clone());
                Some(Hold {
                    row: self.doc.expressions[i].id.clone(),
                    offset: v.screen(p)? - c,
                    solid: v.solid(),
                    follow: dependents(&self.engine.model, &self.doc, i),
                })
            });
        }
        let Some(h) = self.viewer.hold.clone().filter(|h| h.solid == v.solid()) else {
            return false;
        };
        if !r.dragged_by(PointerButton::Primary) {
            self.viewer.hold = None;
            self.seal();
            return false;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let Some(c) = r.interact_pointer_pos() else {
            return true;
        };
        let Ok(i) = self.doc.index(&h.row) else {
            self.viewer.hold = None;
            return true;
        };
        let (m, doc) = (self.engine.model.clone(), self.doc.clone());
        let Some(handle) = Handle::of(&m, &doc, i) else {
            return true;
        };
        let at = handle.at();
        let (up, free) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
        let c = c + h.offset;
        let goal = match v {
            Sight::Flat(..) => v.place(c, at).map(Goal::At),
            Sight::Solid(e, ..) => {
                let ray = e.ray(v.pixel(c));
                if handle.freedom() < 3 {
                    Some(Goal::Ray {
                        from: ray.from,
                        dir: ray.dir,
                    })
                } else if up {
                    gap(ray.from, ray.dir, at, [0.0, 0.0, 1.0])
                        .map(|(_, s)| Goal::At([at[0], at[1], at[2] + s]))
                } else {
                    v.place(c, at).map(Goal::At)
                }
            }
        };
        let Some(mut goal) = goal else { return true };
        let mut unit = v.unit(at);
        if self.settings.snap && !free {
            if let Some(p) = handle.reach(goal) {
                let axis = (v.solid() && up).then_some(2);
                if let Some((q, exact)) = self.pull(v, p, &h.follow, axis) {
                    // Solo si el punto puede llegar hasta ahí.
                    let near = handle.reach(Goal::At(q)).is_some_and(|r| {
                        let d: f64 = (0..3).map(|k| (r[k] - q[k]).powi(2)).sum();
                        d.sqrt() < 1e-3 * unit
                    });
                    if near {
                        goal = Goal::At(q);
                        unit *= if exact { 1e-4 } else { 1e-2 };
                    }
                }
            }
        }
        if let Some(c) = handle.drag(&doc, goal, unit) {
            self.run(c, S::MovePoint);
            self.refresh();
            self.viewer.touch();
        }
        true
    }

    /// Sitio y píxel del punto que se arrastra.
    pub fn held_at(&self, v: Sight) -> Option<(P3, Pos2)> {
        let h = self.viewer.hold.as_ref()?;
        match self.figure(self.doc.index(&h.row).ok()?)? {
            Geo::Point(p) => Some((p3(&p), v.screen(p3(&p))?)),
            _ => None,
        }
    }

    /// Sitio al que atrae el imán: un objeto (exacto) o la rejilla. Con `axis`
    /// solo se mueve en ese eje.
    fn pull(
        &mut self,
        v: Sight,
        p: P3,
        skip: &BTreeSet<usize>,
        axis: Option<usize>,
    ) -> Option<(P3, bool)> {
        let c = v.screen(p)?;
        if axis.is_none() {
            let near = self.points(v, skip);
            let near = near
                .into_iter()
                .filter_map(|n| Some((v.screen(n.2)?.distance(c), n.2)))
                .filter(|n| n.0 < PULL)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, q)) = near {
                return Some((q, true));
            }
            if let Sight::Flat(m, w) = v {
                let doc = self.doc.clone();
                let h = self
                    .engine
                    .trace_plane(&doc, m, w, c, PULL, &|i| skip.contains(&i));
                if let Some(h) = h {
                    return Some((h.at, true));
                }
            }
        }
        if !self.doc.view.grid {
            return None;
        }
        let g = v.grain();
        let mut q = p;
        let mut moved = false;
        for k in 0..3 {
            if !(g[k] > 0.0) || axis.is_some_and(|a| a != k) {
                continue;
            }
            let x = (p[k] / g[k]).round() * g[k];
            let mut to = p;
            to[k] = x;
            if v.screen(to).is_some_and(|s| s.distance(c) < PULL) {
                q[k] = x;
                moved = true;
            }
        }
        moved.then_some((q, false))
    }

    /// Puntos visibles: fila, solución (desde uno) si hay varias, y sitio.
    fn points(&self, v: Sight, skip: &BTreeSet<usize>) -> Vec<(usize, Option<usize>, P3)> {
        let dim = if v.solid() { 3 } else { 2 };
        let doc = &self.doc;
        let mut out = Vec::new();
        for i in 0..self.engine.model.rows.len() {
            if skip.contains(&i) || !self.engine.drawable(doc, i) {
                continue;
            }
            match self.figure(i) {
                Some(Geo::Point(p)) if p.len() == dim => out.push((i, None, p3(&p))),
                Some(Geo::Many(l)) => {
                    for (k, g) in l.iter().enumerate() {
                        if let Geo::Point(p) = g {
                            if p.len() == dim {
                                out.push((i, Some(k + 1), p3(p)));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        out.retain(|p| p.2.iter().all(|x| x.is_finite()));
        out
    }

    /// Señala el punto que se puede coger.
    pub fn show_handle(&mut self, ui: &Ui, v: Sight, c: Pos2, t: &Tokens) -> bool {
        let Some((_, p)) = self.handle_at(v, c) else {
            return false;
        };
        if let Some(s) = v.screen(p) {
            ui.painter()
                .circle_stroke(s, 10.0, Stroke::new(1.5, t.accent.gamma_multiply(0.7)));
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        true
    }

    /// Guía vertical del punto que se mueve en el espacio.
    pub fn drag_guide(&self) -> Vec<Piece> {
        let Some(h) = self.viewer.hold.as_ref().filter(|h| h.solid) else {
            return Vec::new();
        };
        let i = self.doc.index(&h.row).ok();
        let Some(Geo::Point(p)) = i.and_then(|i| self.figure(i)) else {
            return Vec::new();
        };
        let p = p3(&p);
        if p[2] == 0.0 {
            return Vec::new();
        }
        let line = Prim::Line(vec![p, [p[0], p[1], 0.0]]);
        vec![Piece::new(line).width(0.6).dash(Dash::Dashed)]
    }

    // --- Herramientas ------------------------------------------------------

    /// Empieza a construir, o lo deja si ya se estaba con lo mismo.
    pub fn start_make(&mut self, make: Make) {
        if self.viewer.draft.as_ref().is_some_and(|d| d.make == make) {
            self.viewer.draft = None;
            return;
        }
        if let Some(m) = make.view() {
            let now = self.doc.view.mode;
            if now != m && now != ViewMode::Split {
                self.view(|v| v.mode = m);
            }
        }
        self.viewer.draft = Some(Draft {
            make,
            picks: Vec::new(),
            solid: make.view() == Some(ViewMode::D3),
        });
        self.ctx.request_repaint();
    }

    /// Indicación del paso en curso.
    pub fn draft_hint(&self) -> Option<String> {
        let d = self.viewer.draft.as_ref()?;
        let w = d.make.want(&d.picks)?;
        Some(self.tf(S::ToolHint, &[self.t(d.make.label()), self.t(w.hint())]))
    }

    /// Escape deshace el último paso y después deja la herramienta; Intro cierra
    /// un polígono.
    pub fn draft_keys(&mut self, ui: &Ui) {
        if self.viewer.draft.is_none() || self.dialog.is_some() || self.palette.open {
            return;
        }
        if self.is_typing() {
            return;
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            if let Some(d) = &mut self.viewer.draft {
                if d.picks.pop().is_none() {
                    self.viewer.draft = None;
                }
            }
        }
        let close = self
            .viewer
            .draft
            .as_ref()
            .is_some_and(|d| d.make == Make::Polygon && d.picks.len() > 2);
        if close && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
            self.finish(1e-3);
        }
    }

    fn finish(&mut self, unit: f64) {
        let Some(d) = self.viewer.draft.as_mut() else {
            return;
        };
        let picks: Vec<Pick> = std::mem::take(&mut d.picks)
            .into_iter()
            .map(|p| p.pick)
            .collect();
        let (make, solid) = (d.make, d.solid);
        let rhs = move |a: &[String]| make.text(a, solid).unwrap_or_default();
        let f: &dyn Fn(&[String]) -> String = &rhs;
        let r = assemble(&self.doc, &picks, (make != Make::Point).then_some(f), unit);
        match r {
            Ok(Plan { edits, rows }) => {
                let ids = self.insert_with(edits, rows, make.label());
                self.selected = ids.last().cloned().or(self.selected.take());
                self.refresh();
            }
            Err(m) => {
                let text = m.text(self.lang());
                self.error(text);
            }
        }
    }

    /// Lo que se elegiría al pulsar aquí.
    fn aim(&mut self, v: Sight, c: Pos2, free: bool) -> Option<Chosen> {
        let d = self.viewer.draft.clone()?;
        if !d.picks.is_empty() && d.solid != v.solid() {
            return None;
        }
        if d.make
            .view()
            .is_some_and(|m| (m == ViewMode::D3) != v.solid())
        {
            return None;
        }
        let want = d.make.want(&d.picks)?;
        let doc = self.doc.clone();
        let none = BTreeSet::new();
        match want {
            Want::Radius | Want::Size | Want::Height => return self.aim_size(&d, want, v, c),
            _ => {}
        }
        let points = want == Want::Point
            || matches!(
                want,
                Want::Vertex | Want::Place | Want::Corner | Want::Traced | Want::Driver
            );
        if points {
            // Cerrar un polígono sobre su primer vértice.
            if want == Want::Vertex {
                let first = &d.picks[0];
                if v.screen(first.at).is_some_and(|s| s.distance(c) < REACH) {
                    return Some(first.clone());
                }
            }
            let near = self
                .points(v, &none)
                .into_iter()
                .filter_map(|n| Some((v.screen(n.2)?.distance(c), n)))
                .filter(|n| n.0 < REACH)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, (i, k, at))) = near {
                if d.make == Make::Point && k.is_none() {
                    return None;
                }
                let id = doc.expressions[i].id.clone();
                if want == Want::Driver && !self.is_driver(i) {
                    return None;
                }
                return Some(Chosen {
                    text: coordinates(at, v.solid(), 1e-12),
                    pick: k.map_or(Pick::Row(id.clone()), |k| Pick::Nth(id, k)),
                    at,
                    figure: Some(Geo::Point(at[..if v.solid() { 3 } else { 2 }].to_vec())),
                    row: Some(i),
                });
            }
            if matches!(want, Want::Traced | Want::Driver) {
                return None;
            }
        }
        let hit = match v {
            Sight::Flat(m, w) => self.engine.trace_plane(&doc, m, w, c, REACH, &|_| false),
            Sight::Solid(e, _, k) => {
                self.engine
                    .trace_space(&doc, e, v.pixel(c), f64::from(REACH) * k)
            }
        };
        let hit = hit.or_else(|| self.inside(v, c));
        if let Some(h) = hit {
            if let Some(g) = figure_of(&self.engine.model, h.row) {
                if let Some(x) = self.aim_object(&d, want, v, h, &g) {
                    return Some(x);
                }
            }
            if !points {
                return None;
            }
            if v.solid() {
                // Un sitio de una superficie.
                return Some(self.free_point(v, h.at));
            }
        }
        if !points {
            return None;
        }
        let near = d.picks.last().map_or([0.0; 3], |p| p.at);
        let mut p = v.place(c, near)?;
        if self.settings.snap && !free {
            if let Some((q, _)) = self.pull(v, p, &none, None) {
                p = q;
            }
        }
        Some(self.free_point(v, p))
    }

    fn free_point(&self, v: Sight, at: P3) -> Chosen {
        let text = coordinates(at, v.solid(), v.unit(at));
        Chosen {
            pick: Pick::Free(text.clone()),
            text,
            at,
            figure: Some(Geo::Point(at[..if v.solid() { 3 } else { 2 }].to_vec())),
            row: None,
        }
    }

    /// Polígono del plano que contiene el cursor.
    fn inside(&self, v: Sight, c: Pos2) -> Option<Hit> {
        let Sight::Flat(m, _) = v else { return None };
        let [x, y] = m.to_world(c);
        (0..self.engine.model.rows.len()).rev().find_map(|i| {
            if !self.engine.drawable(&self.doc, i) {
                return None;
            }
            let q = match self.figure(i)? {
                Geo::Polygon(q) if q[0].len() == 2 => q,
                _ => return None,
            };
            let mut odd = false;
            for k in 0..q.len() {
                let (a, b) = (&q[k], &q[(k + 1) % q.len()]);
                if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
                {
                    odd = !odd;
                }
            }
            odd.then_some(Hit {
                row: i,
                at: [x, y, 0.0],
            })
        })
    }

    /// Un punto `pointon(objeto, t)`.
    fn is_driver(&self, i: usize) -> bool {
        let ast = parse_row(&self.doc.expressions[i].input, &self.engine.model.ctx);
        matches!(
            ast,
            Ok(RowAst::Eq(Expr::Var(_), Expr::Op(OpKind::PointOn, _), _)
                | RowAst::Expr(Expr::Op(OpKind::PointOn, _), _))
        )
    }

    /// El objeto de una fila, si sirve para este paso.
    fn aim_object(&self, d: &Draft, want: Want, v: Sight, h: Hit, g: &Geo) -> Option<Chosen> {
        // Una ecuación solo se puede escribir dentro de una intersección.
        let equation = matches!(
            self.engine.model.rows[h.row].kind,
            mathaxis_core::Kind::Implicit { .. }
        );
        if equation && d.make != Make::Intersect {
            return None;
        }
        let dim = if v.solid() { 3 } else { 2 };
        let first = d
            .picks
            .first()
            .and_then(|p| figure_of(&self.engine.model, p.row?));
        let whole = !matches!(g, Geo::Many(_) | Geo::Meet(..) | Geo::Measure { .. });
        let same = g.dim() == dim;
        let point = matches!(g, Geo::Point(_));
        let ok = match want {
            Want::Point | Want::Vertex => {
                let half = Expr::rat(1, 2);
                if !same || !whole || point || geo::point_on(g, &half).is_none() {
                    return None;
                }
                let id = self.doc.expressions[h.row].id.clone();
                return Some(Chosen {
                    pick: Pick::On(id, Goal::At(h.at)),
                    text: coordinates(h.at, v.solid(), v.unit(h.at)),
                    at: h.at,
                    figure: Some(Geo::Point(h.at[..dim].to_vec())),
                    row: None,
                });
            }
            Want::Line => {
                let line = matches!(g, Geo::Line { .. } | Geo::Plane { .. });
                // El ángulo mide entre dos objetos compatibles.
                line && same
                    && (d.make != Make::Angle
                        || first.as_ref().is_none_or(|f| geo::angle(f, g).is_some()))
            }
            Want::Corner => same && matches!(g, Geo::Line { .. } | Geo::Plane { .. }),
            Want::Circle => same && matches!(g, Geo::Circle { .. }),
            Want::Round => same && !point && geo::center(g).is_some(),
            Want::Object => same && whole && !point,
            Want::Second => {
                let other = d.picks.first().and_then(|p| p.row) != Some(h.row);
                same && whole && !point && other
            }
            Want::Place => {
                let fits = |f: &Geo| geo::distance(f, g).is_some();
                let from = d.picks.first().and_then(|p| match &p.pick {
                    Pick::Row(_) => first.clone(),
                    _ => Some(Geo::Point(
                        p.at[..dim].iter().map(|x| Expr::real(*x)).collect(),
                    )),
                });
                same && whole && from.is_none_or(|f| fits(&f))
            }
            Want::Polygon => matches!(g, Geo::Polygon(_)),
            Want::Measured => match d.make {
                Make::Length => geo::length(g).is_some(),
                Make::Perimeter => geo::perimeter(g).is_some(),
                Make::Area => geo::area(g).is_some(),
                _ => geo::volume(g).is_some(),
            },
            _ => false,
        };
        if !ok {
            return None;
        }
        let r = &self.engine.model.rows[h.row];
        let row = &self.doc.expressions[h.row];
        let text = match (&r.name, g) {
            (Some(n), _) => n.to_string(),
            (None, Geo::Graph { f, .. }) => mathaxis_core::print::to_text(f, true),
            (None, _) => row.input.clone(),
        };
        Some(Chosen {
            pick: Pick::Row(row.id.clone()),
            text,
            at: h.at,
            figure: self.figure(h.row),
            row: Some(h.row),
        })
    }

    /// Radio, arista o altura que marca el cursor.
    fn aim_size(&self, d: &Draft, want: Want, v: Sight, c: Pos2) -> Option<Chosen> {
        let Sight::Solid(e, ..) = v else { return None };
        let ray = e.ray(v.pixel(c));
        let (a, unit) = (d.picks[0].at, v.unit(d.picks[0].at));
        let x = match want {
            Want::Radius => {
                let b = d.picks[1].at;
                gap(ray.from, ray.dir, a, std::array::from_fn(|k| b[k] - a[k]))?.0
            }
            Want::Size => {
                let dd: f64 = ray.dir.iter().map(|x| x * x).sum();
                let w: P3 = std::array::from_fn(|k| a[k] - ray.from[k]);
                let t = (0..3).map(|k| w[k] * ray.dir[k]).sum::<f64>() / dd;
                let r: f64 = (0..3).map(|k| (w[k] - t * ray.dir[k]).powi(2)).sum();
                r.sqrt() * d.make.edge()
            }
            _ => {
                // Hacia dónde crece lo dice el prisma de altura 1.
                let t = format!("prism({}, 1)", d.picks[0].text);
                let Ok(mathaxis_core::Kind::Geo(g)) = self.engine.model.classify_text(&t) else {
                    return None;
                };
                let g = figure::figure(&g, &value(&self.engine.values)).ok()?;
                let Geo::Solid { v: q, .. } = g else {
                    return None;
                };
                let n = q.len() / 2;
                let mean = |v: &[Vec<f64>]| -> P3 {
                    std::array::from_fn(|k| v.iter().map(|p| p[k]).sum::<f64>() / v.len() as f64)
                };
                let (lo, hi) = (mean(&q[..n]), mean(&q[n..]));
                gap(
                    ray.from,
                    ray.dir,
                    lo,
                    std::array::from_fn(|k| hi[k] - lo[k]),
                )?
                .1
            }
        };
        let digits = number(x, unit);
        if !x.is_finite() || x.abs() < 2.0 * unit {
            return None;
        }
        Some(Chosen {
            pick: Pick::Value(digits.clone()),
            text: digits,
            at: a,
            figure: None,
            row: None,
        })
    }

    /// Clic con una herramienta.
    pub fn draft_click(&mut self, ui: &Ui, v: Sight, c: Pos2) {
        let free = ui.input(|i| i.modifiers.alt);
        let Some(x) = self.aim(v, c, free) else {
            return;
        };
        let unit = v.unit(x.at);
        let Some(d) = self.viewer.draft.as_mut() else {
            return;
        };
        d.solid = v.solid();
        let closes = d.make == Make::Polygon
            && d.picks.len() > 2
            && d.picks[0].at == x.at
            && d.picks[0].pick == x.pick;
        if !closes {
            // Pulsar dos veces el mismo sitio no aporta nada.
            if d.picks.last().is_some_and(|p| p.pick == x.pick) {
                return;
            }
            d.picks.push(x);
        }
        if closes || d.make.want(&d.picks).is_none() {
            self.finish(unit);
        }
    }

    /// Lo elegido hasta ahora y cómo quedaría la construcción al pulsar.
    pub fn sketch(&mut self, ui: &Ui, v: Sight, c: Option<Pos2>) -> Vec<Piece> {
        let mut out = Vec::new();
        let free = ui.input(|i| i.modifiers.alt);
        let next = c.and_then(|c| self.aim(v, c, free));
        let Some(d) = self.viewer.draft.clone() else {
            return out;
        };
        if !d.picks.is_empty() && d.solid != v.solid() {
            return out;
        }
        let w = match v {
            Sight::Flat(_, w) => *w,
            Sight::Solid(e, ..) => {
                let q = 0.5 * e.pixel_at([0.0; 3]).max(0.0015);
                Window {
                    range: e.around(3.0),
                    px: e.unit.map(|u| q * u),
                    solid: true,
                    open: e.open,
                    heights: [0.0; 2],
                }
            }
        };
        let picks: Vec<&Chosen> = d.picks.iter().chain(&next).collect();
        for p in &picks {
            match (&p.figure, p.row) {
                (Some(Geo::Point(_)), _) => out.push(Piece::new(Prim::Point(p.at))),
                // El objeto elegido se resalta.
                (Some(_), Some(i)) => {
                    let kind = self.engine.model.rows[i].kind.clone();
                    out.extend(self.engine.preview(&kind, &w));
                }
                _ => {}
            }
        }
        let args: Vec<String> = picks.iter().map(|p| p.text.clone()).collect();
        let text = d.make.text(&args, v.solid());
        let kind = text.and_then(|t| self.engine.model.classify_text(&t).ok());
        match kind {
            Some(k) => out.extend(self.engine.preview(&k, &w)),
            None => {
                let dots: Vec<P3> = picks
                    .iter()
                    .filter(|p| matches!(p.figure, Some(Geo::Point(_))))
                    .map(|p| p.at)
                    .collect();
                if dots.len() > 1 && d.make != Make::Point {
                    out.push(Piece::new(Prim::Line(dots)).width(0.5).dash(Dash::Dashed));
                }
            }
        }
        out
    }

    /// Dibuja el boceto en el plano.
    pub fn paint_sketch(&mut self, ui: &Ui, m: &Map, w: &Window, c: Option<Pos2>, t: &Tokens) {
        let list = self.sketch(ui, Sight::Flat(m, w), c);
        if list.is_empty() {
            return;
        }
        let p = ui.painter().with_clip_rect(m.rect);
        let style = Style {
            width: 2.0,
            ..Style::default()
        };
        plane::pieces(&p, m, &list, t.accent, &style, t);
    }

    /// Selecciona la figura que hay bajo el cursor.
    pub fn select_figure(&mut self, v: Sight, c: Pos2, hit: Option<Hit>) -> bool {
        use mathaxis_core::Kind;
        let hit = hit.or_else(|| self.inside(v, c));
        let Some(h) = hit else { return false };
        let ok = matches!(
            self.engine.model.rows[h.row].kind,
            Kind::Point(_) | Kind::Geo(_)
        );
        if ok {
            let id = self.doc.expressions[h.row].id.clone();
            self.viewer.reveal = Some(id.clone());
            self.selected = Some(id);
        }
        ok
    }
}

/// Coordenadas escritas con las cifras que se distinguen.
fn coordinates(p: P3, solid: bool, unit: f64) -> String {
    let v: Vec<String> = p[..if solid { 3 } else { 2 }]
        .iter()
        .map(|x| number(*x, unit))
        .collect();
    format!("({})", v.join(", "))
}
