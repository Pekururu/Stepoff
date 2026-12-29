//! A new user's first start, and the first start after an update.
mod common;

use common::{click, shot, start, wait_for};
use egui_kittest::kittest::Queryable;

#[test]
fn explains_how_to_begin_and_what_changed() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");
    let news = concat!("What's new in ", env!("CARGO_PKG_VERSION"));

    // A folder of its own, so that nothing here can start the real game.
    let game = temp.path().join("Arma 3");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(
        settings.join("launcher.toml"),
        format!("gameDirectory = {:?}\n", game.display().to_string()),
    )
    .unwrap();

    let mut first = start();
    assert!(first.query_by_label("Got it").is_none(), "nothing changed");
    wait_for(&mut first, "Pick the Arma 3 folder");
    shot(&mut first, "first-start-no-arma");
    drop(first);

    let version = settings.join("last-version");
    std::fs::remove_file(&version).unwrap();
    std::fs::write(game.join("arma3_x64.exe"), "").unwrap();
    let mut first = start();
    wait_for(&mut first, "Skip");
    assert!(first.query_by_label("Pick the Arma 3 folder").is_none());
    shot(&mut first, "first-start");
    click(&mut first, "Add a repository");
    first.get_by_label("Repository URL");
    click(&mut first, "Cancel");
    click(&mut first, "Skip");
    assert!(first.query_by_label("Add a repository").is_none());
    drop(first);
    assert!(start().query_by_label("Skip").is_none(), "shown once");

    assert_eq!(
        std::fs::read_to_string(&version).unwrap(),
        env!("CARGO_PKG_VERSION")
    );
    std::fs::write(&version, "0.0.1").unwrap();
    let mut updated = start();
    updated.get_by_label("Got it");
    shot(&mut updated, "whats-new");
    click(&mut updated, "Got it");
    assert!(updated.query_by_label("Got it").is_none());
    drop(updated);
    assert!(
        start().query_by_label("Got it").is_none(),
        "shown once: {news}"
    );
}
