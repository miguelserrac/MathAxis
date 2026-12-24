//! Imágenes, animaciones, mallas, datos e informes en archivos.

use super::{project::show, *};
use crate::{
    host::{
        ExportRequest, Film, MeshFormat, MeshRequest, MeshSolid, Motion, Movie, Shot, TableRequest,
    },
    paths,
};
use mathaxis_core::project;
use serde_json::json;
use std::path::Path;

/// Límite de las exportaciones largas.
const LONG: Duration = Duration::from_secs(120);
const LONGEST_MS: u64 = 600_000;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "export_image",
            "Export image",
            Effect::Files,
            "Save the view as an image. The path decides the format: .png, up to 8192 px per \
             side, or .svg, a vector drawing of the 2D view with text as outlines.",
            image,
        ),
        tool(
            "export_animation",
            "Export animation",
            Effect::Files,
            "Save an animation of the view: the camera turning around the vertical axis, a \
             parameter sweeping an interval, or the dynamic systems and PDEs playing. A .gif path \
             gives a GIF; a .png path gives an animated PNG, or numbered files with png_sequence. \
             The project does not change.",
            animation,
        ),
        tool(
            "export_report",
            "Export report",
            Effect::Files,
            "Save the project as a single .html page with its images, typeset formulas, results, \
             data and parameters. It has no scripts and needs no connection.",
            report,
        ),
        tool(
            "export_mesh",
            "Export mesh",
            Effect::Files,
            "Export a surface, or every visible one, for 3D printing or other programs. The path \
             decides the format: .stl, .obj, .3mf (with colour) or .glb (with colour, in metres, y \
             up). Open surfaces can be thickened or closed with a flat base.",
            mesh,
        ),
        tool(
            "export_data",
            "Export data",
            Effect::Files,
            "Export the values of a curve, surface, matrix, simulation or bifurcation diagram as \
             .csv or .json.",
            data,
        ),
    ]
}

/// Límite de tiempo de una exportación larga.
fn long(c: &Ctx, ms: Option<u64>) -> Control {
    c.ctl
        .limited(ms.map_or(LONG, |ms| Duration::from_millis(ms.clamp(100, LONGEST_MS))))
}

fn is(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Escribe el archivo y describe el resultado.
fn write(c: &Ctx, r: &ExportRequest, p: &Path, ctl: &Control) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let f = c.host.export(&doc, r, p, ctl);
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    let f = f?;
    let mut v = json!({ "path": f.path, "bytes": f.bytes });
    if let Some([w, h]) = f.pixels {
        v["width"] = json!(w);
        v["height"] = json!(h);
    }
    if let Some(n) = f.frames {
        v["frames"] = json!(n);
    }
    Ok(Out::new(v, show(&f.path)))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ImageArgs {
    /// Absolute local path ending in .png or .svg.
    path: String,
    /// Width in pixels, 64 to 8192; 1920 by default.
    #[schemars(range(min = 64, max = 8192))]
    width: Option<u32>,
    /// Height in pixels, 64 to 8192; 1200 by default.
    #[schemars(range(min = 64, max = 8192))]
    height: Option<u32>,
    /// Pixels per point, 0.5 to 16: larger values make text and lines thicker. By default, about
    /// 1000 points of width. Not used for .svg, whose width and height are in points.
    scale: Option<f32>,
    /// The theme of the window by default.
    theme: Option<view::ThemeArg>,
    #[serde(default)]
    transparent: bool,
    /// Frame every visible object in the image, without changing the view.
    #[serde(default)]
    fit: bool,
    #[serde(default)]
    overwrite: bool,
    /// Time limit, 120000 by default and 600000 at most.
    timeout_ms: Option<u64>,
}

fn image(c: &Ctx, a: ImageArgs) -> Res {
    let p = paths::check_new(&a.path, &["png", "svg"], &c.folders, a.overwrite)?;
    let svg = is(&p, "svg");
    let px = [a.width.unwrap_or(1920), a.height.unwrap_or(1200)];
    let scale = match a.scale {
        _ if svg => 1.0,
        Some(k) => k,
        None => (px[0] as f32 / 1000.0).clamp(0.5, 16.0),
    };
    if px.iter().any(|x| !(64..=8192).contains(x)) || !(0.5..=16.0).contains(&scale) {
        return Err("width and height must be 64 to 8192, and scale 0.5 to 16.".into());
    }
    let shot = sized(px, scale, a.theme, a.transparent, a.fit);
    let r = if svg {
        ExportRequest::Svg(shot)
    } else {
        ExportRequest::Image(shot)
    };
    write(c, &r, &p, &long(c, a.timeout_ms))
}

fn sized(
    px: [u32; 2],
    scale: f32,
    theme: Option<view::ThemeArg>,
    transparent: bool,
    fit: bool,
) -> Shot {
    // El ancho en puntos se mueve un poco si así el alto pedido sale exacto.
    let near = (px[0] as f32 / scale).round().max(1.0) as u32;
    let tall = |w: u32| (px[1] as f32 * w as f32 / px[0] as f32).round().max(1.0);
    let miss = |w: u32| (tall(w) * px[0] as f32 / w as f32 - px[1] as f32).abs();
    let mut around = (0..=near / 8).flat_map(|d| [near - d, near + d]);
    let best = around.find(|w| *w > 0 && miss(*w) < 0.25);
    let width = best.unwrap_or(near);
    Shot {
        scale: px[0] as f32 / width as f32,
        size: [width, tall(width) as u32],
        dark: theme.map(|t| matches!(t, view::ThemeArg::Dark)),
        transparent,
        fit,
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MotionArg {
    /// The camera turns around the vertical axis.
    Camera,
    /// A parameter goes from one value to another.
    Parameter,
    /// The dynamic systems and PDEs play.
    Simulation,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AnimationArgs {
    /// Absolute local path ending in .gif or .png.
    path: String,
    motion: MotionArg,
    /// With a .png path, write one file per frame (name-0001.png, …) instead of an animated PNG.
    #[serde(default)]
    png_sequence: bool,
    /// Turn of the camera in degrees; 360 by default.
    degrees: Option<f64>,
    /// Parameter to sweep.
    parameter: Option<String>,
    /// Dynamic system to play, as named by simulate; every one by default.
    system: Option<String>,
    /// Start of the sweep or of the simulation. By default, the minimum of the parameter or the
    /// initial time.
    from: Option<f64>,
    /// End of the sweep or of the simulation. By default, the maximum of the parameter or the
    /// final time.
    to: Option<f64>,
    /// Sweep the parameter back to the start, for a seamless loop.
    #[serde(default)]
    back_and_forth: bool,
    /// Duration, 0.1 to 120; 6 by default.
    seconds: Option<f64>,
    /// Frames per second, 1 to 50 for GIF and to 60 for PNG; 25 by default. At most 3600 frames.
    fps: Option<u32>,
    /// Width in pixels, 64 to 3840; 960 by default.
    #[schemars(range(min = 64, max = 3840))]
    width: Option<u32>,
    /// Height in pixels, 64 to 3840; 600 by default.
    #[schemars(range(min = 64, max = 3840))]
    height: Option<u32>,
    /// Pixels per point, 0.5 to 4; 1 by default.
    scale: Option<f32>,
    /// The theme of the window by default.
    theme: Option<view::ThemeArg>,
    /// Only for PNG.
    #[serde(default)]
    transparent: bool,
    /// Frame every visible object, without changing the view.
    #[serde(default)]
    fit: bool,
    #[serde(default)]
    overwrite: bool,
    /// Time limit, 120000 by default and 600000 at most.
    timeout_ms: Option<u64>,
}

fn animation(c: &Ctx, a: AnimationArgs) -> Res {
    let p = paths::check_new(&a.path, &["gif", "png"], &c.folders, a.overwrite)?;
    let film = match (is(&p, "gif"), a.png_sequence) {
        (true, true) => return Err("png_sequence needs a path ending in .png.".into()),
        (true, false) => Film::Gif,
        (false, true) => Film::Frames,
        (false, false) => Film::Apng,
    };
    if film == Film::Frames && !a.overwrite {
        if let Some(q) = frame_there(&p) {
            return Err(format!(
                "\"{}\" already exists. Pass overwrite: true to replace it.",
                q.display()
            ));
        }
    }
    if a.transparent && film == Film::Gif {
        return Err("GIF has no partial transparency: use a .png path.".into());
    }
    let px = [a.width.unwrap_or(960), a.height.unwrap_or(600)];
    let scale = a.scale.unwrap_or(1.0);
    if px.iter().any(|x| !(64..=3840).contains(x)) || !(0.5..=4.0).contains(&scale) {
        return Err("width and height must be 64 to 3840, and scale 0.5 to 4.".into());
    }
    let doc = c.hub.session.lock().doc().clone();
    let motion = match a.motion {
        MotionArg::Camera => Motion::Turn(a.degrees.unwrap_or(360.0)),
        MotionArg::Parameter => {
            let name = a
                .parameter
                .as_deref()
                .ok_or("Give the parameter to sweep.")?;
            let name = canonical(name);
            let p = doc
                .parameters
                .iter()
                .find(|p| p.name == name)
                .ok_or_else(|| format!("There is no parameter \"{name}\"."))?;
            Motion::Sweep {
                from: a.from.unwrap_or(p.min),
                to: a.to.unwrap_or(p.max),
                back: a.back_and_forth,
                name,
            }
        }
        MotionArg::Simulation => Motion::Run {
            system: a.system,
            from: a.from,
            to: a.to,
        },
    };
    let r = ExportRequest::Movie(
        sized(px, scale, a.theme, a.transparent, a.fit),
        Movie {
            motion,
            seconds: a.seconds.unwrap_or(6.0),
            fps: a.fps.unwrap_or(25),
            film,
        },
    );
    write(c, &r, &p, &long(c, a.timeout_ms))
}

/// Un fotograma de una secuencia anterior con el mismo nombre.
fn frame_there(p: &Path) -> Option<PathBuf> {
    let stem = format!("{}-", p.file_stem()?.to_string_lossy());
    let list = std::fs::read_dir(p.parent()?).ok()?;
    list.flatten().map(|e| e.path()).find(|q| {
        let name = q.file_stem().unwrap_or_default().to_string_lossy();
        let number = name.strip_prefix(&stem);
        is(q, "png")
            && number.is_some_and(|n| n.len() >= 4 && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum LanguageArg {
    Es,
    En,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportArgs {
    /// Absolute local path ending in .html.
    path: String,
    /// Title; the name of the project by default.
    title: Option<String>,
    /// Language of the headings and results; English by default.
    language: Option<LanguageArg>,
    #[serde(default)]
    overwrite: bool,
    /// Time limit, 120000 by default and 600000 at most.
    timeout_ms: Option<u64>,
}

fn report(c: &Ctx, a: ReportArgs) -> Res {
    let p = paths::check_new(&a.path, &["html"], &c.folders, a.overwrite)?;
    let title = a.title.unwrap_or_else(|| {
        let s = c.hub.session.lock();
        let file = s.file();
        let name = file.as_deref().and_then(Path::file_stem);
        name.map_or("MathAxis".into(), |n| n.to_string_lossy().into_owned())
    });
    let lang = match a.language {
        Some(LanguageArg::Es) => Lang::Es,
        _ => Lang::En,
    };
    let r = ExportRequest::Report { title, lang };
    write(c, &r, &p, &long(c, a.timeout_ms))
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SolidArg {
    /// Leave open surfaces open.
    #[default]
    Open,
    /// Give the surface a thickness.
    Thicken,
    /// Close it with walls and a flat base below.
    Base,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MeshArgs {
    /// Row with a surface. Omit it with all_visible.
    id: Option<String>,
    /// Export every visible surface and solid in the same file.
    #[serde(default)]
    all_visible: bool,
    /// Absolute local path ending in .stl, .obj, .3mf or .glb.
    path: String,
    /// ASCII STL instead of binary.
    #[serde(default)]
    ascii: bool,
    /// Millimetres per unit, 0.001 to 10000; 10 by default.
    scale: Option<f64>,
    /// Cells per side, 16 to 384; 128 by default.
    #[schemars(range(min = 16, max = 384))]
    resolution: Option<usize>,
    #[serde(default)]
    solid: SolidArg,
    /// Thickness of the shell or of the base, in millimetres, 0.1 to 100; 2 by default.
    thickness: Option<f64>,
    /// Part of an endless surface to export, as [[x min, x max], [y min, y max], [z min, z max]].
    /// Finite surfaces are always exported whole in open space. By default, -5 to 5 on each axis.
    region: Option<[[f64; 2]; 3]>,
    #[serde(default)]
    overwrite: bool,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn mesh(c: &Ctx, a: MeshArgs) -> Res {
    let p = paths::check_new(
        &a.path,
        &["stl", "obj", "3mf", "glb"],
        &c.folders,
        a.overwrite,
    )?;
    let r = MeshRequest {
        format: match () {
            () if is(&p, "obj") => MeshFormat::Obj,
            () if is(&p, "3mf") => MeshFormat::ThreeMf,
            () if is(&p, "glb") => MeshFormat::Glb,
            () if a.ascii => MeshFormat::StlAscii,
            () => MeshFormat::StlBinary,
        },
        scale: a.scale.unwrap_or(10.0),
        cells: a.resolution.unwrap_or(128),
        solid: match a.solid {
            SolidArg::Open => MeshSolid::Open,
            SolidArg::Thicken => MeshSolid::Thicken,
            SolidArg::Base => MeshSolid::Base,
        },
        thickness: a.thickness.unwrap_or(2.0),
        region: a.region,
    };
    if !(16..=384).contains(&r.cells)
        || !(1e-3..=1e4).contains(&r.scale)
        || !(0.1..=100.0).contains(&r.thickness)
    {
        return Err(
            "Out of range: resolution 16 to 384, scale 0.001 to 10000, thickness 0.1 to \
                    100."
                .into(),
        );
    }
    let sound = |r: &[f64; 2]| r[0].is_finite() && r[1].is_finite() && r[0] < r[1];
    if a.region.is_some_and(|r| !r.iter().all(sound)) {
        return Err("Each interval of region must be [min, max] with min < max.".into());
    }
    let doc = c.hub.session.lock().doc().clone();
    let row = match (&a.id, a.all_visible) {
        (Some(id), false) => Some(doc.index(id).map_err(fail)?),
        (None, true) => None,
        _ => return Err("Give either id or all_visible: true.".into()),
    };
    let ctl = control(c, a.timeout_ms);
    let m = c.host.mesh(&doc, row, &r, &ctl)?;
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    project::write_atomic(&p, &m.bytes).map_err(fail)?;
    let detail = format!("{} · {}", show(&p), m.triangles);
    let mut v = json!({
        "path": p, "bytes": m.bytes.len(), "triangles": m.triangles,
        "objects": m.objects, "size_mm": m.size, "watertight": m.watertight,
    });
    if let Some(r) = m.region {
        v["region"] = json!(r);
    }
    Ok(Out::new(v, detail))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DataArgs {
    /// Row with a curve, surface, matrix or dynamic system. It may be omitted if the scene has
    /// only one system.
    id: Option<String>,
    /// Absolute local path ending in .csv or .json.
    path: String,
    /// Start of the sampled interval of an explicit curve; -5 by default.
    from: Option<f64>,
    /// End of the sampled interval of an explicit curve; 5 by default.
    to: Option<f64>,
    /// Samples of a curve, or per side of a surface, 2 to 1000; 101 by default.
    #[schemars(range(min = 2, max = 1000))]
    samples: Option<usize>,
    #[serde(default)]
    overwrite: bool,
    /// Time limit, 30000 by default and 120000 at most.
    timeout_ms: Option<u64>,
}

fn data(c: &Ctx, a: DataArgs) -> Res {
    let p = paths::check_new(&a.path, &["csv", "json"], &c.folders, a.overwrite)?;
    let (from, to) = (a.from.unwrap_or(-5.0), a.to.unwrap_or(5.0));
    let rows = a.samples.unwrap_or(101);
    if !(from.is_finite() && to.is_finite() && from < to) || !(2..=1000).contains(&rows) {
        return Err("from must be less than to, and samples must be 2 to 1000.".into());
    }
    let doc = c.hub.session.lock().doc().clone();
    let row = match &a.id {
        Some(id) => Some(doc.index(id).map_err(fail)?),
        None => None,
    };
    let ctl = control(c, a.timeout_ms);
    let r = TableRequest {
        row,
        from,
        to,
        rows,
    };
    let t = c.host.table(&doc, &r, &ctl)?;
    if ctl.is_cancelled() {
        return Err(calc::stopped());
    }
    let text = if is(&p, "json") {
        t.to_json()
    } else {
        t.to_csv()
    };
    project::write_atomic(&p, text.as_bytes()).map_err(fail)?;
    let detail = format!("{} · {}", show(&p), t.rows.len());
    Ok(Out::new(
        json!({ "path": p, "columns": t.columns, "rows": t.rows.len() }),
        detail,
    ))
}
