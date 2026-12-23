//! Herramientas de la vista y capturas.

use super::*;
use crate::host::Shot;
use mathaxis_core::{
    document::{ClipPlane, Coords, Document, View, ViewMode, MAX_CLIPS},
    Command,
};
use serde_json::json;

pub fn tools() -> Vec<Tool> {
    vec![
        tool(
            "set_view",
            "Set view",
            Effect::Edit,
            "Change what the viewer shows: 2D, 3D or split mode, the 3D box, the 2D window, grid, \
             axes, lighting and coordinate system, or fit everything on screen.",
            set_view,
        ),
        tool(
            "set_camera",
            "Set camera",
            Effect::Edit,
            "Orient the 3D camera with a preset or with angles in degrees.",
            set_camera,
        ),
        tool(
            "set_clip_plane",
            "Set clipping plane",
            Effect::Edit,
            "Add, change or remove a clipping plane of the 3D view. It keeps the side where \
             n · p <= offset. Up to three planes. Exported meshes are cut too.",
            set_clip,
        ),
        tool(
            "capture_view",
            "Capture view",
            Effect::Edit,
            "Return a PNG image of the current view, as it looks in the window. Use it to check \
             the result of the changes.",
            capture,
        ),
    ]
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
enum ModeArg {
    #[serde(rename = "2d")]
    D2,
    #[serde(rename = "3d")]
    D3,
    #[serde(rename = "split")]
    Split,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CoordsArg {
    Cartesian,
    Polar,
    Cylindrical,
    Spherical,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ViewArgs {
    mode: Option<ModeArg>,
    /// Limits of the 3D box as [min, max].
    x: Option<[f64; 2]>,
    y: Option<[f64; 2]>,
    z: Option<[f64; 2]>,
    /// Centre of the 2D window.
    center: Option<[f64; 2]>,
    /// Units visible across the 2D window.
    width: Option<f64>,
    /// Vertical scale of the 2D window relative to the horizontal one; 1 keeps circles round.
    stretch: Option<f64>,
    coordinates: Option<CoordsArg>,
    grid: Option<bool>,
    axes: Option<bool>,
    /// Edges of the 3D box.
    show_box: Option<bool>,
    lighting: Option<bool>,
    /// Same scale on the three axes of the 3D view.
    equal_scale: Option<bool>,
    /// Fit every visible object. Applied after the other changes.
    #[serde(default)]
    fit: bool,
}

/// Guarda la vista en un paso de deshacer propio.
fn store(c: &Ctx, v: View, tool: &str) -> Result<Arc<Document>, String> {
    scene::edit(c, Command::SetView(Box::new(v)), tool)
}

fn set_view(c: &Ctx, a: ViewArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let mut v = doc.view.clone();
    if let Some(m) = a.mode {
        v.mode = match m {
            ModeArg::D2 => ViewMode::D2,
            ModeArg::D3 => ViewMode::D3,
            ModeArg::Split => ViewMode::Split,
        };
    }
    for (k, r) in [a.x, a.y, a.z].into_iter().enumerate() {
        if let Some(r) = r {
            v.bounds.set(k, r);
        }
    }
    macro_rules! set {
        ($($from:ident => $($to:ident).+),*) => { $(if let Some(x) = a.$from { v.$($to).+ = x; })* };
    }
    set!(center => plane.center, width => plane.width, stretch => plane.stretch, grid => grid,
         axes => axes, show_box => show_box, lighting => lighting, equal_scale => equal);
    if let Some(k) = a.coordinates {
        v.coords = match k {
            CoordsArg::Cartesian => Coords::Cartesian,
            CoordsArg::Polar => Coords::Polar,
            CoordsArg::Cylindrical => Coords::Cylindrical,
            CoordsArg::Spherical => Coords::Spherical,
        };
    }
    v.check().map_err(fail)?;
    if a.fit {
        let mut d = (*doc).clone();
        d.view = v.clone();
        if let Some(f) = c.host.fit(&d) {
            v = f;
        }
    }
    let doc = store(c, v, "set_view")?;
    let detail = match doc.view.mode {
        ViewMode::D2 => "2D",
        ViewMode::D3 => "3D",
        ViewMode::Split => "2D + 3D",
    };
    Ok(Out::new(json!({ "view": doc.view }), detail))
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Preset {
    Isometric,
    /// From above: x to the right, y up.
    Top,
    Bottom,
    /// From -y, looking at the xz plane.
    Front,
    Back,
    /// From -x.
    Left,
    /// From +x.
    Right,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CameraArgs {
    preset: Option<Preset>,
    /// Azimuth in degrees; overrides the preset.
    yaw: Option<f64>,
    /// Elevation in degrees, -90 to 90; overrides the preset.
    #[schemars(range(min = -90, max = 90))]
    pitch: Option<f64>,
    /// Distance relative to the box; the default view uses 6.4.
    distance: Option<f64>,
    orthographic: Option<bool>,
}

fn set_camera(c: &Ctx, a: CameraArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let mut v = doc.view.clone();
    let k = &mut v.camera;
    if let Some(p) = a.preset {
        (k.yaw, k.pitch) = match p {
            Preset::Isometric => (-45.0, 35.264),
            Preset::Top => (-90.0, 90.0),
            Preset::Bottom => (-90.0, -90.0),
            Preset::Front => (-90.0, 0.0),
            Preset::Back => (90.0, 0.0),
            Preset::Left => (180.0, 0.0),
            Preset::Right => (0.0, 0.0),
        };
        k.target = [0.0; 3];
    }
    if let Some(x) = a.yaw {
        k.yaw = x;
    }
    if let Some(x) = a.pitch {
        k.pitch = x.clamp(-90.0, 90.0);
    }
    if let Some(x) = a.distance {
        k.distance = x.clamp(0.5, 100.0);
    }
    if let Some(x) = a.orthographic {
        k.orthographic = x;
    }
    // La cámara no se ve en el plano.
    if v.mode == ViewMode::D2 {
        v.mode = ViewMode::D3;
    }
    let doc = store(c, v, "set_camera")?;
    let k = &doc.view.camera;
    let detail = format!("{:.1}° / {:.1}°", k.yaw, k.pitch);
    Ok(Out::new(json!({ "camera": k }), detail))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ClipArgs {
    /// Plane to change, 0 to 2. By default a new plane is added.
    index: Option<usize>,
    /// Normal vector, such as [1, 0, 0].
    normal: Option<[f64; 3]>,
    offset: Option<f64>,
    enabled: Option<bool>,
    /// Remove the plane given by index, or every plane without index.
    #[serde(default)]
    remove: bool,
}

fn set_clip(c: &Ctx, a: ClipArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let mut v = doc.view.clone();
    let n = v.clip_planes.len();
    let exists = |i: usize| {
        if i < n {
            Ok(i)
        } else {
            Err(format!("There is no clipping plane {i}; the view has {n}."))
        }
    };
    match (a.remove, a.index) {
        (true, Some(i)) => {
            v.clip_planes.remove(exists(i)?);
        }
        (true, None) => v.clip_planes.clear(),
        (false, i) => {
            let i = match i {
                Some(i) => exists(i)?,
                None if n >= MAX_CLIPS => {
                    return Err(format!(
                        "There are already {MAX_CLIPS} planes: give index to change one."
                    ))
                }
                None => {
                    v.clip_planes.push(ClipPlane {
                        enabled: true,
                        normal: a.normal.ok_or("A new plane needs its normal vector.")?,
                        offset: 0.0,
                    });
                    n
                }
            };
            let p = &mut v.clip_planes[i];
            if let Some(x) = a.normal {
                p.normal = x;
            }
            if let Some(x) = a.offset {
                p.offset = x;
            }
            if let Some(x) = a.enabled {
                p.enabled = x;
            }
        }
    }
    let doc = store(c, v, "set_clip_plane")?;
    let left = doc.view.clip_planes.len();
    Ok(Out::new(
        json!({ "clip_planes": doc.view.clip_planes }),
        format!("{left}"),
    ))
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ThemeArg {
    Dark,
    Light,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CaptureArgs {
    /// Width in points, 100 to 2000; 1000 by default.
    #[schemars(range(min = 100, max = 2000))]
    width: Option<u32>,
    /// Height in points, 100 to 2000; 700 by default.
    #[schemars(range(min = 100, max = 2000))]
    height: Option<u32>,
    /// Pixels per point, 0.5 to 2; 1 by default.
    scale: Option<f32>,
    /// The theme of the window by default.
    theme: Option<ThemeArg>,
    #[serde(default)]
    transparent: bool,
    /// Also save the image to this absolute path ending in .png.
    path: Option<String>,
    #[serde(default)]
    overwrite: bool,
}

fn capture(c: &Ctx, a: CaptureArgs) -> Res {
    let size = [a.width.unwrap_or(1000), a.height.unwrap_or(700)];
    let scale = a.scale.unwrap_or(1.0);
    if size.iter().any(|x| !(100..=2000).contains(x)) || !(0.5..=2.0).contains(&scale) {
        return Err("width and height must be 100 to 2000, and scale 0.5 to 2.".into());
    }
    let path = a
        .path
        .map(|p| crate::paths::check_new(&p, &["png"], &c.folders, a.overwrite))
        .transpose()?;
    let doc = c.hub.session.lock().doc().clone();
    let shot = Shot {
        size,
        scale,
        dark: a.theme.map(|t| matches!(t, ThemeArg::Dark)),
        transparent: a.transparent,
    };
    let (png, px) = c.host.capture(&doc, &shot)?;
    let mut v = json!({ "width": px[0], "height": px[1], "mime_type": "image/png" });
    if let Some(p) = &path {
        mathaxis_core::project::write_atomic(p, &png).map_err(fail)?;
        v["path"] = json!(p);
    }
    Ok(Out {
        image: Some(png),
        ..Out::new(v, format!("{} × {} px", px[0], px[1]))
    })
}
