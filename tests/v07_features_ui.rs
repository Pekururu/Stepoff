//! UI verification for v0.7.0 features:
//! #20 font size & family customization, #24 Additional Parameters history & pins,
//! and #28 on-demand & pre-launch server mod compatibility check.
mod common;

use std::{fs, net::UdpSocket};

use common::{click, settle, shot, wait_for};
use egui_kittest::kittest::Queryable;
use stepoff::{launcher_options, look};

fn spawn_mock_arma3_rules_server() -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let query_port = socket.local_addr().unwrap().port();
    let game_port = query_port - 1;
    std::thread::spawn(move || {
        // Build a valid Arma 3 ServerBrowserProtocol3 v3 payload requiring @ace.
        let mut raw = Vec::new();
        raw.push(3); // version 3
        raw.push(0); // overflow = 0
        raw.extend_from_slice(&0u16.to_le_bytes()); // dlc_flags
        raw.extend_from_slice(&0u16.to_le_bytes()); // difficulty
        raw.push(1); // 1 mod
        raw.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        raw.push(4); // non-DLC, 4-byte steam_id
        raw.extend_from_slice(&463_939_057u32.to_le_bytes());
        raw.push(4);
        raw.extend_from_slice(b"@ace");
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
        for _ in 0..16 {
            let Ok((size, from)) = socket.recv_from(&mut buf) else {
                break;
            };
            let pkt = &buf[..size];
            if pkt == b"\xff\xff\xff\xffTSource Engine Query\0" {
                let info = b"\xff\xff\xff\xffI\x11Unit\0Altis\0Arma3\0Op Dawn\0\0\0\x05\x40\0";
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
fn typography_parameter_history_and_server_mod_compatibility_check() {
    let temp = tempfile::tempdir().unwrap();
    let config = common::isolate(temp.path());
    let _workshop = common::library(temp.path());
    let game_port = spawn_mock_arma3_rules_server();

    let settings_path = config.join("stepoff/launcher.toml");
    let mut launcher_toml = fs::read_to_string(&settings_path).unwrap();
    launcher_toml.push_str(&format!(
        r#"
[[servers]]
id = "mock"
name = "Mock Ops"
address = "127.0.0.1"
port = {game_port}
"#
    ));
    fs::write(&settings_path, launcher_toml).unwrap();

    let mut harness = common::start();
    if harness.query_by_label("Skip").is_some() {
        click(&mut harness, "Skip");
    }

    // #20: Settings -> Look & Feel text size + font family live preview & persistence.
    click(&mut harness, "Settings");
    click(&mut harness, "Look & Feel");
    click(&mut harness, "115%");
    click(&mut harness, "Monospace");
    shot(&mut harness, "v07-look-typography");
    click(&mut harness, "Save");
    let saved_look = look::load().unwrap();
    assert_eq!(saved_look.font_scale, look::FontScale::Large);
    assert_eq!(saved_look.ui_font, look::UiFont::Mono);

    // #24: Launcher Options Additional Parameters history + pin + clear + restore.
    click(&mut harness, "Launcher Options");
    click(&mut harness, "Additional Parameters");
    harness
        .get_by_label("Additional Parameters")
        .type_text("-debug");
    settle(&mut harness);
    click(&mut harness, "Parameter history");
    click(&mut harness, "Pin current");
    click(&mut harness, "Parameter history");
    shot(&mut harness, "v07-param-history");
    click(&mut harness, "Clear field");
    assert!(
        launcher_options::view()
            .unwrap()
            .settings
            .extra_arguments
            .is_empty()
    );
    click(&mut harness, "Parameter history");
    click(&mut harness, "-debug");
    let after = launcher_options::view().unwrap().settings;
    assert_eq!(after.extra_arguments, vec!["-debug"]);
    assert_eq!(after.pinned_extra_arguments, vec!["-debug"]);

    // #28: Online -> Set as Target -> Check Mods detects missing @ace from mock A2S_RULES server.
    click(&mut harness, "Online");
    click(&mut harness, "Set as Target");
    click(&mut harness, "Check Mods");
    wait_for(&mut harness, "Missing 1 server mod");
    shot(&mut harness, "v07-online-compat-check");

    // Bottom bar Check server mods button is present when server target is active.
    assert!(harness.query_by_label("Check server mods").is_some());
}
