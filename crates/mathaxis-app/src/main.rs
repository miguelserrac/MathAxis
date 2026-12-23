//! MathAxis: calculadora gráfica 2D/3D, cálculo, álgebra y sistemas dinámicos.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use mathaxis_app::{
    app::{App, Start},
    capture,
    settings::{GpuChoice, Settings},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

fn options(gpu: GpuChoice) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("MathAxis")
        .with_app_id("MathAxis")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 580.0])
        .with_drag_and_drop(true);
    if let Some(i) = mathaxis_app::load_png(include_bytes!("../../../assets/icon.png")) {
        viewport = viewport.with_icon(i);
    }
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = match gpu {
        GpuChoice::High => wgpu::PowerPreference::HighPerformance,
        GpuChoice::Low => wgpu::PowerPreference::LowPower,
    };
    setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
        label: Some("mathaxis"),
        required_limits: adapter.limits(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    });
    eframe::NativeOptions {
        viewport,
        centered: true,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--captura") {
        let r = match args.as_slice() {
            [_, a, b] => capture::command(Path::new(a), Path::new(b)),
            _ => Err("MathAxis --captura proyecto.mathaxis salida.png".into()),
        };
        if let Err(e) = r {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let start = Start {
        open: args.first().map(PathBuf::from),
        quiet: false,
    };
    let result = eframe::run_native(
        "MathAxis",
        options(Settings::load().gpu),
        Box::new(|cc| Ok(Box::new(App::new(cc, start)?))),
    );
    if let Err(e) = result {
        // Sin consola en Windows: el error debe verse en una ventana.
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("MathAxis")
            .set_description(format!(
                "No se pudo iniciar MathAxis / MathAxis could not start\n\n{e}"
            ))
            .show();
        std::process::exit(1);
    }
}
