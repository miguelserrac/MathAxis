// Paso de las coordenadas del objeto al espacio normalizado; offset.w = 1 si
// el objeto se desvanece.
struct Place {
    offset: vec4f,
    scale: vec4f,
}
@group(1) @binding(0) var<uniform> place: Place;

fn placed(p: vec3f) -> vec3f { return p * place.scale.xyz + place.offset.xyz; }

// Longitud de la punta de una flecha.
fn head_of(size: f32, len: f32) -> f32 { return min(size, 0.42 * len); }

// Líneas y puntos con extremos redondeados.
struct Seg {
    @location(0) a: vec3f,
    @location(1) width: f32,
    @location(2) b: vec3f,
    @location(3) along: f32,
    @location(4) color: vec4f,
    // 0 continua, 1 discontinua, 2 punteada; +4 punto con volumen; +8 se recorta;
    // +16 asta de una flecha.
    @location(5) kind: u32,
}
struct LineOut {
    @builtin(position) clip: vec4f,
    @location(0) color: vec4f,
    // x a lo largo, y a través, en píxeles; z = longitud.
    @location(1) @interpolate(linear) at: vec3f,
    @location(2) @interpolate(flat) width: f32,
    @location(3) @interpolate(flat) kind: u32,
    @location(4) along: f32,
    @location(5) q: vec3f,
    @location(6) near: f32,
}

@vertex
fn vs_line(@builtin(vertex_index) i: u32, s: Seg) -> LineOut {
    var qa = placed(s.a);
    var qb = placed(s.b);
    if ((s.kind & 16u) != 0u) {
        let d = qb - qa;
        let l = max(length(d), 1e-9);
        qb -= d / l * head_of(0.045 + 0.018 * s.width, l);
    }
    var a = g.vp * vec4f(qa, 1.0);
    var b = g.vp * vec4f(qb, 1.0);
    var out: LineOut;
    let length_of = length(qb - qa);
    // Recorte contra el plano cercano.
    let e = 1e-3;
    if (a.w < e && b.w < e) {
        out.clip = vec4f(0.0, 0.0, 2.0, 1.0);
        return out;
    }
    if (a.w < e) { let t = (e - a.w) / (b.w - a.w); a = mix(a, b, t); qa = mix(qa, qb, t); }
    if (b.w < e) { let t = (e - b.w) / (a.w - b.w); b = mix(b, a, t); qb = mix(qb, qa, t); }
    let half_size = 0.5 * g.viewport.xy;
    let pa = a.xy / a.w * half_size;
    let pb = b.xy / b.w * half_size;
    let len = length(pb - pa);
    let dir = select(vec2f(1.0, 0.0), (pb - pa) / max(len, 1e-6), len > 1e-4);
    let side = vec2f(-dir.y, dir.x);
    let w = s.width * g.viewport.z;
    let r = 0.5 * w + 1.0;
    let end = f32(i & 1u);
    let y = f32(i >> 1u) * 2.0 - 1.0;
    let p = select(pa - dir * r, pb + dir * r, end > 0.5) + side * y * r;
    let c = select(a, b, end > 0.5);
    // Un poco más cerca que la superficie sobre la que se apoya.
    // El extremo redondeado sigue la pendiente: si no, taparía al segmento contiguo.
    let dz = b.z / b.w - a.z / a.w;
    let tip = dz * min(r / max(len, 1e-3), 4.0);
    let z = c.z / c.w + select(-tip, tip, end > 0.5) - closer(0.0055, c.w);
    out.clip = framed(vec4f(p / half_size, max(z, 0.0), 1.0));
    out.at = vec3f(select(-r, len + r, end > 0.5), y * r, len);
    out.width = w;
    out.color = s.color;
    out.kind = s.kind;
    out.along = s.along * place.scale.x + end * length_of;
    out.near = closer(0.0037, c.w);
    out.q = select(qa, qb, end > 0.5);
    return out;
}

struct LineColor {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_line(in: LineOut) -> LineColor {
    if ((in.kind & 8u) != 0u) {
        let p = to_world(in.q);
        if (outside_box(p) || clipped(p)) { discard; }
    }
    let over = max(max(-in.at.x, in.at.x - in.at.z), 0.0);
    let d = length(vec2f(over, in.at.y));
    let cover = clamp(0.5 * in.width + 0.5 - d, 0.0, 1.0);
    let a = cover * in.color.a * fade_at(in.q, place.offset.w);
    let dash = in.kind & 3u;
    if (dash == 1u && fract(in.along / 0.075) > 0.58) { discard; }
    if (dash == 2u && fract(in.along / 0.03) > 0.42) { discard; }
    if (a < 0.03) { discard; }
    var c = in.color.rgb;
    if ((in.kind & 4u) != 0u) {
        let r = 0.5 * in.width;
        let n = vec2f(in.at.x, in.at.y) / r;
        let z = sqrt(max(1.0 - dot(n, n), 0.0));
        c = clamp(c * (0.55 + 0.5 * z) + vec3f(0.12 * pow(z, 12.0)), vec3f(0.0), vec3f(1.0));
    }
    // El borde suavizado queda algo detrás del trazo de los segmentos vecinos.
    return LineColor(vec4f(c * a, a), in.clip.z + in.near * (1.0 - cover));
}

// Mallas calculadas en la CPU.
struct MeshOut {
    @builtin(position) clip: vec4f,
    @location(0) q: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec4f,
    @location(3) @interpolate(flat) flags: u32,
}
@vertex
fn vs_mesh(
    @location(0) q: vec3f,
    @location(1) flags: u32,
    @location(2) normal: vec3f,
    @location(3) color: vec4f,
) -> MeshOut {
    let p = placed(q);
    return MeshOut(framed(g.vp * vec4f(p, 1.0)), p, normal, color, flags);
}
struct MeshColor {
    @location(0) color: vec4f,
    @builtin(sample_mask) mask: u32,
}
fn mesh_color(in: MeshOut) -> vec3f {
    let p = to_world(in.q);
    if ((in.flags & 1u) != 0u && (outside_box(p) || clipped(p))) { discard; }
    if ((in.flags & 2u) == 0u) { return in.color.rgb; }
    return shade(in.color.rgb, in.normal, in.q);
}
@fragment
fn fs_mesh(in: MeshOut) -> MeshColor {
    let c = mesh_color(in);
    let mask = coverage(fade_at(in.q, place.offset.w), in.clip.xy);
    if (mask == 0u) { discard; }
    return MeshColor(vec4f(c, 1.0), mask);
}
@fragment
fn fs_mesh_peel(in: MeshOut) -> Peeled {
    let c = mesh_color(in);
    let fade = fade_at(in.q, place.offset.w);
    return peeled(vec4f(c * in.color.a, in.color.a) * fade, in.clip);
}

// Puntas de flecha.
struct Cone {
    @location(0) start: vec3f,
    @location(1) head: f32,
    @location(2) tip: vec3f,
    @location(3) color: vec4f,
}
@vertex
fn vs_cone(@builtin(vertex_index) i: u32, c: Cone) -> MeshOut {
    let end = placed(c.tip);
    let whole = end - placed(c.start);
    let len = max(length(whole), 1e-9);
    let z = whole / len;
    let h = head_of(c.head, len);
    let base = end - z * h;
    let radius = 0.34 * h;
    let ref_axis = select(vec3f(0.0, 0.0, 1.0), vec3f(1.0, 0.0, 0.0), abs(z.z) > 0.9);
    let x = normalize(cross(ref_axis, z));
    let y = cross(z, x);
    let t = i / 6u;
    let k = i % 6u;
    let turn = 6.2831853 / 14.0;
    let ang = f32(t + select(0u, 1u, k == 1u || k == 4u)) * turn;
    let ring = x * cos(ang) + y * sin(ang);
    var q = base + ring * radius;
    var n = normalize(ring * h + z * radius);
    if (k == 2u) { q = end; }
    if (k >= 3u) {
        n = -z;
        if (k == 5u) { q = base; }
    }
    return MeshOut(framed(g.vp * vec4f(q, 1.0)), q, n, c.color, 2u);
}
