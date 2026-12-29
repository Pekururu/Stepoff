//! Swifty repository support: `repo.json`, modern JSON and legacy text
//! `mod.srf` manifests, part-MD5 verification, and HTTP Range delta patching.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use md5::{Digest as Md5Digest, Md5};
use serde::{Deserialize, Deserializer};
use url::Url;

use super::{
    ManifestEntry, RepositoryEndpoint, RepositoryError, SyncControl, SyncManifest,
    TransferEndpoint, TransferProtocol, local_error,
    transport::{fetch_http_bytes, http_client, http_request, stream_exact},
};
use crate::model::{ManifestSummary, PublishedModset, PublishedServer, RepositoryInfo};
use crate::repository::filesystem::Directory;

/// Files smaller than this are cheaper to fetch in one GET than Range-patch.
const MIN_DELTA_SIZE: u64 = 64 * 1024;
/// Bound concurrent `mod.srf` fetches while inspecting a repository.
const MAX_PARALLEL_SRF: usize = 8;
/// Cap how many PBO header entries we will scan when matching local parts.
const MAX_PBO_ENTRIES: usize = 200_000;

/// One contiguous byte slice described by a Swifty `mod.srf` file entry.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct SwiftyPart {
    pub(super) start: u64,
    pub(super) length: u64,
    /// Uppercase 32-char MD5 hex of the raw bytes in `[start .. start + length)`.
    pub(super) checksum: String,
}

#[derive(Clone, Debug)]
pub(super) struct SwiftyRepo {
    pub(super) required_mods: Vec<SwiftyModEntry>,
    pub(super) optional_mods: Vec<SwiftyModEntry>,
}

#[derive(Clone, Debug)]
pub(super) struct SwiftyModEntry {
    /// Safe relative path from repo root (e.g. `@ace` or `optionals/@jsrs`).
    pub(super) remote_root: PathBuf,
    /// Leaf addon folder name (e.g. `@ace`, `@jsrs`).
    pub(super) addon_name: String,
}

#[derive(Deserialize)]
struct RawRepoJson {
    #[serde(default, alias = "repoName", alias = "RepoName")]
    repo_name: String,
    #[serde(default, alias = "requiredMods", alias = "RequiredMods")]
    required_mods: Vec<RawModRef>,
    #[serde(default, alias = "optionalMods", alias = "OptionalMods")]
    optional_mods: Vec<RawModRef>,
    #[serde(default, alias = "servers", alias = "Servers")]
    servers: Vec<RawServer>,
    #[serde(
        default,
        alias = "repoBasicAuthentication",
        alias = "RepoBasicAuthentication"
    )]
    repo_basic_authentication: Option<RawBasicAuth>,
}

#[derive(Deserialize)]
struct RawModRef {
    #[serde(alias = "modName", alias = "ModName")]
    mod_name: String,
}

#[derive(Deserialize)]
struct RawBasicAuth {
    #[serde(default, alias = "username", alias = "Username")]
    username: String,
    #[serde(default, alias = "password", alias = "Password")]
    password: String,
}

#[derive(Deserialize)]
struct RawServer {
    #[serde(default, alias = "name", alias = "Name")]
    name: String,
    #[serde(default, alias = "address", alias = "Address")]
    address: String,
    #[serde(
        default,
        alias = "port",
        alias = "Port",
        deserialize_with = "deserialize_port"
    )]
    port: Option<u16>,
    #[serde(default, alias = "password", alias = "Password")]
    password: String,
}

fn deserialize_port<'de, D>(deserializer: D) -> Result<Option<u16>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum PortValue {
        Num(u64),
        Str(String),
        Null,
    }
    match Option::<PortValue>::deserialize(deserializer)? {
        None | Some(PortValue::Null) => Ok(None),
        Some(PortValue::Num(value)) => Ok(u16::try_from(value).ok().filter(|p| *p > 0)),
        Some(PortValue::Str(text)) => Ok(text.trim().parse::<u16>().ok().filter(|p| *p > 0)),
    }
}

#[derive(Deserialize)]
struct RawModSrf {
    #[serde(default, alias = "Name", alias = "name")]
    name: String,
    #[serde(default, alias = "Files", alias = "files")]
    files: Vec<RawFileSrf>,
}

#[derive(Deserialize)]
struct RawFileSrf {
    #[serde(alias = "Path", alias = "path")]
    path: String,
    #[serde(alias = "Length", alias = "length")]
    length: u64,
    #[serde(default, alias = "Checksum", alias = "checksum")]
    checksum: String,
    #[serde(default, alias = "Parts", alias = "parts")]
    parts: Vec<RawPartSrf>,
}

#[derive(Deserialize)]
struct RawPartSrf {
    #[serde(alias = "Length", alias = "length")]
    length: u64,
    #[serde(alias = "Start", alias = "start")]
    start: u64,
    #[serde(alias = "Checksum", alias = "checksum")]
    checksum: String,
}

/// Returns `true` when `bytes` (ignoring optional UTF-8 BOM and leading
/// whitespace) looks like a JSON object (Swifty `repo.json`).
pub(super) fn looks_like_json(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    bytes
        .iter()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_some_and(|byte| *byte == b'{')
}

/// Normalizes a user-supplied Swifty URL into its canonical `repo.json` URL and
/// base repository directory URL.
pub(super) fn repo_base_url(parsed: &Url) -> Url {
    let mut base = parsed.clone();
    base.set_query(None);
    base.set_fragment(None);
    let trimmed = base.path().trim_end_matches('/');
    let stripped = trimmed
        .strip_suffix("/repo.json")
        .or_else(|| trimmed.strip_suffix("/REPO.JSON"))
        .unwrap_or(trimmed)
        .to_owned();
    base.set_path(&stripped);
    base
}

pub(super) fn decode_repo_json(
    bytes: &[u8],
    resolved_url: &Url,
    original_source_url: &str,
) -> Result<RepositoryEndpoint, RepositoryError> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        RepositoryError::Unsupported(format!("invalid UTF-8 in repo.json: {error}"))
    })?;
    let text = text.trim_start_matches('\u{feff}');
    let raw: RawRepoJson = serde_json::from_str(text).map_err(|error| {
        RepositoryError::Unsupported(format!("invalid Swifty repo.json: {error}"))
    })?;

    let base = repo_base_url(resolved_url);
    let host = base
        .host_str()
        .ok_or_else(|| RepositoryError::InvalidUrl("Swifty repository URL has no host".into()))?;
    let scheme_is_https = base.scheme() == "https";
    let default_port = if scheme_is_https { 443 } else { 80 };
    let port = base.port().map(i32::from);
    let path_part = base.path().trim_end_matches('/');
    let host_with_path = if path_part.is_empty() || path_part == "/" {
        host.to_owned()
    } else {
        format!("{host}{path_part}")
    };

    let url_user = percent_encoding::percent_decode_str(resolved_url.username())
        .decode_utf8()
        .map(|value| value.into_owned())
        .map_err(|error| RepositoryError::InvalidUrl(error.to_string()))?;
    let url_pass =
        percent_encoding::percent_decode_str(resolved_url.password().unwrap_or_default())
            .decode_utf8()
            .map(|value| value.into_owned())
            .map_err(|error| RepositoryError::InvalidUrl(error.to_string()))?;

    let (login, password) = if !url_user.is_empty() {
        (url_user, url_pass)
    } else if let Some(auth) = raw.repo_basic_authentication
        && !auth.username.is_empty()
    {
        (auth.username, auth.password)
    } else {
        (String::new(), String::new())
    };

    let mut seen_mods = HashSet::new();
    let mut required_mods = Vec::new();
    for item in raw.required_mods {
        let parsed_mod = parse_mod_entry(&item.mod_name)?;
        if seen_mods.insert(
            parsed_mod
                .remote_root
                .to_string_lossy()
                .to_ascii_lowercase(),
        ) {
            required_mods.push(parsed_mod);
        }
    }
    let mut optional_mods = Vec::new();
    for item in raw.optional_mods {
        let parsed_mod = parse_mod_entry(&item.mod_name)?;
        if seen_mods.insert(
            parsed_mod
                .remote_root
                .to_string_lossy()
                .to_ascii_lowercase(),
        ) {
            optional_mods.push(parsed_mod);
        }
    }

    let servers = raw
        .servers
        .into_iter()
        .filter_map(|server| {
            let address = server.address.trim().to_owned();
            let port = server.port?;
            if address.is_empty() || port == 0 {
                return None;
            }
            let name = server.name.trim().to_owned();
            let password = server.password.trim().to_owned();
            Some(PublishedServer {
                name: if name.is_empty() {
                    address.clone()
                } else {
                    name
                },
                address,
                port,
                password: (!password.is_empty()).then_some(password),
            })
        })
        .collect::<Vec<_>>();

    let name = raw.repo_name.trim().to_owned();
    let name = if name.is_empty() {
        host.to_owned()
    } else {
        name
    };
    let protocol = if scheme_is_https {
        "SWIFTY_HTTPS"
    } else {
        "SWIFTY_HTTP"
    };

    let swifty = SwiftyRepo {
        required_mods,
        optional_mods,
    };

    Ok(RepositoryEndpoint {
        info: RepositoryInfo {
            name,
            protocol: protocol.into(),
            host: host_with_path,
            port: port.filter(|value| *value != default_port),
            path: None,
            anonymous: login.is_empty(),
            source_url: crate::repository_store::shown_address(original_source_url),
        },
        servers,
        login,
        password,
        swifty: Some(swifty),
    })
}

fn parse_mod_entry(raw: &str) -> Result<SwiftyModEntry, RepositoryError> {
    let normalized = raw.trim().replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        return Err(RepositoryError::UnsafePath(raw.to_owned()));
    }
    let mut remote_root = PathBuf::new();
    let mut last_segment = None;
    for part in trimmed.split('/') {
        super::decoding::safe_component(part)?;
        remote_root.push(part);
        last_segment = Some(part);
    }
    let addon_name = last_segment
        .filter(|name| name.starts_with('@'))
        .ok_or_else(|| {
            RepositoryError::Unsupported(format!("Swifty mod folder must start with @: {raw}"))
        })?
        .to_owned();
    Ok(SwiftyModEntry {
        remote_root,
        addon_name,
    })
}

/// Fetches every mod's `mod.srf` from a Swifty repository and builds the shared
/// `SyncManifest` + published modsets (`Required mods` when optionals exist).
pub(super) fn fetch_swifty_metadata(
    endpoint: &TransferEndpoint,
    swifty: &SwiftyRepo,
) -> Result<(SyncManifest, Vec<PublishedModset>), RepositoryError> {
    let all_mods: Vec<&SwiftyModEntry> = swifty
        .required_mods
        .iter()
        .chain(swifty.optional_mods.iter())
        .collect();

    let client = http_client(endpoint.protocol == TransferProtocol::SwiftyHttps)?;
    let workers = all_mods.len().clamp(1, MAX_PARALLEL_SRF);
    let next_index = std::sync::atomic::AtomicUsize::new(0);

    let per_mod: Vec<Result<Vec<ManifestEntry>, RepositoryError>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut results = Vec::new();
                    loop {
                        let index = next_index.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = all_mods.get(index) else {
                            break;
                        };
                        let remote_srf_path = format!(
                            "{}/mod.srf",
                            item.remote_root.to_string_lossy().replace('\\', "/")
                        );
                        let outcome = fetch_http_bytes(
                            &client,
                            endpoint,
                            &remote_srf_path,
                            super::MAX_MANIFEST_SIZE,
                        )
                        .and_then(|bytes| decode_mod_srf(&bytes, item));
                        results.push((index, outcome));
                    }
                    results
                })
            })
            .collect();

        let mut ordered: Vec<Option<Result<Vec<ManifestEntry>, RepositoryError>>> =
            (0..all_mods.len()).map(|_| None).collect();
        for handle in handles {
            match handle.join() {
                Ok(batch) => {
                    for (index, outcome) in batch {
                        ordered[index] = Some(outcome);
                    }
                }
                Err(_) => {
                    return vec![Err(RepositoryError::Transfer(
                        "Swifty metadata worker panicked".into(),
                    ))];
                }
            }
        }
        ordered
            .into_iter()
            .map(|slot| {
                slot.unwrap_or_else(|| {
                    Err(RepositoryError::Transfer(
                        "missing Swifty mod metadata result".into(),
                    ))
                })
            })
            .collect()
    });

    let mut entries = Vec::new();
    let mut dirs = HashSet::new();
    let mut total_bytes = 0u64;
    let mut unhashed_files = 0usize;
    for batch in per_mod {
        for entry in batch? {
            total_bytes = total_bytes.saturating_add(entry.size);
            if entry.sha1.is_none() && entry.swifty_checksum.is_none() {
                unhashed_files += 1;
            }
            for ancestor in entry.remote_path.ancestors().skip(1) {
                if !ancestor.as_os_str().is_empty() {
                    dirs.insert(ancestor.to_path_buf());
                }
            }
            entries.push(entry);
        }
    }

    let manifest = SyncManifest {
        summary: ManifestSummary {
            directories: dirs.len(),
            files: entries.len(),
            total_bytes,
            compressed_files: 0,
            addon_roots: all_mods.len(),
            unhashed_files,
        },
        entries,
        // Swifty manages all files inside synced `@mod` folders (skipping `mod.srf`).
        kept_folders: Some(Vec::new()),
    };

    let mut modsets = Vec::new();
    if !swifty.required_mods.is_empty() && !swifty.optional_mods.is_empty() {
        let mut required_names: Vec<String> = swifty
            .required_mods
            .iter()
            .map(|item| item.addon_name.clone())
            .collect();
        required_names.sort_by_key(|name| name.to_ascii_lowercase());
        modsets.push(PublishedModset {
            name: "Required mods".into(),
            description: format!(
                "{} required ({} optional excluded)",
                swifty.required_mods.len(),
                swifty.optional_mods.len()
            ),
            addons: required_names,
            userconfig_folders: Vec::new(),
        });
    }

    Ok((manifest, modsets))
}

/// Decodes either a Swifty 3 JSON `mod.srf` (with optional UTF-8 BOM) or a
/// legacy colon-delimited `ADDON:` `mod.srf` text file into `ManifestEntry` items.
pub(super) fn decode_mod_srf(
    bytes: &[u8],
    mod_entry: &SwiftyModEntry,
) -> Result<Vec<ManifestEntry>, RepositoryError> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        RepositoryError::Unsupported(format!("invalid UTF-8 in mod.srf: {error}"))
    })?;
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let raw_files = if trimmed.starts_with('{') {
        let parsed: RawModSrf = serde_json::from_str(trimmed).map_err(|error| {
            RepositoryError::Unsupported(format!(
                "invalid Swifty JSON mod.srf for {}: {error}",
                mod_entry.addon_name
            ))
        })?;
        let _ = parsed.name;
        parsed.files
    } else if trimmed.starts_with("ADDON:") {
        parse_legacy_srf(trimmed)?
    } else {
        return Err(RepositoryError::Unsupported(format!(
            "unrecognized Swifty mod.srf format for {}",
            mod_entry.addon_name
        )));
    };

    let mut entries = Vec::with_capacity(raw_files.len());
    for file in raw_files {
        let rel = normalize_srf_path(&file.path)?;
        // Never treat `mod.srf` itself as a payload file.
        if rel == Path::new("mod.srf") {
            continue;
        }
        let parts = validate_parts(&file.parts, file.length)?;
        let checksum = normalize_md5(&file.checksum, file.length)?;
        entries.push(ManifestEntry {
            remote_path: mod_entry.remote_root.join(&rel),
            local_path: Path::new(&mod_entry.addon_name).join(&rel),
            addon_name: mod_entry.addon_name.clone(),
            addon_remote_root: mod_entry.remote_root.clone(),
            size: file.length,
            compressed_size: 0,
            sha1: None,
            compressed: false,
            swifty_checksum: checksum,
            swifty_parts: parts,
        });
    }
    Ok(entries)
}

fn parse_legacy_srf(text: &str) -> Result<Vec<RawFileSrf>, RepositoryError> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let header = lines
        .next()
        .ok_or_else(|| RepositoryError::Unsupported("empty legacy mod.srf".into()))?;
    let mut header_parts = header.split(':');
    let magic = header_parts.next().unwrap_or_default();
    let _name = header_parts.next();
    let file_count: usize = header_parts
        .next()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| RepositoryError::Unsupported("invalid legacy mod.srf header".into()))?;
    if magic != "ADDON" || file_count > 500_000 {
        return Err(RepositoryError::Unsupported(
            "invalid legacy mod.srf addon header".into(),
        ));
    }

    let mut files = Vec::with_capacity(file_count);
    for _ in 0..file_count {
        let line = lines.next().ok_or_else(|| {
            RepositoryError::Unsupported("truncated legacy mod.srf file entry".into())
        })?;
        // Format: (PBO|FILE):<path>:<size>:<partCount>:<fileHash>
        let (kind, rest) = line.split_once(':').ok_or_else(|| {
            RepositoryError::Unsupported("invalid legacy mod.srf file line".into())
        })?;
        if kind != "PBO" && kind != "FILE" {
            return Err(RepositoryError::Unsupported(format!(
                "unknown legacy mod.srf file kind: {kind}"
            )));
        }
        let mut tail = rest.rsplitn(4, ':');
        let checksum = tail
            .next()
            .ok_or_else(|| RepositoryError::Unsupported("missing legacy file checksum".into()))?;
        let part_count: usize = tail
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| RepositoryError::Unsupported("invalid legacy part count".into()))?;
        let length: u64 = tail
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| RepositoryError::Unsupported("invalid legacy file size".into()))?;
        let path = tail
            .next()
            .ok_or_else(|| RepositoryError::Unsupported("missing legacy file path".into()))?;
        if part_count > MAX_PBO_ENTRIES {
            return Err(RepositoryError::Unsupported(
                "legacy mod.srf part count exceeds limit".into(),
            ));
        }

        let mut parts = Vec::with_capacity(part_count);
        for _ in 0..part_count {
            let part_line = lines.next().ok_or_else(|| {
                RepositoryError::Unsupported("truncated legacy mod.srf part line".into())
            })?;
            // Format: <partPath>:<start>:<size>:<partHash>
            let mut fields = part_line.rsplitn(4, ':');
            let part_checksum = fields.next().ok_or_else(|| {
                RepositoryError::Unsupported("missing legacy part checksum".into())
            })?;
            let part_length: u64 = fields
                .next()
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| RepositoryError::Unsupported("invalid legacy part length".into()))?;
            let start: u64 = fields
                .next()
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| RepositoryError::Unsupported("invalid legacy part start".into()))?;
            let _part_path = fields.next();
            parts.push(RawPartSrf {
                start,
                length: part_length,
                checksum: part_checksum.to_owned(),
            });
        }

        files.push(RawFileSrf {
            path: path.to_owned(),
            length,
            checksum: checksum.to_owned(),
            parts,
        });
    }
    Ok(files)
}

fn normalize_srf_path(raw: &str) -> Result<PathBuf, RepositoryError> {
    let replaced = raw.replace('\\', "/");
    let trimmed = replaced.trim_start_matches('/');
    if trimmed.is_empty() {
        return Err(RepositoryError::UnsafePath(raw.to_owned()));
    }
    let mut out = PathBuf::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() {
            continue;
        }
        super::decoding::safe_component(segment)?;
        out.push(segment);
    }
    if out.as_os_str().is_empty() {
        return Err(RepositoryError::UnsafePath(raw.to_owned()));
    }
    Ok(out)
}

fn normalize_md5(raw: &str, file_size: u64) -> Result<Option<String>, RepositoryError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return if file_size == 0 {
            Ok(None)
        } else {
            Err(RepositoryError::Unsupported(
                "Swifty file entry is missing a checksum".into(),
            ))
        };
    }
    if trimmed.len() != 32 || !trimmed.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(RepositoryError::Unsupported(format!(
            "invalid Swifty MD5 checksum: {trimmed}"
        )));
    }
    Ok(Some(trimmed.to_ascii_uppercase()))
}

fn validate_parts(raw: &[RawPartSrf], file_size: u64) -> Result<Vec<SwiftyPart>, RepositoryError> {
    if file_size == 0 && raw.is_empty() {
        return Ok(Vec::new());
    }
    let mut parts = Vec::with_capacity(raw.len());
    let mut cursor = 0u64;
    for part in raw {
        if part.start != cursor {
            return Err(RepositoryError::Unsupported(format!(
                "non-contiguous Swifty part table (expected offset {cursor}, got {})",
                part.start
            )));
        }
        let checksum = part.checksum.trim();
        if checksum.len() != 32 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(RepositoryError::Unsupported(format!(
                "invalid Swifty part checksum: {checksum}"
            )));
        }
        cursor = cursor
            .checked_add(part.length)
            .ok_or_else(|| RepositoryError::Unsupported("Swifty part size overflow".into()))?;
        parts.push(SwiftyPart {
            start: part.start,
            length: part.length,
            checksum: checksum.to_ascii_uppercase(),
        });
    }
    if cursor != file_size {
        return Err(RepositoryError::Unsupported(format!(
            "Swifty parts cover {cursor} bytes, expected {file_size}"
        )));
    }
    Ok(parts)
}

/// Computes Swifty's exact file checksum (`HEX_UPPER(MD5(concat(part_md5_hex)))`)
/// in a single streaming pass over `parts`.
pub(super) struct SwiftyPartHasher {
    parts: Vec<SwiftyPart>,
    index: usize,
    remaining_in_part: u64,
    part_hasher: Md5,
    file_hasher: Md5,
    part_mismatch: bool,
}

impl SwiftyPartHasher {
    pub(super) fn new(parts: &[SwiftyPart]) -> Self {
        let first_len = parts.first().map_or(0, |part| part.length);
        let mut hasher = Self {
            parts: parts.to_vec(),
            index: 0,
            remaining_in_part: first_len,
            part_hasher: Md5::new(),
            file_hasher: Md5::new(),
            part_mismatch: false,
        };
        hasher.drain_zero_length_parts();
        hasher
    }

    fn drain_zero_length_parts(&mut self) {
        while self.index < self.parts.len() && self.remaining_in_part == 0 {
            let digest = format!("{:X}", self.part_hasher.finalize_reset());
            if !digest.eq_ignore_ascii_case(&self.parts[self.index].checksum) {
                self.part_mismatch = true;
            }
            self.file_hasher.update(digest.as_bytes());
            self.index += 1;
            self.remaining_in_part = self.parts.get(self.index).map_or(0, |part| part.length);
        }
    }

    pub(super) fn update(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() && self.index < self.parts.len() {
            let take = (bytes.len() as u64).min(self.remaining_in_part) as usize;
            self.part_hasher.update(&bytes[..take]);
            self.remaining_in_part -= take as u64;
            bytes = &bytes[take..];
            if self.remaining_in_part == 0 {
                self.drain_zero_length_parts();
            }
        }
    }

    /// Returns the uppercase 32-char Swifty file checksum if all parts were
    /// consumed and matched, or the computed checksum otherwise.
    pub(super) fn finish(mut self) -> (String, bool) {
        self.drain_zero_length_parts();
        let file_hex = format!("{:X}", self.file_hasher.finalize());
        let ok = !self.part_mismatch && self.index == self.parts.len();
        (file_hex, ok)
    }
}

/// Computes the Swifty checksum of a local file in a single sequential read.
pub(super) fn hash_reader(
    mut file: std::fs::File,
    parts: &[SwiftyPart],
    control: &SyncControl,
) -> Result<String, RepositoryError> {
    if parts.is_empty() {
        return Ok(format!("{:X}", Md5::digest([])));
    }
    let mut hasher = SwiftyPartHasher::new(parts);
    let mut buffer = [0u8; 256 * 1024];
    loop {
        control.checkpoint()?;
        let count = file.read(&mut buffer).map_err(local_error)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let (hex, _) = hasher.finish();
    Ok(hex)
}

/// Prefix used inside `check_cache::Cache` so Swifty checksums can never
/// collide with Arma3Sync SHA-1 entries.
pub(super) fn cache_value(swifty_hex: &str) -> String {
    format!("swifty:{}", swifty_hex.to_ascii_uppercase())
}

pub(super) fn worth_trying_delta(endpoint: &TransferEndpoint, entry: &ManifestEntry) -> bool {
    matches!(
        endpoint.protocol,
        TransferProtocol::SwiftyHttps | TransferProtocol::SwiftyHttp
    ) && !entry.swifty_parts.is_empty()
        && entry.size >= MIN_DELTA_SIZE
}

#[derive(Default)]
pub(super) struct DeltaCredit {
    pub(super) reused: u64,
}

enum PartSource {
    Local { offset: u64, length: u64 },
    Remote { start: u64, length: u64 },
}

/// Attempts to assemble `entry` into `staging_root/target` by reusing unchanged
/// parts from the existing local file and fetching only modified byte ranges
/// with HTTP `Range` (`206 Partial Content`). Returns `Ok(false)` when nothing
/// can be reused or the server does not support `Range`, letting the caller fall
/// back cleanly to a full download.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_partial(
    client: &reqwest::blocking::Client,
    endpoint: &TransferEndpoint,
    entry: &ManifestEntry,
    staging_root: &Directory,
    target: &Path,
    control: &SyncControl,
    before_read: &mut impl FnMut() -> Result<(), RepositoryError>,
    credit: &mut DeltaCredit,
    after_write: &mut impl FnMut(u64) -> Result<(), RepositoryError>,
) -> Result<bool, RepositoryError> {
    let local_file = match staging_root.read(&entry.local_path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(local_error(error)),
    };
    let local_len = local_file.metadata().map_err(local_error)?.len();
    if local_len == 0 {
        return Ok(false);
    }

    let mut local_reader = BufReader::new(local_file);
    let local_index = index_local_parts(&mut local_reader, local_len, entry, control)?;
    if local_index.is_empty() {
        return Ok(false);
    }

    let mut plan = Vec::with_capacity(entry.swifty_parts.len());
    let mut reusable_bytes = 0u64;
    for part in &entry.swifty_parts {
        if let Some(&local_offset) = local_index.get(&(part.checksum.clone(), part.length)) {
            reusable_bytes = reusable_bytes.saturating_add(part.length);
            plan.push(PartSource::Local {
                offset: local_offset,
                length: part.length,
            });
        } else {
            plan.push(PartSource::Remote {
                start: part.start,
                length: part.length,
            });
        }
    }

    // Only pay the Range request overhead if we actually save meaningful bytes.
    if reusable_bytes == 0 || reusable_bytes == entry.size {
        return Ok(false);
    }

    // Coalesce adjacent Remote parts into single HTTP Range requests.
    let mut coalesced: Vec<PartSource> = Vec::with_capacity(plan.len());
    for item in plan {
        match (coalesced.last_mut(), item) {
            (
                Some(PartSource::Remote {
                    start: prev_start,
                    length: prev_len,
                }),
                PartSource::Remote { start, length },
            ) if *prev_start + *prev_len == start => {
                *prev_len += length;
            }
            (
                Some(PartSource::Local {
                    offset: prev_offset,
                    length: prev_len,
                }),
                PartSource::Local { offset, length },
            ) if *prev_offset + *prev_len == offset => {
                *prev_len += length;
            }
            (_, other) => coalesced.push(other),
        }
    }

    let mut output = staging_root.create(target).map_err(local_error)?;
    let remote = entry.remote_path.to_string_lossy().replace('\\', "/");
    let mut copy_buf = [0u8; 256 * 1024];

    for segment in coalesced {
        before_read()?;
        match segment {
            PartSource::Local { offset, length } => {
                local_reader
                    .seek(SeekFrom::Start(offset))
                    .map_err(local_error)?;
                let mut left = length;
                while left > 0 {
                    before_read()?;
                    let want = (left as usize).min(copy_buf.len());
                    let count = local_reader
                        .read(&mut copy_buf[..want])
                        .map_err(local_error)?;
                    if count == 0 {
                        return Ok(false);
                    }
                    output.write_all(&copy_buf[..count]).map_err(local_error)?;
                    left -= count as u64;
                    credit.reused = credit.reused.saturating_add(count as u64);
                    after_write(count as u64)?;
                }
            }
            PartSource::Remote { start, length } => {
                if length == 0 {
                    continue;
                }
                let end = start + length - 1;
                let range_header = format!("bytes={start}-{end}");
                let mut response = http_request(client, endpoint, &remote, Some(&range_header))?;
                if response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                    // Server ignored Range (e.g. returned 200 OK): fall back to full GET.
                    return Ok(false);
                }
                stream_exact(
                    &mut response,
                    &mut output,
                    length,
                    &remote,
                    &mut *before_read,
                    |count| after_write(count as u64),
                )?;
            }
        }
    }
    output.flush().map_err(local_error)?;
    Ok(true)
}

/// Indexes local byte slices by `(uppercase_md5, length) -> local_offset`.
/// For `.pbo` files, parses the local PBO header so even shifted entries reuse
/// local bytes; for other files (or unreadable PBOs), hashes local slices at
/// the remote part boundaries.
fn index_local_parts(
    reader: &mut BufReader<std::fs::File>,
    local_len: u64,
    entry: &ManifestEntry,
    control: &SyncControl,
) -> Result<HashMap<(String, u64), u64>, RepositoryError> {
    let mut index = HashMap::new();
    let is_pbo = entry
        .local_path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pbo"));

    let slices = if is_pbo {
        parse_pbo_slices(reader, local_len).unwrap_or_default()
    } else {
        Vec::new()
    };

    if !slices.is_empty() {
        reader.seek(SeekFrom::Start(0)).map_err(local_error)?;
        for (start, length) in slices {
            control.checkpoint()?;
            let hex = hash_slice(reader, length, control)?;
            index.entry((hex, length)).or_insert(start);
        }
        return Ok(index);
    }

    // Fallback: match same-offset slices from the remote part table.
    reader.seek(SeekFrom::Start(0)).map_err(local_error)?;
    for part in &entry.swifty_parts {
        control.checkpoint()?;
        let Some(end) = part.start.checked_add(part.length) else {
            break;
        };
        if end > local_len {
            break;
        }
        let hex = hash_slice(reader, part.length, control)?;
        if hex == part.checksum {
            index.insert((hex, part.length), part.start);
        }
    }
    Ok(index)
}

fn hash_slice(
    reader: &mut BufReader<std::fs::File>,
    mut length: u64,
    control: &SyncControl,
) -> Result<String, RepositoryError> {
    let mut hasher = Md5::new();
    let mut buf = [0u8; 128 * 1024];
    while length > 0 {
        control.checkpoint()?;
        let want = (length as usize).min(buf.len());
        let count = reader.read(&mut buf[..want]).map_err(local_error)?;
        if count == 0 {
            return Err(RepositoryError::Local(
                "unexpected EOF while hashing local file".into(),
            ));
        }
        hasher.update(&buf[..count]);
        length -= count as u64;
    }
    Ok(format!("{:X}", hasher.finalize()))
}

/// Parses an Arma 3 `.pbo` header into contiguous `(start, length)` slices
/// matching Swifty's `$$HEADER$$`, per-entry payload, and `$$END$$` layout.
fn parse_pbo_slices(
    reader: &mut BufReader<std::fs::File>,
    file_len: u64,
) -> Option<Vec<(u64, u64)>> {
    reader.seek(SeekFrom::Start(0)).ok()?;
    let mut payload_sizes = Vec::new();
    let mut entry_count = 0usize;

    loop {
        if entry_count >= MAX_PBO_ENTRIES {
            return None;
        }
        let name = read_c_string(reader)?;
        let method = read_u32_le(reader)?;
        let _orig_size = read_u32_le(reader)?;
        let _offset = read_u32_le(reader)?;
        let _timestamp = read_u32_le(reader)?;
        let data_size = read_u32_le(reader)?;

        // First entry with `Vers` (0x56657273) carries NUL-terminated property pairs.
        if entry_count == 0 && name.is_empty() && method == 0x5665_7273 {
            loop {
                let key = read_c_string(reader)?;
                if key.is_empty() {
                    break;
                }
                let _val = read_c_string(reader)?;
            }
            entry_count += 1;
            continue;
        }

        // Empty filename terminates the entry table.
        if name.is_empty() {
            break;
        }
        payload_sizes.push(u64::from(data_size));
        entry_count += 1;
    }

    let header_len = reader.stream_position().ok()?;
    if header_len > file_len {
        return None;
    }

    let mut slices = Vec::with_capacity(payload_sizes.len() + 2);
    slices.push((0, header_len));
    let mut offset = header_len;
    for size in payload_sizes {
        let next = offset.checked_add(size)?;
        if next > file_len {
            return None;
        }
        slices.push((offset, size));
        offset = next;
    }
    if offset < file_len {
        slices.push((offset, file_len - offset));
    }
    Some(slices)
}

fn read_c_string(reader: &mut BufReader<std::fs::File>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let count = reader.read_until(0, &mut out).ok()?;
    if count == 0 || out.last() != Some(&0) || out.len() > 64 * 1024 {
        return None;
    }
    out.pop();
    Some(out)
}

fn read_u32_le(reader: &mut BufReader<std::fs::File>) -> Option<u32> {
    let mut buf = [0u8; 4];
    reader.read_exact(&mut buf).ok()?;
    Some(u32::from_le_bytes(buf))
}

#[cfg(test)]
type TestFileSpec<'a> = (&'a str, &'a [u8], Option<&'a [u64]>);

/// Builds a synthetic Swifty `mod.srf` JSON payload for tests.
#[cfg(test)]
pub(super) fn build_test_srf_json(mod_name: &str, files: &[TestFileSpec<'_>]) -> String {
    let mut file_objs = Vec::new();
    for &(rel_path, data, custom_splits) in files {
        let part_ranges: Vec<(u64, u64)> = match custom_splits {
            Some(splits) => {
                let mut offset = 0u64;
                splits
                    .iter()
                    .map(|&len| {
                        let pair = (offset, len);
                        offset += len;
                        pair
                    })
                    .collect()
            }
            None => {
                let mut out = Vec::new();
                let mut offset = 0usize;
                while offset < data.len() {
                    let len = (data.len() - offset).min(5_000_000);
                    out.push((offset as u64, len as u64));
                    offset += len;
                }
                out
            }
        };
        let mut parts_json = Vec::new();
        let mut file_hasher = Md5::new();
        for (idx, (start, len)) in part_ranges.into_iter().enumerate() {
            let slice = &data[start as usize..(start + len) as usize];
            let part_hex = format!("{:X}", Md5::digest(slice));
            file_hasher.update(part_hex.as_bytes());
            parts_json.push(serde_json::json!({
                "Path": format!("part_{idx}"),
                "Start": start,
                "Length": len,
                "Checksum": part_hex,
            }));
        }
        let file_hex = format!("{:X}", file_hasher.finalize());
        file_objs.push(serde_json::json!({
            "Path": rel_path,
            "Length": data.len() as u64,
            "Checksum": file_hex,
            "Type": if rel_path.ends_with(".pbo") { "SwiftyPboFile" } else { "SwiftyFile" },
            "Parts": parts_json,
        }));
    }
    serde_json::json!({
        "Name": mod_name,
        "Checksum": "00000000000000000000000000000000",
        "Files": file_objs,
    })
    .to_string()
}

/// Builds a synthetic valid PBO byte vector with a `Vers` header, entries, and
/// trailing 21-byte signature block for testing PBO-aware delta reuse.
#[cfg(test)]
pub(super) fn build_test_pbo(entries: &[(&str, &[u8])]) -> (Vec<u8>, Vec<u64>) {
    let mut header = Vec::new();
    // Dummy Vers entry
    header.push(0);
    header.extend_from_slice(&0x5665_7273u32.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    // Property terminator (empty key)
    header.push(0);
    for &(name, data) in entries {
        header.extend_from_slice(name.as_bytes());
        header.push(0);
        header.extend_from_slice(&0u32.to_le_bytes()); // method = stored
        header.extend_from_slice(&(data.len() as u32).to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes());
        header.extend_from_slice(&(data.len() as u32).to_le_bytes());
    }
    // Entry terminator
    header.push(0);
    header.extend_from_slice(&[0u8; 20]);

    let mut splits = Vec::with_capacity(entries.len() + 2);
    splits.push(header.len() as u64);
    let mut out = header;
    for &(_, data) in entries {
        out.extend_from_slice(data);
        splits.push(data.len() as u64);
    }
    let trailer = [0xABu8; 21];
    out.extend_from_slice(&trailer);
    splits.push(trailer.len() as u64);
    (out, splits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_repo_json_with_bom_string_ports_and_basic_auth() {
        let json = "\u{feff}{\n\
            \"repoName\": \"Unit Main\",\n\
            \"checksum\": \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\",\n\
            \"requiredMods\": [{\"modName\": \"@cba_a3\", \"checkSum\": \"11111111111111111111111111111111\", \"enabled\": true}],\n\
            \"optionalMods\": [{\"modName\": \"optionals\\\\@jsrs\", \"checkSum\": \"22222222222222222222222222222222\", \"enabled\": false}],\n\
            \"repoBasicAuthentication\": {\"username\": \"member\", \"password\": \"secret\"},\n\
            \"servers\": [{\"name\": \"Main\", \"address\": \"play.example.org\", \"port\": \"2302\", \"password\": \"pw\", \"battleEye\": true}]\n\
        }";
        let resolved = Url::parse("https://repo.example.org/swifty/repo.json").unwrap();
        let endpoint = decode_repo_json(
            json.as_bytes(),
            &resolved,
            "https://repo.example.org/swifty",
        )
        .unwrap();
        assert_eq!(endpoint.info.name, "Unit Main");
        assert_eq!(endpoint.info.protocol, "SWIFTY_HTTPS");
        assert_eq!(endpoint.info.host, "repo.example.org/swifty");
        assert_eq!(endpoint.login, "member");
        assert_eq!(endpoint.password, "secret");
        assert_eq!(endpoint.servers.len(), 1);
        assert_eq!(endpoint.servers[0].port, 2302);
        assert_eq!(endpoint.servers[0].password.as_deref(), Some("pw"));
        let swifty = endpoint.swifty.as_ref().unwrap();
        assert_eq!(swifty.required_mods.len(), 1);
        assert_eq!(swifty.optional_mods.len(), 1);
        assert_eq!(swifty.optional_mods[0].addon_name, "@jsrs");
        assert_eq!(
            swifty.optional_mods[0].remote_root,
            PathBuf::from("optionals/@jsrs")
        );
    }

    #[test]
    fn decodes_both_json_and_legacy_text_mod_srf() {
        let mod_entry = parse_mod_entry("@ace").unwrap();
        let payload = b"hello world";
        let part_hex = format!("{:X}", Md5::digest(payload));
        let file_hex = format!("{:X}", Md5::digest(part_hex.as_bytes()));

        let json_srf = format!(
            "\u{feff}{}",
            build_test_srf_json("@ace", &[("addons\\a.pbo", payload, None)])
        );
        let json_entries = decode_mod_srf(json_srf.as_bytes(), &mod_entry).unwrap();
        assert_eq!(json_entries.len(), 1);
        assert_eq!(
            json_entries[0].local_path,
            PathBuf::from("@ace/addons/a.pbo")
        );
        assert_eq!(
            json_entries[0].swifty_checksum.as_deref(),
            Some(file_hex.as_str())
        );

        let legacy_srf = format!(
            "ADDON:@ace:1:00000000000000000000000000000000\n\
             PBO:addons\\a.pbo:{}:1:{file_hex}\n\
             a.pbo:0:{}:{part_hex}\n",
            payload.len(),
            payload.len()
        );
        let legacy_entries = decode_mod_srf(legacy_srf.as_bytes(), &mod_entry).unwrap();
        assert_eq!(legacy_entries.len(), 1);
        assert_eq!(
            legacy_entries[0].swifty_checksum.as_deref(),
            Some(file_hex.as_str())
        );
        assert_eq!(legacy_entries[0].swifty_parts.len(), 1);
    }

    #[test]
    fn rejects_traversal_and_gapped_parts_in_srf() {
        let mod_entry = parse_mod_entry("@ace").unwrap();
        let traversal = r#"{"Name":"@ace","Files":[{"Path":"../evil.dll","Length":0,"Checksum":"","Parts":[]}]}"#;
        assert!(decode_mod_srf(traversal.as_bytes(), &mod_entry).is_err());

        let gapped = r#"{"Name":"@ace","Files":[{"Path":"addons/a.pbo","Length":10,"Checksum":"00000000000000000000000000000000","Parts":[{"Path":"p","Start":2,"Length":8,"Checksum":"00000000000000000000000000000000"}]}]}"#;
        assert!(decode_mod_srf(gapped.as_bytes(), &mod_entry).is_err());
    }

    #[test]
    fn streaming_part_hasher_matches_pbo_slices() {
        let (pbo_bytes, splits) = build_test_pbo(&[
            ("config.cpp", b"class CfgPatches {};"),
            ("tex.paa", &[0x55u8; 4096]),
        ]);
        let mut temp = tempfile::tempfile().unwrap();
        temp.write_all(&pbo_bytes).unwrap();
        temp.seek(SeekFrom::Start(0)).unwrap();
        let mut reader = BufReader::new(temp);
        let parsed = parse_pbo_slices(&mut reader, pbo_bytes.len() as u64).unwrap();
        let expected_lens: Vec<u64> = parsed.iter().map(|&(_, len)| len).collect();
        assert_eq!(expected_lens, splits);
    }

    struct MockSwiftyState {
        files: HashMap<String, Vec<u8>>,
        support_range: bool,
        required_auth: Option<String>,
        range_requests: usize,
        bytes_sent: usize,
    }

    fn spawn_mock_swifty_server(
        state: std::sync::Arc<std::sync::Mutex<MockSwiftyState>>,
    ) -> (String, std::sync::Arc<std::sync::atomic::AtomicBool>) {
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, Ordering};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();

        std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut req_line = String::new();
                        if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                            continue;
                        }
                        let path = req_line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                        let mut range_header = None;
                        let mut auth_header = None;
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                                break;
                            }
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("range") {
                                    range_header = Some(v.trim().to_owned());
                                } else if k.eq_ignore_ascii_case("authorization") {
                                    auth_header = Some(v.trim().to_owned());
                                }
                            }
                        }

                        let mut guard = state.lock().unwrap();
                        if let Some(expected) = &guard.required_auth
                            && auth_header.as_deref() != Some(expected.as_str())
                        {
                            let _ = stream.write_all(
                                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                            continue;
                        }
                        let Some(body) = guard.files.get(&path).cloned() else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                            continue;
                        };
                        if guard.support_range
                            && let Some(spec) = range_header
                                .as_deref()
                                .and_then(|value| value.strip_prefix("bytes="))
                            && let Some((s, e)) = spec.split_once('-')
                            && let (Ok(start), Ok(end)) = (s.parse::<usize>(), e.parse::<usize>())
                            && start <= end
                            && end < body.len()
                        {
                            let slice = &body[start..=end];
                            guard.range_requests += 1;
                            guard.bytes_sent += slice.len();
                            let head = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                                slice.len(),
                                start,
                                end,
                                body.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(slice);
                            continue;
                        }
                        guard.bytes_sent += body.len();
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        (format!("http://127.0.0.1:{}", addr.port()), stop)
    }

    #[test]
    fn swifty_http_inspect_sync_and_pbo_range_delta_reuse() {
        let tex_bytes = vec![0x7Au8; 120 * 1024];
        let (pbo_v1, splits_v1) =
            build_test_pbo(&[("config.cpp", b"version = 1;"), ("tex.paa", &tex_bytes)]);
        let core_srf_v1 = format!(
            "\u{feff}{}",
            build_test_srf_json("@core", &[("addons/big.pbo", &pbo_v1, Some(&splits_v1))])
        );

        let opt_payload = b"optional mod payload";
        let opt_part_hex = format!("{:X}", Md5::digest(opt_payload));
        let opt_file_hex = format!("{:X}", Md5::digest(opt_part_hex.as_bytes()));
        let opt_legacy_srf = format!(
            "ADDON:@opt:1:00000000000000000000000000000000\n\
             FILE:addons\\opt.bin:{}:1:{opt_file_hex}\n\
             opt.bin_20:0:{}:{opt_part_hex}\n",
            opt_payload.len(),
            opt_payload.len()
        );

        let repo_json = serde_json::json!({
            "repoName": "Swifty Unit",
            "requiredMods": [{"modName": "@core", "checkSum": "11111111111111111111111111111111", "enabled": true}],
            "optionalMods": [{"modName": "optionals/@opt", "checkSum": "22222222222222222222222222222222", "enabled": false}],
            "servers": [{"name": "Ops", "address": "198.51.100.10", "port": "2302", "password": "pw", "battleEye": true}]
        })
        .to_string();

        let mut files = HashMap::new();
        files.insert("/swifty/repo.json".into(), repo_json.into_bytes());
        files.insert("/swifty/@core/mod.srf".into(), core_srf_v1.into_bytes());
        files.insert("/swifty/@core/addons/big.pbo".into(), pbo_v1.clone());
        files.insert(
            "/swifty/optionals/@opt/mod.srf".into(),
            opt_legacy_srf.into_bytes(),
        );
        files.insert(
            "/swifty/optionals/@opt/addons/opt.bin".into(),
            opt_payload.to_vec(),
        );

        let state = std::sync::Arc::new(std::sync::Mutex::new(MockSwiftyState {
            files,
            support_range: true,
            required_auth: None,
            range_requests: 0,
            bytes_sent: 0,
        }));
        let (base_origin, stop) = spawn_mock_swifty_server(state.clone());
        let repo_url = format!("{base_origin}/swifty");

        // 1. Bare base URL auto-detects `repo.json`, modsets, and published server.
        let snapshot = crate::runtime()
            .block_on(crate::repository::inspect(&repo_url))
            .unwrap();
        assert_eq!(snapshot.repository.name, "Swifty Unit");
        assert_eq!(snapshot.repository.protocol, "SWIFTY_HTTP");
        assert_eq!(snapshot.addons.len(), 2);
        assert_eq!(snapshot.published_servers.len(), 1);
        assert_eq!(snapshot.published_servers[0].port, 2302);
        assert_eq!(snapshot.published_modsets.len(), 1);
        assert_eq!(snapshot.published_modsets[0].name, "Required mods");
        assert_eq!(snapshot.published_modsets[0].addons, vec!["@core"]);

        // 2. Initial full sync installs both JSON and legacy-SRF mods cleanly.
        let dest = tempfile::tempdir().unwrap();
        let sync_res = crate::runtime()
            .block_on(crate::repository::execute_sync(
                &repo_url,
                vec!["@core".into(), "@opt".into()],
                dest.path().to_path_buf(),
                std::sync::Arc::new(SyncControl::new()),
                |_| {},
            ))
            .unwrap();
        assert_eq!(sync_res.installed_files, 2);
        assert_eq!(
            std::fs::read(dest.path().join("@core/addons/big.pbo")).unwrap(),
            pbo_v1
        );
        assert_eq!(
            std::fs::read(dest.path().join("optionals/@opt/addons/opt.bin")).unwrap(),
            opt_payload
        );

        // Local `mod.srf` is ignored as non-extra, while stale files are reported & removed.
        std::fs::write(dest.path().join("@core/mod.srf"), b"{}").unwrap();
        std::fs::write(dest.path().join("@core/stale.txt"), b"old").unwrap();
        let plan_clean = crate::runtime()
            .block_on(crate::repository::plan_sync(
                &repo_url,
                vec!["@core".into()],
                dest.path().to_path_buf(),
                false,
                std::sync::Arc::new(SyncControl::new()),
                |_| {},
            ))
            .unwrap();
        assert!(plan_clean.operations.is_empty());
        assert_eq!(plan_clean.extra_files.len(), 1);
        assert_eq!(
            Path::new(&plan_clean.extra_files[0].relative_path),
            Path::new("@core/stale.txt")
        );

        // 3. Grow `config.cpp` inside the PBO, shifting the entire 120 KB `tex.paa`
        //    by +28 bytes; Swifty delta patching must reuse the 120 KB locally!
        let (pbo_v2, splits_v2) = build_test_pbo(&[
            (
                "config.cpp",
                b"version = 2; // shifted offset by extra bytes",
            ),
            ("tex.paa", &tex_bytes),
        ]);
        let core_srf_v2 =
            build_test_srf_json("@core", &[("addons/big.pbo", &pbo_v2, Some(&splits_v2))]);
        {
            let mut guard = state.lock().unwrap();
            guard
                .files
                .insert("/swifty/@core/mod.srf".into(), core_srf_v2.into_bytes());
            guard
                .files
                .insert("/swifty/@core/addons/big.pbo".into(), pbo_v2.clone());
            guard.range_requests = 0;
            guard.bytes_sent = 0;
        }

        let delta_res = crate::runtime()
            .block_on(crate::repository::execute_sync(
                &repo_url,
                vec!["@core".into()],
                dest.path().to_path_buf(),
                std::sync::Arc::new(SyncControl::new()),
                |_| {},
            ))
            .unwrap();
        assert_eq!(delta_res.installed_files, 1);
        assert_eq!(delta_res.deleted_files, 1);
        assert!(!dest.path().join("@core/stale.txt").exists());
        assert!(dest.path().join("@core/mod.srf").exists());
        assert_eq!(
            std::fs::read(dest.path().join("@core/addons/big.pbo")).unwrap(),
            pbo_v2
        );
        assert!(
            delta_res.downloaded_bytes < 4 * 1024,
            "expected shifted 120 KB PBO texture to be reused locally, downloaded {} bytes",
            delta_res.downloaded_bytes
        );
        let guard = state.lock().unwrap();
        assert!(
            guard.range_requests > 0,
            "expected HTTP Range delta requests"
        );
        drop(guard);

        stop.store(true, std::sync::atomic::Ordering::Release);
    }

    #[test]
    fn swifty_delta_falls_back_to_full_get_when_server_ignores_range() {
        let tex_bytes = vec![0x33u8; 96 * 1024];
        let (pbo_v1, _) = build_test_pbo(&[("config.cpp", b"v1"), ("tex.paa", &tex_bytes)]);
        let (pbo_v2, splits_v2) =
            build_test_pbo(&[("config.cpp", b"v2-updated"), ("tex.paa", &tex_bytes)]);
        let core_srf_v2 =
            build_test_srf_json("@core", &[("addons/big.pbo", &pbo_v2, Some(&splits_v2))]);
        let repo_json = serde_json::json!({
            "repoName": "NoRange",
            "requiredMods": [{"modName": "@core", "checkSum": "11111111111111111111111111111111", "enabled": true}],
            "optionalMods": [],
            "servers": []
        })
        .to_string();

        let mut files = HashMap::new();
        files.insert("/repo.json".into(), repo_json.into_bytes());
        files.insert("/@core/mod.srf".into(), core_srf_v2.into_bytes());
        files.insert("/@core/addons/big.pbo".into(), pbo_v2.clone());

        let state = std::sync::Arc::new(std::sync::Mutex::new(MockSwiftyState {
            files,
            support_range: false,
            required_auth: None,
            range_requests: 0,
            bytes_sent: 0,
        }));
        let (base_origin, stop) = spawn_mock_swifty_server(state);
        let dest = tempfile::tempdir().unwrap();
        let local_pbo = dest.path().join("@core/addons/big.pbo");
        std::fs::create_dir_all(local_pbo.parent().unwrap()).unwrap();
        std::fs::write(&local_pbo, &pbo_v1).unwrap();

        let res = crate::runtime()
            .block_on(crate::repository::execute_sync(
                &format!("{base_origin}/repo.json"),
                vec!["@core".into()],
                dest.path().to_path_buf(),
                std::sync::Arc::new(SyncControl::new()),
                |_| {},
            ))
            .unwrap();
        assert_eq!(res.installed_files, 1);
        assert_eq!(std::fs::read(&local_pbo).unwrap(), pbo_v2);
        stop.store(true, std::sync::atomic::Ordering::Release);
    }
}
