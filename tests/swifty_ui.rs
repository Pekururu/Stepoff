//! End-to-end UI flow for adding, checking, and syncing a Swifty repository.
mod common;

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::Arc,
};

use common::{click, settle, shot, wait_for};
use egui_kittest::kittest::Queryable;
use md5::{Digest, Md5};

fn serve_swifty(files: HashMap<String, Vec<u8>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let files = Arc::new(files);
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let files = files.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                    return;
                }
                let path = req_line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                if let Some(body) = files.get(&path) {
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body);
                } else {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
            });
        }
    });
    port
}

#[test]
fn swifty_repository_is_added_checked_and_downloaded_via_ui() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");
    let target = temp.path().join("Arma 3");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(&settings).unwrap();
    fs::write(target.join("arma3_x64.exe"), "").unwrap();
    fs::write(
        settings.join("launcher.toml"),
        format!("gameDirectory = {:?}\n", target.display().to_string()),
    )
    .unwrap();

    let payload = b"swifty-addon-bytes";
    let part_hex = format!("{:X}", Md5::digest(payload));
    let file_hex = format!("{:X}", Md5::digest(part_hex.as_bytes()));
    let srf = serde_json::json!({
        "Name": "@Core",
        "Checksum": "00000000000000000000000000000000",
        "Files": [{
            "Path": "addons\\core.pbo",
            "Length": payload.len(),
            "Checksum": file_hex,
            "Type": "SwiftyFile",
            "Parts": [{
                "Path": "core.pbo_18",
                "Start": 0,
                "Length": payload.len(),
                "Checksum": part_hex
            }]
        }]
    })
    .to_string();
    let repo_json = serde_json::json!({
        "repoName": "Unit Swifty",
        "requiredMods": [{"modName": "@Core", "checkSum": "00000000000000000000000000000000", "enabled": true}],
        "optionalMods": [],
        "servers": [{"name": "Unit Server", "address": "198.51.100.5", "port": "2302", "password": "", "battleEye": true}]
    })
    .to_string();

    let mut files = HashMap::new();
    files.insert("/swifty/repo.json".into(), repo_json.into_bytes());
    files.insert(
        "/swifty/@Core/mod.srf".into(),
        format!("\u{feff}{srf}").into_bytes(),
    );
    files.insert("/swifty/@Core/addons/core.pbo".into(), payload.to_vec());
    let port = serve_swifty(files);

    let mut harness = common::start();
    click(&mut harness, "Skip");
    click(&mut harness, "Repositories");
    click(&mut harness, "Add Repo");
    click(&mut harness, "Repository URL");
    harness
        .get_by_label("Repository URL")
        .type_text(&format!("http://127.0.0.1:{port}/swifty"));
    settle(&mut harness);
    click(&mut harness, "Add");
    wait_for(&mut harness, "Check for Updates");

    click(&mut harness, "Check for Updates");
    let download = "Download Update (18 B)";
    wait_for(&mut harness, download);
    shot(&mut harness, "swifty-update");

    click(&mut harness, download);
    wait_for(&mut harness, "Check for Updates");
    assert_eq!(
        fs::read(target.join("@Core/addons/core.pbo")).unwrap(),
        payload
    );
}
