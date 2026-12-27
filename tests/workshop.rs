//! A new installation finds the Workshop mods by itself, once.
mod common;

use std::fs;

use common::{click, settle, shot, start};
use egui_kittest::kittest::Queryable;
use stepoff::sources::{self, SourceKind};

#[test]
fn a_new_installation_connects_the_workshop() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");
    let workshop = common::library(temp.path());

    // Nothing subscribed yet, so Steam has no folder for it.
    let app = start();
    app.get_by_label("Skip");
    assert!(sources::list().unwrap().is_empty());
    drop(app);

    let item = workshop.join("450814997");
    fs::create_dir_all(item.join("addons")).unwrap();
    fs::write(item.join("mod.cpp"), "name = \"CBA_A3\";\n").unwrap();
    fs::remove_file(settings.join("last-version")).unwrap();
    let mut app = start();
    let found = sources::list().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, SourceKind::Workshop);
    common::wait_for(&mut app, "Add a repository");
    shot(&mut app, "workshop-first-start");
    click(&mut app, "Use Steam Workshop mods");
    assert!(app.query_by_label("Skip").is_none(), "nothing left to do");
    common::wait_for(&mut app, "CBA_A3");
    shot(&mut app, "workshop-connected");
    drop(app);

    // Who removes it does not get it back.
    sources::remove(&found[0].id).unwrap();
    let mut app = start();
    settle(&mut app);
    assert!(sources::list().unwrap().is_empty());
    drop(app);

    // Neither does an installation that was there before this.
    fs::remove_file(settings.join("config.toml")).unwrap();
    fs::write(settings.join("last-version"), "0.2.2").unwrap();
    let mut app = start();
    settle(&mut app);
    assert!(sources::list().unwrap().is_empty());
}
