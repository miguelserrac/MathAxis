//! Mallas con color en 3MF y GLB.

use crate::mesh::{cross, dot, sub, unit, Mesh, P3};
use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{self, Write},
};

/// Una malla en milímetros, con un color para toda ella o uno por punto (RGBA).
pub struct Part<'a> {
    pub mesh: &'a Mesh,
    pub name: &'a str,
    pub colors: &'a [[u8; 4]],
}

impl Part<'_> {
    fn painted(&self) -> bool {
        self.colors.len() == self.mesh.points.len() && self.colors.len() > 1
    }

    fn color(&self, i: usize) -> [u8; 4] {
        let k = if self.painted() { i } else { 0 };
        self.colors.get(k).copied().unwrap_or([128, 128, 128, 255])
    }
}

fn hex(c: [u8; 4]) -> String {
    let [r, g, b, a] = c;
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

fn xml(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Archivo 3MF: el modelo en XML dentro de un ZIP. El color uniforme va como
/// material básico, que leen todos los programas, y el de cada punto, con la
/// extensión de materiales.
pub fn threemf(parts: &[Part], w: &mut dyn Write) -> io::Result<()> {
    let mut low = [f64::INFINITY; 3];
    for p in parts {
        let e = p.mesh.extent();
        low = std::array::from_fn(|k| low[k].min(e[k][0]));
    }
    let mut x = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <model unit=\"millimeter\" xml:lang=\"en-US\" \
         xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\" \
         xmlns:m=\"http://schemas.microsoft.com/3dmanufacturing/material/2015/02\">\n\
         <metadata name=\"Application\">MathAxis</metadata>\n<resources>\n",
    );
    let mut build = String::new();
    let mut id = 0;
    // Escribir en una cadena no falla.
    for p in parts {
        id += 1;
        let paint = id;
        let mut palette: HashMap<[u8; 4], usize> = HashMap::new();
        let mut at = Vec::new();
        if p.painted() {
            let mut list = String::new();
            for c in p.colors {
                let n = palette.len();
                at.push(*palette.entry(*c).or_insert_with(|| {
                    let _ = writeln!(list, "<m:color color=\"{}\"/>", hex(*c));
                    n
                }));
            }
            let _ = writeln!(x, "<m:colorgroup id=\"{paint}\">\n{list}</m:colorgroup>");
        } else {
            let (n, c) = (xml(p.name), hex(p.color(0)));
            let _ = writeln!(
                x,
                "<basematerials id=\"{paint}\"><base name=\"{n}\" displaycolor=\"{c}\"/></basematerials>"
            );
        }
        id += 1;
        let kind = if p.mesh.is_watertight() {
            "model"
        } else {
            "surface"
        };
        let _ = writeln!(
            x,
            "<object id=\"{id}\" type=\"{kind}\" name=\"{}\" pid=\"{paint}\" pindex=\"0\"><mesh>\n<vertices>",
            xml(p.name)
        );
        for q in &p.mesh.points {
            let [a, b, c] = q.map(|v| v as f32);
            let _ = writeln!(x, "<vertex x=\"{a}\" y=\"{b}\" z=\"{c}\"/>");
        }
        x.push_str("</vertices>\n<triangles>\n");
        for t in &p.mesh.triangles {
            let [a, b, c] = *t;
            let _ = write!(x, "<triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"");
            if p.painted() {
                let [i, j, k] = t.map(|i| at[i as usize]);
                let _ = write!(x, " pid=\"{paint}\" p1=\"{i}\" p2=\"{j}\" p3=\"{k}\"");
            }
            x.push_str("/>\n");
        }
        x.push_str("</triangles>\n</mesh></object>\n");
        // Los programas de impresión esperan coordenadas positivas.
        let [a, b, c] = low.map(|v| if v.is_finite() { -v as f32 } else { 0.0 });
        let _ = writeln!(
            build,
            "<item objectid=\"{id}\" transform=\"1 0 0 0 1 0 0 0 1 {a} {b} {c}\"/>"
        );
    }
    let _ = write!(x, "</resources>\n<build>\n{build}</build>\n</model>\n");
    let types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\
        </Types>\n";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" \
        Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/></Relationships>\n";
    zip(
        &[
            ("[Content_Types].xml", types.as_bytes()),
            ("_rels/.rels", rels.as_bytes()),
            ("3D/3dmodel.model", x.as_bytes()),
        ],
        w,
    )
}

/// Un ZIP comprimido, sin fechas: el mismo contenido da siempre el mismo archivo.
fn zip(files: &[(&str, &[u8])], w: &mut dyn Write) -> io::Result<()> {
    let (mut at, mut index) = (0u32, Vec::new());
    let big = |n: usize| {
        u32::try_from(n).map_err(|_| io::Error::new(io::ErrorKind::FileTooLarge, "3MF > 4 GB"))
    };
    for (name, data) in files {
        let z = miniz_oxide::deflate::compress_to_vec(data, 6);
        let mut h = Vec::new();
        for v in [20u16, 0, 8, 0, 0x21] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc32fast::hash(data), big(z.len())?, big(data.len())?] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&[0, 0]);
        index.extend_from_slice(b"PK\x01\x02\x14\x00");
        index.extend_from_slice(&h);
        index.extend_from_slice(&[0; 10]);
        index.extend_from_slice(&at.to_le_bytes());
        index.extend_from_slice(name.as_bytes());
        w.write_all(b"PK\x03\x04")?;
        w.write_all(&h)?;
        w.write_all(name.as_bytes())?;
        w.write_all(&z)?;
        at = big(at as usize + 4 + h.len() + name.len() + z.len())?;
    }
    w.write_all(&index)?;
    let n = (files.len() as u16).to_le_bytes();
    w.write_all(b"PK\x05\x06\0\0\0\0")?;
    w.write_all(&n)?;
    w.write_all(&n)?;
    w.write_all(&big(index.len())?.to_le_bytes())?;
    w.write_all(&at.to_le_bytes())?;
    w.write_all(&[0, 0])
}

/// Coseno del ángulo a partir del cual una arista se ve viva.
const CREASE: f64 = 0.75;

/// Vértices con su normal: los de una arista viva se repiten, uno por cara.
fn corners(m: &Mesh) -> (Vec<(u32, P3)>, Vec<[u32; 3]>) {
    let face: Vec<P3> = m
        .triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| m.points[i as usize]);
            cross(sub(b, a), sub(c, a))
        })
        .collect();
    let mut around: Vec<Vec<u32>> = vec![Vec::new(); m.points.len()];
    for (f, t) in m.triangles.iter().enumerate() {
        for i in t {
            around[*i as usize].push(f as u32);
        }
    }
    let mut made: HashMap<(u32, [i16; 3]), u32> = HashMap::new();
    let mut out = Vec::new();
    let mut tris = Vec::with_capacity(m.triangles.len());
    for (f, t) in m.triangles.iter().enumerate() {
        let own = unit(face[f]);
        tris.push(t.map(|i| {
            let mut n = [0.0; 3];
            for g in &around[i as usize] {
                let v = face[*g as usize];
                if dot(unit(v), own) >= CREASE {
                    n = std::array::from_fn(|k| n[k] + v[k]);
                }
            }
            let n = unit(n);
            // glTF pide normales unitarias también en los triángulos degenerados.
            let n = if dot(n, n) > 0.5 { n } else { [0.0, 0.0, 1.0] };
            let key = n.map(|x| (x * 1e3).round() as i16);
            *made.entry((i, key)).or_insert_with(|| {
                out.push((i, n));
                out.len() as u32 - 1
            })
        }));
    }
    (out, tris)
}

fn json(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// De sRGB a la luz lineal que usa glTF.
fn linear(c: u8) -> f64 {
    let x = f64::from(c) / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

/// Archivo GLB: glTF 2.0 binario, en metros y con el eje vertical en y.
pub fn glb(parts: &[Part], w: &mut dyn Write) -> io::Result<()> {
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut access) = (Vec::new(), Vec::new());
    let (mut meshes, mut nodes, mut materials) = (Vec::new(), Vec::new(), Vec::new());
    let turn = |p: P3| [p[0], p[2], -p[1]].map(|x| x as f32);
    for (i, p) in parts.iter().enumerate() {
        let (points, tris) = corners(p.mesh);
        let mut add = |bytes: &[u8], target: u32, head: String| {
            views.push(format!(
                "{{\"buffer\":0,\"byteOffset\":{},\"byteLength\":{},\"target\":{target}}}",
                bin.len(),
                bytes.len()
            ));
            bin.extend_from_slice(bytes);
            access.push(format!("{{\"bufferView\":{},{head}}}", views.len() - 1));
            access.len() - 1
        };
        let n = points.len();
        let (mut pos, mut normal, mut color) = (Vec::new(), Vec::new(), Vec::new());
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for (k, q) in &points {
            let v = turn(p.mesh.points[*k as usize].map(|x| x / 1000.0));
            for a in 0..3 {
                lo[a] = lo[a].min(v[a]);
                hi[a] = hi[a].max(v[a]);
            }
            v.iter()
                .for_each(|x| pos.extend_from_slice(&x.to_le_bytes()));
            for x in turn(*q) {
                normal.extend_from_slice(&x.to_le_bytes());
            }
            if p.painted() {
                let [r, g, b, _] = p.color(*k as usize);
                for x in [linear(r), linear(g), linear(b), 1.0] {
                    color.extend_from_slice(&((x * 65535.0).round() as u16).to_le_bytes());
                }
            }
        }
        let index: Vec<u8> = tris
            .iter()
            .flatten()
            .flat_map(|i| i.to_le_bytes())
            .collect();
        let vec3 = format!("\"componentType\":5126,\"count\":{n},\"type\":\"VEC3\"");
        let a = add(&pos, 34962, format!("{vec3},\"min\":{lo:?},\"max\":{hi:?}"));
        let b = add(&normal, 34962, vec3.clone());
        let mut set = format!("\"POSITION\":{a},\"NORMAL\":{b}");
        if p.painted() {
            let head = format!(
                "\"componentType\":5123,\"normalized\":true,\"count\":{n},\"type\":\"VEC4\""
            );
            let _ = write!(set, ",\"COLOR_0\":{}", add(&color, 34962, head));
        }
        let head = format!(
            "\"componentType\":5125,\"count\":{},\"type\":\"SCALAR\"",
            3 * tris.len()
        );
        let k = add(&index, 34963, head);
        let [r, g, b, alpha] = p.color(0);
        let rgb = if p.painted() {
            [1.0; 3]
        } else {
            [r, g, b].map(linear)
        };
        let glass = if alpha < 255 {
            ",\"alphaMode\":\"BLEND\""
        } else {
            ""
        };
        materials.push(format!(
            "{{\"pbrMetallicRoughness\":{{\"baseColorFactor\":[{},{},{},{}],\"metallicFactor\":0,\
             \"roughnessFactor\":0.6}},\"doubleSided\":true{glass}}}",
            rgb[0] as f32,
            rgb[1] as f32,
            rgb[2] as f32,
            f32::from(alpha) / 255.0
        ));
        let name = json(p.name);
        meshes.push(format!(
            "{{\"name\":{name},\"primitives\":[{{\"attributes\":{{{set}}},\"indices\":{k},\"material\":{i}}}]}}"
        ));
        nodes.push(format!("{{\"name\":{name},\"mesh\":{i}}}"));
    }
    let all = |v: &[String]| v.join(",");
    let list: Vec<String> = (0..parts.len()).map(|i| i.to_string()).collect();
    let mut text = format!(
        "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"MathAxis\"}},\"scene\":0,\
         \"scenes\":[{{\"nodes\":[{}]}}],\"nodes\":[{}],\"meshes\":[{}],\"materials\":[{}],\
         \"accessors\":[{}],\"bufferViews\":[{}],\"buffers\":[{{\"byteLength\":{}}}]}}",
        list.join(","),
        all(&nodes),
        all(&meshes),
        all(&materials),
        all(&access),
        all(&views),
        bin.len()
    );
    while text.len() % 4 != 0 {
        text.push(' ');
    }
    let size = 12 + 8 + text.len() + 8 + bin.len();
    let size = u32::try_from(size)
        .map_err(|_| io::Error::new(io::ErrorKind::FileTooLarge, "GLB > 4 GB"))?;
    w.write_all(b"glTF")?;
    for v in [2, size, text.len() as u32] {
        w.write_all(&v.to_le_bytes())?;
    }
    w.write_all(b"JSON")?;
    w.write_all(text.as_bytes())?;
    w.write_all(&(bin.len() as u32).to_le_bytes())?;
    w.write_all(b"BIN\0")?;
    w.write_all(&bin)
}
