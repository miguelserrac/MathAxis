// look[0]: conjunto (0 Mandelbrot, 1 Julia, 2 Newton), iteraciones, grado y mapa.
// look[1].x: raíces conocidas.
const ESCAPE: f32 = 1e6;
const NEAR: f32 = 1e-10;

// Franjas que se estrechan hacia el borde, sin saltos.
// Lo que se escapa enseguida queda oscuro.
fn band(k: f32) -> f32 { return 0.5 - 0.5 * cos(1.57079633 * log2(max(k, 3.0) / 3.0)); }

fn paint(p: vec2f) -> vec4f {
    var z = select(p, vec2f(0.0), item.look[0].x < 0.5);
    let n = i32(item.look[0].y);
    let roots = item.look[0].x > 1.5;
    for (var i = 0; i < n; i++) {
        let ok = value(vec4f(z, p));
        let w = vec2f(o[0], o[1]);
        let m = dot(w, w);
        if (roots) {
            if (!ok) { return vec4f(oklch(0.2, 0.0, 0.0), 1.0); }
            let d = w - z;
            let e = dot(d, d) / (1.0 + m);
            z = w;
            if (e < NEAR) {
                let k = f32(i) + 1.0 - log2(max(log(max(e, 1e-20)) / log(NEAR), 1.0));
                return vec4f(root(z, k), 1.0);
            }
            continue;
        }
        if (!ok || !(m < ESCAPE)) {
            var k = f32(i) + 1.0;
            if (ok && m < 1e36 && item.look[0].z > 1.0) {
                k -= log(log(m) / log(ESCAPE)) / log(item.look[0].z);
            }
            return vec4f(decode(colormap(i32(item.look[0].w), band(k))), 1.0);
        }
        z = w;
    }
    return vec4f(oklch(0.13, 0.0, 0.0), 1.0);
}

fn root(z: vec2f, k: f32) -> vec3f {
    let l = 0.34 + 0.44 * exp(-0.11 * k);
    var best = 1e-2;
    var at = -1;
    for (var j = 0; j < i32(item.look[1].x); j++) {
        let d = distance(z, item.points[j].xy);
        if (d < best) { best = d; at = j; }
    }
    if (at < 0) { return oklch(l, 0.0, 0.0); }
    return category(at, l);
}
