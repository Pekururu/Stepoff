use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRepository {
    pub id: String,
    pub name: String,
    pub autoconfig_url: String,
    pub destination: String,
    /// Published modset to sync. `None` syncs every addon in the repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modset: Option<String>,
    /// Swifty optional addons toggled on for syncing when `modset` is `None`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swifty_optionals: Vec<String>,
}

#[derive(Default, Deserialize, Serialize)]
struct RepositoryConfig {
    #[serde(default)]
    repositories: Vec<SavedRepository>,
}

/// An address without the login and password it may carry, for the screen.
pub fn shown_address(address: &str) -> String {
    let Ok(mut url) = url::Url::parse(address) else {
        return address.to_owned();
    };
    if url.username().is_empty() && url.password().is_none() {
        return address.to_owned();
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.into()
}

pub fn list() -> Result<Vec<SavedRepository>, String> {
    Ok(load()?.repositories)
}

pub fn get(id: &str) -> Result<SavedRepository, String> {
    load()?
        .repositories
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| "repository was not found".to_owned())
}

pub fn add(name: String, url: String, destination: String) -> Result<Vec<SavedRepository>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let destination = validate_destination(&destination)?;
    let mut config = load()?;
    if config
        .repositories
        .iter()
        .any(|item| item.autoconfig_url == url)
    {
        return Err("this repository is already configured".into());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    config.repositories.push(SavedRepository {
        id: format!("repository-{stamp:x}"),
        name,
        autoconfig_url: url,
        destination: destination.to_string_lossy().into_owned(),
        modset: None,
        swifty_optionals: Vec::new(),
    });
    save(&config)?;
    Ok(config.repositories)
}

pub fn update(id: &str, destination: String) -> Result<Vec<SavedRepository>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let destination = validate_destination(&destination)?;
    let mut config = load()?;
    let item = config
        .repositories
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or_else(|| "repository was not found".to_owned())?;
    item.destination = destination.to_string_lossy().into_owned();
    save(&config)?;
    Ok(config.repositories)
}

pub fn set_modset(id: &str, modset: Option<String>) -> Result<Vec<SavedRepository>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    config
        .repositories
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or_else(|| "repository was not found".to_owned())?
        .modset = modset;
    save(&config)?;
    Ok(config.repositories)
}

pub fn set_swifty_optionals(
    id: &str,
    optionals: Vec<String>,
) -> Result<Vec<SavedRepository>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    config
        .repositories
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or_else(|| "repository was not found".to_owned())?
        .swifty_optionals = optionals;
    save(&config)?;
    Ok(config.repositories)
}

pub fn remove(id: &str) -> Result<Vec<SavedRepository>, String> {
    let _config_lock = crate::persistence::lock(&config_path()?)?;
    let mut config = load()?;
    let before = config.repositories.len();
    config.repositories.retain(|item| item.id != id);
    if before == config.repositories.len() {
        return Err("repository was not found".into());
    }
    let _ = crate::secrets::delete(&crate::secrets::repo_key(id));
    save(&config)?;
    Ok(config.repositories)
}

fn validate_destination(value: &str) -> Result<PathBuf, String> {
    let path = Path::new(value);
    if !path.is_absolute() {
        return Err("repository destination must be an absolute path".into());
    }
    fs::create_dir_all(path)
        .map_err(|error| format!("could not create repository destination: {error}"))?;
    fs::canonicalize(path)
        .map_err(|error| format!("could not open repository destination: {error}"))
}

fn config_path() -> Result<PathBuf, String> {
    crate::persistence::config_path("repositories.toml")
}

fn load() -> Result<RepositoryConfig, String> {
    let mut config: RepositoryConfig = crate::persistence::load(&config_path()?)?;
    for repo in &mut config.repositories {
        repo.autoconfig_url = resolve_url_secret(&repo.autoconfig_url);
    }
    Ok(config)
}

fn save(config: &RepositoryConfig) -> Result<(), String> {
    let use_keyring = crate::launcher_options::load()
        .map(|s| s.use_keyring)
        .unwrap_or(true);
    let protected = RepositoryConfig {
        repositories: config
            .repositories
            .iter()
            .map(|repo| {
                let mut copy = repo.clone();
                copy.autoconfig_url =
                    protect_url_secret(&repo.id, &repo.autoconfig_url, use_keyring);
                copy
            })
            .collect(),
    };
    crate::persistence::save(&config_path()?, &protected)
}

fn protect_url_secret(repo_id: &str, address: &str, use_keyring: bool) -> String {
    let Ok(mut url) = url::Url::parse(address) else {
        return address.to_owned();
    };
    let Some(raw_pass) = url.password() else {
        return address.to_owned();
    };
    if raw_pass.is_empty() {
        return address.to_owned();
    }
    let decoded = percent_encoding::percent_decode_str(raw_pass)
        .decode_utf8()
        .map(|v| v.into_owned())
        .unwrap_or_else(|_| raw_pass.to_owned());
    let key = crate::secrets::repo_key(repo_id);
    let stored = crate::secrets::protect_password(&key, &decoded, use_keyring);
    if crate::secrets::is_sentinel(&stored) && url.set_password(Some(&stored)).is_ok() {
        url.into()
    } else {
        address.to_owned()
    }
}

fn resolve_url_secret(address: &str) -> String {
    let Ok(mut url) = url::Url::parse(address) else {
        return address.to_owned();
    };
    let Some(raw_pass) = url.password() else {
        return address.to_owned();
    };
    let decoded = percent_encoding::percent_decode_str(raw_pass)
        .decode_utf8()
        .map(|v| v.into_owned())
        .unwrap_or_else(|_| raw_pass.to_owned());
    if !crate::secrets::is_sentinel(&decoded) {
        return address.to_owned();
    }
    if let Some(resolved) = crate::secrets::resolve_password(&decoded)
        && url.set_password(Some(&resolved)).is_ok()
    {
        return url.into();
    }
    address.to_owned()
}
