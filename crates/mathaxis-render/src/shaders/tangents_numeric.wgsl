var<private> tu: vec3f;
var<private> tv: vec3f;
fn at(uv: vec2f) -> vec3f {
    let ok = position(vec4f(uv, 0.0, 0.0));
    return vec3f(o[0], o[1], o[2]);
}
fn tangents(uv: vec2f, cell: vec2f) -> bool {
    let h = max(cell * 0.5, abs(uv) * 1e-3);
    tu = (at(uv + vec2f(h.x, 0.0)) - at(uv - vec2f(h.x, 0.0))) / (2.0 * h.x);
    tv = (at(uv + vec2f(0.0, h.y)) - at(uv - vec2f(0.0, h.y))) / (2.0 * h.y);
    return true;
}
