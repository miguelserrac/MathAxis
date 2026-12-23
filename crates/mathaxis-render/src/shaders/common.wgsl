struct Globals {
    vp: mat4x4f,
    // Cámara en el espacio normalizado; w = 1 si es ortográfica.
    eye: vec4f,
    // w = cambio de profundidad por unidad hacia la cámara.
    forward: vec4f,
    // Centro del espacio normalizado y unidades del usuario por unidad suya.
    center: vec4f,
    unit: vec4f,
    // Semiejes de la caja normalizada; w = iluminación.
    size: vec4f,
    // Ancho, alto y escala de píxeles; w = tema oscuro.
    viewport: vec4f,
    // n · p ≤ d en unidades del usuario; w = d.
    clip: array<vec4f, 3>,
    // x = número de planos de corte; y = escala vertical; z = 1 si no hay caja;
    // w = radio de la zona de los objetos infinitos.
    counts: vec4f,
}
@group(0) @binding(0) var<uniform> g: Globals;

fn to_norm(p: vec3f) -> vec3f {
    return (p - g.center.xyz) / g.unit.xyz;
}
fn to_world(q: vec3f) -> vec3f {
    return g.center.xyz + g.unit.xyz * q;
}
// Una normal se transforma con la inversa de la escala.
fn normal_to_norm(n: vec3f) -> vec3f {
    return n * g.unit.xyz;
}
fn outside_box(p: vec3f) -> bool {
    return g.counts.z < 0.5 && any(abs(to_norm(p)) > g.size.xyz * 1.0002);
}
fn clipped(p: vec3f) -> bool {
    for (var i = 0; i < i32(g.counts.x); i++) {
        if (dot(g.clip[i].xyz, p) > g.clip[i].w) { return true; }
    }
    return false;
}
// Lo infinito se desvanece al alejarse de lo que se mira.
fn fade_at(q: vec3f, on: f32) -> f32 {
    if (on < 0.5) { return 1.0; }
    return 1.0 - smoothstep(0.62 * g.counts.w, g.counts.w, length(q));
}
// Umbral de una trama ordenada de 4 × 4, entre 0 y 1.
fn pattern(at: vec2f) -> f32 {
    let p = vec2u(at) & vec2u(3u);
    let a = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    return (f32(a[p.y * 4u + p.x]) + 0.5) / 16.0;
}
// Muestras del píxel que cubre una opacidad: no depende del orden de dibujo.
fn coverage(alpha: f32, at: vec2f) -> u32 {
    if (alpha >= 1.0) { return 15u; }
    let n = u32(clamp(floor(alpha * 4.0 + pattern(at)), 0.0, 4.0));
    return (1u << n) - 1u;
}
// Acerca la profundidad `d` unidades normalizadas a la cámara.
fn closer(d: f32, w: f32) -> f32 {
    return d * g.forward.w / select(w * w, 1.0, g.eye.w > 0.5);
}
fn view_dir(q: vec3f) -> vec3f {
    if (g.eye.w > 0.5) { return g.forward.xyz; }
    return normalize(q - g.eye.xyz);
}
fn shade(base: vec3f, normal: vec3f, q: vec3f) -> vec3f {
    if (g.size.w < 0.5) { return base; }
    let v = -view_dir(q);
    var n = normalize(normal);
    if (dot(n, v) < 0.0) { n = -n; }
    let l1 = normalize(vec3f(0.35, -0.45, 0.85));
    let l2 = normalize(v + vec3f(0.0, 0.0, 0.35));
    let d = 0.55 * max(dot(n, l1), 0.0) + 0.38 * max(dot(n, l2), 0.0);
    let h = normalize(l1 + v);
    let s = 0.16 * pow(max(dot(n, h), 0.0), 40.0);
    return clamp(base * (0.34 + d) + vec3f(s), vec3f(0.0), vec3f(1.0));
}
fn ramp(t: f32) -> vec3f {
    let c = array<vec3f, 5>(
        vec3f(0.141, 0.255, 0.475), vec3f(0.263, 0.576, 0.765),
        vec3f(0.800, 0.843, 0.835), vec3f(0.965, 0.643, 0.357),
        vec3f(0.780, 0.263, 0.067));
    let x = clamp(t, 0.0, 1.0) * 4.0;
    let i = min(i32(x), 3);
    return mix(c[i], c[i + 1], x - f32(i));
}
