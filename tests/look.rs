//! Choosing a palette, and making one.
mod common;

use common::{click, settle, shot, start};
use eframe::egui::Key;
use egui_kittest::kittest::Queryable;

#[test]
fn shows_colours_at_once_and_keeps_them_with_save() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");
    let mut app = start();
    click(&mut app, "Skip");

    let open = |app: &mut _| {
        click(app, "Tools");
        click(app, "Look and Feel");
    };
    let pixel = |app: &mut egui_kittest::Harness<stepoff::ui::App>| {
        app.render().unwrap().get_pixel(3, 855).0[..3].to_vec()
    };
    let amber = pixel(&mut app);

    open(&mut app);
    shot(&mut app, "look-amber");
    for name in ["Olive", "Mono", "Violet", "Steel"] {
        click(&mut app, name);
        shot(&mut app, &format!("look-{}", name.to_lowercase()));
    }
    click(&mut app, "Cancel");
    assert_eq!(pixel(&mut app), amber, "cancelled");
    assert!(!settings.join("look.toml").exists());

    open(&mut app);
    click(&mut app, "Steel");
    click(&mut app, "Accent");
    app.get_by_label("Red").focus();
    settle(&mut app);
    app.key_press(Key::ArrowRight);
    settle(&mut app);
    shot(&mut app, "look-custom");
    click(&mut app, "Save");
    let steel = pixel(&mut app);
    assert_ne!(steel, amber);
    shot(&mut app, "look-saved");
    drop(app);

    let look = stepoff::look::load().unwrap();
    assert_eq!(look.palette, stepoff::look::Palette::Custom);
    assert_eq!(look.custom.accent, [0x67, 0xb2, 0xf2], "Steel, one redder");
    assert_eq!(pixel(&mut start()), steel, "after a restart");
}
