struct Globals {
    vp: mat4x4f,
    // Cámara en el espacio normalizado; w = 1 si es ortográfica.
    eye: vec4f,
    forward: vec4f,
    // Caja en unidades del usuario.
    lo: vec4f,
    hi: vec4f,
    // Semiejes de la caja normalizada; w = iluminación.
    size: vec4f,
    // Ancho, alto y escala de píxeles; w = tema oscuro.
    viewport: vec4f,
    // n · p ≤ d en unidades del usuario; w = d.
    clip: array<vec4f, 3>,
    // x = número de planos de corte.
    counts: vec4f,
}
@group(0) @binding(0) var<uniform> g: Globals;

fn to_norm(p: vec3f) -> vec3f {
    return (2.0 * p - g.lo.xyz - g.hi.xyz) / (g.hi.xyz - g.lo.xyz) * g.size.xyz;
}
fn to_world(q: vec3f) -> vec3f {
    return 0.5 * (g.lo.xyz + g.hi.xyz) + 0.5 * (g.hi.xyz - g.lo.xyz) * q / g.size.xyz;
}
// Una normal se transforma con la inversa de la escala.
fn normal_to_norm(n: vec3f) -> vec3f {
    return n * (g.hi.xyz - g.lo.xyz) / g.size.xyz;
}
fn outside_box(p: vec3f) -> bool {
    let e = 1e-4 * (g.hi.xyz - g.lo.xyz);
    return any(p < g.lo.xyz - e) || any(p > g.hi.xyz + e);
}
fn clipped(p: vec3f) -> bool {
    for (var i = 0; i < i32(g.counts.x); i++) {
        if (dot(g.clip[i].xyz, p) > g.clip[i].w) { return true; }
    }
    return false;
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
