//! Addons in subfolders, as repositories made with Arma3Sync have them.
mod common;

use common::{click, settle, shot, start, wait_for};
use egui_kittest::kittest::Queryable;
use stepoff::{addon_groups, sources};

#[test]
fn shows_addons_in_their_folders() {
    let temp = tempfile::tempdir().unwrap();
    common::isolate(temp.path());
    let mods = temp.path().join("LT_Mods");
    for addon in [
        "!Core/@CBA_A3",
        "!Core/@ace",
        "!Core/Optional/@HMD",
        "Moderne/@NAF",
        "@Direct",
    ] {
        std::fs::create_dir_all(mods.join(addon).join("addons")).unwrap();
    }
    std::fs::create_dir_all(mods.join("Nothing/here")).unwrap();
    sources::add(&mods.to_string_lossy()).unwrap();
    sources::add(&mods.join("!Core").to_string_lossy()).unwrap();

    let mut app = start();
    // The scan can take longer than a start when the computer is busy.
    wait_for(&mut app, "!Core");
    for shown in ["!Core", "Moderne", "@Direct"] {
        app.get_by_label(shown);
    }
    assert!(app.query_by_label("Nothing").is_none(), "no addons in it");
    assert!(app.query_by_label("@ace").is_none(), "still closed");
    click(&mut app, "!Core");
    app.get_by_label("@ace");
    assert!(app.query_by_label("@HMD").is_none());
    click(&mut app, "Expand All");
    app.get_by_label("@HMD");
    app.get_by_label("@NAF");
    shot(&mut app, "addons-folders");

    // A folder goes into a group with everything in it.
    app.get_by_label("!Core").click_secondary();
    settle(&mut app);
    app.get_by_label_contains("Add to group").click();
    settle(&mut app);
    shot(&mut app, "addons-folder-menu");
    // Not the group itself on the right, nor the launcher profile below.
    let menu = app
        .get_all_by_label("Default")
        .find(|item| item.rect().right() < 640.0 && item.rect().top() < 700.0);
    menu.unwrap().click();
    settle(&mut app);
    assert_eq!(addon_groups::list().unwrap()[0].addon_ids.len(), 3);
    shot(&mut app, "addons-folder-added");

    // The last group can go as well, and stays away after a restart.
    let group = app
        .get_all_by_label("Default")
        .find(|item| item.rect().left() > 640.0 && item.rect().top() < 700.0);
    group.unwrap().click_secondary();
    settle(&mut app);
    click(&mut app, "Delete");
    click(&mut app, "Remove");
    assert!(addon_groups::list().unwrap().is_empty());
    shot(&mut app, "addons-no-groups");
    drop(app);
    app = start();
    settle(&mut app);
    app.get_by_label("Select All");
    assert!(addon_groups::list().unwrap().is_empty());
}
