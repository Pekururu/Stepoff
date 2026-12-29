//! Bottom-bar Launch Target: servers, local Eden Editor missions, optional
//! `mpmissions` scanning, Ctrl+K mission search, and per-profile persistence.

mod common;

use std::fs;

use common::{click, settle, shot, wait_for};
use eframe::egui::{Event, Key};
use egui_kittest::kittest::Queryable;
use stepoff::{launch_selection, launcher_options};

#[test]
fn launch_target_supports_servers_local_missions_and_mp_toggle() {
    let temp = tempfile::tempdir().unwrap();
    let config = common::isolate(temp.path());
    let _workshop = common::library(temp.path());

    // Place mission fixtures where each platform discovers Arma 3 Documents.
    #[cfg(target_os = "linux")]
    let docs = temp
        .path()
        .join("steamapps/compatdata/107410/pfx/drive_c/users/steamuser/Documents");
    #[cfg(windows)]
    let docs = temp.path().join("Documents");

    let sp_mission = docs.join("Arma 3/missions/Op_Alpha.Altis/mission.sqm");
    let mp_mission = docs.join("Arma 3/mpmissions/Coop_Night.VR/mission.sqm");
    fs::create_dir_all(sp_mission.parent().unwrap()).unwrap();
    fs::create_dir_all(mp_mission.parent().unwrap()).unwrap();
    fs::write(&sp_mission, "version=54;").unwrap();
    fs::write(&mp_mission, "version=54;").unwrap();

    // Preconfigure one favorite server so Servers + Local Missions both appear.
    let settings_path = config.join("stepoff/launcher.toml");
    let mut launcher_toml = fs::read_to_string(&settings_path).unwrap();
    launcher_toml.push_str(
        r#"
[[servers]]
id = "unit"
name = "Unit Server"
address = "play.example.org"
port = 2302
"#,
    );
    fs::write(&settings_path, launcher_toml).unwrap();

    let mut harness = common::start();
    if harness.query_by_label("Skip").is_some() {
        click(&mut harness, "Skip");
    }

    // Open Launch Target dropdown: both SP and MP missions are shown by default.
    click(&mut harness, "Launch target");
    wait_for(&mut harness, "Op_Alpha  ·  Altis");
    wait_for(&mut harness, "Coop_Night  ·  VR  (MP)");
    shot(&mut harness, "launch-target-menu");

    // Pick the SP mission and verify persistence + command preview.
    click(&mut harness, "Op_Alpha  ·  Altis");
    let saved = launch_selection::load().unwrap();
    assert!(saved.selected_server_id.is_none());
    assert!(
        saved
            .selected_mission
            .as_deref()
            .is_some_and(|path| path.ends_with("mission.sqm")),
        "expected mission.sqm saved, got {:?}",
        saved.selected_mission
    );

    click(&mut harness, "Launcher Options");
    let preview_ok = harness.query_by_label("Copy CLI").is_some();
    assert!(preview_ok);
    assert!(
        harness.query_by_label("Include MP missions").is_none(),
        "app settings belong in the Settings modal, not Launcher Options"
    );

    // Turning off "Include MP missions" in Settings hides `mpmissions` from the dropdown.
    click(&mut harness, "Settings");
    wait_for(&mut harness, "Include MP missions");
    click(&mut harness, "Include MP missions");
    click(&mut harness, "Save");
    assert!(
        !launcher_options::view()
            .unwrap()
            .settings
            .include_mp_missions
    );
    click(&mut harness, "Launch target");
    wait_for(&mut harness, "Op_Alpha  ·  Altis");
    assert!(
        harness.query_by_label("Coop_Night  ·  VR  (MP)").is_none(),
        "MP mission should be hidden when Include MP missions is off"
    );

    // Re-enable right from inside the Launch Target popup.
    click(&mut harness, "Include multiplayer missions (mpmissions)");
    assert!(
        launcher_options::view()
            .unwrap()
            .settings
            .include_mp_missions
    );
    settle(&mut harness);
    // Close menu and pick MP mission via Ctrl+K search.
    harness.key_press(Key::Escape);
    settle(&mut harness);

    click(&mut harness, "Open search");
    harness
        .input_mut()
        .events
        .push(Event::Text("Coop_Night".into()));
    settle(&mut harness);
    harness.key_press(Key::Enter);
    settle(&mut harness);
    let saved = launch_selection::load().unwrap();
    assert!(saved.selected_server_id.is_none());
    assert!(
        saved
            .selected_mission
            .as_deref()
            .is_some_and(|path| path.contains("Coop_Night")),
        "expected Coop_Night selected via Ctrl+K, got {:?}",
        saved.selected_mission
    );

    // Switching to a server clears `selected_mission`.
    click(&mut harness, "Launch target");
    click(&mut harness, "Unit Server  ·  play.example.org:2302");
    let saved = launch_selection::load().unwrap();
    assert_eq!(saved.selected_server_id.as_deref(), Some("unit"));
    assert!(saved.selected_mission.is_none());
}
