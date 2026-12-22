//! MathAxis: calculadora gráfica 2D/3D, cálculo, álgebra y sistemas dinámicos.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

struct App;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| ui.heading("MathAxis"));
    }
}

fn main() {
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
