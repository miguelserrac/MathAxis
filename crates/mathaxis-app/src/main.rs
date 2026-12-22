//! MathAxis: calculadora gráfica 2D/3D, cálculo, álgebra y sistemas dinámicos.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;

struct App;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| ui.heading("MathAxis"));
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--captura") {
        let r = match args.as_slice() {
            [_, a, b] => mathaxis_app::capture::command(Path::new(a), Path::new(b)),
            _ => Err("MathAxis --captura proyecto.mathaxis salida.png".into()),
        };
        if let Err(e) = r {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let options = eframe::NativeOptions::default();
    if let Err(e) = eframe::run_native("MathAxis", options, Box::new(|_| Ok(Box::new(App)))) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("MathAxis")
            .set_description(format!("No se pudo iniciar MathAxis\n\n{e}"))
            .show();
        std::process::exit(1);
    }
}
