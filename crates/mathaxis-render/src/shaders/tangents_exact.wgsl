var<private> tu: vec3f;
var<private> tv: vec3f;
fn tangents(uv: vec2f, cell: vec2f) -> bool {
    let ok = full(vec4f(uv, 0.0, 0.0));
    tu = vec3f(o[3], o[4], o[5]);
    tv = vec3f(o[6], o[7], o[8]);
    return ok;
}
