struct Item {
    color: vec4f,
    // u₀, u₁, v₀, v₁
    dom: vec4f,
    // Celdas en u y v; pasos de la malla visible en u y v (0 = sin malla).
    grid: vec4f,
    // Paso y origen de las curvas de nivel (0 = sin ellas); z mínima y máxima del color.
    levels: vec4f,
    // Relleno (0 sólido, 1 malla, 2 translúcido), color por altura, pasos, paso z de la malla.
    flags: vec4f,
    // Volumen normalizado que se dibuja; w = 1 si se desvanece.
    vol_lo: vec4f,
    vol_hi: vec4f,
    params: array<vec4f, 16>,
}
@group(1) @binding(0) var<uniform> item: Item;

fn line(x: f32, step: f32, width: f32) -> f32 {
    let t = x / step;
    let w = max(fwidth(t), 1e-7);
    // Al alejarse la malla se desvanece en vez de formar una mancha.
    let d = abs(t - round(t)) / w;
    return (1.0 - smoothstep(width - 0.5, width + 0.5, d)) * clamp(1.6 - 4.0 * w, 0.0, 1.0);
}
fn base_color(p: vec3f) -> vec3f {
    if (item.flags.y > 0.5) {
        return ramp((p.z - item.levels.z) / (item.levels.w - item.levels.z));
    }
    return item.color.rgb;
}
