//! Zona que ocupa un objeto sin límites escritos, con aritmética de intervalos.
//! Se parte de un volumen enorme y se descarta lo que con seguridad está vacío.

use mathaxis_core::interval::Interval;

/// Mitad del lado del volumen donde se busca.
pub const LIMIT: f64 = 1048576.0;
/// Regiones que se prueban como mucho en cada descarte.
const BUDGET: usize = 4000;

#[derive(Clone, Debug, PartialEq)]
pub enum Extent {
    /// No hay nada en todo el volumen.
    Empty,
    /// Está dentro de estos intervalos con seguridad.
    Bounded(Vec<[f64; 2]>),
    /// No se ha podido acotar: es infinito, o se trata como si lo fuera.
    Open,
}

/// Decide si una región puede contener parte del objeto. `false` es una prueba.
pub type Test<'a> = &'a dyn Fn(&[Interval]) -> bool;

/// La región está vacía con seguridad: se subdivide mientras quede presupuesto.
fn vacant(test: Test, region: &[[f64; 2]], budget: &mut usize) -> bool {
    let mut stack = vec![(region.to_vec(), 0u32)];
    while let Some((r, depth)) = stack.pop() {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let i: Vec<Interval> = r.iter().map(|r| Interval::new(r[0], r[1])).collect();
        if !test(&i) {
            continue;
        }
        if depth >= 24 {
            return false;
        }
        // Se parte el lado más largo respecto a la región inicial.
        let k = (0..r.len())
            .max_by(|a, b| (r[*a][1] - r[*a][0]).total_cmp(&(r[*b][1] - r[*b][0])))
            .unwrap_or(0);
        let m = 0.5 * (r[k][0] + r[k][1]);
        if !(m > r[k][0] && m < r[k][1]) {
            return false;
        }
        let (mut a, mut b) = (r.clone(), r);
        a[k][1] = m;
        b[k][0] = m;
        stack.push((b, depth + 1));
        stack.push((a, depth + 1));
    }
    true
}

/// Intervalos que contienen el objeto. `fixed[k]` da los límites de una
/// coordenada que ya los tiene.
pub fn extent(test: Test, fixed: &[Option<[f64; 2]>]) -> Extent {
    let n = fixed.len();
    let mut free: Vec<usize> = (0..n).filter(|k| fixed[*k].is_none()).collect();
    let mut r: Vec<[f64; 2]> = fixed.iter().map(|f| f.unwrap_or([-LIMIT, LIMIT])).collect();
    if vacant(test, &r, &mut BUDGET.clone()) {
        return Extent::Empty;
    }
    if free.is_empty() {
        return Extent::Bounded(r);
    }
    // Capas cúbicas de fuera hacia dentro, comunes a todas las coordenadas libres.
    let mut half = LIMIT;
    while half > 1e-9 {
        let inner = half / 2.0;
        let clear = free.iter().all(|&k| {
            [[inner, half], [-half, -inner]].iter().all(|side| {
                let mut s = r.clone();
                for &j in &free {
                    s[j] = [-half, half];
                }
                s[k] = *side;
                vacant(test, &s, &mut BUDGET.clone())
            })
        });
        if !clear {
            break;
        }
        half = inner;
    }
    if half == LIMIT {
        return Extent::Open;
    }
    for &k in &free {
        r[k] = [-half, half];
    }
    // Cada cara avanza por bisección mientras lo que deja atrás esté vacío.
    free.sort_unstable();
    for _ in 0..2 {
        for &k in &free {
            for side in 0..2 {
                let out = r[k][side];
                let far = r[k][1 - side];
                let (mut good, mut bad) = (out, far);
                for _ in 0..22 {
                    let m = 0.5 * (good + bad);
                    let mut s = r.clone();
                    s[k] = [m.min(out), m.max(out)];
                    if vacant(test, &s, &mut BUDGET.clone()) {
                        good = m;
                    } else {
                        bad = m;
                    }
                    if (good - bad).abs() < 1e-5 * (out - far).abs() {
                        break;
                    }
                }
                r[k][side] = good;
            }
        }
    }
    Extent::Bounded(r)
}

/// Caja ajustada de una superficie implícita dentro de una que la contiene. Los
/// intervalos nunca la recortan pero pueden dejar holgura; aquí se mide.
pub fn tighten(f: &mathaxis_core::program::Bound, r: &[[f64; 2]; 3]) -> [[f64; 2]; 3] {
    let mut r = *r;
    for _ in 0..2 {
        let size: Vec<f64> = r.iter().map(|r| r[1] - r[0]).collect();
        let around = std::array::from_fn(|k| [r[k][0] - 0.02 * size[k], r[k][1] + 0.02 * size[k]]);
        let m = crate::mesh::implicit(f, &around, 40, false);
        if m.points.is_empty() {
            return r;
        }
        let e = m.extent();
        r = std::array::from_fn(|k| [e[k][0].max(r[k][0]), e[k][1].min(r[k][1])]);
    }
    r
}
