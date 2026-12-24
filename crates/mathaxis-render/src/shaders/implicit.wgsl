struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(perspective, SAMPLING) q: vec3f,
}

// Caras del volumen; se dibujan las traseras y el rayo se recorta en el sombreador.
@vertex
fn vs(@builtin(vertex_index) i: u32) -> Varying {
    let f = i / 6u;
    let k = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u)[i % 6u];
    let a = f32(k & 1u) * 2.0 - 1.0;
    let b = f32(k >> 1u) * 2.0 - 1.0;
    var q: vec3f;
    switch (f) {
        case 0u: { q = vec3f(1.0, a, b); }
        case 1u: { q = vec3f(-1.0, b, a); }
        case 2u: { q = vec3f(b, 1.0, a); }
        case 3u: { q = vec3f(a, -1.0, b); }
        case 4u: { q = vec3f(a, b, 1.0); }
        default: { q = vec3f(b, a, -1.0); }
    }
    var out: Varying;
    out.q = mix(item.vol_lo.xyz, item.vol_hi.xyz, 0.5 * q + 0.5);
    out.clip = framed(g.vp * vec4f(out.q, 1.0));
    return out;
}

struct Pixel {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

fn surface_color(p: vec3f, px: f32) -> vec4f {
    let ok = gradient(vec4f(p, 0.0));
    let grad = vec3f(o[1], o[2], o[3]);
    var n = normal_to_norm(grad);
    if (!(dot(n, n) > 0.0)) { n = vec3f(0.0, 0.0, 1.0); }
    n = normalize(n);
    let q = to_norm(p);
    let v = view_dir(q);
    let facing = max(abs(dot(n, v)), 0.05);
    // Anchura de un píxel sobre la superficie: no hay derivadas fiables aquí.
    var mesh = 0.0;
    if (item.flags.w > 0.0) {
        let unit = 1.0 / g.unit.xyz;
        for (var k = 0; k < 3; k++) {
            let slope = sqrt(max(1.0 - n[k] * n[k], 1e-4));
            let d = abs(p[k] / item.flags.w - round(p[k] / item.flags.w)) * item.flags.w * unit[k];
            mesh = max(mesh, 1.0 - smoothstep(0.5 * px, 1.6 * px, d / slope * mix(facing, 1.0, 0.5)));
        }
    }
    var level = 0.0;
    if (item.levels.x > 0.0) {
        let t = (p.z - item.levels.y) / item.levels.x;
        let d = abs(t - round(t)) * item.levels.x / g.unit.z;
        level = 1.0 - smoothstep(0.6 * px, 1.8 * px, d / sqrt(max(1.0 - n.z * n.z, 1e-4)));
    }
    var color = base_color(vec4f(p, 0.0));
    var alpha = item.color.a;
    if (item.flags.x > 0.5 && item.flags.x < 1.5) {
        let m = max(mesh, level);
        return vec4f(color * m, m);
    }
    color = shade(color, n, q);
    if (item.flags.x > 1.5) {
        alpha = min(1.0, alpha + 0.35 * pow(1.0 - facing, 3.0));
    }
    let ink = select(vec3f(1.0), vec3f(0.0), dot(color, vec3f(0.3, 0.6, 0.1)) > 0.25);
    color = mix(color, ink, 0.28 * mesh);
    color = mix(color, select(vec3f(0.08), vec3f(0.97), g.viewport.w > 0.5), 0.8 * level);
    alpha = max(alpha, 0.85 * level);
    return vec4f(color * alpha, alpha);
}

// Primer punto de la superficie en el rayo cuya profundidad pasa de `limit`;
// sin color si no hay ninguno.
fn march(in: Varying, one: u32, limit: f32) -> Pixel {
    let nothing = Pixel(vec4f(0.0), 1.0);
    let persp = g.eye.w < 0.5;
    let dir = select(g.forward.xyz, normalize(in.q - g.eye.xyz), persp);
    let fades = item.vol_lo.w > 0.5;
    let extent = length(item.vol_hi.xyz - item.vol_lo.xyz);
    var start = select(in.q - dir * 1.5 * extent, g.eye.xyz, persp);
    // Tramo del rayo dentro del volumen.
    let inv = 1.0 / select(dir, vec3f(1e-9), abs(dir) < vec3f(1e-9));
    let a = (item.vol_lo.xyz - start) * inv;
    let b = (item.vol_hi.xyz - start) * inv;
    let near = min(a, b);
    let far = max(a, b);
    var t0 = max(max(near.x, max(near.y, near.z)), 0.0);
    var t1 = min(far.x, min(far.y, far.z));
    if (fades) {
        // Solo la parte de la zona donde queda algo que ver.
        let m = -dot(start, dir);
        let h = g.counts.w * g.counts.w - dot(start, start) + m * m;
        if (h <= 0.0) { return nothing; }
        t0 = max(t0, m - sqrt(h));
        t1 = min(t1, m + sqrt(h));
    }
    if (!(t1 > t0)) { return nothing; }
    let w0 = to_world(start + dir * t0);
    let w1 = to_world(start + dir * t1);
    let steps = i32(item.flags.z);
    // Paso constante en longitud: los rayos cortos necesitan menos.
    let n = clamp(i32(ceil(f32(steps) * (t1 - t0) / min(extent, 7.0))), 2, steps);
    // En tramos muy largos los pasos crecen con la distancia.
    let grow = log(1.0 + (t1 - t0) / 5.0) * step(8.0, t1 - t0);
    let translucent = item.flags.x > 0.5;
    // Lo ya recorrido por las capas anteriores no se repite.
    var from_step = 1;
    if (limit > 0.0) {
        let p0 = g.vp * vec4f(start, 1.0);
        let pd = g.vp * vec4f(dir, 0.0);
        let t = (limit * p0.w - p0.z) / (pd.z - limit * pd.w);
        var part = clamp((t - t0) / (t1 - t0), 0.0, 1.0);
        if (grow > 0.0) { part = log(1.0 + part * (exp(grow) - 1.0)) / grow; }
        from_step = max(i32(floor(part * f32(n))) - 1, 1);
    }
    var ta = f32(from_step - 1) / f32(n);
    if (grow > 0.0) { ta = (exp(grow * ta) - 1.0) / (exp(grow) - 1.0); }
    var ka = value(vec4f(mix(w0, w1, ta), 0.0));
    var fa = o[0];
    for (var i = from_step; i <= n; i++) {
        var tb = f32(i) / f32(n);
        if (grow > 0.0) { tb = (exp(grow * tb) - 1.0) / (exp(grow) - 1.0); }
        let kb = value(vec4f(mix(w0, w1, tb), 0.0));
        let fb = o[0];
        if ((fa < 0.0) != (fb < 0.0)) {
            var l = ta;
            var r = tb;
            var fl = fa;
            var fr = fb;
            var m = 0.5 * (l + r);
            var fm = 0.0;
            var ok = true;
            for (var k = 0; k < 10; k++) {
                let s = clamp(fl / (fl - fr), 0.05, 0.95);
                m = mix(l, r, select(s, 0.5, (k % 3) == 2));
                ok = value(vec4f(mix(w0, w1, m), 0.0));
                fm = o[0];
                if ((fm < 0.0) == (fl < 0.0)) { l = m; fl = fm; } else { r = m; fr = fm; }
            }
            let p = mix(w0, w1, m);
            let q = to_norm(p);
            let clip = g.vp * vec4f(q, 1.0);
            let depth = clip.z / clip.w;
            // El margen evita repetir el mismo corte por el redondeo.
            let past = limit <= 0.0 || depth > limit + closer(1e-3, clip.w) + 1.2e-7;
            // En un polo el valor crece al acercarse.
            if (ok && past && abs(fm) <= 0.08 * max(abs(fa), abs(fb)) + 1e-6 && !clipped(p)) {
                let px = 2.0 * clip.w / g.viewport.y / g.counts.y;
                var c = surface_color(p, px);
                let fade = fade_at(q, item.vol_lo.w);
                if (translucent) {
                    c *= fade;
                } else if (fade < fract(pattern(in.clip.xy) + 0.25 * f32(one))) {
                    c = vec4f(0.0);
                }
                if (c.a > 0.02) { return Pixel(c, clamp(depth, 0.0, 1.0)); }
            }
        }
        fa = fb;
        ta = tb;
    }
    return nothing;
}

@fragment
fn fs(in: Varying SAMPLE_INPUT) -> Pixel {
    let s = march(in, SAMPLE_INDEX, 0.0);
    if (s.color.a <= 0.0) { discard; }
    return s;
}

@fragment
fn fs_peel(in: Varying SAMPLE_INPUT) -> Peeled {
    let at = vec2i(in.clip.xy);
    var limit = textureLoad(before, at, i32(SAMPLE_INDEX));
    if (SPREAD) {
        for (var s = 1; s < 4; s++) { limit = min(limit, textureLoad(before, at, s)); }
    }
    let s = march(in, SAMPLE_INDEX, limit);
    if (s.color.a <= 0.0) { discard; }
    let mask = layer_mask(in.clip.xy, s.depth);
    if (mask == 0u) { discard; }
    return Peeled(s.color, s.depth, mask);
}
