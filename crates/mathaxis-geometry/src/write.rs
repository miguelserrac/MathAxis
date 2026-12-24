//! Archivos STL y OBJ.

use crate::mesh::{cross, sub, unit, Mesh};
use std::io::{self, Write};

pub fn stl_binary(m: &Mesh, w: &mut dyn Write) -> io::Result<()> {
    let mut head = [0u8; 80];
    let title = b"MathAxis - mm";
    head[..title.len()].copy_from_slice(title);
    w.write_all(&head)?;
    w.write_all(&(m.triangles.len() as u32).to_le_bytes())?;
    for t in &m.triangles {
        let [a, b, c] = t.map(|i| m.points[i as usize]);
        let n = unit(cross(sub(b, a), sub(c, a)));
        for v in [n, a, b, c] {
            for x in v {
                w.write_all(&(x as f32).to_le_bytes())?;
            }
        }
        w.write_all(&[0, 0])?;
    }
    Ok(())
}

pub fn stl_ascii(m: &Mesh, w: &mut dyn Write) -> io::Result<()> {
    writeln!(w, "solid MathAxis")?;
    for t in &m.triangles {
        let [a, b, c] = t.map(|i| m.points[i as usize]);
        let n = unit(cross(sub(b, a), sub(c, a)));
        writeln!(
            w,
            "  facet normal {} {} {}",
            n[0] as f32, n[1] as f32, n[2] as f32
        )?;
        writeln!(w, "    outer loop")?;
        for p in [a, b, c] {
            writeln!(
                w,
                "      vertex {} {} {}",
                p[0] as f32, p[1] as f32, p[2] as f32
            )?;
        }
        writeln!(w, "    endloop\n  endfacet")?;
    }
    writeln!(w, "endsolid MathAxis")
}

pub fn obj(m: &Mesh, w: &mut dyn Write) -> io::Result<()> {
    objs(&[(m, "MathAxis")], w)
}

/// Varias mallas en un OBJ, cada una con su nombre.
pub fn objs(all: &[(&Mesh, &str)], w: &mut dyn Write) -> io::Result<()> {
    writeln!(w, "# MathAxis - mm")?;
    let mut first = 1;
    for (m, name) in all {
        let name: String = name.chars().filter(|c| !c.is_control()).collect();
        one_obj(m, &name, first, w)?;
        first += m.points.len() as u32;
    }
    Ok(())
}

fn one_obj(m: &Mesh, name: &str, first: u32, w: &mut dyn Write) -> io::Result<()> {
    writeln!(w, "o {name}")?;
    for p in &m.points {
        writeln!(w, "v {} {} {}", p[0] as f32, p[1] as f32, p[2] as f32)?;
    }
    for n in m.normals() {
        writeln!(w, "vn {} {} {}", n[0] as f32, n[1] as f32, n[2] as f32)?;
    }
    for t in &m.triangles {
        let [a, b, c] = t.map(|i| i + first);
        writeln!(w, "f {a}//{a} {b}//{b} {c}//{c}")?;
    }
    Ok(())
}
