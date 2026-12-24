//! Encuadre automático: la zona que ocupa lo que se dibuja.

use super::*;
use mathaxis_core::document::{Bounds, Plane2};

/// Intervalo que cubre una lista de valores sin los más extremos.
fn robust(v: &mut Vec<f64>, cut: f64) -> Option<[f64; 2]> {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let k = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    Some([k(cut), k(1.0 - cut)])
}

fn join(a: Option<[f64; 2]>, b: Option<[f64; 2]>) -> Option<[f64; 2]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([a[0].min(b[0]), a[1].max(b[1])]),
        (a, b) => a.or(b),
    }
}

/// Amplía un intervalo; uno sin longitud recibe la indicada.
pub(super) fn pad(r: [f64; 2], by: f64, least: f64) -> [f64; 2] {
    let w = r[1] - r[0];
    if w <= 1e-9 * (r[0].abs() + r[1].abs()) {
        return [r[0] - least / 2.0, r[1] + least / 2.0];
    }
    [r[0] - by * w, r[1] + by * w]
}

impl Engine {
    /// Vista del plano que muestra todos los objetos visibles, o solo los de `only`.
    pub fn fit_plane(
        &mut self,
        doc: &Document,
        size: [f64; 2],
        w: &Window,
        only: Option<&[usize]>,
    ) -> Option<Plane2> {
        if doc.view.section.is_some() {
            return self.fit_slice(doc, size);
        }
        let mut box2 = [None, None];
        let mut heights: Vec<f64> = Vec::new();
        let mut free = false;
        // Con datos, mandan ellos y no las curvas sin fin.
        let mut data = false;
        let mut system = self.leaders(doc).first().copied();
        if let Some(o) = only {
            system = system.filter(|i| o.contains(i));
        }
        // El retrato de fases llena siempre la vista: cuentan solo sus soluciones.
        if let Some((sim, ax)) = system.and_then(|i| {
            let s = self.source(i)?;
            let sim = doc.simulation(&s.key());
            let ax = dynamics::axes(&sim, s.states().len(), 2);
            matches!(sim.view, SimView::Phase | SimView::Basins).then_some((sim, ax))
        }) {
            let r = self.solution(&sim.system)?.clone();
            let mut b = [None; 3];
            for p in dynamics::orbits(&r.as_ref().as_ref().ok()?.tracks, &sim, &ax, None) {
                grow(&mut b, &p);
            }
            let (x, y) = (pad(b[0]?, 0.3, 4.0), pad(b[1]?, 0.3, 4.0));
            let width = x[1] - x[0];
            return Some(Plane2 {
                center: [(x[0] + x[1]) / 2.0, (y[0] + y[1]) / 2.0],
                width,
                stretch: (y[1] - y[0]) / (width * size[1] / size[0]),
            });
        }
        // Un mecanismo necesita ver el pivote y todo su alcance; una telaraña, el
        // cuadrado que recorre la órbita y no la función, que puede ser enorme.
        let mut fixed = None;
        if let Some((i, src)) = system.and_then(|i| Some((i, self.source(i)?))) {
            let sim = doc.simulation(&src.key());
            if sim.view == SimView::Trajectory {
                let r = dynamics::reach(sim.mechanism, &self.values);
                if r > 0.0 {
                    fixed = Some((i, [[-r, r]; 2]));
                } else if src.is_map() {
                    let s = self.solution(&src.key())?.clone();
                    let mut o = s.as_ref().as_ref().ok()?.orbit.clone();
                    let r = pad(robust(&mut o, 0.0)?, 0.15, 1.0);
                    fixed = Some((i, [r, r]));
                }
            }
        }
        let mut list = self.plane(doc, w);
        if let Some(o) = only {
            list.retain(|(i, _)| o.contains(i));
        }
        // Una EDP ocupa su dominio, y sus perfiles la altura de toda la evolución.
        for i in self.leaders(doc) {
            if !self.source(i).is_some_and(|s| s.is_pde()) || only.is_some_and(|o| !o.contains(&i))
            {
                continue;
            }
            list.retain(|(k, _)| *k != i);
            if let Some(b) = self.pde_extent(doc, i) {
                box2 = [0, 1].map(|k| join(box2[k], Some(b[k])));
            }
        }
        for (i, pieces) in &list {
            if let Some((_, r)) = fixed.filter(|f| f.0 == *i) {
                box2 = [join(box2[0], Some(r[0])), join(box2[1], Some(r[1]))];
                continue;
            }
            match self.model.rows[*i].kind {
                // Las curvas de nivel llenan el plano: se muestra la caja.
                Kind::Surface(_) => {
                    // Sin caja, la zona de siempre alrededor del origen.
                    let b = match doc.view.space {
                        SpaceMode::Open => Bounds::default(),
                        SpaceMode::Box => doc.view.bounds,
                    };
                    box2[0] = join(box2[0], Some(b.x));
                    box2[1] = join(box2[1], Some(b.y));
                    continue;
                }
                Kind::Implicit { .. } => {
                    if let Some(e) = self.implicit_extent(doc, *i, w) {
                        box2[0] = join(box2[0], Some(e[0]));
                        box2[1] = join(box2[1], Some(e[1]));
                    }
                    continue;
                }
                // Una recta sin fin se encuadra por los puntos que la definen.
                Kind::Geo(ref g) if !g.is_bounded() => {
                    for p in pieces::anchors(g, &self.values) {
                        box2 = [0, 1].map(|k| join(box2[k], Some([p[k]; 2])));
                    }
                    continue;
                }
                Kind::Table(_) => data = true,
                Kind::Each(ref k, _)
                    if k.dim() == Some(2) && pieces::is_finite(k, &Style::default()) =>
                {
                    data = true;
                }
                Kind::Calc(ref c) => {
                    if let Calc::Study(s) = &**c {
                        if s.op >= OpKind::Histogram {
                            data = true;
                            if !pieces::is_finite(&self.model.rows[*i].kind, &Style::default()) {
                                let f = pieces::data::frame(s, &self.values, &Control::default());
                                if let Some(f) = f {
                                    box2 = [0, 1].map(|k| join(box2[k], Some(f[k])));
                                }
                                continue;
                            }
                        }
                    }
                }
                _ => {}
            }
            // Una curva explícita ocupa todo el ancho: solo se ajusta su altura.
            let open = matches!(
                &self.model.rows[*i].kind,
                Kind::Curve(Curve::Y(_) | Curve::X(_)) | Kind::Region(_) | Kind::Field(_)
            ) || matches!(&self.model.rows[*i].kind, Kind::Calc(c)
                if !matches!(&**c, Calc::Study(s) if s.op >= OpKind::Histogram))
                || matches!(&self.model.rows[*i].kind, Kind::Each(k, _)
                    if !pieces::is_finite(k, &Style::default()));
            for p in pieces.iter() {
                if matches!(p.tone, Tone::Muted) {
                    continue;
                }
                let (mut x, mut y): (Vec<f64>, Vec<f64>) = match &p.prim {
                    Prim::Line(l) | Prim::Fill(l, _) => l.iter().map(|p| (p[0], p[1])).unzip(),
                    Prim::Point(a) | Prim::Label(a, _) | Prim::Name(a, _) => {
                        (vec![a[0]], vec![a[1]])
                    }
                    Prim::Arrow(a, b) => (vec![a[0], b[0]], vec![a[1], b[1]]),
                    Prim::Cloud(d) => d.iter().map(|p| (p[0], p[1])).unzip(),
                    Prim::Dots(d) => d.iter().map(|p| (f64::from(p[0]), f64::from(p[1]))).unzip(),
                };
                if open {
                    free = true;
                    heights.append(&mut y);
                } else {
                    let cut = if matches!(p.prim, Prim::Dots(_) | Prim::Cloud(_)) {
                        0.002
                    } else {
                        0.0
                    };
                    box2[0] = join(box2[0], robust(&mut x, cut));
                    box2[1] = join(box2[1], robust(&mut y, cut));
                }
            }
        }
        // Una imagen llena la vista: se muestra la zona con más detalle.
        for i in 0..self.model.rows.len() {
            if only.is_some_and(|o| !o.contains(&i)) || !self.drawable(doc, i) {
                continue;
            }
            if let Some(o) = self.orbits_of(doc, i) {
                let v = self.values.clone();
                let r = o.extent(&pieces::value(&v));
                box2 = [0, 1].map(|k| join(box2[k], Some(r[k])));
            }
        }
        let aspect = size[1] / size[0];
        let data = data && box2.iter().all(Option::is_some);
        if system.is_none() && free && !data {
            let y = join(robust(&mut heights, 0.03), box2[1]);
            let x = pad(
                join(Some([-8.0, 8.0]), box2[0])?,
                if box2[0].is_some() { 0.1 } else { 0.0 },
                1.0,
            );
            let width = x[1] - x[0];
            let c = [(x[0] + x[1]) / 2.0, 0.0];
            let base = Plane2 {
                center: c,
                width,
                stretch: 1.0,
            };
            let Some(y) = y else { return Some(base) };
            let y = pad(y, 0.12, width * aspect);
            // Cerca de la escala natural se conserva: los ángulos son reales.
            let stretch = (y[1] - y[0]) / (width * aspect);
            let near = (0.25..=1.3).contains(&stretch);
            let mid = (y[0] + y[1]) / 2.0;
            let zero = y[0] <= 0.0 && y[1] >= 0.0 && near && mid.abs() < 0.2 * width * aspect;
            return Some(Plane2 {
                center: [c[0], if zero { 0.0 } else { mid }],
                width,
                stretch: if near { 1.0 } else { stretch },
            });
        }
        let x = pad(box2[0]?, 0.09, 4.0);
        let y = pad(box2[1]?, 0.12, 4.0);
        let (w, h) = (x[1] - x[0], y[1] - y[0]);
        let center = [(x[0] + x[1]) / 2.0, (y[0] + y[1]) / 2.0];
        // Series, fases y diagramas mezclan magnitudes: cada eje a su escala.
        let mixed = system.is_some_and(|i| {
            self.source(i).is_some_and(|s| {
                let sim = doc.simulation(&s.key());
                if let Source::Pde(p) = &s {
                    return p.dims == 1;
                }
                sim.mechanism == Mechanism::None || sim.view != SimView::Trajectory
            })
        });
        // Unos datos con magnitudes parecidas conservan los ángulos.
        let mixed = mixed || data && !(0.25..=4.0).contains(&(h / (w * aspect)));
        Some(if mixed {
            Plane2 {
                center,
                width: w,
                stretch: h / (w * aspect),
            }
        } else {
            Plane2 {
                center,
                width: w.max(h / aspect),
                stretch: 1.0,
            }
        })
    }

    /// Puntos de un objeto finito del espacio; vacío si es infinito o si aún se
    /// está calculando.
    pub fn cloud(&mut self, doc: &Document, i: usize) -> Vec<[f64; 3]> {
        if let Some(b) = self.body(doc, i) {
            return b
                .as_ref()
                .as_ref()
                .map(|b| b.cloud.clone())
                .unwrap_or_default();
        }
        let row = &doc.expressions[i];
        let kind = &self.model.rows[i].kind;
        if !pieces::is_finite(kind, &row.style) {
            return Vec::new();
        }
        // La cámara solo decide el detalle: sirve la última geometría dibujada.
        let id = format!("{}|3", row.id);
        let list = match self.flats.peek(&id) {
            Some(p) => p.clone(),
            None => {
                let eye = eye_of(&doc.view, [900.0, 700.0]);
                let zone = self.zone(doc, i, &eye, 4);
                let w = self.window(doc, i, &eye, &zone);
                match self.pieces(doc, i, &w) {
                    Some(p) => p,
                    None => return Vec::new(),
                }
            }
        };
        let mut out = Vec::new();
        for p in list.as_ref().as_ref().map(Vec::as_slice).unwrap_or(&[]) {
            gather(&mut out, p);
        }
        zone::thin(&out)
    }

    /// Objetos finitos visibles con sus puntos: filas y trayectorias.
    pub fn clouds(&mut self, doc: &Document) -> Vec<(usize, Vec<[f64; 3]>)> {
        let mut out = Vec::new();
        for i in self.leaders(doc) {
            let c = self.pde_cloud(doc, i);
            if !c.is_empty() {
                out.push((i, c));
            }
            if let Some((_, l)) = self.system_space(doc, i) {
                let mut p = Vec::new();
                for x in l.iter() {
                    gather(&mut p, x);
                }
                out.push((i, zone::thin(&p)));
            }
        }
        for i in 0..self.model.rows.len() {
            if self.drawable(doc, i) {
                let c = self.cloud(doc, i);
                if !c.is_empty() {
                    out.push((i, c));
                }
            }
        }
        out
    }

    /// Un objeto que no llega al infinito.
    pub(super) fn is_bounded(&mut self, doc: &Document, i: usize) -> bool {
        match self.body(doc, i) {
            Some(b) => b.as_ref().as_ref().is_ok_and(|b| b.range.is_some()),
            None => pieces::is_finite(&self.model.rows[i].kind, &doc.expressions[i].style),
        }
    }

    /// Vista del espacio en la que cabe todo, o solo las filas de `only`. Con
    /// caja se ajustan sus límites; sin ella, solo la cámara.
    pub fn fit_space(
        &mut self,
        doc: &Document,
        size: [f64; 2],
        only: Option<&[usize]>,
    ) -> Option<View> {
        let open = doc.view.space == SpaceMode::Open;
        let old = doc.view.bounds;
        let wanted = |i: usize| only.is_none_or(|o| o.contains(&i));
        let mut points: Vec<[f64; 3]> = Vec::new();
        let mut system = false;
        let leaders = self.leaders(doc);
        for (i, c) in self.clouds(doc) {
            if wanted(i) {
                system |= leaders.contains(&i);
                points.extend(c);
            }
        }
        // Lo infinito llena la vista: solo cuenta por dónde anda su altura.
        let v = self.values.clone();
        let cube = |c: [f64; 3], h: f64| c.map(|c| [c - h, c + h]);
        let frame = if open {
            cube([0.0; 3], 5.0)
        } else {
            old.axes()
        };
        let mut endless = false;
        let mut heights: Option<[f64; 2]> = None;
        let mut keep = [false; 3];
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) || !wanted(i) {
                continue;
            }
            let kind = self.model.rows[i].kind.clone();
            let own = doc.expressions[i].style.domain.clone();
            if self.is_bounded(doc, i) {
                continue;
            }
            endless = true;
            match Self::solid_kind(&kind) {
                Some(Kind::Surface(s)) if s.form == SurfaceForm::Z => {
                    keep = [true, true, keep[2]];
                    // Sin caja manda la parte cercana al centro.
                    let k = if open { 0.6 } else { 1.0 };
                    let r = frame.map(|r| r.map(|x| k * x));
                    let r = if open { r } else { frame };
                    for v in pieces::members(&kind, &v) {
                        heights = join(heights, height_range(&s, &r, &own, &v));
                    }
                }
                _ => keep = [true; 3],
            }
        }
        if points.is_empty() && !endless {
            return None;
        }
        let mut b: [Option<[f64; 2]>; 3] = [None; 3];
        for p in &points {
            for k in 0..3 {
                b[k] = join(b[k], Some([p[k], p[k]]));
            }
        }
        let mut out = doc.view.clone();
        let home = mathaxis_core::document::Camera::default();
        if !open {
            b[2] = join(b[2], heights);
            let widest = b
                .iter()
                .flatten()
                .map(|r| r[1] - r[0])
                .fold(0.0, f64::max)
                .max(1e-6);
            for k in 0..3 {
                let r = match (b[k], keep[k]) {
                    (Some(r), false) => nice(pad(r, 0.06, widest)),
                    (Some(r), true) => [r[0].min(frame[k][0]), r[1].max(frame[k][1])],
                    (None, _) => frame[k],
                };
                out.bounds.set(k, r);
            }
            out.camera.distance = home.distance;
            out.camera.target = home.target;
            return Some(out);
        }
        // Escala común de los tres ejes, salvo magnitudes que no se comparan.
        let mut half = [5.0; 3];
        let mut center = [0.0; 3];
        if let [Some(x), Some(y), Some(z)] = b {
            let r = [x, y, z];
            center = r.map(|r| 0.5 * (r[0] + r[1]));
            // Lo plano salvo el redondeo, como una sección, no tiene grosor.
            let w = r.map(|r| 0.5 * (r[1] - r[0]));
            let flat = 1e-7 * w.iter().fold(0.0f64, |a, b| a.max(*b));
            let w = w.map(|x| if x > flat { x } else { 0.0 });
            let most = w.iter().fold(0.0f64, |a, b| a.max(*b));
            let least = w.iter().fold(f64::INFINITY, |a, b| a.min(*b));
            if system && !doc.view.equal && least > 0.0 && most > 10.0 * least {
                half = w;
            } else if most > 0.0 && !endless {
                half = [most; 3];
            }
        }
        if endless {
            // El origen a la vista mientras lo finito quepa a su alrededor.
            let near = b.iter().flatten().all(|r| r[0] > -6.0 && r[1] < 6.0);
            let level = heights.map(|h| 0.5 * (h[0] + h[1]));
            if near {
                center = [0.0; 3];
                if let (Some(z), Some(h)) = (level, heights) {
                    // Casi plana o casi vertical: el eje z, a su propia escala.
                    let w = 0.5 * (h[1] - h[0]);
                    if w > 25.0 && !doc.view.equal {
                        half[2] = w;
                    }
                    if z.abs() > 0.3 * half[2] {
                        center[2] = z;
                    }
                }
            }
        }
        out.bounds = if half == [5.0; 3] || half[0] == half[1] && half[1] == half[2] {
            Bounds::default()
        } else {
            let r: [[f64; 2]; 3] =
                std::array::from_fn(|k| [center[k] - half[k], center[k] + half[k]]);
            Bounds {
                x: r[0],
                y: r[1],
                z: r[2],
            }
        };
        // Distancia con la que todos los puntos quedan dentro, con margen.
        let base = out.bounds.axes().map(|r| 0.5 * (r[1] - r[0]));
        let mid = out.bounds.axes().map(|r| 0.5 * (r[0] + r[1]));
        out.camera.target = std::array::from_fn(|k| (center[k] - mid[k]) / base[k]);
        let mut look = out.clone();
        look.camera.distance = home.distance;
        let eye = eye_of(&look, size);
        let v: Vec<[f64; 3]> = points
            .iter()
            .map(|p| std::array::from_fn(|k| (p[k] - center[k]) / base[k]))
            .collect();
        let mut zoom = eye.frame(&v);
        if endless {
            zoom = zoom.max(1.0);
        } else if zoom <= 0.0 {
            // Un solo punto: la escala de siempre.
            zoom = 1.0;
        }
        out.camera.distance = home.distance * zoom;
        Some(out)
    }

    /// Filas finitas que no se ven enteras: `true` si no se ve nada de ellas.
    pub fn hidden(&mut self, doc: &Document, eye: &Eye) -> Vec<(usize, bool)> {
        let mut out = Vec::new();
        for (i, c) in self.clouds(doc) {
            let seen = c
                .iter()
                .filter(|p| {
                    eye.project(**p).is_some_and(|q| {
                        q[0] >= 0.0 && q[1] >= 0.0 && q[0] <= eye.size[0] && q[1] <= eye.size[1]
                    })
                })
                .count();
            if seen < c.len() {
                out.push((i, seen == 0));
            }
        }
        out
    }

    /// Límites que harían caber en la caja lo que ahora recorta.
    pub fn overflow(&mut self, doc: &Document) -> Option<Bounds> {
        if doc.view.space != SpaceMode::Box {
            return None;
        }
        let old = doc.view.bounds.axes();
        let mut b = old;
        for (_, c) in self.clouds(doc) {
            for p in c {
                for k in 0..3 {
                    b[k] = [b[k][0].min(p[k]), b[k][1].max(p[k])];
                }
            }
        }
        let mut out = doc.view.bounds;
        let mut any = false;
        for k in 0..3 {
            let e = 0.004 * (old[k][1] - old[k][0]);
            if b[k][0] < old[k][0] - e || b[k][1] > old[k][1] + e {
                out.set(k, nice(pad(b[k], 0.04, 1.0)));
                any = true;
            }
        }
        any.then_some(out)
    }

    /// Zona que ocupa una curva implícita. Si no está acotada, la ventana actual:
    /// de otro modo cada encuadre se alejaría más.
    fn implicit_extent(&self, doc: &Document, i: usize, w: &Window) -> Option<[[f64; 2]; 2]> {
        let (kind, style) = (&self.model.rows[i].kind, &doc.expressions[i].style);
        let mut wide = *w;
        for _ in 0..3 {
            let mut b = [None; 3];
            // Son pocos milisegundos y no deben desplazar lo que ya está dibujado.
            for p in &pieces::build(kind, style, &self.values, &wide, &Control::default()).ok()? {
                grow(&mut b, p);
            }
            let e = [b[0]?, b[1]?];
            let inside = (0..2).all(|k| {
                let r = wide.range[k];
                let edge = 0.01 * (r[1] - r[0]);
                e[k][0] > r[0] + edge && e[k][1] < r[1] - edge
            });
            if inside {
                return Some(e);
            }
            wide.range = wide.range.map(|r| pad(r, 1.0, 1.0));
            wide.px = wide.px.map(|x| 3.0 * x);
        }
        // Se descuenta el margen de cálculo para quedarse con lo visible.
        let k = (1.0 - 1.0 / Window::MARGIN) / 2.0;
        Some([w.range[0], w.range[1]].map(|r| {
            let d = k * (r[1] - r[0]);
            [r[0] + d, r[1] - d]
        }))
    }

    /// Vista en la que cabe todo; `None` si no hay nada que encuadrar.
    /// `space` es el tamaño de la vista del espacio, si se ve.
    pub fn fit(
        &mut self,
        doc: &Document,
        plane: Option<([f64; 2], Window)>,
        space: Option<[f64; 2]>,
        only: Option<&[usize]>,
    ) -> Option<View> {
        let mut v = doc.view.clone();
        for i in self.leaders(doc) {
            if let Some(s) = self.source(i) {
                let sim = doc.simulation(&s.key());
                self.run(i, &sim);
            }
        }
        if let Some((size, w)) = plane {
            if let Some(p) = self.fit_plane(doc, size, &w, only) {
                v.plane = p;
            }
        }
        if let Some(size) = space {
            if let Some(s) = self.fit_space(doc, size, only) {
                v.bounds = s.bounds;
                v.camera = s.camera;
            }
        }
        v.check().is_ok().then_some(v)
    }
}

fn gather(out: &mut Vec<[f64; 3]>, p: &Piece) {
    match &p.prim {
        Prim::Line(l) | Prim::Fill(l, _) => out.extend_from_slice(l),
        Prim::Point(a) | Prim::Label(a, _) | Prim::Name(a, _) => out.push(*a),
        Prim::Arrow(a, c) => out.extend([*a, *c]),
        Prim::Cloud(v) => out.extend_from_slice(v),
        Prim::Dots(_) => {}
    }
}

pub(super) fn grow(b: &mut [Option<[f64; 2]>; 3], p: &Piece) {
    let mut add = |q: &[f64; 3]| {
        if q.iter().all(|x| x.is_finite()) {
            for k in 0..3 {
                b[k] = join(b[k], Some([q[k], q[k]]));
            }
        }
    };
    match &p.prim {
        Prim::Line(l) | Prim::Fill(l, _) => l.iter().for_each(add),
        Prim::Cloud(l) => l.iter().for_each(add),
        Prim::Point(a) | Prim::Label(a, _) | Prim::Name(a, _) => add(a),
        Prim::Arrow(a, c) => {
            add(a);
            add(c);
        }
        Prim::Dots(_) => {}
    }
}

/// Extremos redondeados hacia fuera a dos cifras.
pub fn nice([a, b]: [f64; 2]) -> [f64; 2] {
    let s = ticks::nice_step(b - a, 20.0);
    [(a / s).floor() * s, (b / s).ceil() * s]
}
