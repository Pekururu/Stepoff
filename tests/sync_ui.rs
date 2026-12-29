//! Adds, checks and downloads an arma3sync repository through the UI, served
//! from the protocol fixtures by local HTTP and FTP servers.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
};

use common::{click, settle, shot, wait_for};
use egui_kittest::kittest::Queryable;

/// Accepts connections until the test process ends.
fn serve(handle: impl Fn(TcpStream) + Clone + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let handle = handle.clone();
            std::thread::spawn(move || handle(stream));
        }
    });
    port
}

fn file(path: &str) -> Option<&'static [u8]> {
    Some(match path.trim_start_matches('/') {
        ".a3s/sync" => include_bytes!("fixtures/sync.gz"),
        ".a3s/serverinfo" => include_bytes!("fixtures/serverinfo.gz"),
        ".a3s/events" => include_bytes!("fixtures/events.gz"),
        "collection/@Alpha/addons/example.pbo" => b"fixture data",
        "@Bravo/file.pbo" => b"bravo",
        "collection/@Alpha/empty.txt" => b"",
        _ => return None,
    })
}

/// Whether the server lost a file that is on its list.
static GONE: AtomicBool = AtomicBool::new(false);
static DROPPED: AtomicBool = AtomicBool::new(false);

fn ftp(mut control: TcpStream) {
    let mut reader = BufReader::new(control.try_clone().unwrap());
    let mut passive = None;
    control.write_all(b"220 Fixture\r\n").unwrap();
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let (command, argument) = line
            .trim_end()
            .split_once(' ')
            .unwrap_or((line.trim_end(), ""));
        let reply = match command {
            "USER" => "230 Logged in\r\n".to_owned(),
            "TYPE" => "200 Binary\r\n".to_owned(),
            "EPSV" | "PASV" => {
                let data = TcpListener::bind("127.0.0.1:0").unwrap();
                let port = data.local_addr().unwrap().port();
                passive = Some(data);
                if command == "EPSV" {
                    format!("229 Extended (|||{port}|)\r\n")
                } else {
                    format!("227 Passive (127,0,0,1,{},{})\r\n", port / 256, port % 256)
                }
            }
            "RETR" => match file(argument)
                .filter(|_| !(argument.ends_with("file.pbo") && GONE.load(Ordering::SeqCst)))
            {
                Some(contents) => {
                    control.write_all(b"150 Opening\r\n").unwrap();
                    let (mut data, _) = passive.take().unwrap().accept().unwrap();
                    if argument.ends_with("example.pbo") && !DROPPED.swap(true, Ordering::SeqCst) {
                        // The first try breaks off halfway.
                        let _ = data.write_all(&contents[..5]);
                    } else if argument.ends_with("file.pbo") {
                        for byte in contents {
                            std::thread::sleep(std::time::Duration::from_millis(600));
                            let _ = data.write_all(&[*byte]);
                        }
                    } else {
                        let _ = data.write_all(contents);
                    }
                    "226 Complete\r\n".to_owned()
                }
                None => "550 No such file\r\n".to_owned(),
            },
            "QUIT" => return,
            _ => "500 Unsupported\r\n".to_owned(),
        };
        if control.write_all(reply.as_bytes()).is_err() {
            return;
        }
        line.clear();
    }
}

/// The fixture autoconfig, pointed at the local FTP server.
fn autoconfig(port: u16) -> Vec<u8> {
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(&include_bytes!("fixtures/autoconfig.gz")[..])
        .read_to_end(&mut data)
        .unwrap();
    let java_string = |text: &str| {
        let mut bytes = vec![0x74];
        bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
        bytes
    };
    for (old, new) in [
        ("repo.example.test", "127.0.0.1".to_owned()),
        ("21", port.to_string()),
    ] {
        let old = java_string(old);
        let start = data
            .windows(old.len())
            .position(|part| part == old)
            .unwrap();
        data.splice(start..start + old.len(), java_string(&new));
    }
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&data).unwrap();
    gzip.finish().unwrap()
}

#[test]
fn repository_is_added_checked_and_downloaded() {
    let temp = tempfile::tempdir().unwrap();
    let settings = common::isolate(temp.path()).join("stepoff");
    // The Arma 3 folder is where mods go by default.
    let target = temp.path().join("Arma 3");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(&settings).unwrap();
    fs::write(target.join("arma3_x64.exe"), "").unwrap();
    fs::write(
        settings.join("launcher.toml"),
        format!("gameDirectory = {:?}\n", target.display().to_string()),
    )
    .unwrap();
    let body = autoconfig(serve(ftp));
    let http = serve(move |mut stream| {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 2 {
            line.clear();
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    });

    let mut harness = common::start();
    click(&mut harness, "Skip");
    click(&mut harness, "Repositories");
    click(&mut harness, "Add Repo");
    click(&mut harness, "Repository URL");
    harness
        .get_by_label("Repository URL")
        .type_text(&format!("http://127.0.0.1:{http}/autoconfig"));
    settle(&mut harness);
    assert_eq!(
        harness.get_by_label("Download folder").value(),
        Some(target.display().to_string())
    );
    shot(&mut harness, "repository-dialog");
    click(&mut harness, "Add");
    wait_for(&mut harness, "Check for Updates");

    click(&mut harness, "Check for Updates");
    let download = "Download Update (17 B)";
    wait_for(&mut harness, download);
    shot(&mut harness, "repository-update");
    assert!(!target.join("@Bravo").exists(), "a check must not download");

    // The second published modset, Unit, becomes an addon group,
    // here before its addons are downloaded.
    click(&mut harness, "Addons");
    click(&mut harness, "Modsets");
    shot(&mut harness, "modsets");
    harness.get_all_by_label("Apply").nth(1).unwrap().click();
    settle(&mut harness);
    click(&mut harness, "Close");
    let groups = stepoff::addon_groups::list().unwrap();
    let unit = groups.iter().find(|group| group.name == "Unit").unwrap();
    assert_eq!(unit.addon_ids.len(), 3);
    assert_eq!(unit.addon_ids[2], "dlc:gm");
    click(&mut harness, "Repositories");

    // Something the unit removed from its mod long ago, and a file of the
    // player in a folder where the unit allows that.
    fs::create_dir_all(target.join("@Bravo")).unwrap();
    fs::write(target.join("@Bravo/old.pbo"), "old").unwrap();
    let own = target.join("collection/@Alpha/addons/own.pbo");
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&own, "own").unwrap();

    GONE.store(true, Ordering::SeqCst);
    click(&mut harness, download);
    let outdated = "Synthetic repository: the file list is out of date; \
                    ask its admin to rebuild it (@Bravo/file.pbo)";
    wait_for(&mut harness, outdated);
    shot(&mut harness, "repository-outdated");
    GONE.store(false, Ordering::SeqCst);
    wait_for(&mut harness, download);
    let old = target.join("@Bravo/old.pbo");
    assert!(old.exists(), "a failed update must not delete anything");
    click(&mut harness, download);
    wait_for(&mut harness, "Download speed");
    for _ in 0..4 {
        settle(&mut harness);
    }
    shot(&mut harness, "repository-downloading");
    // After the download the app checks again and finds nothing left to do.
    wait_for(&mut harness, "Check for Updates");
    shot(&mut harness, "repository-synced");
    assert_eq!(fs::read(target.join("@Bravo/file.pbo")).unwrap(), b"bravo");
    assert_eq!(
        fs::read(target.join("collection/@Alpha/addons/example.pbo")).unwrap(),
        b"fixture data"
    );

    assert!(DROPPED.load(Ordering::SeqCst), "the retry was not tested");
    assert!(!old.exists(), "the update deletes leftover files");
    assert!(harness.query_by_label("Leftover Files (1)").is_none());

    // Without anything to download, they can be deleted by hand.
    fs::write(&old, "old").unwrap();
    click(&mut harness, "Check for Updates");
    wait_for(&mut harness, "Leftover Files (1)");
    click(&mut harness, "Leftover Files (1)");
    shot(&mut harness, "repository-leftovers");
    click(&mut harness, "Delete All");
    wait_for(&mut harness, "Check for Updates");
    assert!(!old.exists());
    assert_eq!(fs::read(&own).unwrap(), b"own");
    assert!(target.join("@Bravo/file.pbo").exists());
    assert!(harness.query_by_label("Leftover Files (1)").is_none());

    // So does the server it publishes.
    click(&mut harness, "Online");
    click(&mut harness, "Add 1 from Repos");
    let servers = stepoff::launcher_options::view().unwrap().settings.servers;
    assert_eq!(servers[0].name, "Unit Server");
    assert!(harness.query_by_label("Add 1 from Repos").is_none());
    shot(&mut harness, "online-from-repo");

    // The group found its addons, one of them in the repository's subfolder.
    let groups = stepoff::addon_groups::list().unwrap();
    let unit = groups.iter().find(|group| group.name == "Unit").unwrap();
    let catalog = stepoff::sources::catalog().unwrap();
    for id in &unit.addon_ids[..2] {
        assert!(catalog.iter().any(|addon| addon.id == *id), "{id} unknown");
    }
    click(&mut harness, "Addons");
    shot(&mut harness, "addons-synced");
}
