struct Blit {
    // Esquina y tamaño, en la textura, de lo que ocupa el recuadro.
    corner: vec2f,
    size: vec2f,
    // Parte de la textura ya calculada; 1 si el destino guarda luz lineal.
    done: f32,
    linear: f32,
    pad: vec2f,
}
@group(0) @binding(0) var<uniform> b: Blit;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var smooth_: sampler;

struct Out {
    @builtin(position) at: vec4f,
    @location(0) uv: vec2f,
}
@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let p = vec2f(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1));
    var o: Out;
    o.at = vec4f(p, 0.0, 1.0);
    o.uv = b.corner + b.size * vec2f(0.5 + 0.5 * p.x, 0.5 - 0.5 * p.y);
    return o;
}
@fragment
fn fs(v: Out) -> @location(0) vec4f {
    let c = textureSampleLevel(image, smooth_, v.uv, 0.0);
    if (any(v.uv < vec2f(0.0)) || v.uv.x > 1.0 || v.uv.y > b.done) { discard; }
    if (b.linear < 0.5 || c.a <= 0.0) { return c; }
    let s = c.rgb / c.a;
    let low = s / 12.92;
    let high = pow((s + 0.055) / 1.055, vec3f(2.4));
    return vec4f(select(high, low, s <= vec3f(0.04045)) * c.a, c.a);
}
