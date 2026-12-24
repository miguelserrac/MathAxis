//! MathAxis: interfaz, motor de dibujo y servidor integrado.

pub mod actions;
pub mod animate;
pub mod app;
pub mod bottom;
pub mod caption;
pub mod capture;
pub mod dialogs;
pub mod dynamics;
pub mod engine;
pub mod export;
pub mod formula;
pub mod geometry;
pub mod home;
pub mod icons;
pub mod inspector;
pub mod list;
pub mod movie;
pub mod palette;
pub mod panels;
pub mod pieces;
pub mod plane;
pub mod recovery;
pub mod remote;
pub mod report;
pub mod revive;
pub mod settings;
pub mod sheet;
pub mod show;
pub mod slice;
pub mod space;
pub mod stage;
pub mod svg;
pub mod tabs;
pub mod theme;
pub mod tools;
pub mod viewer;
pub mod widgets;
pub mod worker;

/// Decodifica un PNG de 8 bits, con paleta o sin ella, a RGBA.
pub fn load_png(bytes: &[u8]) -> Option<egui::IconData> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut r = d.read_info().ok()?;
    let mut rgba = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut rgba).ok()?;
    let ok = info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight;
    ok.then_some(egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    })
}
