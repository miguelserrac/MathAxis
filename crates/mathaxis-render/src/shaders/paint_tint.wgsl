fn base_color(c: vec4f) -> vec3f {
    if (item.flags.y < 0.5) { return item.color.rgb; }
    let ok = tint(c);
    if (!ok) { return vec3f(0.5); }
    return colormap(i32(item.flags.y) - 1, (o[0] - item.levels.z) / (item.levels.w - item.levels.z));
}
