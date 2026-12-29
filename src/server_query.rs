//! Asks a game server for its ping, players, mission (Steam's A2S_INFO), and
//! required mods/DLCs (Arma 3's ServerBrowserProtocol3 over A2S_RULES).

use std::{
    collections::{BTreeMap, HashSet},
    net::{ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};

use crate::sources::DiscoveredAddon;

const REQUEST: &[u8] = b"\xff\xff\xff\xffTSource Engine Query\0";
const RULES_REQUEST: &[u8] = b"\xff\xff\xff\xffV\xff\xff\xff\xff";
const PLAYER_REQUEST: &[u8] = b"\xff\xff\xff\xffU\xff\xff\xff\xff";
const TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq)]
pub struct ServerPlayer {
    pub name: String,
    pub score: i32,
    pub duration_secs: f32,
}

impl ServerPlayer {
    pub fn duration_label(&self) -> String {
        let secs = self.duration_secs.max(0.0) as u64;
        if secs < 60 {
            format!("{secs}s")
        } else if secs < 3600 {
            format!("{}m", secs / 60)
        } else {
            format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerStatus {
    pub ping: u32,
    pub players: u8,
    pub max_players: u8,
    pub mission: String,
    pub map: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerMod {
    pub name: String,
    pub steam_id: u64,
    pub dlc: bool,
}

impl ServerMod {
    /// Compact label for inline chips (e.g., `OCAP`, `Deformer`, `@ace`).
    pub fn short_name(&self) -> String {
        let trimmed = self.name.trim();
        if !trimmed.is_empty() {
            trimmed.to_owned()
        } else if self.dlc {
            format!("Creator DLC ({})", self.steam_id)
        } else if self.steam_id > 0 {
            format!("Workshop {}", self.steam_id)
        } else {
            "Unknown mod".into()
        }
    }

    /// Detailed label including Workshop ID / AppID when available.
    pub fn display_label(&self) -> String {
        let trimmed = self.name.trim();
        if !trimmed.is_empty() {
            if self.steam_id > 0 && !self.dlc {
                format!("{trimmed} (Workshop {})", self.steam_id)
            } else {
                trimmed.to_owned()
            }
        } else if self.dlc {
            format!("Creator DLC (AppID {})", self.steam_id)
        } else if self.steam_id > 0 {
            format!("Workshop Mod {}", self.steam_id)
        } else {
            "Unknown mod".into()
        }
    }

    /// Stable, human-readable identifier stored in a server's `ignoredMods` list.
    pub fn ignore_key(&self) -> String {
        self.short_name()
    }

    /// Returns `true` if this server mod matches any entry in `ignored_mods`.
    pub fn matches_ignored(&self, ignored_mods: &[String]) -> bool {
        if ignored_mods.is_empty() {
            return false;
        }
        let short = self.short_name();
        let display = self.display_label();
        let norm_name = normalize_mod_name(&self.name);
        let norm_short = normalize_mod_name(&short);
        ignored_mods.iter().any(|entry| {
            let entry = entry.trim();
            if entry.is_empty() {
                return false;
            }
            if entry.eq_ignore_ascii_case(&short) || entry.eq_ignore_ascii_case(&display) {
                return true;
            }
            let norm_entry = normalize_mod_name(entry);
            if !norm_entry.is_empty()
                && ((!norm_name.is_empty() && norm_entry == norm_name)
                    || (!norm_short.is_empty() && norm_entry == norm_short))
            {
                return true;
            }
            if self.steam_id > 0 {
                let id_str = self.steam_id.to_string();
                if entry == id_str
                    || entry.eq_ignore_ascii_case(&format!("workshop:{id_str}"))
                    || entry.eq_ignore_ascii_case(&format!("workshop {id_str}"))
                    || entry.eq_ignore_ascii_case(&format!("workshop mod {id_str}"))
                {
                    return true;
                }
            }
            false
        })
    }

    pub fn web_url(&self) -> Option<String> {
        if self.steam_id == 0 {
            return None;
        }
        if self.dlc {
            Some(format!(
                "https://store.steampowered.com/app/{}",
                self.steam_id
            ))
        } else {
            Some(format!(
                "https://steamcommunity.com/sharedfiles/filedetails/?id={}",
                self.steam_id
            ))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerRules {
    pub mods: Vec<ServerMod>,
    /// Set when the server reported overflow (`steamProtocolMaxDataSize` exceeded).
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompatibilityReport {
    pub matched_mods: usize,
    pub total_server_mods: usize,
    pub missing_mods: Vec<String>,
    pub missing_entries: Vec<ServerMod>,
    pub ignored_mods: Vec<String>,
    pub extra_mods: Vec<String>,
    pub server_mods: Vec<ServerMod>,
    pub pending_repo_updates: Vec<String>,
    pub truncated: bool,
    pub query_error: Option<String>,
}

impl CompatibilityReport {
    pub fn has_issues(&self) -> bool {
        !self.missing_mods.is_empty()
            || !self.extra_mods.is_empty()
            || !self.pending_repo_updates.is_empty()
    }

    pub fn summary(&self) -> String {
        if self.has_issues() {
            let mut parts = Vec::new();
            if !self.missing_mods.is_empty() {
                let count = self.missing_mods.len();
                parts.push(format!(
                    "Missing {} server {}",
                    count,
                    if count == 1 { "mod" } else { "mods" }
                ));
            }
            if !self.extra_mods.is_empty() {
                let count = self.extra_mods.len();
                parts.push(format!(
                    "{} extra {}",
                    count,
                    if count == 1 { "mod" } else { "mods" }
                ));
            }
            if !self.pending_repo_updates.is_empty() {
                let count = self.pending_repo_updates.len();
                parts.push(format!(
                    "{} pending repo {}",
                    count,
                    if count == 1 { "update" } else { "updates" }
                ));
            }
            return parts.join(" · ");
        }
        if let Some(error) = &self.query_error {
            return format!("Server mod check unavailable ({error})");
        }
        if self.total_server_mods == 0 {
            return "Compatible · vanilla server (no required mods reported)".into();
        }
        let ignored_count = self.ignored_mods.len();
        let required_mods = self.total_server_mods.saturating_sub(ignored_count);
        let ignored_note = if ignored_count > 0 {
            format!(" ({ignored_count} ignored)")
        } else {
            String::new()
        };
        let suffix = if self.truncated {
            " (server list truncated)"
        } else {
            ""
        };
        if required_mods == 0 && ignored_count > 0 {
            return format!(
                "Compatible · {ignored_count} ignored server {}{suffix}",
                if ignored_count == 1 { "mod" } else { "mods" }
            );
        }
        format!(
            "Compatible · {}/{} server mods matched{ignored_note}{suffix}",
            self.matched_mods, required_mods
        )
    }

    pub fn details_text(&self) -> String {
        let mut lines = Vec::new();
        if !self.missing_mods.is_empty() {
            lines.push(format!(
                "Missing server mods ({}):",
                self.missing_mods.len()
            ));
            for item in self.missing_mods.iter().take(12) {
                lines.push(format!("  • {item}"));
            }
            if self.missing_mods.len() > 12 {
                lines.push(format!("  • …and {} more", self.missing_mods.len() - 12));
            }
        }
        if !self.extra_mods.is_empty() {
            lines.push(format!(
                "Extra local mods not listed by server ({}):",
                self.extra_mods.len()
            ));
            for item in self.extra_mods.iter().take(12) {
                lines.push(format!("  • {item}"));
            }
            if self.extra_mods.len() > 12 {
                lines.push(format!("  • …and {} more", self.extra_mods.len() - 12));
            }
        }
        if !self.pending_repo_updates.is_empty() {
            lines.push(format!(
                "Pending repository updates ({}):",
                self.pending_repo_updates.len()
            ));
            for repo in &self.pending_repo_updates {
                lines.push(format!("  • {repo}"));
            }
        }
        if !self.ignored_mods.is_empty() {
            lines.push(format!(
                "Ignored server mods ({}):",
                self.ignored_mods.len()
            ));
            for item in self.ignored_mods.iter().take(12) {
                lines.push(format!("  • {item}"));
            }
            if self.ignored_mods.len() > 12 {
                lines.push(format!("  • …and {} more", self.ignored_mods.len() - 12));
            }
        }
        if self.truncated {
            lines.push(
                "Note: Server reported query overflow (steamProtocolMaxDataSize); mod list may be incomplete.".into(),
            );
        }
        if let Some(error) = &self.query_error {
            lines.push(format!("Server mod query note: {error}"));
        }
        lines.join("\n")
    }
}

/// `port` is the game port; Arma answers queries on the one after it.
pub fn query(address: &str, port: u16) -> Result<ServerStatus, String> {
    let target = query_socket_addr(address, port)?;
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

/// Queries Arma 3's `A2S_RULES` binary expansion to read the server's required
/// mod and Creator DLC list.
pub fn query_rules(address: &str, port: u16) -> Result<ServerRules, String> {
    let target = query_socket_addr(address, port)?;
    let local = if target.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let ask = || -> Result<ServerRules, String> {
        let socket = UdpSocket::bind(local).map_err(|_| "Could not open UDP socket".to_owned())?;
        socket
            .connect(target)
            .map_err(|_| "Could not connect to query port".to_owned())?;
        socket
            .set_read_timeout(Some(TIMEOUT))
            .map_err(|_| "Could not configure timeout".to_owned())?;

        let mut request = RULES_REQUEST.to_vec();
        let mut buffer = [0u8; 4096];
        for _ in 0..3 {
            socket
                .send(&request)
                .map_err(|_| "Failed to send query".to_owned())?;
            let size = socket
                .recv(&mut buffer)
                .map_err(|_| "No reply from server".to_owned())?;
            let packet = &buffer[..size];
            match packet {
                [0xff, 0xff, 0xff, 0xff, b'A', challenge @ ..] if challenge.len() == 4 => {
                    request.truncate(5);
                    request.extend_from_slice(challenge);
                }
                [0xff, 0xff, 0xff, 0xff, b'E', payload @ ..] => {
                    return parse_rules_payload(payload);
                }
                [0xfe, 0xff, 0xff, 0xff, ..] => {
                    let assembled = collect_split_packets(&socket, packet)?;
                    let Some(payload) = assembled.strip_prefix(b"\xff\xff\xff\xffE") else {
                        return Err("Unexpected split rules reply".into());
                    };
                    return parse_rules_payload(payload);
                }
                _ => return Err("Unexpected rules reply".into()),
            }
        }
        Err("Server challenge did not complete".into())
    };
    ask().or_else(|_| ask())
}

/// Queries Valve's `A2S_PLAYER` endpoint to list currently connected players
/// and their session durations.
pub fn query_players(address: &str, port: u16) -> Result<Vec<ServerPlayer>, String> {
    let target = query_socket_addr(address, port)?;
    let local = if target.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let ask = || -> Result<Vec<ServerPlayer>, String> {
        let socket = UdpSocket::bind(local).map_err(|_| "Could not open UDP socket".to_owned())?;
        socket
            .connect(target)
            .map_err(|_| "Could not connect to query port".to_owned())?;
        socket
            .set_read_timeout(Some(TIMEOUT))
            .map_err(|_| "Could not configure timeout".to_owned())?;

        let mut request = PLAYER_REQUEST.to_vec();
        let mut buffer = [0u8; 4096];
        for _ in 0..3 {
            socket
                .send(&request)
                .map_err(|_| "Failed to send player query".to_owned())?;
            let size = socket
                .recv(&mut buffer)
                .map_err(|_| "No reply from server".to_owned())?;
            match &buffer[..size] {
                [0xff, 0xff, 0xff, 0xff, b'A', challenge @ ..] if challenge.len() == 4 => {
                    request.truncate(5);
                    request.extend_from_slice(challenge);
                }
                [0xff, 0xff, 0xff, 0xff, b'D', payload @ ..] => {
                    return parse_players_payload(payload);
                }
                _ => return Err("Unexpected player list reply".into()),
            }
        }
        Err("Server challenge did not complete".into())
    };
    ask().or_else(|_| ask())
}

fn parse_players_payload(payload: &[u8]) -> Result<Vec<ServerPlayer>, String> {
    let Some(&count) = payload.first() else {
        return Err("Truncated player list".into());
    };
    let mut pos = 1usize;
    let mut players = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        if pos >= payload.len() {
            break;
        }
        // Index byte
        pos += 1;
        let Some(end) = payload[pos..].iter().position(|&b| b == 0) else {
            break;
        };
        let name = String::from_utf8_lossy(&payload[pos..pos + end])
            .trim()
            .to_owned();
        pos += end + 1;
        if pos + 8 > payload.len() {
            break;
        }
        let score = i32::from_le_bytes(payload[pos..pos + 4].try_into().unwrap());
        let duration_secs = f32::from_le_bytes(payload[pos + 4..pos + 8].try_into().unwrap());
        pos += 8;
        if !name.is_empty() {
            players.push(ServerPlayer {
                name,
                score,
                duration_secs,
            });
        }
    }
    players.sort_by(|a, b| {
        b.duration_secs
            .partial_cmp(&a.duration_secs)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(players)
}

/// Compares a server's `A2S_RULES` mod list against the active load order and
/// known pending repository updates.
pub fn compare_mods(
    rules: Result<&ServerRules, &str>,
    active_addons: &[&DiscoveredAddon],
    active_dlc_app_ids: &[u32],
    pending_repo_updates: Vec<String>,
) -> CompatibilityReport {
    compare_mods_with_ignored(
        rules,
        active_addons,
        active_dlc_app_ids,
        pending_repo_updates,
        &[],
    )
}

/// Compares a server's `A2S_RULES` mod list against the active load order,
/// skipping any missing server mods listed in `ignored_mods` (e.g. server-side
/// only or optional mods).
pub fn compare_mods_with_ignored(
    rules: Result<&ServerRules, &str>,
    active_addons: &[&DiscoveredAddon],
    active_dlc_app_ids: &[u32],
    pending_repo_updates: Vec<String>,
    ignored_mods: &[String],
) -> CompatibilityReport {
    let rules = match rules {
        Ok(rules) => rules,
        Err(error) => {
            return CompatibilityReport {
                pending_repo_updates,
                query_error: Some(error.to_owned()),
                ..CompatibilityReport::default()
            };
        }
    };

    let active_workshop_ids: HashSet<u64> = active_addons
        .iter()
        .filter_map(|addon| addon.workshop_id)
        .collect();
    let active_names: HashSet<String> = active_addons
        .iter()
        .flat_map(|addon| {
            [
                normalize_mod_name(&addon.name),
                normalize_mod_name(&addon.folder),
            ]
        })
        .filter(|name| !name.is_empty())
        .collect();
    let active_dlcs: HashSet<u32> = active_dlc_app_ids.iter().copied().collect();

    let server_workshop_ids: HashSet<u64> = rules
        .mods
        .iter()
        .filter(|m| !m.dlc && m.steam_id > 0)
        .map(|m| m.steam_id)
        .collect();
    let server_names: HashSet<String> = rules
        .mods
        .iter()
        .filter(|m| !m.dlc)
        .map(|m| normalize_mod_name(&m.name))
        .filter(|name| !name.is_empty())
        .collect();

    let mut matched = 0usize;
    let mut missing = Vec::new();
    let mut missing_entries = Vec::new();
    let mut ignored = Vec::new();
    for server_mod in &rules.mods {
        let present = if server_mod.dlc {
            u32::try_from(server_mod.steam_id).is_ok_and(|app_id| active_dlcs.contains(&app_id))
        } else {
            let by_id =
                server_mod.steam_id > 0 && active_workshop_ids.contains(&server_mod.steam_id);
            let normalized = normalize_mod_name(&server_mod.name);
            let by_name = !normalized.is_empty() && active_names.contains(&normalized);
            by_id || by_name
        };
        if present {
            matched += 1;
        } else if server_mod.matches_ignored(ignored_mods) {
            ignored.push(server_mod.short_name());
        } else {
            missing.push(server_mod.display_label());
            missing_entries.push(server_mod.clone());
        }
    }

    // Only flag extra client mods when the server returned a complete mod list.
    let mut extra_mods = Vec::new();
    if !rules.truncated && !rules.mods.is_empty() {
        for addon in active_addons {
            let by_id = addon
                .workshop_id
                .is_some_and(|id| server_workshop_ids.contains(&id));
            let by_name = server_names.contains(&normalize_mod_name(&addon.name))
                || server_names.contains(&normalize_mod_name(&addon.folder));
            if !by_id && !by_name {
                let label = if addon.folder.starts_with('@') {
                    addon.folder.clone()
                } else {
                    addon.name.clone()
                };
                extra_mods.push(label);
            }
        }
    }

    CompatibilityReport {
        matched_mods: matched,
        total_server_mods: rules.mods.len(),
        missing_mods: missing,
        missing_entries,
        ignored_mods: ignored,
        extra_mods,
        server_mods: rules.mods.clone(),
        pending_repo_updates,
        truncated: rules.truncated,
        query_error: None,
    }
}

pub(crate) fn normalize_mod_name(value: &str) -> String {
    value.trim().trim_start_matches('@').to_ascii_lowercase()
}

fn query_socket_addr(address: &str, port: u16) -> Result<std::net::SocketAddr, String> {
    let port = port
        .checked_add(1)
        .ok_or_else(|| "the port is too high to query".to_owned())?;
    (address, port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut found| found.next())
        .ok_or_else(|| "Address not found".to_owned())
}

fn parse_split_header(pkt: &[u8]) -> Result<(i32, u8, u8, &[u8]), String> {
    if pkt.len() < 12 || &pkt[..4] != b"\xfe\xff\xff\xff" {
        return Err("Malformed split packet".into());
    }
    let id = i32::from_le_bytes(pkt[4..8].try_into().unwrap());
    if id < 0 {
        return Err("Compressed split packets are not supported".into());
    }
    let total = pkt[8];
    let index = pkt[9];
    // Source Engine split header includes 2-byte max packet size at bytes 10..12.
    Ok((id, total, index, &pkt[12..]))
}

fn collect_split_packets(socket: &UdpSocket, first: &[u8]) -> Result<Vec<u8>, String> {
    let mut parts: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
    let (expected_id, total, idx, slice) = parse_split_header(first)?;
    if total == 0 || total > 32 {
        return Err("Invalid split packet count".into());
    }
    parts.insert(idx, slice.to_vec());

    let mut buf = [0u8; 4096];
    while parts.len() < usize::from(total) {
        let size = socket
            .recv(&mut buf)
            .map_err(|_| "Incomplete split rules reply".to_owned())?;
        let (id, pkt_total, pkt_idx, pkt_slice) = parse_split_header(&buf[..size])?;
        if id != expected_id || pkt_total != total {
            continue;
        }
        parts.insert(pkt_idx, pkt_slice.to_vec());
    }

    let mut combined = Vec::new();
    for index in 0..total {
        let Some(chunk) = parts.get(&index) else {
            return Err("Missing split packet chunk".into());
        };
        combined.extend_from_slice(chunk);
    }
    Ok(combined)
}

/// Decodes `S2A_RULES` body (`u16 count` + null-terminated key/value pairs) into
/// Arma 3's `ServerBrowserProtocol3` binary stream and parses its mod list.
fn parse_rules_payload(payload: &[u8]) -> Result<ServerRules, String> {
    if payload.len() < 2 {
        return Err("Truncated rules response".into());
    }
    let count = usize::from(u16::from_le_bytes([payload[0], payload[1]]));
    let mut cursor = &payload[2..];
    let mut chunks: BTreeMap<u8, &[u8]> = BTreeMap::new();
    let mut expected_total: Option<u8> = None;

    for _ in 0..count {
        let Some(key_end) = cursor.iter().position(|&b| b == 0) else {
            break;
        };
        let key = &cursor[..key_end];
        cursor = &cursor[key_end + 1..];
        let Some(val_end) = cursor.iter().position(|&b| b == 0) else {
            break;
        };
        let val = &cursor[..val_end];
        cursor = &cursor[val_end + 1..];

        // Arma 3 smuggles binary data in 2-byte keys: `[chunk_index (1..=total), total]`.
        if key.len() == 2 && key[0] >= 1 && key[1] >= key[0] {
            if let Some(total) = expected_total
                && total != key[1]
            {
                continue;
            }
            expected_total = Some(key[1]);
            chunks.insert(key[0], val);
        }
    }

    let total =
        expected_total.ok_or_else(|| "Server did not advertise Arma 3 mod rules".to_owned())?;
    let mut escaped = Vec::new();
    for index in 1..=total {
        let Some(chunk) = chunks.get(&index) else {
            return Err("Incomplete Arma 3 mod rules chunks".into());
        };
        escaped.extend_from_slice(chunk);
    }

    let raw = unescape_arma3_rules(&escaped)?;
    parse_arma3_binary_rules(&raw)
}

fn unescape_arma3_rules(input: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == 0x01 {
            let Some(&next) = input.get(i + 1) else {
                return Err("Incomplete escape sequence in server rules".into());
            };
            match next {
                0x01 => out.push(0x01),
                0x02 => out.push(0x00),
                0x03 => out.push(0xFF),
                _ => return Err("Unknown escape sequence in server rules".into()),
            }
            i += 2;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    Ok(out)
}

fn parse_arma3_binary_rules(data: &[u8]) -> Result<ServerRules, String> {
    let mut pos = 0usize;
    let take_u8 = |pos: &mut usize| -> Option<u8> {
        let value = *data.get(*pos)?;
        *pos += 1;
        Some(value)
    };
    let take_u16 = |pos: &mut usize| -> Option<u16> {
        let bytes = data.get(*pos..*pos + 2)?;
        *pos += 2;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    };
    let take_bytes = |pos: &mut usize, len: usize| -> Option<&[u8]> {
        let bytes = data.get(*pos..*pos + len)?;
        *pos += len;
        Some(bytes)
    };

    let version = take_u8(&mut pos).ok_or("Truncated Arma 3 rules header")?;
    if version != 2 && version != 3 {
        return Err(format!("Unsupported Arma 3 rules version {version}"));
    }
    let overflow = take_u8(&mut pos).ok_or("Truncated Arma 3 rules overflow flags")?;
    let dlc_flags = take_u16(&mut pos).ok_or("Truncated Arma 3 DLC flags")?;
    if version == 3 {
        let _difficulty = take_u16(&mut pos).ok_or("Truncated Arma 3 difficulty")?;
    }
    let dlc_hash_bytes = (dlc_flags.count_ones() as usize) * 4;
    let _dlc_hashes = take_bytes(&mut pos, dlc_hash_bytes).ok_or("Truncated Arma 3 DLC hashes")?;

    let mod_count = usize::from(take_u8(&mut pos).ok_or("Truncated Arma 3 mod count")?);
    let mut mods = Vec::with_capacity(mod_count);
    for _ in 0..mod_count {
        let _hash = take_bytes(&mut pos, 4).ok_or("Truncated mod hash")?;
        let length_byte = take_u8(&mut pos).ok_or("Truncated mod flags")?;
        let dlc = (length_byte & 0x10) != 0;
        let id_len = usize::from(length_byte & 0x0F);
        if !(1..=8).contains(&id_len) {
            return Err("Invalid mod Steam ID length".into());
        }
        let id_bytes = take_bytes(&mut pos, id_len).ok_or("Truncated mod Steam ID")?;
        let mut padded = [0u8; 8];
        padded[..id_len].copy_from_slice(id_bytes);
        let steam_id = u64::from_le_bytes(padded);
        let name_len = usize::from(take_u8(&mut pos).ok_or("Truncated mod name length")?);
        let name_bytes = take_bytes(&mut pos, name_len).ok_or("Truncated mod name")?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        mods.push(ServerMod {
            name,
            steam_id,
            dlc,
        });
    }

    Ok(ServerRules {
        mods,
        truncated: overflow != 0,
    })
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
    use crate::sources::SourceKind;

    fn escape_rules(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &b in raw {
            match b {
                0x01 => out.extend_from_slice(&[0x01, 0x01]),
                0x00 => out.extend_from_slice(&[0x01, 0x02]),
                0xFF => out.extend_from_slice(&[0x01, 0x03]),
                other => out.push(other),
            }
        }
        out
    }

    fn build_arma3_rules_blob(overflow: u8, mods: &[(&str, u64, bool)]) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.push(3); // protocol v3
        raw.push(overflow);
        raw.extend_from_slice(&0u16.to_le_bytes()); // dlc_flags
        raw.extend_from_slice(&0u16.to_le_bytes()); // difficulty
        raw.push(mods.len() as u8);
        for &(name, steam_id, dlc) in mods {
            raw.extend_from_slice(&0x1234_5678u32.to_le_bytes());
            let flag = if dlc { 0x10 } else { 0x00 };
            raw.push(flag | 4); // 4-byte steam_id
            raw.extend_from_slice(&(steam_id as u32).to_le_bytes());
            raw.push(name.len() as u8);
            raw.extend_from_slice(name.as_bytes());
        }
        raw.push(0); // 0 signatures
        raw
    }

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
    fn queries_arma3_a2s_rules_and_compares_mods_and_dlcs() {
        let blob = build_arma3_rules_blob(
            1, // overflow set -> truncated = true
            &[
                ("CBA_A3", 450_814_997, false),
                ("@ace", 463_939_057, false),
                ("Global Mobilization", 1_042_220, true),
                ("Custom Unit Mod", 0, false),
            ],
        );
        let escaped = escape_rules(&blob);
        let mid = escaped.len() / 2;

        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port() - 1;
        std::thread::spawn(move || {
            let mut buffer = [0; 64];
            let (size, from) = server.recv_from(&mut buffer).unwrap();
            assert_eq!(&buffer[..size], RULES_REQUEST);
            server.send_to(b"\xff\xff\xff\xffA9876", from).unwrap();
            let (size, from) = server.recv_from(&mut buffer).unwrap();
            assert_eq!(&buffer[..size], b"\xff\xff\xff\xffV9876");

            // Send 2 chunks out of order (chunk 2/2 then 1/2).
            let mut reply = Vec::new();
            reply.extend_from_slice(b"\xff\xff\xff\xffE");
            reply.extend_from_slice(&2u16.to_le_bytes());
            reply.extend_from_slice(&[2, 2, 0]);
            reply.extend_from_slice(&escaped[mid..]);
            reply.push(0);
            reply.extend_from_slice(&[1, 2, 0]);
            reply.extend_from_slice(&escaped[..mid]);
            reply.push(0);
            server.send_to(&reply, from).unwrap();
        });

        let rules = query_rules("127.0.0.1", port).unwrap();
        assert!(rules.truncated);
        assert_eq!(rules.mods.len(), 4);
        assert_eq!(rules.mods[0].steam_id, 450_814_997);
        assert!(rules.mods[2].dlc);

        let cba = DiscoveredAddon {
            id: "path:/mods/450814997".into(),
            name: "Community Base Addons".into(),
            folder: "450814997".into(),
            subfolder: String::new(),
            path: "/mods/450814997".into(),
            source_kind: SourceKind::Workshop,
            source_id: "ws".into(),
            workshop_id: Some(450_814_997),
            is_repository: false,
        };
        let unit = DiscoveredAddon {
            id: "path:/mods/@Custom Unit Mod".into(),
            name: "Custom Unit Mod".into(),
            folder: "@Custom Unit Mod".into(),
            subfolder: String::new(),
            path: "/mods/@Custom Unit Mod".into(),
            source_kind: SourceKind::Custom,
            source_id: "repo".into(),
            workshop_id: None,
            is_repository: true,
        };

        let report = compare_mods(
            Ok(&rules),
            &[&cba, &unit],
            &[1_042_220],
            vec!["Unit Repo".into()],
        );
        assert_eq!(report.matched_mods, 3);
        assert_eq!(report.total_server_mods, 4);
        assert_eq!(report.missing_mods, vec!["@ace (Workshop 463939057)"]);
        assert_eq!(report.pending_repo_updates, vec!["Unit Repo"]);
        assert!(report.has_issues());
    }

    #[test]
    fn cut_off_replies_are_refused() {
        assert_eq!(parse(b"\x11Unit\0Altis\0Arma3\0Op\0\0\0\x20", 1), None);
        assert_eq!(parse(b"", 1), None);
    }

    #[test]
    fn queries_a2s_player_list_and_flags_extra_client_mods() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port() - 1;
        std::thread::spawn(move || {
            let mut buffer = [0; 64];
            let (size, from) = server.recv_from(&mut buffer).unwrap();
            assert_eq!(&buffer[..size], PLAYER_REQUEST);
            server.send_to(b"\xff\xff\xff\xffA4321", from).unwrap();
            let (size, from) = server.recv_from(&mut buffer).unwrap();
            assert_eq!(&buffer[..size], b"\xff\xff\xff\xffU4321");

            let mut reply = Vec::new();
            reply.extend_from_slice(b"\xff\xff\xff\xffD");
            reply.push(2); // 2 players
            reply.push(0);
            reply.extend_from_slice(b"Bravo\0");
            reply.extend_from_slice(&5i32.to_le_bytes());
            reply.extend_from_slice(&120.0f32.to_le_bytes());
            reply.push(1);
            reply.extend_from_slice(b"Alpha\0");
            reply.extend_from_slice(&12i32.to_le_bytes());
            reply.extend_from_slice(&4200.0f32.to_le_bytes());
            server.send_to(&reply, from).unwrap();
        });

        let players = query_players("127.0.0.1", port).unwrap();
        assert_eq!(players.len(), 2);
        assert_eq!(players[0].name, "Alpha");
        assert_eq!(players[0].duration_label(), "1h 10m");
        assert_eq!(players[1].name, "Bravo");
        assert_eq!(players[1].duration_label(), "2m");

        // Complete (non-truncated) server rules should flag extra local mods.
        let rules = ServerRules {
            mods: vec![ServerMod {
                name: "CBA_A3".into(),
                steam_id: 450_814_997,
                dlc: false,
            }],
            truncated: false,
        };
        let cba = DiscoveredAddon {
            id: "path:/mods/@CBA_A3".into(),
            name: "CBA_A3".into(),
            folder: "@CBA_A3".into(),
            subfolder: String::new(),
            path: "/mods/@CBA_A3".into(),
            source_kind: SourceKind::Custom,
            source_id: "s".into(),
            workshop_id: Some(450_814_997),
            is_repository: false,
        };
        let dev = DiscoveredAddon {
            id: "path:/mods/@LocalDev".into(),
            name: "Local Dev".into(),
            folder: "@LocalDev".into(),
            subfolder: String::new(),
            path: "/mods/@LocalDev".into(),
            source_kind: SourceKind::Custom,
            source_id: "s".into(),
            workshop_id: None,
            is_repository: false,
        };
        let report = compare_mods(Ok(&rules), &[&cba, &dev], &[], Vec::new());
        assert_eq!(report.extra_mods, vec!["@LocalDev"]);
        assert!(report.has_issues());
    }

    #[test]
    fn ignored_server_mods_return_clean_compatible_report() {
        let rules = ServerRules {
            mods: vec![
                ServerMod {
                    name: "CBA_A3".into(),
                    steam_id: 450_814_997,
                    dlc: false,
                },
                ServerMod {
                    name: "OCAP".into(),
                    steam_id: 0,
                    dlc: false,
                },
                ServerMod {
                    name: "@Deformer".into(),
                    steam_id: 2_822_758_266,
                    dlc: false,
                },
            ],
            truncated: false,
        };
        let cba = DiscoveredAddon {
            id: "path:/mods/@CBA_A3".into(),
            name: "CBA_A3".into(),
            folder: "@CBA_A3".into(),
            subfolder: String::new(),
            path: "/mods/@CBA_A3".into(),
            source_kind: SourceKind::Custom,
            source_id: "s".into(),
            workshop_id: Some(450_814_997),
            is_repository: false,
        };

        // Ignoring only OCAP leaves Deformer missing.
        let partial =
            compare_mods_with_ignored(Ok(&rules), &[&cba], &[], Vec::new(), &["ocap".into()]);
        assert_eq!(partial.missing_entries.len(), 1);
        assert_eq!(partial.missing_entries[0].short_name(), "@Deformer");
        assert_eq!(partial.ignored_mods, vec!["OCAP"]);
        assert!(partial.has_issues());
        assert_eq!(partial.summary(), "Missing 1 server mod");

        // Ignoring both (case/prefix insensitive) returns a clean compatible state.
        let clean = compare_mods_with_ignored(
            Ok(&rules),
            &[&cba],
            &[],
            Vec::new(),
            &["OCAP".into(), "deformer".into()],
        );
        assert!(!clean.has_issues());
        assert!(clean.missing_entries.is_empty());
        assert_eq!(clean.ignored_mods, vec!["OCAP", "@Deformer"]);
        assert_eq!(
            clean.summary(),
            "Compatible · 1/1 server mods matched (2 ignored)"
        );
        assert!(clean.details_text().contains("Ignored server mods (2):"));
    }
}
