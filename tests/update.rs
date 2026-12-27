//! Offers a newer Stepoff, and installs it only when it arrives undamaged.
mod common;

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
};

use common::{shot, start, wait_for};
use egui_kittest::kittest::Queryable;
use sha2::{Digest, Sha256};

#[test]
fn updates_from_a_release() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");
    // A harmless program stands in for the installer.
    let setup = if cfg!(windows) {
        std::fs::read(r"C:\Windows\System32\where.exe").unwrap()
    } else {
        b"setup".to_vec()
    };
    let digest = Arc::new(Mutex::new("0".repeat(64)));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    // SAFETY: no other thread exists yet.
    unsafe {
        std::env::set_var("STEPOFF_UPDATES", format!("{address}/latest"));
        std::env::set_var("TEMP", temp.path());
        std::env::set_var("TMP", temp.path());
    }
    let (served, sum) = (setup.clone(), digest.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            reader.read_line(&mut request).unwrap();
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let body = if request.contains("/latest") {
                serde_json::json!({
                    "tag_name": "v99.0.0",
                    "html_url": format!("{address}/page"),
                    "assets": [{
                        "name": "stepoff-windows-x86_64-setup.exe",
                        "browser_download_url": format!("{address}/setup"),
                        "digest": format!("sha256:{}", sum.lock().unwrap()),
                    }],
                })
                .to_string()
                .into_bytes()
            } else {
                served.clone()
            };
            let length = body.len();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });

    let mut app = start();
    wait_for(&mut app, "Update to 99.0.0");
    if cfg!(windows) {
        wait_for(&mut app, "Skip");
        app.get_by_label("Skip").click();
        common::settle(&mut app);
        shot(&mut app, "update-offered");
        // The checksum does not fit: nothing is written or started.
        common::click(&mut app, "Update to 99.0.0");
        let damaged = "Stepoff was not updated: the installer was damaged on the way, try again";
        wait_for(&mut app, damaged);
        shot(&mut app, "update-damaged");
        let file = temp
            .path()
            .join("stepoff-update/stepoff-windows-x86_64-setup.exe");
        assert!(!file.exists());
        drop(app);

        *digest.lock().unwrap() = format!("{:x}", Sha256::digest(&setup));
        app = start();
        wait_for(&mut app, "Update to 99.0.0");
        app.get_by_label("Update to 99.0.0").click();
        let begun = std::time::Instant::now();
        // Makes way for the installer.
        while !app.output().viewport_output.values().any(|output| {
            let close = |command: &_| matches!(command, eframe::egui::ViewportCommand::Close);
            output.commands.iter().any(close)
        }) {
            assert!(begun.elapsed().as_secs() < 15, "did not close");
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.step();
        }
        assert_eq!(std::fs::read(file).unwrap(), setup);
    }
    drop(app);

    std::fs::write(settings.join("launcher.toml"), "checkForUpdates = false\n").unwrap();
    let mut app = start();
    common::settle(&mut app);
    assert!(app.query_by_label("Update to 99.0.0").is_none());
}
