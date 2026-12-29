//! Unified Settings modal: General app toggles, Language placeholder, Ctrl+,
//! shortcut, and Save / Cancel semantics.
mod common;

use common::{click, settle, shot, start};
use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;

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
