//! UI verification for v0.7.0 quick UX wins:
//! #21 profile drag reorder, #22 dynamic upward profile dropdown,
//! #23 Launcher Options tooltips, #25 server drag reorder,
//! #26 masked server password toggle, #27 single launch control on Online.
mod common;

use std::fs;

use common::{click, drag, settle, shot, wait_for};
use eframe::egui::Key;
use egui_kittest::kittest::Queryable;
use stepoff::{launch_selection, launcher_options, launcher_profiles};

#[test]
fn quick_ux_wins_profiles_servers_password_and_single_launch_control() {
    let temp = tempfile::tempdir().unwrap();
    let config = common::isolate(temp.path());
    let _workshop = common::library(temp.path());

    // Preconfigure two favorite servers (one with password) so Online can be tested directly.
    let settings_path = config.join("stepoff/launcher.toml");
    let mut launcher_toml = fs::read_to_string(&settings_path).unwrap();
    launcher_toml.push_str(
        r#"
[[servers]]
id = "alpha"
name = "Alpha Ops"
address = "alpha.example.org"
port = 2302
password = "top-secret-password"

[[servers]]
id = "bravo"
name = "Bravo Training"
address = "bravo.example.org"
port = 2402
"#,
    );
    fs::write(&settings_path, launcher_toml).unwrap();

    let mut harness = common::start();
    if harness.query_by_label("Skip").is_some() {
        click(&mut harness, "Skip");
    }

    // #21 & #22: Create a second and third profile, reorder via drag grip, and verify dropdown.
    click(&mut harness, "Launcher profile");
    click(&mut harness, "Manage profiles…");
    for name in ["Unit Ops", "Mission Making"] {
        click(&mut harness, "New Profile");
        harness.get_by_label("Name").type_text(name);
        settle(&mut harness);
        click(&mut harness, "Save");
        click(&mut harness, "Launcher profile");
        click(&mut harness, "Manage profiles…");
    }
    shot(&mut harness, "ux-profiles-modal");
    let before_profiles: Vec<String> = launcher_profiles::load()
        .unwrap()
        .profiles
        .into_iter()
        .map(|profile| profile.name)
        .collect();
    assert_eq!(
        before_profiles,
        vec!["Default", "Unit Ops", "Mission Making"]
    );

    // Drag "Mission Making" above "Default".
    let from = harness
        .get_by_label("Reorder Mission Making")
        .rect()
        .center();
    let to = harness.get_by_label("Reorder Default").rect().center_top();
    drag(&mut harness, from, to, "ux-profiles-drag");
    let after_profiles: Vec<String> = launcher_profiles::load()
        .unwrap()
        .profiles
        .into_iter()
        .map(|profile| profile.name)
        .collect();
    assert_eq!(
        after_profiles,
        vec!["Mission Making", "Default", "Unit Ops"]
    );
    click(&mut harness, "Close");

    // #22: Bottom-bar Launcher Profile dropdown opens upward with all items visible.
    click(&mut harness, "Launcher profile");
    wait_for(&mut harness, "Mission Making");
    assert!(harness.get_all_by_label("Default").count() >= 2);
    wait_for(&mut harness, "Unit Ops");
    wait_for(&mut harness, "Manage profiles…");
    shot(&mut harness, "ux-profile-dropdown");
    harness.key_press(Key::Escape);
    settle(&mut harness);

    // #23: Launcher Options flags still toggle cleanly with tooltips attached.
    click(&mut harness, "Launcher Options");
    click(&mut harness, "File Patching");
    assert!(launcher_options::view().unwrap().settings.file_patching);

    // #25, #26, #27: Online screen has single launch model, drag reorder, and password hide/show.
    click(&mut harness, "Online");
    assert!(
        harness.query_by_label("Connect & Launch").is_none(),
        "redundant Connect & Launch CTA should be removed (#27)"
    );
    assert!(
        harness.query_by_label("Join").is_none(),
        "redundant row-level Join CTA should be replaced with Set as Target (#27)"
    );
    shot(&mut harness, "ux-online-screen");

    // Set Alpha Ops as Launch Target via row button (#27).
    harness
        .get_all_by_label("Set as Target")
        .next()
        .unwrap()
        .click();
    settle(&mut harness);
    assert_eq!(
        launch_selection::load()
            .unwrap()
            .selected_server_id
            .as_deref(),
        Some("alpha")
    );

    #[cfg(windows)]
    {
        // #37: leave 14 points before the 90-point Game Version label.
        harness.set_size(eframe::egui::vec2(stepoff::window_state::MIN_WIDTH, 860.0));
        settle(&mut harness);
        let target = harness.get_by_label("Launch target").rect();
        let version = harness.get_by_label("Game version").rect();
        assert!(version.left() - target.right() >= 104.0);
        harness.set_size(eframe::egui::vec2(1280.0, 860.0));
        settle(&mut harness);
    }

    // Reorder Favorite Servers: drag Bravo Training above Alpha Ops (#25).
    let server_from = harness
        .get_by_label("Reorder Bravo Training")
        .rect()
        .center();
    let server_to = harness
        .get_by_label("Reorder Alpha Ops")
        .rect()
        .center_top();
    drag(&mut harness, server_from, server_to, "ux-servers-drag");
    let server_ids: Vec<String> = launcher_options::view()
        .unwrap()
        .settings
        .servers
        .into_iter()
        .map(|server| server.id)
        .collect();
    assert_eq!(server_ids, vec!["bravo", "alpha"]);

    // #26: Edit Alpha Ops -> password hidden by default with Show/Hide toggle, resets on reopen.
    click(&mut harness, "Server Alpha Ops");
    click(&mut harness, "Edit");
    wait_for(&mut harness, "Show");
    shot(&mut harness, "ux-server-password-hidden");
    click(&mut harness, "Show");
    wait_for(&mut harness, "Hide");
    click(&mut harness, "Cancel");

    click(&mut harness, "Edit");
    wait_for(&mut harness, "Show");
    assert!(
        harness.query_by_label("Hide").is_none(),
        "password visibility must reset to hidden when reopening modal (#26)"
    );
    click(&mut harness, "Cancel");
}
