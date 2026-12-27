//! The installer's own window, up to where Inno Setup takes over.
#![cfg(windows)]

mod common;

use std::{path::Path, time::Duration};

use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use stepoff::ui::setup::{SIZE, Setup};

type Window = Harness<'static, Setup>;

fn open(create: impl FnOnce(&eframe::egui::Context) -> std::io::Result<Setup>) -> Window {
    let mut window = Harness::builder()
        .with_size(vec2(SIZE[0], SIZE[1]))
        .with_pixels_per_point(1.0)
        .with_step_dt(0.05)
        .build_eframe(|cc| create(&cc.egui_ctx).unwrap());
    settle(&mut window);
    window
}

fn settle(window: &mut Window) {
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(25));
        window.step();
    }
}

fn click(window: &mut Window, label: &str) {
    window.get_by_label(label).click();
    settle(window);
}

fn shot(window: &mut Window, name: &str) {
    if let Some(folder) = std::env::var_os("STEPOFF_SHOTS") {
        let image = window.render().expect("render");
        image
            .save(Path::new(&folder).join(format!("setup-{name}.png")))
            .unwrap();
    }
}

#[test]
fn offers_what_fits_this_pc_and_reports_failures() {
    let temp = tempfile::tempdir().unwrap();
    let config = common::isolate(temp.path());
    std::fs::create_dir_all(&config).unwrap();
    let missing = temp.path().join("missing-setup.exe");
    let folder = temp.path().join("Stepoff");
    let install = |installed: Option<&str>| {
        let installed = installed.map(|version| (folder.clone(), version.to_owned()));
        open(|ctx| Setup::install(ctx, missing.clone(), installed))
    };

    let mut fresh = install(None);
    fresh.get_by_label("Install Stepoff");
    shot(&mut fresh, "install");
    click(&mut fresh, "Add a desktop shortcut");
    click(&mut fresh, "Install");
    fresh.get_by_label("Something went wrong");
    shot(&mut fresh, "failed");

    let mut update = install(Some("0.0.9"));
    update.get_by_label("Update Stepoff");
    shot(&mut update, "update");

    let mut newer = install(Some("99.0.0"));
    newer.get_by_label("Go back a version");
    shot(&mut newer, "older");

    let mut same = install(Some(env!("CARGO_PKG_VERSION")));
    same.get_by_label("Stepoff is already installed");
    shot(&mut same, "repair");
    click(&mut same, "Uninstall");
    same.get_by_label("Uninstall Stepoff");
    click(&mut same, "Cancel");
    same.get_by_label("Stepoff is already installed");

    let mut uninstall = open(|ctx| Setup::uninstall(ctx, folder.clone()));
    uninstall.get_by_label("Uninstall Stepoff");
    shot(&mut uninstall, "uninstall");

    // Held open without sharing, as Windows does with a running program.
    std::fs::create_dir_all(&folder).unwrap();
    let exe = folder.join("stepoff.exe");
    std::fs::write(&exe, "").unwrap();
    let lock = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&exe)
            .unwrap()
    };
    click(&mut uninstall, "Uninstall");
    uninstall.get_by_label("Close Stepoff first");
    shot(&mut uninstall, "running");
    drop(lock);
    std::thread::sleep(Duration::from_secs(1));
    settle(&mut uninstall);
    click(&mut uninstall, "Uninstall");
    uninstall.get_by_label("Something went wrong");
    assert!(exe.exists(), "nothing is deleted without Inno Setup");
}
