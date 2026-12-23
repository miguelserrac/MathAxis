//! Encuadre automático: la zona que ocupa lo que se dibuja.

use super::*;
use mathaxis_core::document::{Bounds, Plane2, View};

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
fn pad(r: [f64; 2], by: f64, least: f64) -> [f64; 2] {
    let w = r[1] - r[0];
    if w <= 1e-9 * (r[0].abs() + r[1].abs()) {
        return [r[0] - least / 2.0, r[1] + least / 2.0];
    }
    [r[0] - by * w, r[1] + by * w]
}

impl Engine {
    /// Vista del plano que muestra todos los objetos visibles.
    pub fn fit_plane(&mut self, doc: &Document, size: [f64; 2], w: &Window) -> Option<Plane2> {
        let mut box2 = [None, None];
        let mut heights: Vec<f64> = Vec::new();
        let mut free = false;
        let system = self.leaders(doc).first().copied();
        // El retrato de fases llena siempre la vista: cuentan solo sus soluciones.
        if let Some((sim, ax)) = system.and_then(|i| {
            let s = self.source(i)?;
            let sim = doc.simulation(&s.key());
            let ax = dynamics::axes(&sim, s.states().len(), 2);
            (sim.view == SimView::Phase).then_some((sim, ax))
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
        let list = self.plane(doc, w);
        for (i, pieces) in &list {
            if let Some((_, r)) = fixed.filter(|f| f.0 == *i) {
                box2 = [join(box2[0], Some(r[0])), join(box2[1], Some(r[1]))];
                continue;
            }
            match self.model.rows[*i].kind {
                // Las curvas de nivel llenan el plano: se muestra la caja.
                Kind::Surface(_) => {
                    let b = doc.view.bounds;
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
                _ => {}
            }
            // Una curva explícita ocupa todo el ancho: solo se ajusta su altura.
            let open = matches!(
                &self.model.rows[*i].kind,
                Kind::Curve(Curve::Y(_) | Curve::X(_)) | Kind::Calc(_) | Kind::Region(_)
            ) || matches!(&self.model.rows[*i].kind, Kind::Field(_));
            for p in pieces.iter() {
                if matches!(p.tone, Tone::Muted) {
                    continue;
                }
                let (mut x, mut y): (Vec<f64>, Vec<f64>) = match &p.prim {
                    Prim::Line(l) | Prim::Fill(l, _) => l.iter().map(|p| (p[0], p[1])).unzip(),
                    Prim::Point(a) | Prim::Label(a, _) => (vec![a[0]], vec![a[1]]),
                    Prim::Arrow(a, b) => (vec![a[0], b[0]], vec![a[1], b[1]]),
                    Prim::Dots(d) => d.iter().map(|p| (f64::from(p[0]), f64::from(p[1]))).unzip(),
                };
                if open {
                    free = true;
                    heights.append(&mut y);
                } else {
                    let cut = if matches!(p.prim, Prim::Dots(_)) {
                        0.002
                    } else {
                        0.0
                    };
                    box2[0] = join(box2[0], robust(&mut x, cut));
                    box2[1] = join(box2[1], robust(&mut y, cut));
                }
            }
        }
        let aspect = size[1] / size[0];
        if system.is_none() && free {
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
                sim.mechanism == Mechanism::None || sim.view != SimView::Trajectory
            })
        });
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

    /// Caja que contiene los objetos del espacio.
    pub fn fit_space(&mut self, doc: &Document, w: &Window) -> Option<Bounds> {
        let old = doc.view.bounds;
        let mut b: [Option<[f64; 2]>; 3] = [None; 3];
        let mut keep = [false; 3];
        for i in self.leaders(doc) {
            for p in self.system_space(doc, i).unwrap_or_default() {
                grow(&mut b, &p);
            }
        }
        let v = self.values.clone();
        for i in 0..self.model.rows.len() {
            if !self.drawable(doc, i) {
                continue;
            }
            match Self::solid_kind(&self.model.rows[i].kind) {
                Some(Kind::Surface(s)) if s.form == SurfaceForm::Z => {
                    keep = [true, true, keep[2]];
                    b[2] = join(b[2], height_range(&s, &old, &v));
                    continue;
                }
                Some(k @ Kind::Surface(_)) => {
                    if let Ok(m) = mesh_of(&k, &old, &v, 40, false, &Control::default()) {
                        if !m.points.is_empty() {
                            let e = m.extent();
                            for k in 0..3 {
                                b[k] = join(b[k], Some(e[k]));
                            }
                        }
                    }
                    continue;
                }
                Some(Kind::Implicit { .. }) => {
                    keep = [true; 3];
                    continue;
                }
                _ => {}
            }
            if matches!(self.model.rows[i].kind, Kind::Field(_)) {
                keep = [true; 3];
                continue;
            }
            if let Some(p) = self.pieces(doc, i, w) {
                if let Ok(l) = &*p {
                    for p in l {
                        grow(&mut b, p);
                    }
                }
            }
        }
        if b.iter().all(Option::is_none) && !keep.contains(&true) {
            return None;
        }
        let mut out = old;
        let axes = old.axes();
        let widest = b
            .iter()
            .flatten()
            .map(|r| r[1] - r[0])
            .fold(0.0, f64::max)
            .max(1e-6);
        for k in 0..3 {
            let r = match (b[k], keep[k]) {
                (Some(r), false) => nice(pad(r, 0.06, widest)),
                (Some(r), true) => [r[0].min(axes[k][0]), r[1].max(axes[k][1])],
                (None, _) => axes[k],
            };
            out.set(k, r);
        }
        Some(out)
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
    pub fn fit(
        &mut self,
        doc: &Document,
        plane: Option<([f64; 2], Window)>,
        space: Option<Window>,
    ) -> Option<View> {
        let mut v = doc.view.clone();
        if let Some((size, w)) = plane {
            if let Some(p) = self.fit_plane(doc, size, &w) {
                v.plane = p;
            }
        }
        if let Some(w) = space {
            if let Some(b) = self.fit_space(doc, &w) {
                v.bounds = b;
            }
            let d = mathaxis_core::document::Camera::default();
            v.camera.distance = d.distance;
            v.camera.target = d.target;
        }
        v.check().is_ok().then_some(v)
    }
}

fn grow(b: &mut [Option<[f64; 2]>; 3], p: &Piece) {
    let mut add = |q: &[f64; 3]| {
        if q.iter().all(|x| x.is_finite()) {
            for k in 0..3 {
                b[k] = join(b[k], Some([q[k], q[k]]));
            }
        }
    };
    match &p.prim {
        Prim::Line(l) | Prim::Fill(l, _) => l.iter().for_each(add),
        Prim::Point(a) | Prim::Label(a, _) => add(a),
        Prim::Arrow(a, c) => {
            add(a);
            add(c);
        }
        Prim::Dots(_) => {}
    }
}

/// Extremos redondeados hacia fuera a dos cifras.
fn nice([a, b]: [f64; 2]) -> [f64; 2] {
    let s = ticks::nice_step(b - a, 20.0);
    [(a / s).floor() * s, (b / s).ceil() * s]
}
