#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use stepoff::{
    cli,
    single_instance::{self, Acquisition, InstanceMessage},
    window_state::{self, WindowState},
};

fn main() -> eframe::Result {
    #[cfg(windows)]
    {
        use stepoff::ui::setup::{self, Request, Setup};

        let error = |error: std::io::Error| eframe::Error::AppCreation(Box::new(error));
        match Request::parse(std::env::args_os().skip(1)) {
            Some(Request::Install { setup, installed }) => {
                return run_window(
                    "Stepoff Setup",
                    WindowState {
                        width: setup::SIZE[0],
                        height: setup::SIZE[1],
                        x: None,
                        y: None,
                        maximized: false,
                    },
                    false,
                    move |cc| Ok(Box::new(Setup::install(&cc.egui_ctx, setup, installed)?)),
                );
            }
            Some(Request::Uninstall) => return setup::relocate().map_err(error),
            Some(Request::Remove(folder)) => {
                let result = run_window(
                    "Uninstall Stepoff",
                    WindowState {
                        width: setup::SIZE[0],
                        height: setup::SIZE[1],
                        x: None,
                        y: None,
                        maximized: false,
                    },
                    false,
                    move |cc| Ok(Box::new(Setup::uninstall(&cc.egui_ctx, folder)?)),
                );
                setup::discard_copy();
                return result;
            }
            None => {}
        }
    }

    let request = cli::parse(std::env::args_os().skip(1));
    if request.print_version {
        println!("stepoff {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if request.print_help {
        print!("{}", cli::help_text());
        return Ok(());
    }

    let message = request
        .open_file
        .clone()
        .map(InstanceMessage::OpenFile)
        .unwrap_or(InstanceMessage::Focus);
    let primary = match single_instance::acquire(message) {
        Ok(Acquisition::SecondarySent) => return Ok(()),
        Ok(Acquisition::Primary(instance)) => Some(instance),
        Err(_) => None,
    };

    let geometry = window_state::load();
    run_window("Stepoff", geometry, true, move |cc| {
        Ok(Box::new(stepoff::ui::App::new_with_startup(
            &cc.egui_ctx,
            primary,
            request,
        )))
    })
}

fn run_window(
    title: &str,
    geometry: WindowState,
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
        .with_inner_size([geometry.width, geometry.height]);
    if resizable {
        viewport =
            viewport.with_min_inner_size([window_state::MIN_WIDTH, window_state::MIN_HEIGHT]);
        if let (Some(x), Some(y)) = (geometry.x, geometry.y) {
            viewport = viewport.with_position([x, y]);
        }
        if geometry.maximized {
            viewport = viewport.with_maximized(true);
        }
    } else {
        viewport = viewport.with_resizable(false);
    }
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
        centered: !resizable || (geometry.x.is_none() && geometry.y.is_none()),
        ..Default::default()
    };
    eframe::run_native(title, options, Box::new(create))
}

type Failure = Box<dyn std::error::Error + Send + Sync>;
