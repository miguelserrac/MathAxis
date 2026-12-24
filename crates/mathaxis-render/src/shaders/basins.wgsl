// look[0]: pasos, paso, puntos y escala de tiempo.
// look[1]: ejes, estados y radio de escape. look[2]: estado de partida.
// look[3]: radio de captura y distancia máxima a un atractor.
var<private> sound: bool = true;

fn rhs(y: vec4f) -> vec4f {
    sound = value(y) && sound;
    return vec4f(o[0], o[1], o[2], o[3]);
}

fn gap(y: vec4f, j: i32) -> f32 {
    let d = (y - item.points[j]) * mask();
    return dot(d, d);
}

// El tiempo ocupa el último lugar y no cuenta como distancia.
fn mask() -> vec4f {
    let n = item.look[1].z;
    return select(vec4f(0.0), vec4f(1.0), vec4f(0.5, 1.5, 2.5, 3.5) < vec4f(n));
}

fn tag(j: i32) -> f32 { return item.tags[j / 4][j % 4]; }

fn paint(p: vec2f) -> vec4f {
    var y = item.look[2];
    y[i32(item.look[1].x)] = p.x;
    y[i32(item.look[1].y)] = p.y;
    sound = true;
    let h = item.look[0].y;
    let n = i32(item.look[0].x);
    let points = i32(item.look[0].z);
    let near = item.look[3].x * item.look[3].x;
    for (var k = 0; k < n; k++) {
        let a = rhs(y);
        let b = rhs(y + 0.5 * h * a);
        let c = rhs(y + 0.5 * h * b);
        let d = rhs(y + h * c);
        y += h / 6.0 * (a + 2.0 * b + 2.0 * c + d);
        let q = y * mask();
        if (!sound || !(dot(q, q) < item.look[1].w * item.look[1].w)) {
            return vec4f(oklch(0.16, 0.0, 0.0), 1.0);
        }
        // Al llegar a un punto fijo ya no sale de él.
        if (k % 4 == 3) {
            for (var j = 0; j < points; j++) {
                if (tag(j) >= 100.0 && gap(y, j) < near) {
                    return arrival(i32(tag(j)) - 100, f32(k + 1) * h);
                }
            }
        }
    }
    var best = item.look[3].y * item.look[3].y;
    var at = -1;
    for (var j = 0; j < points; j++) {
        let g = gap(y, j);
        if (g < best) { best = g; at = i32(tag(j)) % 100; }
    }
    if (at < 0) { return vec4f(oklch(0.5, 0.0, 0.0), 1.0); }
    return arrival(at, f32(n) * h);
}

fn arrival(at: i32, t: f32) -> vec4f {
    return vec4f(category(at, 0.42 + 0.34 * exp(-t / item.look[0].w)), 1.0);
}
