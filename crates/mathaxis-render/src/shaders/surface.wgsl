struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) world: vec3f,
    @location(2) cell: f32,
}

// `t` recorre el dominio de 0 a 1; z es el lado de su celda.
@vertex
fn vs(@location(0) t: vec3f) -> Varying {
    let uv = mix(item.dom.xz, item.dom.yw, t.xy);
    var out: Varying;
    let ok = position(vec4f(uv, 0.0, 0.0));
    // Lo muy lejano se acota para no perder precisión al interpolar.
    let span = select(80.0, 8000.0, g.counts.z > 0.5) * g.unit.xyz;
    let p = clamp(vec3f(o[0], o[1], o[2]), g.center.xyz - span, g.center.xyz + span);
    out.world = p;
    out.uv = uv;
    out.cell = t.z;
    out.clip = framed(g.vp * vec4f(to_norm(p), 1.0));
    return out;
}

struct Shown {
    color: vec4f,
    fade: f32,
}
struct Pixel {
    @location(0) color: vec4f,
    @builtin(sample_mask) mask: u32,
}

// Color premultiplicado y, si es opaca, lo que queda al desvanecerse.
fn paint(in: Varying) -> Shown {
    let cell = abs(item.dom.yw - item.dom.xz) * in.cell;
    let gu = line(in.uv.x, max(item.grid.z, 1e-20), 0.55);
    let gv = line(in.uv.y, max(item.grid.w, 1e-20), 0.55);
    let ok = position(vec4f(in.uv, 0.0, 0.0));
    let p = vec3f(o[0], o[1], o[2]);
    var du: vec3f;
    var dv: vec3f;
    let smooth_ok = tangents(in.uv, cell);
    du = tu;
    dv = tv;
    // El triángulo no sigue a la función: hay un salto o un polo entre vértices.
    let scale = 1.0 / g.unit.xyz;
    let gap = length((p - in.world) * scale);
    let expected = length(du * scale) * cell.x + length(dv * scale) * cell.y;
    let jump = gap > 0.004 + 1.5 * expected;
    var level = 0.0;
    if (item.levels.x > 0.0) {
        level = line(p.z - item.levels.y, item.levels.x, 0.7);
    }
    if (!ok || jump || outside_box(p) || outside_box(in.world) || clipped(p)) { discard; }
    var n = normal_to_norm(cross(du, dv));
    if (!smooth_ok || dot(n, n) == 0.0) { n = vec3f(0.0, 0.0, 1.0); }
    let q = to_norm(p);
    if (any(q < item.vol_lo.xyz) || any(q > item.vol_hi.xyz)) { discard; }
    let fade = fade_at(q, item.vol_lo.w);
    if (fade <= 0.0) { discard; }
    var color = base_color(vec4f(in.uv, 0.0, 0.0));
    var mesh = 0.0;
    if (item.grid.z > 0.0) { mesh = max(gu, gv); }
    var alpha = item.color.a;
    if (item.flags.x > 0.5 && item.flags.x < 1.5) {
        let m = max(mesh, level);
        if (m < 0.03) { discard; }
        return Shown(vec4f(color * m, m) * fade, 1.0);
    }
    color = shade(color, n, q);
    if (item.flags.x > 1.5) {
        let facing = abs(dot(normalize(n), view_dir(q)));
        alpha = min(1.0, alpha + 0.35 * pow(1.0 - facing, 3.0));
    }
    let ink = select(vec3f(1.0), vec3f(0.0), dot(color, vec3f(0.3, 0.6, 0.1)) > 0.25);
    color = mix(color, ink, 0.28 * mesh);
    color = mix(color, select(vec3f(0.08), vec3f(0.97), g.viewport.w > 0.5), 0.8 * level);
    alpha = max(alpha, 0.85 * level);
    let shown = vec4f(color * alpha, alpha);
    if (item.flags.x > 1.5) { return Shown(shown * fade, 1.0); }
    return Shown(shown, fade);
}

@fragment
fn fs(in: Varying) -> Pixel {
    let s = paint(in);
    let mask = coverage(s.fade, in.clip.xy);
    if (mask == 0u) { discard; }
    return Pixel(s.color, mask);
}

@fragment
fn fs_peel(in: Varying) -> Peeled {
    let s = paint(in);
    return peeled(s.color, in.clip);
}
