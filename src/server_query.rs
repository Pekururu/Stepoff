//! Asks a game server for its ping, players and mission (Steam's A2S_INFO).

use std::{
    net::{ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};

const REQUEST: &[u8] = b"\xff\xff\xff\xffTSource Engine Query\0";
const TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerStatus {
    pub ping: u32,
    pub players: u8,
    pub max_players: u8,
    pub mission: String,
    pub map: String,
}

/// `port` is the game port; Arma answers queries on the one after it.
pub fn query(address: &str, port: u16) -> Result<ServerStatus, String> {
    let port = port
        .checked_add(1)
        .ok_or_else(|| "the port is too high to query".to_owned())?;
    let target = (address, port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut found| found.next())
        .ok_or_else(|| "Address not found".to_owned())?;
    let local = if target.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let ask = || -> std::io::Result<Option<ServerStatus>> {
        let socket = UdpSocket::bind(local)?;
        socket.connect(target)?;
        socket.set_read_timeout(Some(TIMEOUT))?;
        let mut request = REQUEST.to_vec();
        let mut buffer = [0; 2048];
        // Most servers first hand out a number to repeat back.
        for _ in 0..3 {
            let sent = Instant::now();
            socket.send(&request)?;
            let size = socket.recv(&mut buffer)?;
            let ping = sent.elapsed().as_millis() as u32;
            match &buffer[..size] {
                [0xff, 0xff, 0xff, 0xff, b'A', challenge @ ..] if challenge.len() == 4 => {
                    request.truncate(REQUEST.len());
                    request.extend_from_slice(challenge);
                }
                [0xff, 0xff, 0xff, 0xff, b'I', info @ ..] => return Ok(parse(info, ping)),
                _ => return Ok(None),
            }
        }
        Ok(None)
    };
    // UDP loses packets, so silence gets a second try.
    match ask().or_else(|_| ask()) {
        Ok(Some(status)) => Ok(status),
        Ok(None) => Err("Unexpected reply".into()),
        Err(_) => Err("No reply".into()),
    }
}

/// Protocol byte, then name, map, folder and game as C strings, an app ID,
/// and the player counts. Arma puts the mission in `game`.
fn parse(info: &[u8], ping: u32) -> Option<ServerStatus> {
    let mut parts = info.get(1..)?.splitn(5, |byte| *byte == 0);
    let mut text = || Some(String::from_utf8_lossy(parts.next()?).trim().to_owned());
    let (_name, map, _folder, mission) = (text()?, text()?, text()?, text()?);
    let rest = parts.next()?;
    Some(ServerStatus {
        ping,
        players: *rest.get(2)?,
        max_players: *rest.get(3)?,
        mission,
        map,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_the_challenge_and_reads_the_players() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port() - 1;
        std::thread::spawn(move || {
            let mut buffer = [0; 64];
            let (size, from) = server.recv_from(&mut buffer).unwrap();
            assert_eq!(&buffer[..size], REQUEST);
            server.send_to(b"\xff\xff\xff\xffA1234", from).unwrap();
            let (size, from) = server.recv_from(&mut buffer).unwrap();
            assert!(buffer[..size].ends_with(b"\x001234"));
            let info = b"\xff\xff\xff\xffI\x11Unit\0Altis\0Arma3\0Op Dawn\0\0\0\x20\x40\0";
            server.send_to(info, from).unwrap();
        });
        let status = query("127.0.0.1", port).unwrap();
        assert_eq!((status.players, status.max_players), (32, 64));
        assert_eq!((&*status.mission, &*status.map), ("Op Dawn", "Altis"));
    }

    #[test]
    fn cut_off_replies_are_refused() {
        assert_eq!(parse(b"\x11Unit\0Altis\0Arma3\0Op\0\0\0\x20", 1), None);
        assert_eq!(parse(b"", 1), None);
    }
}
