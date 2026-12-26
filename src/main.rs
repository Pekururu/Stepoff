#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        #[cfg(windows)]
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_app_id("stepoff")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo/stepoff-256.png"))
                    .expect("valid icon"),
            )
            .with_decorations(false)
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([1160.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Stepoff",
        options,
        Box::new(|cc| Ok(Box::new(stepoff::ui::App::new(&cc.egui_ctx)))),
    )
}
