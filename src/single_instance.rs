//! Single-instance guard and lightweight loopback IPC so launching Stepoff a
//! second time focuses the existing window (and forwards any dropped/CLI file)
//! instead of racing on syncs or config writes.

use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const LOCK_FILE: &str = "instance.lock";
const ADDR_FILE: &str = "instance.addr";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(400);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceMessage {
    Focus,
    OpenFile(PathBuf),
}

pub enum Acquisition {
    Primary(PrimaryInstance),
    SecondarySent,
}

pub struct PrimaryInstance {
    _lock: File,
    addr_path: PathBuf,
    receiver: Receiver<InstanceMessage>,
}

impl PrimaryInstance {
    pub fn try_recv(&self) -> Option<InstanceMessage> {
        self.receiver.try_recv().ok()
    }
}

impl Drop for PrimaryInstance {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.addr_path);
    }
}

/// Attempts to become the primary Stepoff instance for the current config
/// directory. If another instance already holds the lock, forwards `message`
/// to it and returns `Acquisition::SecondarySent`.
pub fn acquire(message: InstanceMessage) -> Result<Acquisition, String> {
    let dir = crate::persistence::config_path(LOCK_FILE)?
        .parent()
        .ok_or_else(|| "invalid config directory".to_owned())?
        .to_path_buf();
    acquire_in(&dir, message)
}

pub fn acquire_in(dir: &Path, message: InstanceMessage) -> Result<Acquisition, String> {
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let lock_path = dir.join(LOCK_FILE);
    let addr_path = dir.join(ADDR_FILE);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|error| error.to_string())?;

    if fs2::FileExt::try_lock_exclusive(&lock).is_err() {
        let _ = forward_message(&addr_path, &message);
        return Ok(Acquisition::SecondarySent);
    }

    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|error| format!("instance ipc bind: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let token = generate_token();
    write_addr_file(&addr_path, port, &token)?;

    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            if reader.read_line(&mut line).is_ok()
                && let Some(msg) = parse_wire_line(line.trim_end_matches(['\r', '\n']), &token)
            {
                let _ = sender.send(msg);
                let mut writer = stream;
                let _ = writer.write_all(b"OK\n");
            }
        }
    });

    Ok(Acquisition::Primary(PrimaryInstance {
        _lock: lock,
        addr_path,
        receiver,
    }))
}

fn generate_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id();
    let ptr = &nanos as *const u128 as usize;
    format!("{nanos:032x}{pid:08x}{ptr:016x}")
}

fn write_addr_file(path: &Path, port: u16, token: &str) -> Result<(), String> {
    let payload = format!("{port} {token}\n");
    crate::persistence::atomic_write(path, payload.as_bytes())
        .map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn forward_message(addr_path: &Path, message: &InstanceMessage) -> Result<(), String> {
    let content = fs::read_to_string(addr_path).map_err(|error| error.to_string())?;
    let mut parts = content.trim().splitn(2, ' ');
    let port: u16 = parts
        .next()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| "invalid instance port".to_owned())?;
    let token = parts
        .next()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "missing instance token".to_owned())?;

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream =
        TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|error| error.to_string())?;
    let _ = stream.set_read_timeout(Some(CONNECT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONNECT_TIMEOUT));
    let wire = format_wire_line(token, message);
    stream
        .write_all(wire.as_bytes())
        .map_err(|error| error.to_string())?;
    let _ = stream.flush();
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    let _ = reader.read_line(&mut reply);
    Ok(())
}

fn format_wire_line(token: &str, message: &InstanceMessage) -> String {
    match message {
        InstanceMessage::Focus => format!("{token}\tFOCUS\n"),
        InstanceMessage::OpenFile(path) => format!("{token}\tOPEN\t{}\n", path.display()),
    }
}

fn parse_wire_line(line: &str, expected_token: &str) -> Option<InstanceMessage> {
    let (token, rest) = line.split_once('\t')?;
    if token != expected_token {
        return None;
    }
    if rest == "FOCUS" {
        return Some(InstanceMessage::Focus);
    }
    if let Some(path) = rest.strip_prefix("OPEN\t")
        && !path.is_empty()
    {
        return Some(InstanceMessage::OpenFile(PathBuf::from(path)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_instance_forwards_focus_and_file_to_primary() {
        let dir = tempfile::tempdir().unwrap();
        let Acquisition::Primary(primary) = acquire_in(dir.path(), InstanceMessage::Focus).unwrap()
        else {
            panic!("expected primary instance");
        };

        let second = acquire_in(
            dir.path(),
            InstanceMessage::OpenFile(PathBuf::from("/tmp/example-preset.html")),
        )
        .unwrap();
        assert!(matches!(second, Acquisition::SecondarySent));

        let received = primary
            .receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(
            received,
            InstanceMessage::OpenFile(PathBuf::from("/tmp/example-preset.html"))
        );

        let third = acquire_in(dir.path(), InstanceMessage::Focus).unwrap();
        assert!(matches!(third, Acquisition::SecondarySent));
        let received = primary
            .receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(received, InstanceMessage::Focus);
    }
}
