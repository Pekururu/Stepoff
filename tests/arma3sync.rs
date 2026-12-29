//! Imports settings that the classes of the original Arma3Sync 1.6.92 and of
//! the 2026 fork wrote; see `fixtures/README.md`.
mod common;

use std::{fs, path::Path};

use stepoff::{
    addon_groups, arma3sync, launch_selection, launcher_options, launcher_profiles,
    repository_store, sources,
};

#[test]
fn imports_both_versions() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/arma3sync");
    for version in ["original", "fork"] {
        let temp = tempfile::tempdir().unwrap();
        common::isolate(temp.path());
        let mods = temp.path().join("Mods");
        // `@ace` sits a level deeper, where Arma3Sync also looks.
        for addon in ["@CBA_A3", "Unit mods/@ace"] {
            fs::create_dir_all(mods.join(addon).join("addons")).unwrap();
        }
        let id = |addon: &str| {
            let path = fs::canonicalize(mods.join(addon)).unwrap();
            format!("path:{}", path.display())
        };

        let mut settings = arma3sync::read(&fixtures.join(version)).unwrap();
        assert_eq!(settings.folders(), [Path::new(r"Z:\Example\Mods")]);
        for profile in &mut settings.profiles {
            profile.folders = vec![mods.clone()];
        }
        settings.set_destinations(&mods);
        // A Workshop that Stepoff connected by itself is no setup of the user.
        let workshop = common::library(temp.path());
        fs::create_dir_all(workshop.join("450814997/addons")).unwrap();
        sources::plan_workshop().unwrap();
        sources::connect_workshop().unwrap();
        assert_eq!(sources::list().unwrap().len(), 1);
        let report = arma3sync::import(&settings).unwrap();
        assert!(!report.kept_profile);
        assert_eq!(
            report.added,
            [
                "1 addon folder",
                "3 repositories",
                "2 servers",
                "3 addon groups",
                "2 profiles"
            ],
            "{version}"
        );
        // `-mod=` belongs to the addon groups and is filtered from extra args.
        assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
        assert!(report.notes[0].contains("-mod=evil"));

        let repositories = repository_store::list().unwrap();
        assert_eq!(
            repositories[0].autoconfig_url,
            "ftp://unit%20user:p%40ss%3Aw%2Frd@ftp.example.invalid:2121/mods"
        );
        assert_eq!(
            repository_store::shown_address(&repositories[0].autoconfig_url),
            "ftp://ftp.example.invalid:2121/mods"
        );
        assert_eq!(
            repositories[1].autoconfig_url,
            "http://example.invalid/repo/.a3s/autoconfig"
        );
        assert_eq!(
            repositories[2].autoconfig_url,
            "https://example.invalid/repo/.a3s/autoconfig"
        );

        let groups = addon_groups::list().unwrap();
        let names = groups.iter().map(|group| &*group.name).collect::<Vec<_>>();
        assert_eq!(names, ["Unit", "Unit - Terrain", "Training"]);
        assert_eq!(
            groups[0].addon_ids,
            [id("@CBA_A3"), id("Unit mods/@ace"), "dlc:gm".into()]
        );
        assert!(groups[1].addon_ids[0].ends_with("@Terrain"), "not on disk");
        let source = groups[2].source.as_ref().unwrap();
        assert_eq!(source.repository_id, repositories[0].id);

        // Main was in use, with everything ticked and `@ace` first.
        let profiles = launcher_profiles::load().unwrap();
        assert_eq!(profiles.active_name(), "Main");
        let selection = launch_selection::load().unwrap();
        assert_eq!(
            selection.modline(&groups),
            [id("Unit mods/@ace"), id("@CBA_A3"), "dlc:gm".into()]
        );
        assert_eq!(selection.player_profile.as_deref(), Some("Test Pilot"));
        let zeus = &profiles.profiles[1].selection;
        assert_eq!(zeus.modline(&groups), [id("@CBA_A3"), "dlc:gm".into()]);

        let options = launcher_options::view().unwrap().settings;
        assert!(options.enable_ht && options.no_pause && options.skip_intro);
        assert!(options.battleye && !options.world_empty && !options.huge_pages);
        assert_eq!((options.cpu_count, options.ex_threads), (Some(6), Some(7)));
        assert_eq!(options.max_memory, Some(8192));
        assert_eq!(options.extra_arguments, [r"-par=C:\My Files\x.txt"]);
        let server = &options.servers[0];
        assert_eq!((&*server.address, server.port), ("192.0.2.10", 2302));
        assert_eq!(server.password.as_deref(), Some("fixture-secret"));
        assert_eq!(selection.selected_server_id.as_ref(), Some(&server.id));
        assert_eq!(options.servers[1].name, "example.invalid");

        // A second import finds nothing new.
        let again = arma3sync::import(&settings).unwrap();
        assert!(again.added.is_empty(), "{:?}", again.added);
        assert_eq!(sources::list().unwrap().len(), 2, "mods and Workshop");
        let catalog = sources::catalog().unwrap();
        let ace = catalog.iter().find(|addon| addon.folder == "@ace").unwrap();
        assert_eq!(ace.subfolder, "Unit mods");
        assert_eq!(launcher_profiles::load().unwrap().profiles.len(), 2);
    }

    #[cfg(windows)]
    first_start::imports(&fixtures);
}

/// Stepoff only looks for an installation on Windows.
#[cfg(windows)]
mod first_start {
    use std::{fs, path::Path};

    use egui_kittest::kittest::Queryable;

    use crate::common::{self, click, shot, start, wait_for};

    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// Every file with its content, to show that nothing was changed.
    fn snapshot(folder: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files = Vec::new();
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(snapshot(&path));
            } else {
                files.push((path.display().to_string(), fs::read(&path).unwrap()));
            }
        }
        files.sort();
        files
    }

    pub fn imports(fixtures: &Path) {
        let temp = tempfile::tempdir().unwrap();
        common::isolate(temp.path());
        let old = temp.path().join("roaming/Arma3Sync");
        copy(&fixtures.join("fork"), &old);
        let before = snapshot(&old);

        let mut app = start();
        shot(&mut app, "first-start-arma3sync");
        click(&mut app, "Import");
        app.get_by_label("Profiles: Main, Zeus");
        shot(&mut app, "import-found");
        click(&mut app, "Import");
        wait_for(&mut app, "Added 2 profiles");
        shot(&mut app, "import-done");
        click(&mut app, "Close");
        assert!(app.query_by_label("Skip").is_none(), "first start is over");
        shot(&mut app, "import-after");
        click(&mut app, "Tools");
        click(&mut app, "Import from Arma3Sync");
        app.get_by_label("Profiles: Main, Zeus");
        assert_eq!(snapshot(&old), before, "Arma3Sync's files changed");
    }
}
