// Pases de pantalla completa: oclusión ambiental y composición de capas.
struct Post {
    // De coordenadas de recorte de la imagen entera al espacio normalizado.
    back: mat4x4f,
    vp: mat4x4f,
    // Escala y desplazamiento de la tesela.
    tile: vec4f,
    // Ancho y alto de la textura; radio en unidades y radio máximo en píxeles.
    size: vec4f,
    // Píxeles por unidad a distancia 1; w = 1 si es ortográfica.
    scale: vec4f,
}
@group(0) @binding(0) var<uniform> post: Post;
@group(1) @binding(0) var depth: texture_depth_multisampled_2d;
@group(1) @binding(1) var image: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.5, 1.0);
}

fn place(p: vec2i, z: f32) -> vec3f {
    let uv = (vec2f(p) + 0.5) / post.size.xy;
    let ndc = (vec2f(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y) - post.tile.zw) / post.tile.xy;
    let q = post.back * vec4f(ndc, z, 1.0);
    return q.xyz / q.w;
}
fn depth_at(p: vec2i) -> f32 {
    let q = clamp(p, vec2i(0), vec2i(post.size.xy) - 1);
    return textureLoad(depth, q, 0);
}

@fragment
fn occlusion(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2i(at.xy);
    let z = depth_at(p);
    if (z >= 1.0) { return vec4f(1.0); }
    let c = place(p, z);
    // Normal con la diferencia más corta de cada lado: respeta los bordes.
    let l = c - place(p - vec2i(1, 0), depth_at(p - vec2i(1, 0)));
    let r = place(p + vec2i(1, 0), depth_at(p + vec2i(1, 0))) - c;
    let u = c - place(p - vec2i(0, 1), depth_at(p - vec2i(0, 1)));
    let d = place(p + vec2i(0, 1), depth_at(p + vec2i(0, 1))) - c;
    let dx = select(r, l, dot(l, l) < dot(r, r));
    let dy = select(d, u, dot(u, u) < dot(d, d));
    let n = normalize(cross(dy, dx));
    let w = select((post.vp * vec4f(c, 1.0)).w, 1.0, post.scale.w > 0.5);
    let reach = min(post.size.z * post.scale.x / w, post.size.w);
    if (reach < 2.0) { return vec4f(1.0); }
    // Giro distinto en cada píxel de un bloque de 4 × 4, que luego se promedia.
    let k = vec2u(p) & vec2u(3u);
    let turn = f32((k.x * 5u + k.y * 9u + k.x * k.y * 3u) % 16u) / 16.0;
    var sum = 0.0;
    const N = 16;
    for (var i = 0; i < N; i++) {
        let t = (f32(i) + turn) / f32(N);
        let a = 6.2831853 * (7.0 * t + turn);
        let q = p + vec2i(round(reach * t * vec2f(cos(a), sin(a))));
        let zq = depth_at(q);
        if (zq >= 1.0) { continue; }
        let v = place(q, zq) - c;
        let e = dot(v, v);
        let far = max(1.0 - e / (post.size.z * post.size.z), 0.0);
        sum += far * max(dot(v, n) - 0.06 * sqrt(e), 0.0) / sqrt(e + 1e-5);
    }
    let open = clamp(1.0 - 1.9 * sum / f32(N), 0.0, 1.0);
    return vec4f(open, z, 0.0, 1.0);
}

// Promedio de un bloque de 4 × 4 sin mezclar superficies a distinta distancia.
@fragment
fn soften(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2i(at.xy);
    let z = depth_at(p);
    let c = place(p, z);
    var sum = 0.0;
    var all = 0.0;
    for (var j = -2; j < 2; j++) {
        for (var i = -2; i < 2; i++) {
            let q = clamp(p + vec2i(i, j), vec2i(0), vec2i(post.size.xy) - 1);
            let zq = textureLoad(depth, q, 0);
            var w = 1e-4;
            if (zq < 1.0 && z < 1.0) {
                let v = place(q, zq) - c;
                w += exp(-60.0 * dot(v, v));
            }
            sum += w * textureLoad(image, q, 0).r;
            all += w;
        }
    }
    return vec4f(vec3f(sum / all), 1.0);
}

@fragment
fn copy(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return textureLoad(image, vec2i(at.xy), 0);
}
