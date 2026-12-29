//! Shareable `.stepoff` unit onboarding bundles and full Stepoff config
//! backup / restore snapshots for cross-PC migration.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

use crate::{
    launcher_options::{self, SavedServer},
    repository_store,
};

const MAX_BUNDLE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitBundle {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub repositories: Vec<BundleRepository>,
    #[serde(default)]
    pub servers: Vec<BundleServer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleRepository {
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modset: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleServer {
    pub name: String,
    pub address: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teamspeak_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BundleImportReport {
    pub added_repos: usize,
    pub added_servers: usize,
    pub notes: Vec<String>,
}

/// Builds a sanitized unit onboarding bundle from the current Stepoff setup.
/// Credentials/passwords are always stripped so the file is safe to share publicly.
pub fn build_unit_bundle(name: String) -> Result<UnitBundle, String> {
    let repos = repository_store::list()?;
    let settings = launcher_options::load()?;
    Ok(UnitBundle {
        version: 1,
        name: if name.trim().is_empty() {
            "Stepoff Unit Setup".into()
        } else {
            name.trim().to_owned()
        },
        repositories: repos
            .into_iter()
            .map(|r| BundleRepository {
                name: r.name,
                url: repository_store::shown_address(&r.autoconfig_url),
                modset: r.modset,
            })
            .collect(),
        servers: settings
            .servers
            .into_iter()
            .map(|s| BundleServer {
                name: s.name,
                address: s.address,
                port: s.port,
                teamspeak_url: s.teamspeak_url,
            })
            .collect(),
    })
}

pub fn write_unit_bundle(path: &Path, bundle: &UnitBundle) -> Result<(), String> {
    let json = serde_json::to_string_pretty(bundle).map_err(|error| error.to_string())?;
    crate::persistence::atomic_write(path, json.as_bytes()).map_err(|error| error.to_string())
}

pub fn read_unit_bundle(path: &Path) -> Result<UnitBundle, String> {
    let meta = fs::metadata(path).map_err(|error| error.to_string())?;
    if meta.len() > MAX_BUNDLE_BYTES {
        return Err("Bundle file is too large".into());
    }
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let bundle: UnitBundle = serde_json::from_str(&text)
        .map_err(|error| format!("Invalid .stepoff unit bundle: {error}"))?;
    if bundle.version != 1 {
        return Err(format!("Unsupported bundle version {}", bundle.version));
    }
    Ok(bundle)
}

/// Imports repositories and servers from a `.stepoff` bundle without duplicating
/// existing entries. New repositories default to `default_repo_destination`.
pub fn import_unit_bundle(
    bundle: &UnitBundle,
    default_repo_destination: &Path,
) -> Result<BundleImportReport, String> {
    let mut report = BundleImportReport::default();
    let existing_repos = repository_store::list()?;
    for repo in &bundle.repositories {
        if existing_repos.iter().any(|r| {
            r.autoconfig_url.eq_ignore_ascii_case(&repo.url)
                || r.name.eq_ignore_ascii_case(&repo.name)
        }) {
            continue;
        }
        match repository_store::add(
            repo.name.clone(),
            repo.url.clone(),
            default_repo_destination.to_string_lossy().into_owned(),
        ) {
            Ok(list) => {
                if let Some(modset) = repo.modset.clone()
                    && let Some(added) = list.iter().find(|r| r.autoconfig_url == repo.url)
                {
                    let _ = repository_store::set_modset(&added.id, Some(modset));
                }
                report.added_repos += 1;
            }
            Err(error) => report.notes.push(format!("Repo {}: {error}", repo.name)),
        }
    }

    let mut settings = launcher_options::load()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    for (idx, server) in bundle.servers.iter().enumerate() {
        let already = settings
            .servers
            .iter()
            .any(|s| s.address.eq_ignore_ascii_case(&server.address) && s.port == server.port);
        if already {
            continue;
        }
        let candidate = SavedServer {
            id: format!("bundle-{stamp:x}-{idx}"),
            name: server
                .name
                .chars()
                .take(80)
                .collect::<String>()
                .trim()
                .into(),
            address: server.address.trim().into(),
            port: server.port,
            password: None,
            teamspeak_url: server.teamspeak_url.clone(),
            ignored_mods: Vec::new(),
        };
        let mut next = settings.clone();
        next.servers.push(candidate);
        match launcher_options::check(&next) {
            Ok(()) => {
                settings = next;
                report.added_servers += 1;
            }
            Err(error) => report
                .notes
                .push(format!("Server {}: {error}", server.name)),
        }
    }
    if report.added_servers > 0 {
        launcher_options::store(&settings)?;
    }
    Ok(report)
}

/// Full Stepoff configuration backup snapshot (with passwords redacted for safety).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigBackup {
    pub version: u32,
    pub stepoff_version: String,
    pub files: BTreeMap<String, String>,
}

const BACKUP_FILES: &[&str] = &[
    "config.toml",
    "launcher.toml",
    "addon-groups.toml",
    "launch-selection.toml",
    "launcher-profiles.toml",
    "repositories.toml",
    "look.toml",
    "external-apps.toml",
];

pub fn export_config_backup(dest: &Path) -> Result<usize, String> {
    let mut files = BTreeMap::new();
    for &name in BACKUP_FILES {
        let path = crate::persistence::config_path(name)?;
        if !path.is_file() {
            continue;
        }
        let content = match name {
            "launcher.toml" => {
                let mut settings = launcher_options::load()?;
                for server in &mut settings.servers {
                    server.password = None;
                }
                toml::to_string_pretty(&settings).map_err(|e| e.to_string())?
            }
            "repositories.toml" => {
                let mut repos = repository_store::list()?;
                for repo in &mut repos {
                    repo.autoconfig_url = repository_store::shown_address(&repo.autoconfig_url);
                }
                #[derive(Serialize)]
                struct RepoWrap {
                    repositories: Vec<repository_store::SavedRepository>,
                }
                toml::to_string_pretty(&RepoWrap {
                    repositories: repos,
                })
                .map_err(|e| e.to_string())?
            }
            _ => fs::read_to_string(&path).map_err(|e| e.to_string())?,
        };
        files.insert(name.to_owned(), content);
    }
    let count = files.len();
    let backup = ConfigBackup {
        version: 1,
        stepoff_version: env!("CARGO_PKG_VERSION").into(),
        files,
    };
    let encoded = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    crate::persistence::atomic_write(dest, encoded.as_bytes()).map_err(|e| e.to_string())?;
    Ok(count)
}

pub fn restore_config_backup(src: &Path) -> Result<usize, String> {
    let meta = fs::metadata(src).map_err(|error| error.to_string())?;
    if meta.len() > MAX_BUNDLE_BYTES {
        return Err("Backup file is too large".into());
    }
    let text = fs::read_to_string(src).map_err(|error| error.to_string())?;
    let backup: ConfigBackup = serde_json::from_str(&text)
        .map_err(|error| format!("Invalid Stepoff backup file: {error}"))?;
    if backup.version != 1 {
        return Err(format!("Unsupported backup version {}", backup.version));
    }
    let mut restored = 0usize;
    for (name, content) in &backup.files {
        if !BACKUP_FILES.contains(&name.as_str()) {
            continue;
        }
        // Validate TOML syntax before touching disk.
        let _: toml::Value = toml::from_str(content)
            .map_err(|error| format!("Corrupt {name} inside backup: {error}"))?;
        let target = crate::persistence::config_path(name)?;
        let _lock = crate::persistence::lock(&target)?;
        crate::persistence::atomic_write(&target, content.as_bytes())
            .map_err(|error| error.to_string())?;
        restored += 1;
    }
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_bundle_roundtrip_preserves_repos_and_servers() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("unit.stepoff");
        let bundle = UnitBundle {
            version: 1,
            name: "Task Force Alpha".into(),
            repositories: vec![BundleRepository {
                name: "Main Repo".into(),
                url: "https://mods.example.org/repo.json".into(),
                modset: Some("Required mods".into()),
            }],
            servers: vec![BundleServer {
                name: "Op Server".into(),
                address: "play.example.org".into(),
                port: 2302,
                teamspeak_url: Some("ts3server://ts.example.org".into()),
            }],
        };
        write_unit_bundle(&file, &bundle).unwrap();
        let read = read_unit_bundle(&file).unwrap();
        assert_eq!(read, bundle);
    }
}
