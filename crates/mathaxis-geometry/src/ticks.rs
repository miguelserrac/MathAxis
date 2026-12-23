//! Marcas de los ejes y niveles con valores redondos.

/// Paso 1, 2 o 5 × 10ⁿ para repartir unas `target` marcas.
pub fn nice_step(span: f64, target: f64) -> f64 {
    if !(span > 0.0 && span.is_finite()) {
        return 1.0;
    }
    let raw = span / target.max(1.0);
    let base = 10f64.powf(raw.log10().floor());
    let k = raw / base;
    base * if k <= 1.0 {
        1.0
    } else if k <= 2.0 {
        2.0
    } else if k <= 5.0 {
        5.0
    } else {
        10.0
    }
}

/// Múltiplos de `step` en `[lo, hi]`.
pub fn multiples(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let (a, b) = ((lo / step - 1e-9).ceil(), (hi / step + 1e-9).floor());
    if !(b >= a) || b - a > 10_000.0 {
        return Vec::new();
    }
    (0..=(b - a) as i64)
        .map(|i| {
            let v = (a + i as f64) * step;
            if v == 0.0 {
                0.0
            } else {
                v
            }
        })
        .collect()
}

pub fn ticks(lo: f64, hi: f64, target: f64) -> Vec<f64> {
    multiples(lo, hi, nice_step(hi - lo, target))
}

/// Etiqueta con los decimales que pide el paso.
pub fn label(x: f64, step: f64) -> String {
    let m = x.abs().max(step.abs());
    // Lejos del cero, un paso diminuto se lee mejor con todos sus decimales.
    if m >= 1e6 || (step < 1e-4 && step > 0.0 && m < 1e-2) {
        let digits = (m / step).log10().ceil().clamp(0.0, 15.0) as usize;
        let s = format!("{x:.digits$e}");
        return if x == 0.0 { "0".into() } else { s };
    }
    let digits = (-(step.log10() + 1e-9).floor()).clamp(0.0, 15.0) as usize;
    let s = format!("{x:.digits$}");
    if s.trim_start_matches(['-', '0', '.']).is_empty() {
        "0".into()
    } else {
        s
    }
}

/// `count` niveles repartidos dentro de `(lo, hi)` con valores redondos.
pub fn levels(lo: f64, hi: f64, count: usize) -> Vec<f64> {
    if !(hi > lo) {
        return Vec::new();
    }
    let step = nice_step(hi - lo, count as f64 * 1.3);
    multiples(lo, hi, step)
}
