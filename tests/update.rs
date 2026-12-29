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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn linux_tarball(script: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let encoder = flate2::write::GzEncoder::new(&mut bytes, flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    for (name, data, mode) in [
        ("stepoff-linux-x86_64/stepoff", script, 0o755),
        (
            "stepoff-linux-x86_64/stepoff.desktop",
            b"[Desktop Entry]\nName=Stepoff\nExec=stepoff\n".as_slice(),
            0o644,
        ),
        (
            "stepoff-linux-x86_64/stepoff.png",
            b"png-fixture".as_slice(),
            0o644,
        ),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder.append_data(&mut header, name, data).unwrap();
    }
    let encoder = builder.into_inner().unwrap();
    encoder.finish().unwrap().flush().unwrap();
    bytes
}

#[test]
fn updates_from_a_release() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    let (bin_dir, data_dir, target_bin, marker, replacement_script) = {
        let bin_dir = temp.path().join("bin");
        let data_dir = temp.path().join("data");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let target_bin = bin_dir.join("stepoff");
        std::fs::write(&target_bin, b"old-stepoff").unwrap();
        let marker = temp.path().join("relaunched.txt");
        let script = format!("#!/bin/sh\nprintf updated > \"{}\"\n", marker.display()).into_bytes();
        (bin_dir, data_dir, target_bin, marker, script)
    };

    // A harmless program (or tarball containing a tiny script on Linux) stands in for the release.
    let (asset_name, setup) = {
        #[cfg(windows)]
        {
            (
                "stepoff-windows-x86_64-setup.exe",
                std::fs::read(r"C:\Windows\System32\where.exe").unwrap(),
            )
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            (
                "stepoff-linux-x86_64.tar.gz",
                linux_tarball(&replacement_script),
            )
        }
        #[cfg(not(any(windows, all(target_os = "linux", target_arch = "x86_64"))))]
        {
            ("stepoff-windows-x86_64-setup.exe", b"setup".to_vec())
        }
    };

    let digest = Arc::new(Mutex::new("0".repeat(64)));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    // SAFETY: no other thread exists yet.
    unsafe {
        std::env::set_var("STEPOFF_UPDATES", format!("{address}/latest"));
        std::env::set_var("TEMP", temp.path());
        std::env::set_var("TMP", temp.path());
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            std::env::remove_var("APPIMAGE");
            std::env::set_var("STEPOFF_UPDATE_TARGET", &target_bin);
            std::env::set_var("XDG_BIN_HOME", &bin_dir);
            std::env::set_var("XDG_DATA_HOME", &data_dir);
        }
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
                        "name": asset_name,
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
    if cfg!(any(
        windows,
        all(target_os = "linux", target_arch = "x86_64")
    )) {
        wait_for(&mut app, "Skip");
        app.get_by_label("Skip").click();
        common::settle(&mut app);
        shot(&mut app, "update-offered");
        // The checksum does not fit: nothing is written or started.
        common::click(&mut app, "Update to 99.0.0");
        let damaged = "Stepoff was not updated: the installer was damaged on the way, try again";
        wait_for(&mut app, damaged);
        shot(&mut app, "update-damaged");
        #[cfg(windows)]
        {
            let file = temp
                .path()
                .join("stepoff-update/stepoff-windows-x86_64-setup.exe");
            assert!(!file.exists());
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            assert_eq!(std::fs::read(&target_bin).unwrap(), b"old-stepoff");
            assert!(!marker.exists());
        }
        drop(app);

        *digest.lock().unwrap() = format!("{:x}", Sha256::digest(&setup));
        app = start();
        wait_for(&mut app, "Update to 99.0.0");
        app.get_by_label("Update to 99.0.0").click();
        let begun = std::time::Instant::now();
        // Makes way for the installer or updated binary.
        while !app.output().viewport_output.values().any(|output| {
            let close = |command: &_| matches!(command, eframe::egui::ViewportCommand::Close);
            output.commands.iter().any(close)
        }) {
            assert!(begun.elapsed().as_secs() < 15, "did not close");
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.step();
        }
        #[cfg(windows)]
        {
            let file = temp
                .path()
                .join("stepoff-update/stepoff-windows-x86_64-setup.exe");
            assert_eq!(std::fs::read(file).unwrap(), setup);
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            assert_eq!(std::fs::read(&target_bin).unwrap(), replacement_script);
            let started = std::time::Instant::now();
            while !marker.exists() {
                assert!(
                    started.elapsed().as_secs() < 5,
                    "updated binary did not launch"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert_eq!(std::fs::read_to_string(&marker).unwrap(), "updated");
            let desktop =
                std::fs::read_to_string(data_dir.join("applications/stepoff.desktop")).unwrap();
            assert!(
                desktop.contains(&format!("Exec={}", target_bin.display())),
                "unexpected desktop entry: {desktop}"
            );
            assert_eq!(
                std::fs::read(data_dir.join("icons/hicolor/256x256/apps/stepoff.png")).unwrap(),
                b"png-fixture"
            );
        }
    }
    drop(app);

    std::fs::write(settings.join("launcher.toml"), "checkForUpdates = false\n").unwrap();
    let mut app = start();
    common::settle(&mut app);
    assert!(app.query_by_label("Update to 99.0.0").is_none());
}
