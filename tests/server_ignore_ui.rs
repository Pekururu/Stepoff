//! UI verification for issue #30:
//! Inline missing server mod chips in Selected Server Details with one-click
//! per-server ignore and reversible management inside Edit Server.
mod common;

use std::{fs, net::UdpSocket};

use common::{click, settle, shot, wait_for};
use egui_kittest::kittest::Queryable;
use stepoff::launcher_options;

fn spawn_mock_server_with_server_side_mods() -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let query_port = socket.local_addr().unwrap().port();
    let game_port = query_port - 1;
    std::thread::spawn(move || {
        // Advertise two server-side mods: OCAP (local/0 ID) and Deformer (Workshop ID).
        let mut raw = Vec::new();
        raw.push(3); // protocol v3
        raw.push(0); // overflow = 0
        raw.extend_from_slice(&0u16.to_le_bytes()); // dlc_flags
        raw.extend_from_slice(&0u16.to_le_bytes()); // difficulty
        raw.push(2); // 2 mods

        // Mod 1: OCAP (steam_id = 0)
        raw.extend_from_slice(&0x1111_2222u32.to_le_bytes());
        raw.push(4);
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.push(4);
        raw.extend_from_slice(b"OCAP");

        // Mod 2: Deformer (Workshop 2822758266)
        raw.extend_from_slice(&0x3333_4444u32.to_le_bytes());
        raw.push(4);
        raw.extend_from_slice(&2_822_758_266u32.to_le_bytes());
        raw.push(8);
        raw.extend_from_slice(b"Deformer");

        raw.push(0); // 0 signatures

        let mut escaped = Vec::new();
        for b in raw {
            match b {
                0x01 => escaped.extend_from_slice(&[0x01, 0x01]),
                0x00 => escaped.extend_from_slice(&[0x01, 0x02]),
                0xFF => escaped.extend_from_slice(&[0x01, 0x03]),
                other => escaped.push(other),
            }
        }

        let mut buf = [0u8; 256];
        for _ in 0..24 {
            let Ok((size, from)) = socket.recv_from(&mut buf) else {
                break;
            };
            let pkt = &buf[..size];
            if pkt == b"\xff\xff\xff\xffTSource Engine Query\0" {
                let info = b"\xff\xff\xff\xffI\x11Lowtac\0Altis\0Arma3\0Op Night\0\0\0\x08\x40\0";
                let _ = socket.send_to(info, from);
            } else if pkt == b"\xff\xff\xff\xffV\xff\xff\xff\xff" {
                let _ = socket.send_to(b"\xff\xff\xff\xffA5678", from);
            } else if pkt == b"\xff\xff\xff\xffV5678" {
                let mut reply = Vec::new();
                reply.extend_from_slice(b"\xff\xff\xff\xffE");
                reply.extend_from_slice(&1u16.to_le_bytes());
                reply.extend_from_slice(&[1, 1, 0]);
                reply.extend_from_slice(&escaped);
                reply.push(0);
                let _ = socket.send_to(&reply, from);
            }
        }
    });
    game_port
}

#[test]
fn inline_missing_server_mod_chips_and_per_server_ignore_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let config = common::isolate(temp.path());
    let _workshop = common::library(temp.path());
    let game_port = spawn_mock_server_with_server_side_mods();

    let settings_path = config.join("stepoff/launcher.toml");
    let mut launcher_toml = fs::read_to_string(&settings_path).unwrap();
    launcher_toml.push_str(&format!(
        r#"
[[servers]]
id = "lowtac"
name = "Lowtac Ops"
address = "127.0.0.1"
port = {game_port}
"#
    ));
    fs::write(&settings_path, launcher_toml).unwrap();

    let mut harness = common::start();
    if harness.query_by_label("Skip").is_some() {
        click(&mut harness, "Skip");
    }

    click(&mut harness, "Online");
    click(&mut harness, "Set as Target");
    click(&mut harness, "Check Mods");
    wait_for(&mut harness, "Missing 2 server mods");

    // Both missing mods appear immediately as inline removable chips.
    assert!(harness.query_by_label("Ignore OCAP").is_some());
    assert!(harness.query_by_label("Ignore Deformer").is_some());
    assert!(harness.query_by_label("Launch TeamSpeak").is_some());
    shot(&mut harness, "issue30-missing-chips");

    // Dismiss OCAP: persisted in launcher.toml and removed from inline chips immediately.
    click(&mut harness, "Ignore OCAP");
    settle(&mut harness);
    assert!(harness.query_by_label("Ignore OCAP").is_none());
    assert!(harness.query_by_label("Ignore Deformer").is_some());
    let saved = launcher_options::view().unwrap().settings;
    assert_eq!(saved.servers[0].ignored_mods, vec!["OCAP"]);

    // Dismiss Deformer: returns to clean ready state with no missing chips left.
    click(&mut harness, "Ignore Deformer");
    settle(&mut harness);
    assert!(harness.query_by_label("Ignore Deformer").is_none());
    shot(&mut harness, "issue30-all-ignored-clean");
    let saved = launcher_options::view().unwrap().settings;
    assert_eq!(saved.servers[0].ignored_mods, vec!["OCAP", "Deformer"]);

    // Open Edit server -> both ignored mods are manageable and reversible.
    click(&mut harness, "Edit");
    wait_for(&mut harness, "Restore OCAP");
    assert!(harness.query_by_label("Restore Deformer").is_some());
    shot(&mut harness, "issue30-edit-server-ignored");

    // Restore OCAP and Save -> OCAP immediately reappears as a missing mod chip.
    click(&mut harness, "Restore OCAP");
    click(&mut harness, "Save");
    settle(&mut harness);
    assert!(harness.query_by_label("Ignore OCAP").is_some());
    assert!(harness.query_by_label("Ignore Deformer").is_none());
    let saved = launcher_options::view().unwrap().settings;
    assert_eq!(saved.servers[0].ignored_mods, vec!["Deformer"]);
}
