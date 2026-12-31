//! Headless UI tests for issues #4, #5, #7, #10, #11 and #36.

mod common;

use std::{fs, path::Path};

use common::{click, settle, shot};
use eframe::egui::{Event, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use stepoff::{addon_groups, launch_selection, ui::App};

fn mod_folder(root: &Path, relative: &str, name: &str) -> String {
    let folder = root.join(relative);
    fs::create_dir_all(folder.join("addons")).unwrap();
    fs::write(folder.join("addons/main.pbo"), b"pbo").unwrap();
    fs::write(folder.join("mod.cpp"), format!("name = \"{name}\";\n")).unwrap();
    let path = fs::canonicalize(folder).unwrap();
    format!("path:{}", path.display())
}

fn pointer_click(
    harness: &mut Harness<App>,
    pos: Pos2,
    button: PointerButton,
    modifiers: Modifiers,
) {
    harness.input_mut().modifiers = modifiers;
    for event in [
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers,
        },
        Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers,
        },
    ] {
        harness.input_mut().events.push(event);
        harness.step();
    }
    harness.input_mut().modifiers = Modifiers::NONE;
    settle(harness);
}

#[test]
fn issues_submenu_reorder_multiselect_preview_and_searchbar() {
    let temp = tempfile::tempdir().unwrap();
    let config = common::isolate(temp.path());
    let old = config.join("stepoff");
    let mods = temp.path().join("!LT_MODS");
    fs::create_dir_all(&old).unwrap();

    let alpha = mod_folder(&mods, "!LT_Modset_Core/@Alpha", "@Alpha");
    let bravo = mod_folder(&mods, "!LT_Modset_Core/@Bravo", "@Bravo");
    let charlie = mod_folder(&mods, "!LT_Modset_Core/@Charlie", "@Charlie");
    let delta = mod_folder(&mods, "LT_Vietnam/@Delta", "@Delta");

    fs::write(
        old.join("config.toml"),
        format!(
            "[[sources]]\nid = \"custom-1\"\nname = \"!LT_MODS\"\npath = {:?}\nkind = \"custom\"\nenabled = true\n",
            fs::canonicalize(&mods).unwrap().display().to_string()
        ),
    )
    .unwrap();
    fs::write(
        old.join("addon-groups.toml"),
        format!(
            "[[groups]]\nid = \"g1\"\nname = \"WOKRSHOP\"\naddonIds = [{alpha:?}, {bravo:?}, {charlie:?}, {delta:?}]\n\n\
             [[groups]]\nid = \"g2\"\nname = \"LT_OPTIONAL\"\naddonIds = [{delta:?}]\n\n\
             [[groups]]\nid = \"g3\"\nname = \"LT_SET_MODERN\"\naddonIds = [{alpha:?}]\n\n\
             [[groups]]\nid = \"g4\"\nname = \"LT_SET_VIETNAM\"\naddonIds = [{bravo:?}]\n\n\
             [[groups]]\nid = \"g5\"\nname = \"LT_MISSIEMAKER\"\naddonIds = []\n"
        ),
    )
    .unwrap();
    fs::write(
        old.join("launch-selection.toml"),
        "activeGroupIds = [\"g1\"]\n",
    )
    .unwrap();
    let game = temp.path().join("Arma 3");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("arma3_x64.exe"), "").unwrap();
    fs::write(
        old.join("launcher.toml"),
        format!("gameDirectory = {:?}\nnoSplash = true\n", game),
    )
    .unwrap();

    let mut harness = common::start();

    // #36: dragging unused space after Repositories moves the window.
    let pos = Pos2::new(900.0, 73.0);
    for event in [
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerMoved(pos + vec2(30.0, 0.0)),
    ] {
        harness.input_mut().events.push(event);
        harness.step();
    }
    assert!(harness.output().viewport_output.values().any(|output| {
        output
            .commands
            .contains(&eframe::egui::ViewportCommand::StartDrag)
    }));
    harness.input_mut().events.push(Event::PointerButton {
        pos: pos + vec2(30.0, 0.0),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.step();

    // #11: Searchbar keeps fixed 460px width on standard and wide viewports.
    let search_rect = harness.get_by_label("Open search").rect();
    assert!(
        (search_rect.width() - 460.0).abs() < 1.5,
        "expected fixed 460px searchbar at 1280px, got {}",
        search_rect.width()
    );
    harness.set_size(vec2(1920.0, 1080.0));
    settle(&mut harness);
    let wide_search = harness.get_by_label("Open search").rect();
    assert!(
        (wide_search.width() - 460.0).abs() < 1.5,
        "expected fixed 460px searchbar at 1920px, got {}",
        wide_search.width()
    );
    assert!(
        wide_search.left() > 700.0 && 1920.0 - wide_search.right() > 700.0,
        "searchbar should stay centered with large grab space on both sides: {wide_search:?}"
    );
    shot(&mut harness, "issue11-wide-topbar");
    harness.set_size(vec2(1280.0, 860.0));
    settle(&mut harness);

    // #4: "Add to group" submenu stays wide enough for single-line group names.
    let folder_rect = harness.get_by_label("!LT_Modset_Core").rect();
    let right_click_pos = Pos2::new(folder_rect.left() + 80.0, folder_rect.center().y);
    pointer_click(
        &mut harness,
        right_click_pos,
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    let add_to_group = harness
        .get_by_label_contains("Add to group")
        .rect()
        .center();
    harness
        .input_mut()
        .events
        .push(Event::PointerMoved(add_to_group));
    harness.step();
    settle(&mut harness);
    for name in [
        "WOKRSHOP",
        "LT_OPTIONAL",
        "LT_SET_MODERN",
        "LT_SET_VIETNAM",
        "LT_MISSIEMAKER",
    ] {
        let items: Vec<_> = harness.query_all_by_label(name).collect();
        // The submenu button is the one opened in the popup (not the CollapsingHeader in groups).
        let menu_button = items
            .iter()
            .find(|node| node.rect().left() < 640.0)
            .unwrap_or_else(|| panic!("expected submenu button for {name}"));
        assert!(
            menu_button.rect().height() < 34.0,
            "submenu entry {name} wrapped onto multiple lines (height = {})",
            menu_button.rect().height()
        );
    }
    shot(&mut harness, "issue4-submenu");
    // Dismiss context menu.
    pointer_click(
        &mut harness,
        Pos2::new(10.0, 10.0),
        PointerButton::Primary,
        Modifiers::NONE,
    );

    // #5: Move down / Move up in Addon Group context menu reorders groups.
    let group_names = || {
        addon_groups::list()
            .unwrap()
            .into_iter()
            .map(|group| group.name)
            .collect::<Vec<_>>()
    };
    let first_group = harness.get_by_label("WOKRSHOP").rect().center();
    pointer_click(
        &mut harness,
        first_group,
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    shot(&mut harness, "issue5-move-menu");
    click(&mut harness, "Move down");
    assert_eq!(
        group_names(),
        [
            "LT_OPTIONAL",
            "WOKRSHOP",
            "LT_SET_MODERN",
            "LT_SET_VIETNAM",
            "LT_MISSIEMAKER"
        ]
    );
    let moved_group = harness.get_by_label("WOKRSHOP").rect().center();
    pointer_click(
        &mut harness,
        moved_group,
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    click(&mut harness, "Move up");
    assert_eq!(group_names()[0], "WOKRSHOP");

    // #7: Shift+Click contiguous selection of addons inside WOKRSHOP and bulk removal
    // without changing active checkboxes.
    let modline_before = launch_selection::load()
        .unwrap()
        .modline(&addon_groups::list().unwrap());
    assert_eq!(modline_before.len(), 4);
    let row_pos = |harness: &Harness<App>, label: &str| {
        let r = harness.get_by_label(label).rect();
        Pos2::new(r.left() + 140.0, r.center().y)
    };
    let alpha_row = row_pos(&harness, "Select @Alpha in WOKRSHOP");
    let bravo_row = row_pos(&harness, "Select @Bravo in WOKRSHOP");
    let charlie_row = row_pos(&harness, "Select @Charlie in WOKRSHOP");
    pointer_click(
        &mut harness,
        alpha_row,
        PointerButton::Primary,
        Modifiers::NONE,
    );
    pointer_click(
        &mut harness,
        charlie_row,
        PointerButton::Primary,
        Modifiers::SHIFT,
    );
    // Active load-order checkboxes did not change when rows were selected.
    assert_eq!(
        launch_selection::load()
            .unwrap()
            .modline(&addon_groups::list().unwrap()),
        modline_before
    );
    shot(&mut harness, "issue7-multiselect");
    pointer_click(
        &mut harness,
        bravo_row,
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    click(&mut harness, "Remove 3 addons from group");
    let groups_after_addon_remove = addon_groups::list().unwrap();
    assert_eq!(groups_after_addon_remove[0].addon_ids, vec![delta.clone()]);

    // #7: Ctrl+Click multi-selection of groups and bulk deletion via confirmation dialog.
    let g2_pos = harness.get_by_label("LT_OPTIONAL").rect().center();
    let g4_pos = harness.get_by_label("LT_SET_VIETNAM").rect().center();
    pointer_click(
        &mut harness,
        g2_pos,
        PointerButton::Primary,
        Modifiers::COMMAND,
    );
    pointer_click(
        &mut harness,
        g4_pos,
        PointerButton::Primary,
        Modifiers::COMMAND,
    );
    pointer_click(
        &mut harness,
        g4_pos,
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    click(&mut harness, "Delete 2 groups");
    click(&mut harness, "Remove");
    assert_eq!(
        group_names(),
        ["WOKRSHOP", "LT_SET_MODERN", "LT_MISSIEMAKER"]
    );

    // #10: Launch Command Preview preserves !LT_MODS path and slashes cleanly without Workshop.
    click(&mut harness, "Launcher Options");
    shot(&mut harness, "issue10-preview");
    let preview = harness.get_by_label_contains("!LT_MODS").rect();
    assert!(preview.height() > 0.0 && preview.width() > 0.0);
}
