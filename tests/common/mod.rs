//! Shared by the UI tests. `STEPOFF_SHOTS` names a folder for screenshots.

// Each test binary uses its own part of this.
#![allow(dead_code)]

use std::{
    path::Path,
    time::{Duration, Instant},
};

use eframe::egui::{Event, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use stepoff::ui::App;

/// Points every settings folder at `home`. Call before anything else runs.
pub fn isolate(home: &Path) -> std::path::PathBuf {
    let config = home.join("config");
    // SAFETY: each UI test binary holds one test, so no other thread exists.
    unsafe {
        std::env::set_var("HOME", home);
        std::env::set_var("USERPROFILE", home);
        std::env::set_var("LOCALAPPDATA", &config);
        std::env::set_var("APPDATA", home.join("roaming"));
        std::env::set_var("XDG_CONFIG_HOME", &config);
    }
    config
}

/// A Steam library with Arma 3 in `home`, chosen in Stepoff's settings, so that
/// a test does not find the one of this computer. Returns its Workshop folder,
/// which does not exist yet.
pub fn library(home: &Path) -> std::path::PathBuf {
    let steamapps = home.join("steamapps");
    let game = steamapps.join("common/Arma 3");
    let settings = home.join("config/stepoff");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(game.join("arma3_x64.exe"), "").unwrap();
    std::fs::write(
        settings.join("launcher.toml"),
        format!("gameDirectory = {:?}\n", game.display().to_string()),
    )
    .unwrap();
    steamapps.join("workshop/content/107410")
}

pub fn start() -> Harness<'static, App> {
    // egui_kittest 0.32 clicks at physical coordinates: keep the scale at 1.
    let mut harness = Harness::builder()
        .with_size(vec2(1280.0, 860.0))
        .with_pixels_per_point(1.0)
        .with_step_dt(0.05)
        .build_eframe(|cc| App::new(&cc.egui_ctx));
    settle(&mut harness);
    harness
}

pub fn settle(harness: &mut Harness<App>) {
    // Scans run on threads, so give their results a moment to arrive.
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(25));
        harness.step();
    }
}

pub fn click(harness: &mut Harness<'static, App>, label: &str) {
    wait_for(harness, label);
    // A window that just grew only has its final place in the next frame.
    harness.run_steps(2);
    harness.get_by_label(label).click();
    settle(harness);
}

/// Drags with the mouse, with a screenshot before letting go.
pub fn drag(harness: &mut Harness<App>, from: Pos2, to: Pos2, name: &str) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.input_mut().events.push(Event::PointerMoved(from));
    harness.step();
    harness.input_mut().events.push(button(from, true));
    harness.step();
    for pos in [from.lerp(to, 0.5), to] {
        harness.input_mut().events.push(Event::PointerMoved(pos));
        harness.step();
    }
    harness.step();
    shot(harness, name);
    harness.input_mut().events.push(button(to, false));
    settle(harness);
}

pub fn shot(harness: &mut Harness<App>, name: &str) {
    if let Some(folder) = std::env::var_os("STEPOFF_SHOTS") {
        let image = harness.render().expect("render");
        image
            .save(Path::new(&folder).join(format!("{name}.png")))
            .unwrap();
    }
}

pub fn wait_for(harness: &mut Harness<'static, App>, label: &str) {
    let start = Instant::now();
    while harness.query_by_label(label).is_none() {
        // A failing download is retried for 15 seconds before it is reported.
        if start.elapsed().as_secs() >= 30 {
            shot(harness, "timeout");
            panic!("never saw {label}");
        }
        settle(harness);
    }
}
