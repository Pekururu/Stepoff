#![cfg(target_os = "linux")]

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
};

use stepoff::{
    addon_groups, game_launch, launch_selection, launcher_options,
    model::{LaunchAddonInput, LaunchAddonKind},
    repository_store, sources,
};

#[test]
fn legacy_config_and_proton_launch() {
    // Use a subprocess so HOME, XDG_CONFIG_HOME and PATH are scoped to this
    // fixture and the test leaves the user's Steam and Armasync data alone.
    if std::env::var_os("STEPOFF_LAUNCH_FIXTURE").is_some() {
        stepoff::persistence::import_armasync().unwrap();
        let selection = launch_selection::load().unwrap();
        assert_eq!(selection.player_profile.as_deref(), Some("Test Pilot"));
        let groups = addon_groups::list().unwrap();
        assert_eq!(groups[0].name, "Fixture group");
        let repositories = repository_store::list().unwrap();
        assert_eq!(repositories[0].name, "Fixture repository");
        let sources = sources::list().unwrap();
        assert!(sources.iter().any(|source| source.managed_by_repository));
        assert!(
            sources
                .iter()
                .any(|source| source.id == "custom-fixture" && !source.enabled)
        );
        let preview = launcher_options::view().unwrap();
        assert_eq!(preview.settings.servers[0].address, "example.invalid");
        let installation = game_launch::ready().unwrap();
        assert!(installation.game_directory.ends_with("Arma 3"));
        let voice = stepoff::voice::status();
        assert!(voice.prefix_initialized && !voice.teamspeak_installed);
        let addons: Vec<_> = groups[0]
            .addon_ids
            .iter()
            .map(|id| LaunchAddonInput {
                kind: LaunchAddonKind::Mod,
                value: id.strip_prefix("path:").unwrap().into(),
            })
            .collect();
        let launch = game_launch::launch(
            addons.clone(),
            selection.selected_server_id.clone(),
            selection.player_profile.clone(),
        )
        .unwrap();
        assert!(Path::new(&launch.log_file).is_file());

        let home = std::env::var_os("HOME").unwrap();
        let steam = Path::new(&home).join("bin/steam");
        fs::remove_file(&steam).unwrap();
        fs::write(
            &steam,
            concat!(
                "#!/bin/sh\n",
                "printf '%s\\n' \"$@\" > \"$ARMASYNC_STEAM_ARGUMENTS\"\n",
                "(/bin/sleep 1; exec \"$PWD/arma3_x64.exe\" 2) &\n",
            ),
        )
        .unwrap();
        fs::set_permissions(&steam, fs::Permissions::from_mode(0o700)).unwrap();
        let mut settings = preview.settings;
        settings.launch_through_steam = true;
        let view = launcher_options::save(settings).unwrap();
        assert!(view.command_preview.starts_with("steam -applaunch 107410 "));
        let steam_launch = game_launch::launch(
            addons,
            selection.selected_server_id,
            selection.player_profile,
        )
        .unwrap();
        assert_ne!(steam_launch.process_id, launch.process_id);

        let voice_client = installation
            .prefix_directory
            .join("pfx/drive_c/Program Files/TeamSpeak 3 Client/ts3client_win64.exe");
        fs::create_dir_all(voice_client.parent().unwrap()).unwrap();
        fs::write(&voice_client, "").unwrap();
        let voice = stepoff::voice::status();
        assert!(voice.teamspeak_installed);
        assert_eq!(voice.teamspeak_executable.as_deref(), voice_client.to_str());
        let acre = installation.game_directory.join("@acre2");
        fs::create_dir(&acre).unwrap();
        fs::write(acre.join("acre2_win64.dll"), "").unwrap();
        let radio = stepoff::voice::status()
            .radio_plugins
            .into_iter()
            .find(|radio| radio.id == "acre2")
            .unwrap();
        assert!(radio.mod_directory.is_some());
        assert!(!radio.plugin_installed);

        let user_plugins = installation
            .prefix_directory
            .join("pfx/drive_c/users/steamuser/AppData/Roaming/TS3Client/plugins");
        fs::create_dir_all(&user_plugins).unwrap();
        fs::write(user_plugins.join("acre2_win64.dll"), "").unwrap();
        let radio = stepoff::voice::status()
            .radio_plugins
            .into_iter()
            .find(|radio| radio.id == "acre2")
            .unwrap();
        assert!(radio.plugin_installed);
        assert_eq!(
            radio.plugin_destination.as_deref(),
            user_plugins.join("acre2_win64.dll").to_str()
        );
        let mut selection = launch_selection::load().unwrap();
        selection.selected_server_id = None;
        launch_selection::save(selection).unwrap();
        assert!(
            launch_selection::load()
                .unwrap()
                .selected_server_id
                .is_none()
        );
        return;
    }

    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path();
    let tools = home.join("bin");
    let legacy = home.join(".config/armasync");
    let steam_library = home.join(".local/share/Steam/steamapps");
    fs::create_dir_all(&tools).unwrap();
    fs::create_dir_all(&legacy).unwrap();
    fs::create_dir_all(steam_library.join("common/Arma 3")).unwrap();
    fs::create_dir_all(steam_library.join("compatdata/107410/pfx/drive_c")).unwrap();
    let download_root = home.join("fixture-downloads");
    let first_mod = download_root.join("@Load First");
    let second_mod = download_root.join("@Load Second");
    fs::create_dir_all(first_mod.join("addons")).unwrap();
    fs::create_dir_all(second_mod.join("addons")).unwrap();
    fs::write(
        legacy.join("repositories.toml"),
        format!(
            "[[repositories]]\nid = \"fixture-repo\"\nname = \"Fixture repository\"\nautoconfigUrl = \"https://example.invalid/autoconfig\"\ndestination = {:?}\n",
            download_root.to_str().unwrap()
        ),
    )
    .unwrap();
    fs::write(
        legacy.join("config.toml"),
        format!(
            "[[sources]]\nid = \"custom-fixture\"\nname = \"Fixture source\"\npath = {:?}\nkind = \"custom\"\nenabled = false\n",
            home.join("disabled-mods").to_str().unwrap()
        ),
    )
    .unwrap();
    fs::write(
        steam_library.join("appmanifest_107410.acf"),
        r#""installdir" "Arma 3""#,
    )
    .unwrap();
    let executable = steam_library.join("common/Arma 3/arma3_x64.exe");
    symlink("/bin/sleep", &executable).unwrap();

    let selection = concat!(
        "activeAddonGroupId = \"fixture\"\n",
        "selectedServerId = \"test-server\"\n",
        "playerProfile = \"Test Pilot\"\n",
    );
    fs::write(legacy.join("launch-selection.toml"), selection).unwrap();
    fs::write(
        legacy.join("addon-groups.toml"),
        format!(
            "[[groups]]\nid = \"fixture\"\nname = \"Fixture group\"\naddonIds = {:?}\n",
            [
                format!("path:{}", first_mod.display()),
                format!("path:{}", second_mod.display()),
            ]
        ),
    )
    .unwrap();
    fs::write(
        legacy.join("launcher.toml"),
        concat!(
            "playerProfiles = [\"Test Pilot\"]\n",
            "[[servers]]\nid = \"test-server\"\nname = \"Test Server\"\n",
            "address = \"example.invalid\"\nport = 2302\n",
        ),
    )
    .unwrap();

    let capture = home.join("arguments");
    let steam_capture = home.join("steam-arguments");
    let shim = tools.join("protontricks-launch");
    fs::write(
        &shim,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$ARMASYNC_FIXTURE_ARGUMENTS\"\nexec \"$3\" 2\n",
    )
    .unwrap();
    fs::set_permissions(shim, fs::Permissions::from_mode(0o700)).unwrap();
    let steam = tools.join("steam");
    symlink("/bin/sleep", &steam).unwrap();
    let mut steam_process = Command::new(steam).arg("10").spawn().unwrap();
    let outcome = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "legacy_config_and_proton_launch"])
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("new-config"))
        .env("PATH", &tools)
        .env("STEPOFF_LAUNCH_FIXTURE", "1")
        .env("ARMASYNC_FIXTURE_ARGUMENTS", &capture)
        .env("ARMASYNC_STEAM_ARGUMENTS", &steam_capture)
        .output();
    let _ = steam_process.kill();
    steam_process.wait().unwrap();
    let outcome = outcome.unwrap();
    assert!(
        outcome.status.success(),
        "{}",
        String::from_utf8_lossy(&outcome.stdout)
    );
    let output = fs::read_to_string(capture).unwrap();
    let windows_path = |path: &Path| format!("Z:{}", path.to_string_lossy().replace('/', "\\"));
    let mod_argument = format!(
        "-mod={};{}",
        windows_path(&first_mod),
        windows_path(&second_mod)
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        [
            "--appid",
            "107410",
            executable.to_str().unwrap(),
            "-noLauncher",
            "-noSplash",
            "-skipIntro",
            "-name=Test Pilot",
            "-connect=example.invalid",
            "-port=2302",
            &mod_argument,
        ]
    );
    let output = fs::read_to_string(steam_capture).unwrap();
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        [
            "-applaunch",
            "107410",
            "-noLauncher",
            "-noSplash",
            "-skipIntro",
            "-name=Test Pilot",
            "-connect=example.invalid",
            "-port=2302",
            &mod_argument,
        ]
    );
    assert_eq!(
        fs::read_to_string(legacy.join("launch-selection.toml")).unwrap(),
        selection
    );
    assert!(
        home.join("new-config/stepoff/launch-selection.toml")
            .is_file()
    );
}
