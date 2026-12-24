fn paint(z: vec2f) -> vec4f {
    if (!value(vec4f(z, 0.0, 0.0))) { return vec4f(0.0); }
    let w = vec2f(o[0], o[1]);
    let s = max(abs(w.x), abs(w.y));
    if (s == 0.0) { return vec4f(oklch(0.32, 0.0, 0.0), 1.0); }
    let u = w / s;
    // Logaritmo del módulo y argumento, sin desbordarse.
    let m = log(s) + 0.5 * log(dot(u, u));
    let h = atan2(w.y, w.x);
    let t = atan(0.5 * m) * 0.63661977;
    var l = 0.64 + 0.32 * t;
    if (item.look[0].x > 0.5) {
        let p = m * 1.44269504;
        let q = h * 1.90985932;
        l *= 0.86 + 0.09 * (p - floor(p)) + 0.09 * (q - floor(q));
    }
    return vec4f(oklch(l, 0.13 * (1.0 - t * t * t * t), h + 0.95), 1.0);
}
