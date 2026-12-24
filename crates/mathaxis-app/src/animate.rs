//! Animaciones: giro de la cámara, barrido de un parámetro y simulaciones, en
//! GIF, APNG o una secuencia de PNG. Cada fotograma se escribe en cuanto se
//! dibuja: la memoria no crece con la duración.

use crate::{
    capture::{Plays, Shot, Studio},
    engine::{Play, Trails},
};
use mathaxis_core::{
    document::{Document, ViewMode},
    project, Msg, S,
};
use mathaxis_numeric::Control;
use mathaxis_render::capture::Image;
use std::{
    io::Write,
    path::{Path, PathBuf},
};

/// Lo que se mueve.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    /// Giro de la cámara alrededor del eje vertical, en grados.
    Turn(f64),
    /// Barrido de un parámetro, de ida o de ida y vuelta.
    Sweep {
        name: String,
        from: f64,
        to: f64,
        back: bool,
    },
    /// Reproducción de un sistema dinámico o de una EDP; `None` los mueve todos.
    /// Sin extremos, de principio a fin.
    Run {
        system: Option<String>,
        span: [Option<f64>; 2],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Film {
    Gif,
    Apng,
    /// Un PNG por fotograma.
    Frames,
}

impl Film {
    pub fn extension(self) -> &'static str {
        match self {
            Film::Gif => "gif",
            Film::Apng | Film::Frames => "png",
        }
    }

    /// El formato GIF mide el tiempo en centésimas y los visores no pasan de 50.
    pub fn max_fps(self) -> u32 {
        if self == Film::Gif {
            50
        } else {
            60
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Movie {
    pub motion: Motion,
    pub seconds: f64,
    pub fps: u32,
    pub film: Film,
}

pub const MAX_SECONDS: f64 = 120.0;
pub const MAX_FRAMES: u32 = 3600;
pub const MAX_WIDTH: u32 = 3840;

/// Lo que se ha escrito.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    /// Archivo, o primero de la secuencia.
    pub path: PathBuf,
    pub frames: u32,
    pub pixels: [u32; 2],
    pub bytes: u64,
}

impl Movie {
    pub fn frames(&self) -> u32 {
        ((self.seconds * f64::from(self.fps)).round() as u32).max(2)
    }

    pub fn check(&self, doc: &Document) -> Result<(), Msg> {
        let fps = self.film.max_fps();
        if !(1..=fps).contains(&self.fps) {
            return Err(Msg::with(S::BadFps, [fps.to_string()]));
        }
        if !(0.1..=MAX_SECONDS).contains(&self.seconds) || self.frames() > MAX_FRAMES {
            let limits = [MAX_SECONDS.to_string(), MAX_FRAMES.to_string()];
            return Err(Msg::with(S::BadLength, limits));
        }
        match &self.motion {
            Motion::Turn(a) if !a.is_finite() || *a == 0.0 => Err(S::NothingMoves.into()),
            Motion::Turn(_) if doc.view.mode == ViewMode::D2 => Err(S::TurnIsSpatial.into()),
            Motion::Sweep { name, from, to, .. } => {
                if doc.parameters.iter().all(|p| p.name != *name) {
                    return Err(Msg::with(S::NoSuchParam, [name.clone()]));
                }
                if !(from.is_finite() && to.is_finite()) || from == to {
                    return Err(S::NothingMoves.into());
                }
                Ok(())
            }
            Motion::Run {
                span: [Some(a), Some(b)],
                ..
            } if !(a.is_finite() && b.is_finite() && a < b) => Err(S::NothingMoves.into()),
            _ => Ok(()),
        }
    }

    /// Avance del fotograma `i`. Lo que acaba donde empezó no repite el primero:
    /// así el bucle no da un tirón.
    fn at(&self, i: u32) -> f64 {
        let (i, n) = (f64::from(i), f64::from(self.frames()));
        match &self.motion {
            Motion::Turn(a) if a % 360.0 == 0.0 => i / n,
            Motion::Sweep { back: true, .. } => 1.0 - (2.0 * i / n - 1.0).abs(),
            _ => i / (n - 1.0),
        }
    }
}

/// Dibuja la animación y la escribe en `path`. Una secuencia añade a ese nombre
/// el número de cada fotograma.
pub fn write(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    play: &Plays,
    trails: &Trails,
    shot: &Shot,
    movie: &Movie,
    path: &Path,
    ctl: &Control,
) -> Result<Made, Msg> {
    movie.check(doc)?;
    let mut shot = *shot;
    // Un GIF no tiene transparencias parciales.
    shot.transparent &= movie.film != Film::Gif;
    let wrong = |e: String| Msg::with(S::DrawFailed, [e]);
    let mut studio = Studio::new(device, queue, &shot).map_err(wrong)?;
    if studio.pixels[0].max(studio.pixels[1]) > MAX_WIDTH {
        let [w, h] = studio.pixels;
        return Err(wrong(format!("{w}×{h} px > {MAX_WIDTH} px")));
    }
    studio.engine.trails.clone_from(trails);
    studio.engine.bare = true;
    let mut doc = studio.framed(doc);
    let mut play = play.clone();
    let spans = match &movie.motion {
        Motion::Run { system, span } => {
            // Las soluciones se calculan al dibujar por primera vez.
            studio.image(&doc, &play).map_err(wrong)?;
            let s = spans(&studio, system.as_deref(), *span);
            if s.is_empty() {
                return Err(S::NothingMoves.into());
            }
            s
        }
        _ => Vec::new(),
    };
    let yaw = doc.view.camera.yaw;
    let count = movie.frames();
    let mut frame = |i: u32| -> Result<Image, Msg> {
        if ctl.is_cancelled() {
            return Err(S::Cancelled.into());
        }
        let u = movie.at(i);
        match &movie.motion {
            Motion::Turn(a) => doc.view.camera.yaw = yaw + a * u,
            Motion::Sweep { name, from, to, .. } => {
                if let Some(p) = doc.parameters.iter_mut().find(|p| p.name == *name) {
                    p.value = if u == 1.0 {
                        *to
                    } else {
                        from + (to - from) * u
                    };
                }
            }
            Motion::Run { .. } => {
                for (k, [a, b]) in &spans {
                    let time = a + (b - a) * u;
                    let playing = false;
                    play.insert(k.clone(), Play { time, playing });
                }
            }
        }
        let img = studio.image(&doc, &play).map_err(wrong)?;
        ctl.set_progress(f64::from(i + 1) / f64::from(count));
        Ok(img)
    };
    let mut made = Made {
        path: path.to_owned(),
        frames: count,
        pixels: [0; 2],
        bytes: 0,
    };
    match movie.film {
        Film::Frames => {
            let mut done: Vec<PathBuf> = Vec::new();
            for i in 0..count {
                let to = numbered(path, i + 1, count);
                let r = frame(i).and_then(|f| {
                    let b = f.png().map_err(wrong)?;
                    project::write_atomic(&to, &b)?;
                    Ok((f, b.len() as u64))
                });
                match r {
                    Ok((f, n)) => {
                        made.pixels = [f.width, f.height];
                        made.bytes += n;
                        done.push(to);
                    }
                    Err(e) => {
                        // Una secuencia a medias no sirve: se retira.
                        for p in done {
                            let _ = std::fs::remove_file(p);
                        }
                        return Err(e);
                    }
                }
            }
            made.path = numbered(path, 1, count);
        }
        Film::Gif | Film::Apng => {
            project::write_with(path, |out| {
                let first = frame(0)?;
                made.pixels = [first.width, first.height];
                let rest = (1..count).map(&mut frame);
                if movie.film == Film::Gif {
                    gif(first, rest, movie.fps, out)
                } else {
                    apng(first, rest, count, movie.fps, out)
                }
            })?;
            made.bytes = std::fs::metadata(path).map_or(0, |m| m.len());
        }
    }
    Ok(made)
}

/// Sistemas que se reproducen y su intervalo.
fn spans(s: &Studio, only: Option<&str>, given: [Option<f64>; 2]) -> Vec<(String, [f64; 2])> {
    let m = &s.engine.model;
    let ode = m.systems.iter().map(|s| s.key());
    let pde = m.pdes.iter().map(|s| s.key());
    ode.chain(pde)
        .filter(|k| only.is_none_or(|o| o == k))
        .filter_map(|k| {
            let (a, b) = s.engine.span(&k)?;
            let r = [given[0].unwrap_or(a), given[1].unwrap_or(b)].map(|t| t.clamp(a, b));
            (r[0] < r[1]).then_some((k, r))
        })
        .collect()
}

/// `giro.png` → `giro-0007.png`.
pub fn numbered(path: &Path, i: u32, count: u32) -> PathBuf {
    let digits = count.to_string().len().max(4);
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}-{i:0digits$}.png"))
}

/// Zona que cambia de una imagen a otra: `[x, y, ancho, alto]`.
fn changed(a: &Image, b: &Image) -> Option<[u32; 4]> {
    let w = 4 * a.width as usize;
    let rows = || a.rgba.chunks(w).zip(b.rgba.chunks(w));
    let top = rows().position(|(a, b)| a != b)?;
    let low = a.height as usize - rows().rev().position(|(a, b)| a != b)?;
    let (mut left, mut right) = (a.width as usize, 0);
    for (a, b) in rows().take(low).skip(top) {
        let px = || a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
        if let Some(k) = px().position(|(a, b)| a != b) {
            left = left.min(k);
            let end = px().rev().position(|(a, b)| a != b).unwrap_or(0);
            right = right.max(a.len() / 4 - end);
        }
    }
    let [x, y, r, b] = [left, top, right, low].map(|v| v as u32);
    Some([x, y, r - x, b - y])
}

fn cut(i: &Image, [x, y, w, h]: [u32; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 * (w * h) as usize);
    for r in y..y + h {
        let at = 4 * (r * i.width + x) as usize;
        out.extend_from_slice(&i.rgba[at..at + 4 * w as usize]);
    }
    out
}

fn gif(
    first: Image,
    rest: impl Iterator<Item = Result<Image, Msg>>,
    fps: u32,
    out: &mut dyn Write,
) -> Result<(), Msg> {
    let wrong = |e: gif::EncodingError| Msg::with(S::DrawFailed, [e.to_string()]);
    let (w, h) = (first.width as u16, first.height as u16);
    let mut e = gif::Encoder::new(out, w, h, &[]).map_err(wrong)?;
    e.set_repeat(gif::Repeat::Infinite).map_err(wrong)?;
    // Las centésimas se reparten para que la duración total sea la pedida.
    let delay = |i: u32| {
        let at = |i: u32| (u64::from(i) * 200 / u64::from(fps)).div_ceil(2);
        (at(i + 1) - at(i)) as u16
    };
    let mut one = |i: u32, [x, y, w, h]: [u32; 4], mut px: Vec<u8>| {
        let mut f = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut px, 8);
        (f.left, f.top) = (x as u16, y as u16);
        f.delay = delay(i);
        f.dispose = gif::DisposalMethod::Keep;
        e.write_frame(&f).map_err(wrong)
    };
    one(0, [0, 0, first.width, first.height], first.rgba.clone())?;
    let mut last = first;
    for (i, f) in rest.enumerate() {
        let f = f?;
        // Solo se guarda lo que cambia; lo demás queda transparente.
        let (at, px) = match changed(&last, &f) {
            Some(r) => {
                let (old, mut new) = (cut(&last, r), cut(&f, r));
                let old = old.as_chunks::<4>().0;
                for (a, b) in old.iter().zip(new.as_chunks_mut::<4>().0) {
                    if a == b {
                        *b = [0; 4];
                    }
                }
                (r, new)
            }
            None => ([0, 0, 1, 1], vec![0; 4]),
        };
        one(i as u32 + 1, at, px)?;
        last = f;
    }
    Ok(())
}

fn apng(
    first: Image,
    rest: impl Iterator<Item = Result<Image, Msg>>,
    count: u32,
    fps: u32,
    out: &mut dyn Write,
) -> Result<(), Msg> {
    let wrong = |e: png::EncodingError| Msg::with(S::DrawFailed, [e.to_string()]);
    let mut e = png::Encoder::new(out, first.width, first.height);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_animated(count, 0).map_err(wrong)?;
    e.set_frame_delay(1, fps as u16).map_err(wrong)?;
    e.set_blend_op(png::BlendOp::Source).map_err(wrong)?;
    let mut e = e.write_header().map_err(wrong)?;
    e.write_image_data(&first.rgba).map_err(wrong)?;
    let mut last = first;
    for f in rest {
        let f = f?;
        let r = changed(&last, &f).unwrap_or([0, 0, 1, 1]);
        e.reset_frame_position().map_err(wrong)?;
        e.set_frame_dimension(r[2], r[3]).map_err(wrong)?;
        e.set_frame_position(r[0], r[1]).map_err(wrong)?;
        e.write_image_data(&cut(&f, r)).map_err(wrong)?;
        last = f;
    }
    e.finish().map_err(wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(at: u32) -> Image {
        let (width, height) = (40, 30);
        let mut rgba = vec![255; 4 * 40 * 30];
        for y in 5..9 {
            for x in at..at + 4 {
                let k = 4 * (y * width + x) as usize;
                rgba[k..k + 3].copy_from_slice(&[200, 80, 10]);
            }
        }
        Image {
            width,
            height,
            rgba,
        }
    }

    /// Al reproducirlos se recuperan los fotogramas, aunque solo se guarde lo
    /// que cambia, y duran lo pedido.
    #[test]
    fn films_replay_every_frame() {
        let frames: Vec<Image> = [3, 5, 5, 20].map(picture).into();
        let rest = || frames[1..].iter().cloned().map(Ok);
        let mut out = Vec::new();
        gif(frames[0].clone(), rest(), 30, &mut out).unwrap();
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::RGBA);
        let mut d = o.read_info(&out[..]).unwrap();
        let mut seen = vec![0; 4 * 40 * 30];
        let mut time = 0;
        for f in &frames {
            let g = d.read_next_frame().unwrap().unwrap();
            time += g.delay;
            for (k, p) in g.buffer.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (k % g.width as usize, k / g.width as usize);
                let at = 4 * ((y + g.top as usize) * 40 + x + g.left as usize);
                if p[3] > 0 {
                    seen[at..at + 4].copy_from_slice(p);
                }
            }
            let far = seen.iter().zip(&f.rgba).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(far <= Some(4), "{far:?}");
        }
        assert!(d.read_next_frame().unwrap().is_none());
        assert_eq!(time, 13);

        let mut out = Vec::new();
        apng(frames[0].clone(), rest(), 4, 30, &mut out).unwrap();
        let mut d = png::Decoder::new(std::io::Cursor::new(&out[..]))
            .read_info()
            .unwrap();
        assert_eq!(d.info().animation_control().unwrap().num_frames, 4);
        let mut seen = vec![0; 4 * 40 * 30];
        for f in &frames {
            let mut b = vec![0; d.output_buffer_size().unwrap()];
            d.next_frame(&mut b).unwrap();
            let c = *d.info().frame_control().unwrap();
            for y in 0..c.height {
                let n = 4 * c.width as usize;
                let at = 4 * ((y + c.y_offset) * 40 + c.x_offset) as usize;
                seen[at..at + n].copy_from_slice(&b[y as usize * n..][..n]);
            }
            assert_eq!(seen, f.rgba);
        }
    }

    #[test]
    fn loops_do_not_repeat_their_first_frame() {
        let mut m = Movie {
            motion: Motion::Turn(360.0),
            seconds: 1.0,
            fps: 4,
            film: Film::Gif,
        };
        let all = |m: &Movie| (0..4).map(|i| m.at(i)).collect::<Vec<_>>();
        assert_eq!(all(&m), [0.0, 0.25, 0.5, 0.75]);
        m.motion = Motion::Sweep {
            name: "a".into(),
            from: 0.0,
            to: 1.0,
            back: true,
        };
        assert_eq!(all(&m), [0.0, 0.5, 1.0, 0.5]);
        m.motion = Motion::Turn(90.0);
        assert_eq!(m.at(3), 1.0);
        let p = numbered(Path::new("a/giro.png"), 7, 48);
        assert_eq!(p, Path::new("a/giro-0007.png"));
    }
}
