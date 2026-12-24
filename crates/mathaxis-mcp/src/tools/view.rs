//! Herramientas de la vista y capturas.

use super::*;
use crate::host::Shot;
use mathaxis_core::{
    document::{
        Camera, ClipPlane, Coords, Document, Section, SpaceMode, View, ViewMode, MAX_CLIPS,
    },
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
             axes, lighting, contact shadows and coordinate system, or fit everything on screen.",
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
            "set_space_mode",
            "Set space mode",
            Effect::Edit,
            "Choose what delimits the 3D view. In open space nothing is cut: finite objects are \
             always drawn whole and endless ones follow the camera. A box cuts everything at its \
             limits.",
            set_space_mode,
        ),
        tool(
            "fit_view",
            "Fit view",
            Effect::Edit,
            "Frame every visible object, or only the given rows, using their true extent. In a \
             box it adjusts the limits to the content.",
            fit_view,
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
            "set_section",
            "Set section plane",
            Effect::Edit,
            "Cut the scene with the plane n · p = offset and show the cut in the 2D view, in the \
             coordinates of that plane: (y, z), (x, z) or (x, y) for a plane perpendicular to an \
             axis. The view changes to split if it was 3D only. Move it by calling again with \
             another offset, and end it with remove.",
            set_section,
        ),
        tool(
            "save_view",
            "Save view",
            Effect::Edit,
            "Save the current view with a name: camera, 2D window, section, clipping planes and \
             which rows are visible. The saved views, in order, are the slides of the presentation \
             mode of the window. A view with the same name is replaced.",
            save_view,
        ),
        tool(
            "show_view",
            "Show saved view",
            Effect::Edit,
            "Go to a saved view by name. Without a name it lists them.",
            show_view,
        ),
        tool(
            "remove_view",
            "Remove saved view",
            Effect::Edit,
            "Remove a saved view by name. The others keep their order.",
            remove_view,
        ),
        tool(
            "present",
            "Present saved views",
            Effect::Edit,
            "Control the full screen presentation of the window, which goes through the saved \
             views with animated transitions. The document does not change. Without saved views it \
             shows the current one.",
            present,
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
    /// Limits of the 3D box as [min, max]. In open space they set the region the camera frames.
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
    /// Soft contact shadows where surfaces meet.
    contact_shadows: Option<bool>,
    /// Same scale on the three axes of the 3D view.
    equal_scale: Option<bool>,
    /// Fit every visible object. Applied after the other changes.
    #[serde(default)]
    fit: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveViewArgs {
    /// Name, up to 120 characters.
    name: String,
    /// Place in the list, from 0; the end by default.
    index: Option<usize>,
}

/// Nombres de las vistas guardadas, en orden.
fn names(doc: &Document) -> Value {
    json!({ "views": doc.views.iter().map(|v| &v.name).collect::<Vec<_>>() })
}

fn save_view(c: &Ctx, a: SaveViewArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let name = a.name.trim().to_owned();
    let new = doc.save_view(name.clone());
    let mut v = doc.views.clone();
    let old = v.iter().position(|x| x.name == name);
    if let Some(i) = old {
        v.remove(i);
    }
    let end = v.len();
    v.insert(a.index.or(old).unwrap_or(end).min(end), new);
    let doc = scene::edit(c, Command::SetViews(v), "save_view")?;
    Ok(Out::new(names(&doc), name))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShowViewArgs {
    name: Option<String>,
}

fn saved(doc: &Document, name: &str) -> Result<usize, String> {
    let found = doc.views.iter().position(|v| v.name == name.trim());
    found.ok_or_else(|| {
        let all: Vec<&str> = doc.views.iter().map(|v| v.name.as_str()).collect();
        let list = if all.is_empty() {
            "none".into()
        } else {
            all.join(", ")
        };
        format!("There is no saved view \"{name}\". Saved: {list}.")
    })
}

fn show_view(c: &Ctx, a: ShowViewArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let Some(name) = a.name else {
        return Ok(Out::new(names(&doc), ""));
    };
    let v = &doc.views[saved(&doc, &name)?];
    let doc = scene::edit(c, doc.recall(v), "show_view")?;
    Ok(Out::new(json!({ "view": doc.view }), name))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveViewArgs {
    name: String,
}

fn remove_view(c: &Ctx, a: RemoveViewArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let mut v = doc.views.clone();
    v.remove(saved(&doc, &a.name)?);
    let doc = scene::edit(c, Command::SetViews(v), "remove_view")?;
    Ok(Out::new(names(&doc), a.name))
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum PresentArg {
    Start,
    Next,
    Previous,
    Stop,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PresentArgs {
    action: PresentArg,
}

fn present(c: &Ctx, a: PresentArgs) -> Res {
    use crate::hub::Present as P;
    let doc = c.hub.session.lock().doc().clone();
    let (what, name) = match a.action {
        PresentArg::Start => (P::Start, "start"),
        PresentArg::Next => (P::Next, "next"),
        PresentArg::Previous => (P::Previous, "previous"),
        PresentArg::Stop => (P::Stop, "stop"),
    };
    c.hub.ask(Request::Present(what));
    Ok(Out::new(names(&doc), name))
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
            // Sin caja no hay nada que limitar: se mira a esa zona.
            if v.space == SpaceMode::Open {
                let d = Camera::default();
                (v.camera.target, v.camera.distance) = (d.target, d.distance);
            }
        }
    }
    macro_rules! set {
        ($($from:ident => $($to:ident).+),*) => { $(if let Some(x) = a.$from { v.$($to).+ = x; })* };
    }
    set!(center => plane.center, width => plane.width, stretch => plane.stretch, grid => grid,
         axes => axes, show_box => show_box, lighting => lighting, contact_shadows => occlusion, equal_scale => equal);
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
        if let Some(f) = c.host.fit(&d, None) {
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
enum SpaceArg {
    /// Nothing is cut.
    Open,
    /// The limits of the box cut everything.
    Box,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SpaceArgs {
    mode: SpaceArg,
    /// Adjust the limits of the box, or the camera in open space, to the visible objects.
    #[serde(default)]
    fit: bool,
}

fn set_space_mode(c: &Ctx, a: SpaceArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let mut d = (*doc).clone();
    d.view.space = match a.mode {
        SpaceArg::Open => SpaceMode::Open,
        SpaceArg::Box => SpaceMode::Box,
    };
    if d.view.mode == ViewMode::D2 {
        d.view.mode = ViewMode::D3;
    }
    if a.fit {
        if let Some(v) = c.host.fit(&d, None) {
            d.view = v;
        }
    }
    let doc = store(c, d.view, "set_space_mode")?;
    let detail = match doc.view.space {
        SpaceMode::Open => "open",
        SpaceMode::Box => "box",
    };
    Ok(Out::new(json!({ "view": doc.view }), detail))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FitArgs {
    /// Rows to frame. Every visible object by default.
    #[serde(default)]
    ids: Vec<String>,
}

fn fit_view(c: &Ctx, a: FitArgs) -> Res {
    let doc = c.hub.session.lock().doc().clone();
    let rows: Vec<usize> = a
        .ids
        .iter()
        .map(|id| doc.index(id).map_err(fail))
        .collect::<Result<_, _>>()?;
    let only = (!rows.is_empty()).then_some(&rows[..]);
    let v = c
        .host
        .fit(&doc, only)
        .ok_or("There is nothing visible to frame.")?;
    let doc = store(c, v, "fit_view")?;
    Ok(Out::new(
        json!({ "view": doc.view }),
        format!("{}", rows.len()),
    ))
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
    /// Distance relative to the box; the default view uses 6.4. In open space it is the zoom.
    distance: Option<f64>,
    /// Point the camera looks at, in user coordinates.
    target: Option<[f64; 3]>,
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
        // Sin caja se sigue mirando al mismo sitio.
        if v.space == SpaceMode::Box {
            k.target = [0.0; 3];
        }
    }
    if let Some(x) = a.yaw {
        k.yaw = x;
    }
    if let Some(x) = a.pitch {
        k.pitch = x.clamp(-90.0, 90.0);
    }
    if let Some(x) = a.distance {
        k.distance = match v.space {
            SpaceMode::Box => x.clamp(0.5, 100.0),
            SpaceMode::Open if x > 0.0 => x.clamp(1e-9, 1e9),
            SpaceMode::Open => return Err("distance must be positive.".into()),
        };
    }
    if let Some(p) = a.target {
        let b = v.bounds.axes();
        let widest = b.iter().map(|r| r[1] - r[0]).fold(0.0, f64::max);
        for j in 0..3 {
            // Con escala común, el lado mayor de la caja mide 2.
            let w = if v.equal { widest } else { b[j][1] - b[j][0] };
            k.target[j] = (2.0 * p[j] - b[j][0] - b[j][1]) / w;
        }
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

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SectionArgs {
    /// Normal vector, such as [1, 0, 0]. Needed the first time.
    normal: Option<[f64; 3]>,
    /// Position along the normal: the plane is normal . p = offset.
    offset: Option<f64>,
    /// Also hide the side with normal . p > offset in the 3D view.
    hide_side: Option<bool>,
    /// Remove the section; the 2D view shows the plane objects again.
    #[serde(default)]
    remove: bool,
}

fn set_section(c: &Ctx, a: SectionArgs) -> Res {
    let mut v = c.hub.session.lock().doc().view.clone();
    if a.remove {
        v.section = None;
    } else {
        let old = v.section;
        let normal = a.normal.or(old.map(|s| s.normal));
        v.section = Some(Section {
            normal: normal.ok_or("A new section needs its normal vector.")?,
            offset: a.offset.or(old.map(|s| s.offset)).unwrap_or(0.0),
            cut: a.hide_side.or(old.map(|s| s.cut)).unwrap_or(false),
        });
        if v.mode == ViewMode::D3 {
            v.mode = ViewMode::Split;
        }
    }
    let doc = store(c, v, "set_section")?;
    let v = &doc.view;
    let s = v
        .section
        .map(|s| json!({ "normal": s.normal, "offset": s.offset, "hide_side": s.cut }));
    let text = if s.is_some() { "on" } else { "off" };
    Ok(Out::new(json!({ "section": s, "mode": v.mode }), text))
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
pub(super) enum ThemeArg {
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
    /// Frame every visible object in the image, without changing the view.
    #[serde(default)]
    fit: bool,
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
        fit: a.fit,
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
