//! DLC among the available addons, against a made-up Steam library.
mod common;

use std::fs;

use common::{click, drag, settle, shot};
use egui_kittest::kittest::Queryable;
use stepoff::{addon_groups, launch_selection};

#[test]
fn dlc_is_dragged_like_an_addon() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");
    let steamapps = temp.path().join("steamapps");
    let game = steamapps.join("common/Arma 3");
    fs::create_dir_all(game.join("GM")).unwrap();
    fs::create_dir_all(game.join("WS")).unwrap();
    fs::create_dir_all(&settings).unwrap();
    fs::write(game.join("arma3_x64.exe"), "").unwrap();
    fs::write(
        steamapps.join("appmanifest_107410.acf"),
        "\"dlcappid\"\t\"1042220\"\n\"dlcappid\"\t\"1681170\"\n",
    )
    .unwrap();
    fs::write(
        settings.join("launcher.toml"),
        format!("gameDirectory = {:?}\n", game.display().to_string()),
    )
    .unwrap();
    fs::write(
        settings.join("addon-groups.toml"),
        "[[groups]]\nid = \"g1\"\nname = \"Unit\"\naddonIds = []\n",
    )
    .unwrap();
    // The switches of 0.2.2, which no longer count.
    fs::write(
        settings.join("launch-selection.toml"),
        "activeGroupIds = [\"g1\"]\ndlcs = [\"dlc:ws\"]\n",
    )
    .unwrap();

    let mut app = common::start();
    click(&mut app, "Skip");
    let modline = || {
        launch_selection::load()
            .unwrap()
            .modline(&addon_groups::list().unwrap())
    };
    assert!(modline().is_empty(), "nothing loads unseen");
    assert_eq!(addon_groups::list().unwrap().len(), 1, "no extra group");

    let folder = |app: &egui_kittest::Harness<stepoff::ui::App>| {
        app.get_all_by_label("DLC")
            .find(|item| item.rect().right() < 640.0)
            .unwrap()
            .rect()
            .center()
    };
    let unit = app.get_by_label("Unit").rect().center();
    app.get_all_by_label("DLC")
        .find(|item| item.rect().right() < 640.0)
        .unwrap()
        .click();
    settle(&mut app);
    let row = |app: &egui_kittest::Harness<stepoff::ui::App>, name: &str| {
        app.get_by_label(name).rect().center()
    };
    let from = row(&app, "Global Mobilization");
    drag(&mut app, from, unit, "dlc-drag");
    assert_eq!(modline(), ["dlc:gm"]);
    shot(&mut app, "dlc-tree");

    // One that is not installed stays where it is.
    let from = row(&app, "Spearhead 1944");
    drag(&mut app, from, unit, "dlc-missing");
    assert_eq!(modline(), ["dlc:gm"]);

    // The whole folder brings what is installed.
    let from = folder(&app);
    drag(&mut app, from, unit, "dlc-folder");
    let groups = addon_groups::list().unwrap();
    let unit = groups.iter().find(|group| group.id == "g1").unwrap();
    assert_eq!(unit.addon_ids, ["dlc:gm", "dlc:ws"]);

    click(&mut app, "List");
    app.get_by_label("Spearhead 1944");
    shot(&mut app, "dlc-list");
}
