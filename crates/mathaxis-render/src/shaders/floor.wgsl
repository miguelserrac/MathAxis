// Rejilla infinita que se desvanece a lo lejos.
struct Floor {
    color: vec4f,
    // Eje perpendicular, posición del plano, radio visible y 1 si es polar.
    plane: vec4f,
    // Separación de las líneas menores en cada dirección; z = menores por mayor.
    step: vec4f,
    // Línea mayor cercana al centro y origen del usuario.
    phase: vec4f,
}
@group(1) @binding(0) var<uniform> floor_: Floor;

struct FloorOut {
    @builtin(position) clip: vec4f,
    @location(0) at: vec2f,
}

fn on_plane(at: vec2f) -> vec3f {
    let h = floor_.plane.y;
    if (floor_.plane.x < 0.5) { return vec3f(h, at.x, at.y); }
    if (floor_.plane.x < 1.5) { return vec3f(at.y, h, at.x); }
    return vec3f(at.x, at.y, h);
}

@vertex
fn vs_floor(@builtin(vertex_index) i: u32) -> FloorOut {
    let at = (vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0) * floor_.plane.z;
    return FloorOut(framed(g.vp * vec4f(on_plane(at), 1.0)), at);
}

// Líneas en los enteros de `x`; se apagan cuando están demasiado juntas.
fn ruled(x: f32, width: f32) -> f32 {
    let w = max(fwidth(x), 1e-7);
    let d = abs(x - round(x)) / w;
    return (1.0 - smoothstep(width - 0.5, width + 0.5, d)) * clamp(1.4 - 5.0 * w, 0.0, 1.0);
}

struct FloorColor {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_floor(in: FloorOut) -> FloorColor {
    let n = floor_.step.z;
    let px = 0.5 * g.viewport.z;
    var minor: f32;
    var major: f32;
    if (floor_.plane.w > 0.5) {
        let p = (in.at - floor_.phase.zw) / floor_.step.xy;
        let r = length(p);
        minor = ruled(r, px);
        let turn = abs(atan2(p.y, p.x)) / 0.5235987755982988;
        // Una separación constante en píxeles cerca del centro sería una mancha.
        let rays = ruled(turn, px) * smoothstep(0.2, 1.0, r / n);
        major = max(ruled(r / n, px), rays);
    } else {
        let p = (in.at - floor_.phase.xy) / floor_.step.xy;
        minor = max(ruled(p.x, px), ruled(p.y, px));
        major = max(ruled(p.x / n, px), ruled(p.y / n, px));
    }
    let q = on_plane(in.at);
    let far = 1.0 - smoothstep(0.25, 1.0, length(q) / floor_.plane.z);
    let a = max(0.34 * minor, major) * far * floor_.color.a;
    if (a < 0.004) { discard; }
    // Un poco por detrás de lo que se dibuja sobre el plano.
    let w = 1.0 / in.clip.w;
    return FloorColor(vec4f(floor_.color.rgb * a, a), min(in.clip.z + closer(0.004, w), 1.0));
}
