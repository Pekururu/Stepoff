//! TeamSpeak setup, TFAR/ACRE2 plugin installation, and system checks on Linux,
//! clicked through with stand-ins for Steam, Proton and protontricks. Nothing is
//! downloaded and no real prefix is touched.
#![cfg(target_os = "linux")]

mod common;

use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
};

use common::{click, settle, shot, wait_for};
use egui_kittest::kittest::Queryable;
use zip::write::SimpleFileOptions;

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn write_ts3_plugin(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).unwrap();
    let mut archive = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    for (name, bytes) in entries {
        archive.start_file(*name, options).unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap();
}

#[test]
fn teamspeak_setup_and_system_checks() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let config = common::isolate(home);
    let tools = home.join("bin");
    let steam = home.join(".local/share/Steam/steamapps");
    let game = steam.join("common/Arma 3");
    let compat = steam.join("compatdata/107410");
    let mods = home.join("unit-mods");
    let tfar_mod = mods.join("@Unit_TFAR");
    let acre_mod = mods.join("@ACRE2");
    for folder in [
        &tools,
        &home.join("Downloads"),
        &home.join(".cache/stepoff"),
        &compat.join("pfx/drive_c"),
        &game,
        &config.join("stepoff"),
        &tfar_mod.join("addons"),
        &tfar_mod.join("teamspeak"),
        &acre_mod.join("addons"),
        &acre_mod.join("plugin"),
    ] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(
        steam.join("appmanifest_107410.acf"),
        r#""installdir" "Arma 3""#,
    )
    .unwrap();
    symlink("/bin/sleep", game.join("arma3_x64.exe")).unwrap();
    write_ts3_plugin(
        &tfar_mod.join("teamspeak/task_force_radio.ts3_plugin"),
        &[
            ("package.ini", b"Name = TFAR\n"),
            ("plugins/task_force_radio_win64.dll", b"tfar-dll"),
            ("plugins/radio-sounds/click.wav", b"click"),
        ],
    );
    fs::write(acre_mod.join("plugin/acre2_win64.dll"), b"acre-dll").unwrap();
    fs::write(
        config.join("stepoff/config.toml"),
        format!(
            "[[sources]]\nid = \"custom-unit\"\nname = \"Unit mods\"\npath = {:?}\nkind = \"custom\"\nenabled = true\n",
            mods.to_str().unwrap()
        ),
    )
    .unwrap();

    // A cached installer, so the app has no reason to download one.
    let mut installer = b"MZ".to_vec();
    installer.resize(2 * 1024 * 1024, 0);
    fs::write(
        home.join(".cache/stepoff/TeamSpeak3-Client-win64-3.6.2.exe"),
        installer,
    )
    .unwrap();
    fs::write(
        config.join("stepoff/launcher.toml"),
        "[[servers]]\nid = \"unit\"\nname = \"Unit\"\naddress = \"example.invalid\"\nport = 2302\npassword = \"fixture-secret\"\n",
    )
    .unwrap();

    let prefix = compat.join("pfx");
    let client = prefix.join("drive_c/Program Files/TeamSpeak 3 Client");
    let broken = home.join("broken");
    let captured_args = home.join("ts-install-args");
    script(
        &tools.join("protontricks"),
        &format!(
            "if [ -e '{}' ]; then echo 'fixture failure' >&2; exit 1; fi\n[ \"$1 $2\" = '107410 -q' ] || exit 2\necho \"$3\" >> '{}/winetricks.log'",
            broken.display(),
            prefix.display()
        ),
    );
    script(
        &tools.join("protontricks-launch"),
        &format!(
            "printf '%s\\n' \"$@\" > '{1}'\necho '-password=fixture-secret'\nmkdir -p '{0}/plugins'\ntouch '{0}/ts3client_win64.exe'\ntouch '{0}/plugins/gamepad_joystick_win64.dll'",
            client.display(),
            captured_args.display()
        ),
    );
    script(&tools.join("wpctl"), "exit 0");
    let path = std::env::var("PATH").unwrap();
    // SAFETY: no other thread exists yet; this binary holds one test.
    unsafe {
        std::env::set_var("PATH", format!("{}:{path}", tools.display()));
        std::env::set_var("FLATPAK_SYSTEM_DIR", home.join("no-system-flatpak"));
    };

    fs::write(&broken, "").unwrap();
    let mut harness = common::start();
    assert!(
        harness.query_by_label("Game version").is_none(),
        "BattlEye / Game version selector must not appear on Linux"
    );
    click(&mut harness, "External Apps");
    wait_for(&mut harness, "TeamSpeak 3: Not installed");
    wait_for(&mut harness, "Arma 3: Game executable found");
    wait_for(&mut harness, "Launch tool: Installed");
    wait_for(&mut harness, "TFAR (@Unit_TFAR): Not installed");
    wait_for(&mut harness, "ACRE2 (@ACRE2): Not installed");
    shot(&mut harness, "linux-start");

    // Silent install passes /S (no /Overwolf), stages inside prefix Temp, and
    // automatically disables gamepad_joystick_win64.dll.
    click(&mut harness, "Install TeamSpeak");
    shot(&mut harness, "linux-confirm");
    click(&mut harness, "Continue");
    wait_for(&mut harness, "Start TeamSpeak");
    wait_for(&mut harness, "TeamSpeak 3: Installed");
    let args = fs::read_to_string(&captured_args).unwrap();
    let arg_lines: Vec<_> = args.lines().collect();
    assert!(arg_lines.contains(&"/S"), "expected /S in {arg_lines:?}");
    assert!(
        !arg_lines
            .iter()
            .any(|arg| arg.eq_ignore_ascii_case("/overwolf")),
        "Overwolf switch must never be passed: {arg_lines:?}"
    );
    assert!(
        arg_lines
            .iter()
            .any(|arg| arg
                .contains("drive_c/users/steamuser/Temp/TeamSpeak3-Client-win64-3.6.2.exe")),
        "installer should be staged inside prefix Temp: {arg_lines:?}"
    );
    assert!(
        !prefix
            .join("drive_c/users/steamuser/Temp/TeamSpeak3-Client-win64-3.6.2.exe")
            .exists(),
        "staged installer should be cleaned up"
    );
    assert!(
        !client.join("plugins/gamepad_joystick_win64.dll").exists()
            && client
                .join("plugins/gamepad_joystick_win64.dll.disabled")
                .is_file(),
        "controller crash plugin should be disabled automatically"
    );
    let backups = fs::read_dir(compat.parent().unwrap().join(".stepoff-backups"));
    assert_eq!(backups.unwrap().count(), 1, "no restore point");
    assert!(!prefix.join("winetricks.log").exists());

    // One-click TFAR (.ts3_plugin) and ACRE2 (.dll) installation.
    click(&mut harness, "Install TFAR");
    wait_for(&mut harness, "TFAR (@Unit_TFAR): Up to date");
    let plugins_dir = prefix.join("drive_c/users/steamuser/AppData/Roaming/TS3Client/plugins");
    assert_eq!(
        fs::read(plugins_dir.join("task_force_radio_win64.dll")).unwrap(),
        b"tfar-dll"
    );
    assert_eq!(
        fs::read(plugins_dir.join("radio-sounds/click.wav")).unwrap(),
        b"click"
    );

    click(&mut harness, "Install ACRE2");
    wait_for(&mut harness, "ACRE2 (@ACRE2): Up to date");
    assert_eq!(
        fs::read(plugins_dir.join("acre2_win64.dll")).unwrap(),
        b"acre-dll"
    );

    // Toggle "Start TeamSpeak with Arma" persistence.
    click(&mut harness, "Start TeamSpeak with Arma");
    let saved_launcher = fs::read_to_string(config.join("stepoff/launcher.toml")).unwrap();
    assert!(
        saved_launcher.contains("launchTeamspeakWithArma = true"),
        "{saved_launcher}"
    );

    // A failing tool leaves its message and log on screen.
    click(&mut harness, "Run Repair");
    click(&mut harness, "Continue");
    wait_for(&mut harness, "Open Log");
    shot(&mut harness, "linux-failure");
    fs::remove_file(&broken).unwrap();
    click(&mut harness, "Run Repair");
    click(&mut harness, "Continue");
    wait_for(&mut harness, "Prefix is ready. A restore point was saved.");
    let verbs = fs::read_to_string(prefix.join("winetricks.log")).unwrap();
    assert_eq!(verbs.lines().count(), 6, "{verbs}");

    click(&mut harness, "Stepoff Companion Theme");
    let ts3_dir = prefix.join("drive_c/users/steamuser/AppData/Roaming/TS3Client");
    let skin = ts3_dir.join("styles/Stepoff.qss");
    let chat_skin = ts3_dir.join("styles/Stepoff_chat.qss");
    let watermark = ts3_dir.join("styles/Stepoff/watermark.png");
    let icon_pack = ts3_dir.join("gfx/Stepoff/settings.ini");
    let talking_icon = ts3_dir.join("gfx/Stepoff/player_on.svg");
    for _ in 0..20 {
        settle(&mut harness);
        if skin.is_file() && icon_pack.is_file() {
            break;
        }
    }
    assert!(skin.is_file());
    assert!(chat_skin.is_file());
    assert!(watermark.is_file());
    assert!(icon_pack.is_file());
    assert!(talking_icon.is_file());
    shot(&mut harness, "linux-done");

    click(&mut harness, "Support Bundle");
    let mut bundle = None;
    for _ in 0..40 {
        settle(&mut harness);
        bundle = fs::read_dir(home.join("Downloads"))
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|extension| extension == "zst"));
        if bundle.is_some() {
            break;
        }
    }
    let contents = Command::new("tar")
        .args(["--zstd", "-xOf"])
        .arg(bundle.expect("no support bundle"))
        .output()
        .unwrap();
    assert!(contents.status.success());
    let text = String::from_utf8_lossy(&contents.stdout);
    assert!(text.contains("example.invalid"));
    assert!(!text.contains("fixture-secret"), "password leaked");
}
