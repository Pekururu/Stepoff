//! Unified Settings modal: General app toggles, Look & Feel palettes/custom
//! colours, Language placeholder, and Save / Cancel semantics.
mod common;

use common::{click, settle, shot, start};
use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;

#[test]
fn shows_colours_at_once_and_keeps_them_with_save() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");
    let mut app = start();
    click(&mut app, "Skip");

    // "Look and Feel" is removed from Tools; Settings lives in the top bar.
    click(&mut app, "Tools");
    assert!(app.query_by_label("Look and Feel").is_none());
    app.key_press(Key::Escape);
    settle(&mut app);

    let open_look = |app: &mut _| {
        click(app, "Settings");
        click(app, "Look & Feel");
    };
    let pixel = |app: &mut egui_kittest::Harness<stepoff::ui::App>| {
        app.render().unwrap().get_pixel(3, 855).0[..3].to_vec()
    };
    let amber = pixel(&mut app);

    open_look(&mut app);
    shot(&mut app, "look-amber");
    for name in ["Olive", "Mono", "Violet", "Steel"] {
        click(&mut app, name);
        shot(&mut app, &format!("look-{}", name.to_lowercase()));
    }
    click(&mut app, "Cancel");
    assert_eq!(pixel(&mut app), amber, "cancelled");
    assert!(!settings.join("look.toml").exists());

    open_look(&mut app);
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

#[test]
fn settings_modal_general_toggles_language_tab_and_shortcut() {
    let temp = tempfile::tempdir().unwrap();
    let _config = common::isolate(temp.path());
    let mut app = start();
    click(&mut app, "Skip");

    // Ctrl+, opens Settings on the General tab.
    app.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    settle(&mut app);
    shot(&mut app, "settings-general");

    // Toggling then clicking Cancel does not persist.
    click(&mut app, "Close Stepoff on launch");
    click(&mut app, "Cancel");
    assert!(
        !stepoff::launcher_options::view()
            .unwrap()
            .settings
            .close_on_launch
    );

    // Toggling then clicking Save persists General settings without creating look.toml.
    click(&mut app, "Settings");
    click(&mut app, "Close Stepoff on launch");
    click(&mut app, "Auto-check repos on startup");

    // Language tab shows English default and future translations placeholder.
    click(&mut app, "Language");
    assert!(app.query_by_label("Display language").is_some());
    shot(&mut app, "settings-language");

    click(&mut app, "Save");
    let saved = stepoff::launcher_options::view().unwrap().settings;
    assert!(saved.close_on_launch);
    assert!(saved.check_repositories_on_start);
}
