//! Drives the real app headlessly against throwaway settings.

mod common;

use std::{fs, path::Path};

use common::{click, drag, settle, shot, wait_for};
use eframe::egui::{Event, Key, Modifiers, PointerButton, vec2};
use egui_kittest::kittest::Queryable;
use stepoff::{addon_groups, launch_selection};

fn mod_folder(root: &Path, name: &str, version: &str, size: usize) -> String {
    let folder = root.join(name);
    fs::create_dir_all(folder.join("addons")).unwrap();
    fs::write(folder.join("addons/main.pbo"), vec![0; size]).unwrap();
    fs::write(
        folder.join("mod.cpp"),
        format!("name = \"{name}\";\nversion = \"{version}\";\n"),
    )
    .unwrap();
    let path = fs::canonicalize(folder).unwrap();
    format!("path:{}", path.display())
}

/// Answers status queries like a game server; returns its game port.
fn game_server() -> u16 {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port() - 1;
    std::thread::spawn(move || {
        while let Ok((_, from)) = socket.recv_from(&mut [0; 64]) {
            let info = b"\xff\xff\xff\xffI\x11Local\0Altis\0Arma3\0Op Dawn\0\0\0\x20\x40\0";
            let _ = socket.send_to(info, from);
        }
    });
    port
}

#[test]
fn loads_settings_and_edits_them() {
    let temp = tempfile::tempdir().unwrap();
    let config = common::isolate(temp.path());
    let old = config.join("stepoff");
    let mods = temp.path().join("LT_Mods");
    fs::create_dir_all(&old).unwrap();
    let ids = [
        ("@CBA_A3", "3.18.1", 1_840_000),
        ("@ace", "3.18.2", 12_000_000),
        ("@ACRE2", "2.13.1", 4_120_000),
        ("@CUP_Units", "1.18.1", 9_000_000),
    ]
    .map(|(name, version, size)| mod_folder(&mods, name, version, size));
    fs::write(
        old.join("config.toml"),
        format!(
            "[[sources]]\nid = \"custom-1\"\nname = \"LT_Mods\"\npath = {:?}\nkind = \"custom\"\nenabled = true\n",
            fs::canonicalize(&mods).unwrap().display().to_string()
        ),
    )
    .unwrap();
    fs::write(
        old.join("addon-groups.toml"),
        format!(
            "[[groups]]\nid = \"g1\"\nname = \"LT_Gameplay\"\naddonIds = [{:?}, {:?}, \"path:gone/@Removed\"]\n\n[[groups]]\nid = \"g2\"\nname = \"Test\"\naddonIds = [{:?}]\n",
            ids[0], ids[1], ids[2]
        ),
    )
    .unwrap();
    fs::write(
        old.join("launch-selection.toml"),
        "activeAddonGroupId = \"g1\"\n",
    )
    .unwrap();
    // A copy of the game outside Steam, chosen by hand.
    let game = temp.path().join("Copies/Arma 3");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("arma3_x64.exe"), "").unwrap();
    fs::write(
        old.join("launcher.toml"),
        format!("gameDirectory = {:?}\nnoSplash = true\nplayerProfiles = [\"Zeus\"]\n\n[[servers]]\nid = \"s1\"\nname = \"Main\"\naddress = \"192.0.2.1\"\nport = 2302\npassword = \"secret\"\n\n[[servers]]\nid = \"s2\"\nname = \"Local\"\naddress = \"127.0.0.1\"\nport = {}\n", game, game_server()),
    )
    .unwrap();

    let mut harness = common::start();
    shot(&mut harness, "addons");

    // The old single active group became the first of several.
    let modline = || {
        launch_selection::load()
            .unwrap()
            .modline(&addon_groups::list().unwrap())
    };
    assert_eq!(modline(), [&ids[0], &ids[1], "path:gone/@Removed"]);
    click(&mut harness, "Activate Test");
    click(&mut harness, "@Removed in LT_Gameplay");
    assert_eq!(modline(), [&*ids[0], &*ids[1], &*ids[2]]);
    shot(&mut harness, "addons-two-groups");

    // Group and addon ticks follow each other: dash, all, none, one.
    click(&mut harness, "Activate LT_Gameplay");
    assert_eq!(
        modline(),
        [&*ids[0], &*ids[1], "path:gone/@Removed", &*ids[2]]
    );
    click(&mut harness, "Activate LT_Gameplay");
    assert_eq!(modline(), [&*ids[2]]);
    shot(&mut harness, "addons-group-off");
    click(&mut harness, "@ace in LT_Gameplay");
    assert_eq!(modline(), [&*ids[1], &*ids[2]]);
    click(&mut harness, "@CBA_A3 in LT_Gameplay");
    assert_eq!(modline(), [&*ids[0], &*ids[1], &*ids[2]]);

    // Drag an addon that is in no group onto Test.
    let from = harness.get_by_label("@CUP_Units").rect().center();
    let to = harness.get_by_label("Test").rect().center();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for event in [
        Event::PointerMoved(from),
        button(from, true),
        Event::PointerMoved(from + vec2(30.0, 10.0)),
        Event::PointerMoved(to),
        button(to, false),
    ] {
        harness.input_mut().events.push(event);
        harness.step();
    }
    settle(&mut harness);
    assert_eq!(modline(), [&*ids[0], &*ids[1], &*ids[2], &*ids[3]]);

    // A preset dropped on the window becomes a group; what is missing is listed.
    let html = temp.path().join("preset.html");
    let preset = stepoff::preset::Preset {
        name: "Test".into(),
        mods: [("ACE", "@ace", None), ("Nope", "", Some(123))]
            .map(|(name, folder, workshop_id)| stepoff::preset::PresetMod {
                name: name.into(),
                folder: Some(folder.into()),
                workshop_id,
            })
            .into(),
        dlcs: Vec::new(),
    };
    fs::write(&html, stepoff::preset::render(&preset)).unwrap();
    harness
        .input_mut()
        .dropped_files
        .push(eframe::egui::DroppedFile {
            path: Some(html),
            ..Default::default()
        });
    settle(&mut harness);
    shot(&mut harness, "preset-missing");
    click(&mut harness, "Close");
    let groups = addon_groups::list().unwrap();
    assert_eq!(groups[2].name, "Test 2");
    assert_eq!(groups[2].addon_ids, [ids[1].clone()]);

    // Dropped between the addons of an open group, one lands there, also when it
    // was in the group already. Test is open since an addon was dragged onto it.
    let addons = |group: usize| addon_groups::list().unwrap()[group].addon_ids.clone();
    let before = addon_groups::list().unwrap();
    let ticks = launch_selection::load().unwrap();
    let center = |harness: &egui_kittest::Harness<stepoff::ui::App>, label: &str| {
        harness.get_by_label(label).rect().center()
    };
    for (addon, target, offset, order) in [
        ("@CBA_A3", "@CUP_Units in Test", -8.0, vec![2, 0, 3]),
        ("@CUP_Units", "@ACRE2 in Test", -8.0, vec![3, 2, 0]),
        ("@CUP_Units", "@CBA_A3 in Test", 8.0, vec![2, 0, 3]),
    ] {
        let from = center(&harness, addon);
        let to = center(&harness, target) + vec2(60.0, offset);
        drag(&mut harness, from, to, "addons-insert");
        let order: Vec<_> = order.iter().map(|index| ids[*index].clone()).collect();
        assert_eq!(addons(1), order);
    }
    // Dragged out of a group, an addon moves: within it, to a place in another
    // group, and onto the folder of another group. An unticked one stays so.
    let removed = "path:gone/@Removed".to_owned();
    let (cba, ace, acre, cup) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    for (addon, target, offset, gameplay, test) in [
        (
            "@CUP_Units in Test",
            "@ACRE2 in Test",
            -8.0,
            vec![cba, ace, &removed],
            vec![cup, acre, cba],
        ),
        (
            "@Removed in LT_Gameplay",
            "@ACRE2 in Test",
            -8.0,
            vec![cba, ace],
            vec![cup, &removed, acre, cba],
        ),
        (
            "@ACRE2 in Test",
            "LT_Gameplay",
            0.0,
            vec![cba, ace, acre],
            vec![cup, &removed, cba],
        ),
    ] {
        let from = center(&harness, addon) + vec2(60.0, 0.0);
        let to = center(&harness, target) + vec2(60.0, offset);
        drag(&mut harness, from, to, "addons-move");
        assert_eq!(addons(0).iter().collect::<Vec<_>>(), gameplay);
        assert_eq!(addons(1).iter().collect::<Vec<_>>(), test);
    }
    assert!(!modline().contains(&removed));
    assert!(modline().contains(acre));
    // Groups are dragged past each other, open or not.
    let names = || {
        let groups = addon_groups::list().unwrap();
        groups.into_iter().map(|g| g.name).collect::<Vec<_>>()
    };
    for (from, to, offset, order) in [
        (
            "Test 2",
            "LT_Gameplay",
            -10.0,
            ["Test 2", "LT_Gameplay", "Test"],
        ),
        (
            "Test 2",
            "@CBA_A3 in Test",
            10.0,
            ["LT_Gameplay", "Test", "Test 2"],
        ),
    ] {
        let from = center(&harness, from);
        let to = center(&harness, to) + vec2(0.0, offset);
        drag(&mut harness, from, to, "addons-move-group");
        assert_eq!(names(), order);
    }
    addon_groups::save(before).unwrap();
    launch_selection::save(ticks).unwrap();
    drop(harness);
    let mut harness = common::start();

    click(&mut harness, "List");
    shot(&mut harness, "addons-list");

    click(&mut harness, "Addon Options");
    click(&mut harness, "Priority 3 @ACRE2");
    click(&mut harness, "Load first");
    assert_eq!(modline(), [&*ids[2], &*ids[0], &*ids[1], &*ids[3]]);
    // Dragged to just below the last row, then back up between two others.
    let middle = |harness: &egui_kittest::Harness<stepoff::ui::App>, label: &str| {
        harness.get_by_label(label).rect().center()
    };
    for (from, to, order) in [
        ("Priority 1 @ACRE2", "Priority 4", [0, 1, 3, 2]),
        ("Priority 4 @ACRE2", "Priority 2", [0, 2, 1, 3]),
    ] {
        let start = middle(&harness, from);
        let row = harness.get_by_label_contains(to).rect();
        let down = to == "Priority 4";
        let end = row.center() + vec2(0.0, if down { 15.0 } else { -15.0 });
        drag(&mut harness, start, end, "addon-options-drag");
        assert_eq!(modline(), order.map(|index| ids[index].as_str()));
    }
    shot(&mut harness, "addon-options");

    click(&mut harness, "Launcher Options");
    click(&mut harness, "Use Huge Pages");
    let saved = fs::read_to_string(config.join("stepoff/launcher.toml")).unwrap();
    assert!(saved.contains("hugePages = true") && saved.contains("192.0.2.1"));
    #[cfg(windows)]
    {
        click(&mut harness, "Game version");
        click(&mut harness, "Arma 3  (BattlEye)");
    }
    let settings = || stepoff::launcher_options::view().unwrap();
    // One display mode at a time, or none.
    let modes = || {
        let saved = settings().settings;
        [saved.fullscreen, saved.borderless, saved.windowed]
    };
    for (label, expected) in [
        ("Fullscreen", [true, false, false]),
        ("Windowed Mode", [false, false, true]),
        ("Borderless Window", [false, true, false]),
    ] {
        click(&mut harness, label);
        assert_eq!(modes(), expected);
    }
    shot(&mut harness, "launcher-options");
    click(&mut harness, "Borderless Window");
    assert_eq!(modes(), [false; 3]);
    assert_eq!(settings().settings.battleye, cfg!(windows));
    let executable = settings().environment.executable.unwrap();
    assert_eq!(
        std::path::Path::new(&executable),
        game.join("arma3_x64.exe")
    );
    click(&mut harness, "Use Steam's");
    assert_eq!(settings().settings.game_directory, None);

    click(&mut harness, "Online");
    click(&mut harness, "Server Local");
    wait_for(&mut harness, "Mission: Op Dawn  ·  Map: Altis");
    click(&mut harness, "Server Main");
    wait_for(
        &mut harness,
        "No reply. The server may be off or hide its status.",
    );
    click(&mut harness, "Server Local");
    shot(&mut harness, "online");
    click(&mut harness, "Add Server");
    shot(&mut harness, "server-dialog");
    click(&mut harness, "Cancel");

    click(&mut harness, "Repositories");
    shot(&mut harness, "repositories");

    click(&mut harness, "Open search");
    shot(&mut harness, "search");
    harness.input_mut().events.push(Event::Text("main".into()));
    settle(&mut harness);
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(
        launch_selection::load().unwrap().selected_server_id,
        Some("s1".into())
    );

    // A new launcher profile starts as a copy, then goes its own way.
    let saved_profiles = || stepoff::launcher_profiles::load().unwrap();
    let before = launch_selection::load().unwrap();
    click(&mut harness, "Launcher profile");
    click(&mut harness, "Manage profiles…");
    click(&mut harness, "New Profile");
    harness
        .input_mut()
        .events
        .push(Event::Text("Mission making".into()));
    settle(&mut harness);
    click(&mut harness, "Arma player profile");
    shot(&mut harness, "profile-form");
    click(&mut harness, "Zeus");
    click(&mut harness, "Save");
    assert_eq!(saved_profiles().active_name(), "Mission making");
    let copy = launch_selection::load().unwrap();
    assert_eq!(copy.player_profile.as_deref(), Some("Zeus"));
    assert_eq!(copy.active_group_ids, before.active_group_ids);
    click(&mut harness, "Launcher Options");
    click(&mut harness, "Use Huge Pages");
    click(&mut harness, "Addons");
    click(&mut harness, "Activate Test");
    let changed = launch_selection::load().unwrap();

    click(&mut harness, "Launcher profile");
    click(&mut harness, "Default");
    assert_eq!(launch_selection::load().unwrap(), before);
    assert!(settings().settings.huge_pages);
    assert_eq!(settings().settings.servers.len(), 2);
    click(&mut harness, "Launcher profile");
    click(&mut harness, "Mission making");
    assert_eq!(launch_selection::load().unwrap(), changed);
    assert!(!settings().settings.huge_pages);
    shot(&mut harness, "profile-active");
    click(&mut harness, "Launcher profile");
    click(&mut harness, "Manage profiles…");
    shot(&mut harness, "profiles");
    click(&mut harness, "Delete Default");
    click(&mut harness, "Remove");
    assert_eq!(saved_profiles().profiles.len(), 1);
    click(&mut harness, "Close");
}
