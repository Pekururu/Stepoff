#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;

fn main() -> eframe::Result {
    #[cfg(windows)]
    {
        use stepoff::ui::setup::{self, Request, Setup};

        let error = |error: std::io::Error| eframe::Error::AppCreation(Box::new(error));
        match Request::parse(std::env::args_os().skip(1)) {
            Some(Request::Install { setup, installed }) => {
                return run("Stepoff Setup", setup::SIZE, false, move |cc| {
                    Ok(Box::new(Setup::install(&cc.egui_ctx, setup, installed)?))
                });
            }
            Some(Request::Uninstall) => return setup::relocate().map_err(error),
            Some(Request::Remove(folder)) => {
                let result = run("Uninstall Stepoff", setup::SIZE, false, move |cc| {
                    Ok(Box::new(Setup::uninstall(&cc.egui_ctx, folder)?))
                });
                setup::discard_copy();
                return result;
            }
            None => {}
        }
    }
    run("Stepoff", [1280.0, 860.0], true, |cc| {
        Ok(Box::new(stepoff::ui::App::new(&cc.egui_ctx)))
    })
}

fn run(
    title: &str,
    size: [f32; 2],
    resizable: bool,
    create: impl FnOnce(&eframe::CreationContext) -> Result<Box<dyn eframe::App>, Failure> + 'static,
) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("stepoff")
        .with_icon(
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo/stepoff-256.png"))
                .expect("valid icon"),
        )
        .with_decorations(false)
        .with_inner_size(size);
    viewport = if resizable {
        viewport.with_min_inner_size([1160.0, 640.0])
    } else {
        viewport.with_resizable(false)
    };
    let options = eframe::NativeOptions {
        #[cfg(target_os = "linux")]
        vsync: false,
        #[cfg(windows)]
        renderer: eframe::Renderer::Wgpu,
        // Windows waits for a repaint at every step of a window drag. Waiting for
        // the screen as well makes the window trail behind the mouse.
        #[cfg(windows)]
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            present_mode: eframe::wgpu::PresentMode::AutoNoVsync,
            ..Default::default()
        },
        viewport,
        centered: !resizable,
        ..Default::default()
    };
    eframe::run_native(title, options, Box::new(create))
}

type Failure = Box<dyn std::error::Error + Send + Sync>;
