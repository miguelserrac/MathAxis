// Transparencia capa a capa: cada pase dibuja lo más cercano que quede detrás
// de la capa anterior y delante de lo opaco.
@group(2) @binding(0) var before: texture_depth_multisampled_2d;
@group(2) @binding(1) var solid: texture_depth_multisampled_2d;

struct Peeled {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
    @builtin(sample_mask) mask: u32,
}

// Muestras del píxel en las que la profundidad `z` pertenece a esta capa.
fn layer_mask(at: vec2f, z: f32) -> u32 {
    let p = vec2i(at);
    var m = 0u;
    for (var s = 0; s < 4; s++) {
        if (z > textureLoad(before, p, s) && z < textureLoad(solid, p, s)) { m |= 1u << u32(s); }
    }
    return m;
}
fn peeled(color: vec4f, at: vec4f) -> Peeled {
    let mask = layer_mask(at.xy, at.z);
    if (mask == 0u || color.a <= 0.0) { discard; }
    return Peeled(color, at.z, mask);
}
