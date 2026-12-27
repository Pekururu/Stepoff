//! Finds newer versions of Stepoff on GitHub and downloads their installer.
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;
use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/Pekururu/Stepoff/releases/latest";
/// Every release needs the tag `v<version>`, as in `Cargo.toml`, and the installer
/// attached under this name. Drafts and pre-releases are not offered.
const SETUP: &str = "stepoff-windows-x86_64-setup.exe";
/// Far more than an installer needs.
const MAX_SETUP: u64 = 200 * 1024 * 1024;
const MAX_RELEASE: u64 = 1024 * 1024;

/// What GitHub says about a release, as far as it is used here.
#[derive(Clone, Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    /// `sha256:<hex>`, calculated by GitHub.
    digest: Option<String>,
}

/// A version newer than this one.
#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    /// The page of the release.
    pub page: String,
    setup: Option<Asset>,
}

/// Where to ask for the latest release. Development builds and tests do not ask
/// GitHub; `STEPOFF_UPDATES` can give them another address.
pub fn address() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("STEPOFF_UPDATES").ok()
    } else {
        Some(LATEST.into())
    }
}

/// The latest release, if it is newer than this version and has an installer.
pub fn find(address: &str) -> Result<Option<Update>, String> {
    let release = fetch(address, MAX_RELEASE, Duration::from_secs(20))?;
    let release = serde_json::from_slice(&release).map_err(|error| error.to_string())?;
    Ok(newer(release, env!("CARGO_PKG_VERSION")))
}

fn newer(release: Release, current: &str) -> Option<Update> {
    let version = release.tag_name.trim_start_matches('v').to_owned();
    let setup = release.assets.into_iter().find(|asset| asset.name == SETUP);
    let usable = setup.is_some() || !cfg!(windows);
    (usable && version_number(&version) > version_number(current)).then_some(Update {
        version,
        page: release.html_url,
        setup,
    })
}

pub fn version_number(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// Downloads the installer into `folder`. Only a file with the checksum that
/// GitHub gave is written there.
pub fn download(update: &Update, folder: &Path) -> Result<PathBuf, String> {
    let setup = update
        .setup
        .as_ref()
        .ok_or("the release has no installer")?;
    let expected = setup
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .ok_or("GitHub gave no checksum for the installer")?;
    let contents = fetch(
        &setup.browser_download_url,
        MAX_SETUP,
        Duration::from_secs(15 * 60),
    )?;
    if !format!("{:x}", Sha256::digest(&contents)).eq_ignore_ascii_case(expected) {
        return Err("the installer was damaged on the way, try again".into());
    }
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let path = folder.join(SETUP);
    fs::write(&path, contents).map_err(|error| error.to_string())?;
    Ok(path)
}

fn fetch(address: &str, limit: u64, timeout: Duration) -> Result<Vec<u8>, String> {
    let response = reqwest::blocking::Client::builder()
        .user_agent(concat!("Stepoff/", env!("CARGO_PKG_VERSION")))
        .https_only(!cfg!(debug_assertions))
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .build()
        .and_then(|client| client.get(address).send())
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| error.without_url().to_string())?;
    let mut contents = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut contents)
        .map_err(|error| error.to_string())?;
    if contents.len() as u64 > limit {
        return Err("the download is larger than expected".into());
    }
    Ok(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, asset: &str) -> Release {
        serde_json::from_value(serde_json::json!({
            "tag_name": tag,
            "html_url": "https://example.test/release",
            "assets": [{ "name": asset, "browser_download_url": "https://example.test/setup" }],
        }))
        .unwrap()
    }

    #[test]
    fn offers_only_newer_versions() {
        let version = |tag| newer(release(tag, SETUP), "0.9.1").map(|update| update.version);
        assert_eq!(version("v0.10.0").as_deref(), Some("0.10.0"));
        assert_eq!(version("0.9.2").as_deref(), Some("0.9.2"));
        for tag in ["v0.9.1", "v0.9.0", "nightly"] {
            assert_eq!(version(tag), None, "{tag}");
        }
        // Windows waits until the installer has been uploaded.
        let without = newer(release("v1.0.0", "source.zip"), "0.9.1");
        assert_eq!(without.is_none(), cfg!(windows));
    }

    #[test]
    fn needs_a_checksum() {
        let update = newer(release("v1.0.0", SETUP), "0.9.1").unwrap();
        let temp = tempfile::tempdir().unwrap();
        let error = download(&update, temp.path()).unwrap_err();
        assert!(error.contains("no checksum"), "{error}");
    }
}
