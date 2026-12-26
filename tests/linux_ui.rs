//! Radio setup and system checks on Linux, clicked through with stand-ins for
//! Steam, Proton and protontricks. Nothing is downloaded and no real prefix
//! is touched.
#![cfg(target_os = "linux")]

mod common;

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
};

use common::{click, settle, shot, wait_for};

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn radio_setup_and_system_checks() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let config = common::isolate(home);
    let tools = home.join("bin");
    let steam = home.join(".local/share/Steam/steamapps");
    let game = steam.join("common/Arma 3");
    let compat = steam.join("compatdata/107410");
    for folder in [
        &tools,
        &home.join("Downloads"),
        &home.join(".cache/stepoff"),
        &compat.join("pfx/drive_c"),
        &game.join("@CBA_A3"),
        &game.join("@acre2/plugin"),
        &config.join("armasync"),
    ] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(
        steam.join("appmanifest_107410.acf"),
        r#""installdir" "Arma 3""#,
    )
    .unwrap();
    symlink("/bin/sleep", game.join("arma3_x64.exe")).unwrap();
    fs::write(game.join("@acre2/plugin/acre2_win64.dll"), "").unwrap();
    // A cached installer, so the app has no reason to download one.
    let mut installer = b"MZ".to_vec();
    installer.resize(2 * 1024 * 1024, 0);
    fs::write(
        home.join(".cache/stepoff/TeamSpeak3-Client-win64-3.6.2.exe"),
        installer,
    )
    .unwrap();
    fs::write(
        config.join("armasync/launcher.toml"),
        "[[servers]]\nid = \"unit\"\nname = \"Unit\"\naddress = \"example.invalid\"\nport = 2302\npassword = \"fixture-secret\"\n",
    )
    .unwrap();

    let prefix = compat.join("pfx");
    let client = prefix.join("drive_c/Program Files/TeamSpeak 3 Client");
    let broken = home.join("broken");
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
            "echo '-password=fixture-secret'\nmkdir -p '{0}/plugins'\ntouch '{0}/ts3client_win64.exe'",
            client.display()
        ),
    );
    script(&tools.join("wpctl"), "exit 0");
    let path = std::env::var("PATH").unwrap();
    // SAFETY: no other thread exists yet; this binary holds one test.
    unsafe { std::env::set_var("PATH", format!("{}:{path}", tools.display())) };

    fs::write(&broken, "").unwrap();
    let mut harness = common::start();
    click(&mut harness, "External Apps");
    wait_for(&mut harness, "Radio mod and CBA_A3: done");
    wait_for(&mut harness, "Prepare Proton prefix: not done");
    shot(&mut harness, "linux-radio-start");

    // A failing tool leaves its message and log on screen.
    click(&mut harness, "Prepare Prefix");
    shot(&mut harness, "linux-confirm");
    click(&mut harness, "Continue");
    wait_for(&mut harness, "Open Log");
    shot(&mut harness, "linux-failure");
    assert!(!prefix.join("winetricks.log").exists());

    fs::remove_file(&broken).unwrap();
    click(&mut harness, "Prepare Prefix");
    click(&mut harness, "Continue");
    wait_for(&mut harness, "Prepare Proton prefix: done");
    let verbs = fs::read_to_string(prefix.join("winetricks.log")).unwrap();
    assert_eq!(verbs.lines().count(), 5, "{verbs}");
    let backups = || {
        fs::read_dir(compat.parent().unwrap().join(".stepoff-backups"))
            .unwrap()
            .count()
    };
    assert!(
        backups() >= 1,
        "no restore point before changing the prefix"
    );

    click(&mut harness, "Open Installer");
    click(&mut harness, "Continue");
    wait_for(
        &mut harness,
        "Installer opened. Check again when it is done.",
    );
    click(&mut harness, "Check Again");
    wait_for(&mut harness, "Install TeamSpeak 3.6.2: done");

    // The radio mod puts its plugin there when Arma runs with it.
    fs::write(client.join("plugins/acre2_win64.dll"), "").unwrap();
    settle(&mut harness);
    click(&mut harness, "Check Again");
    wait_for(&mut harness, "One-time TeamSpeak settings: done");

    click(&mut harness, "Dark TeamSpeak skin");
    let skin =
        prefix.join("drive_c/users/steamuser/AppData/Roaming/TS3Client/styles/Stepoff Dark.qss");
    for _ in 0..20 {
        settle(&mut harness);
        if skin.is_file() {
            break;
        }
    }
    assert!(skin.is_file());
    shot(&mut harness, "linux-radio-done");

    click(&mut harness, "System Checks");
    wait_for(&mut harness, "Arma 3: Game executable found");
    wait_for(&mut harness, "Launch tool: Installed");
    shot(&mut harness, "linux-checks");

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
