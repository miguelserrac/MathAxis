struct Item {
    // Centro de la vista y unidades del usuario por píxel.
    view: vec4f,
    // Ancho y alto en píxeles, muestras por lado y opacidad.
    size: vec4f,
    // Ajustes propios de cada dibujo.
    look: array<vec4f, 4>,
    params: array<vec4f, 16>,
    // Raíces o atractores y el número de cada uno.
    points: array<vec4f, 64>,
    tags: array<vec4f, 16>,
}
@group(0) @binding(0) var<uniform> item: Item;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1));
    return vec4f(p, 0.0, 1.0);
}

// Color uniforme a la vista: mismo tono, misma luminosidad aparente.
fn oklch(l: f32, c: f32, h: f32) -> vec3f {
    let a = c * cos(h);
    let b = c * sin(h);
    let x = l + 0.3963377774 * a + 0.2158037573 * b;
    let y = l - 0.1055613458 * a - 0.0638541728 * b;
    let z = l - 0.0894841775 * a - 1.2914855480 * b;
    let q = vec3f(x * x * x, y * y * y, z * z * z);
    return clamp(vec3f(
        4.0767416621 * q.x - 3.3077115913 * q.y + 0.2309699292 * q.z,
        -1.2684380046 * q.x + 2.6097574011 * q.y - 0.3413193965 * q.z,
        -0.0041960863 * q.x - 0.7034186147 * q.y + 1.7076147010 * q.z),
        vec3f(0.0), vec3f(1.0));
}
fn encode(c: vec3f) -> vec3f {
    let low = c * 12.92;
    let high = 1.055 * pow(max(c, vec3f(1e-9)), vec3f(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3f(0.0031308));
}

fn decode(c: vec3f) -> vec3f {
    let high = pow((c + 0.055) / 1.055, vec3f(2.4));
    return select(high, c / 12.92, c <= vec3f(0.04045));
}

// Colores que se distinguen entre sí para raíces y atractores.
fn category(k: i32, l: f32) -> vec3f {
    var h = array<f32, 12>(0.95, 4.45, 2.6, 5.4, 1.65, 0.35, 3.5, 4.95, 1.3, 5.95, 2.1, 4.0);
    return oklch(l, 0.13, h[k % 12]);
}

@fragment
fn fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let n = i32(item.size.z);
    var sum = vec4f(0.0);
    for (var j = 0; j < n; j++) {
        for (var i = 0; i < n; i++) {
            let s = (vec2f(f32(i), f32(j)) + 0.5) / f32(n) - 0.5;
            let d = (at.xy + s - 0.5 * item.size.xy) * vec2f(1.0, -1.0);
            sum += paint(item.view.xy + d * item.view.zw);
        }
    }
    // El promedio se hace con luz y no con valores ya codificados.
    if (sum.a <= 0.0) { return vec4f(0.0); }
    let a = sum.a / f32(n * n) * item.size.w;
    return vec4f(encode(sum.rgb / sum.a) * a, a);
}
